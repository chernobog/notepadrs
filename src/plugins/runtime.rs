use std::collections::BTreeSet;
use std::fmt;

use serde::Serialize;
use wasmi::{Caller, Config, Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder};

use crate::plugins::manifest::{
    is_control_or_bidi, PluginCapability, PluginLimits, HOST_MAX_DIAGNOSTICS,
    HOST_MAX_DIAGNOSTIC_MESSAGE_BYTES, HOST_MAX_NOTICE_BYTES, HOST_MAX_OUTPUT_BYTES,
};

/// Host ABI error codes returned to WASM plugins.
pub const ABI_OK: i32 = 0;
pub const ABI_ERR_PERMISSION_DENIED: i32 = -403;
pub const ABI_ERR_INVALID_ARG: i32 = -400;
pub const ABI_ERR_TOO_LARGE: i32 = -413;
pub const ABI_ERR_INVALID_UTF8: i32 = -422;
pub const ABI_ERR_OUT_OF_FUEL: i32 = -429;

/// Base fuel charged per host ABI call plus per 64 bytes copied across the sandbox boundary.
const HOST_CALL_BASE_FUEL: u64 = 100;
const HOST_BYTES_PER_FUEL: usize = 64;

/// Privacy-preserving active document metadata (basename only — never full filesystem path!).
#[derive(Debug, Clone, Default, Serialize)]
pub struct DocumentMetadata {
    pub filename: String,
    pub language: String,
    pub cursor_line: u32,
    pub cursor_col: u32,
}

/// Input context provided to a sandboxed plugin command.
#[derive(Debug, Clone, Default)]
pub struct PluginInput {
    /// Active selection if non-empty, otherwise full active document text (subject to capabilities).
    pub document_text: String,
    pub selection_text: Option<String>,
    pub metadata: DocumentMetadata,
}

/// Severity of a structured diagnostic emitted by a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Info,
    Warning,
    Error,
}

impl DiagnosticSeverity {
    pub fn from_abi(code: i32) -> Self {
        match code {
            2 => Self::Error,
            1 => Self::Warning,
            _ => Self::Info,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// A clickable diagnostic emitted by a sandboxed plugin into the Diagnostics panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginDiagnostic {
    pub severity: DiagnosticSeverity,
    pub line: u32,
    pub col: u32,
    pub message: String,
}

/// How the plugin's returned text should be applied to the active editor tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputTarget {
    ReplaceDocument,
    ReplaceSelection,
}

/// Result produced by a sandboxed WASM plugin execution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginOutput {
    pub replacement: Option<(OutputTarget, String)>,
    pub notice: Option<String>,
    pub diagnostics: Vec<PluginDiagnostic>,
    pub fuel_consumed: u64,
}

/// Errors returned when loading or running a WASM plugin inside the sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginRuntimeError {
    InvalidModule(String),
    UnauthorizedImport(String),
    MissingExport(String),
    FuelExhausted { max_fuel: u64 },
    MemoryLimitExceeded(String),
    CapabilityDenied(PluginCapability),
    PluginReturnedError { code: i32, notice: Option<String> },
    Trap(String),
}

impl fmt::Display for PluginRuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModule(e) => write!(f, "Invalid WebAssembly module: {e}"),
            Self::UnauthorizedImport(e) => {
                write!(f, "Blocked unauthorized host/WASI import: {e}")
            }
            Self::MissingExport(name) => write!(f, "Plugin does not export `{name}`"),
            Self::FuelExhausted { max_fuel } => {
                write!(
                    f,
                    "Plugin exceeded CPU instruction budget ({max_fuel} fuel) and was terminated"
                )
            }
            Self::MemoryLimitExceeded(e) => {
                write!(f, "Plugin exceeded sandbox memory limit: {e}")
            }
            Self::CapabilityDenied(cap) => {
                write!(
                    f,
                    "Plugin attempted action requiring ungranted capability `{}`",
                    cap.as_str()
                )
            }
            Self::PluginReturnedError { code, notice } => {
                if let Some(msg) = notice {
                    write!(f, "Plugin failed (code {code}): {msg}")
                } else {
                    write!(f, "Plugin returned error code {code}")
                }
            }
            Self::Trap(e) => write!(f, "Plugin trapped: {e}"),
        }
    }
}

impl std::error::Error for PluginRuntimeError {}

struct SandboxState {
    limits: StoreLimits,
    capabilities: BTreeSet<PluginCapability>,
    effective_input: Vec<u8>,
    metadata_bytes: Vec<u8>,
    input_is_selection: bool,
    output_text: Option<String>,
    notice: Option<String>,
    diagnostics: Vec<PluginDiagnostic>,
    denied_capability: Option<PluginCapability>,
    host_fuel_exhausted: bool,
}

impl SandboxState {
    fn has_cap(&self, cap: PluginCapability) -> bool {
        self.capabilities.contains(&cap)
    }

    fn can_read_input(&self) -> bool {
        if self.input_is_selection {
            self.has_cap(PluginCapability::SelectionRead)
        } else {
            self.has_cap(PluginCapability::DocumentReadActive)
        }
    }

    fn required_read_cap(&self) -> PluginCapability {
        if self.input_is_selection {
            PluginCapability::SelectionRead
        } else {
            PluginCapability::DocumentReadActive
        }
    }

    fn required_write_cap(&self) -> PluginCapability {
        if self.input_is_selection {
            PluginCapability::SelectionReplace
        } else {
            PluginCapability::DocumentEditActive
        }
    }

    fn record_denial(&mut self, cap: PluginCapability) {
        if self.denied_capability.is_none() {
            self.denied_capability = Some(cap);
        }
    }
}

/// Executes a single exported command function inside a fresh, memory- & fuel-bounded `wasmi` sandbox.
pub fn execute_wasm_command(
    wasm_bytes: &[u8],
    export_name: &str,
    approved_capabilities: &BTreeSet<PluginCapability>,
    limits: &PluginLimits,
    input: &PluginInput,
) -> Result<PluginOutput, PluginRuntimeError> {
    if (wasm_bytes.len() as u64) > crate::plugins::manifest::MAX_WASM_BYTES {
        return Err(PluginRuntimeError::InvalidModule(format!(
            "WebAssembly module exceeds maximum allowed size ({} bytes)",
            crate::plugins::manifest::MAX_WASM_BYTES
        )));
    }
    if !wasm_bytes.starts_with(b"\0asm") {
        return Err(PluginRuntimeError::InvalidModule(
            "expected binary WebAssembly module (missing \\0asm magic header)".to_owned(),
        ));
    }

    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);

    let module = Module::new(&engine, wasm_bytes)
        .map_err(|e| PluginRuntimeError::InvalidModule(e.to_string()))?;

    // Reject any module importing outside our narrow `"notepadrs"` host namespace before instantiation.
    for import in module.imports() {
        if import.module() != "notepadrs" {
            return Err(PluginRuntimeError::UnauthorizedImport(format!(
                "{}::{}",
                import.module(),
                import.name()
            )));
        }
    }

    let max_memory_bytes = limits.effective_memory_bytes();
    let max_fuel = limits.effective_fuel();

    // Defense-in-depth: only populate guest-readable bytes if the corresponding read capability is granted.
    let (effective_input, input_is_selection) = match &input.selection_text {
        Some(sel)
            if !sel.is_empty()
                && approved_capabilities.contains(&PluginCapability::SelectionRead) =>
        {
            (sel.as_bytes().to_vec(), true)
        }
        _ if approved_capabilities.contains(&PluginCapability::DocumentReadActive) => {
            (input.document_text.as_bytes().to_vec(), false)
        }
        _ => (Vec::new(), false),
    };

    // Only populate basename-only metadata JSON when `document:read_metadata` is granted.
    let metadata_bytes = if approved_capabilities.contains(&PluginCapability::DocumentReadMetadata)
    {
        let safe_meta = DocumentMetadata {
            filename: std::path::Path::new(&input.metadata.filename)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| input.metadata.filename.clone()),
            language: input.metadata.language.clone(),
            cursor_line: input.metadata.cursor_line,
            cursor_col: input.metadata.cursor_col,
        };
        serde_json::to_vec(&safe_meta).unwrap_or_default()
    } else {
        Vec::new()
    };

    let store_limits = StoreLimitsBuilder::new()
        .memory_size(max_memory_bytes)
        .table_elements(2048)
        .instances(2)
        .memories(1)
        .tables(2)
        .trap_on_grow_failure(false)
        .build();

    let state = SandboxState {
        limits: store_limits,
        capabilities: approved_capabilities.clone(),
        effective_input,
        metadata_bytes,
        input_is_selection,
        output_text: None,
        notice: None,
        diagnostics: Vec::new(),
        denied_capability: None,
        host_fuel_exhausted: false,
    };

    let mut store = Store::new(&engine, state);
    store.limiter(|s| &mut s.limits);
    store
        .set_fuel(max_fuel)
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    let mut linker = Linker::<SandboxState>::new(&engine);
    register_host_abi(&mut linker)?;

    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| classify_wasmi_error(e, max_fuel))?;

    let func = instance
        .get_typed_func::<(), i32>(&store, export_name)
        .map_err(|_| PluginRuntimeError::MissingExport(export_name.to_owned()))?;

    let exit_code = func
        .call(&mut store, ())
        .map_err(|e| classify_wasmi_error(e, max_fuel))?;

    let remaining_fuel = store.get_fuel().unwrap_or(0);
    let fuel_consumed = max_fuel.saturating_sub(remaining_fuel);
    let final_state = store.into_data();

    if final_state.host_fuel_exhausted {
        return Err(PluginRuntimeError::FuelExhausted { max_fuel });
    }

    if let Some(denied) = final_state.denied_capability {
        return Err(PluginRuntimeError::CapabilityDenied(denied));
    }

    if exit_code != ABI_OK {
        return Err(PluginRuntimeError::PluginReturnedError {
            code: exit_code,
            notice: final_state.notice,
        });
    }

    let replacement = final_state.output_text.map(|text| {
        let target = if final_state.input_is_selection {
            OutputTarget::ReplaceSelection
        } else {
            OutputTarget::ReplaceDocument
        };
        (target, text)
    });

    Ok(PluginOutput {
        replacement,
        notice: final_state.notice,
        diagnostics: final_state.diagnostics,
        fuel_consumed,
    })
}

/// Charges fuel for host ABI work so a plugin cannot bypass CPU metering via tight host-call loops.
fn charge_host_fuel(caller: &mut Caller<'_, SandboxState>, bytes: usize) -> bool {
    let cost = HOST_CALL_BASE_FUEL.saturating_add((bytes / HOST_BYTES_PER_FUEL) as u64);
    let remaining = caller.get_fuel().unwrap_or(0);
    if remaining < cost {
        let _ = caller.set_fuel(0);
        caller.data_mut().host_fuel_exhausted = true;
        return false;
    }
    let _ = caller.set_fuel(remaining - cost);
    true
}

fn charge_host_bytes(caller: &mut Caller<'_, SandboxState>, bytes: usize) -> bool {
    let cost = (bytes / HOST_BYTES_PER_FUEL) as u64;
    if cost == 0 {
        return true;
    }
    let remaining = caller.get_fuel().unwrap_or(0);
    if remaining < cost {
        let _ = caller.set_fuel(0);
        caller.data_mut().host_fuel_exhausted = true;
        return false;
    }
    let _ = caller.set_fuel(remaining - cost);
    true
}

/// Strips control characters and BiDi override characters from plugin-supplied strings.
pub fn sanitize_ui_text(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .filter(|&c| !is_control_or_bidi(c))
        .collect::<String>()
        .trim()
        .to_owned()
}

fn register_host_abi(linker: &mut Linker<SandboxState>) -> Result<(), PluginRuntimeError> {
    linker
        .func_wrap(
            "notepadrs",
            "host_has_selection",
            |mut caller: Caller<'_, SandboxState>| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                let st = caller.data();
                if st.input_is_selection && st.has_cap(PluginCapability::SelectionRead) {
                    1
                } else {
                    0
                }
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_input_len",
            |mut caller: Caller<'_, SandboxState>| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                let st = caller.data_mut();
                if !st.can_read_input() {
                    let req = st.required_read_cap();
                    st.record_denial(req);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                i32::try_from(st.effective_input.len()).unwrap_or(ABI_ERR_TOO_LARGE)
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_read_input",
            |mut caller: Caller<'_, SandboxState>, dst_ptr: i32, max_len: i32| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                if dst_ptr < 0 || max_len < 0 {
                    return ABI_ERR_INVALID_ARG;
                }
                if !caller.data().can_read_input() {
                    let req = caller.data().required_read_cap();
                    caller.data_mut().record_denial(req);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return ABI_ERR_INVALID_ARG;
                };

                let to_copy = caller.data().effective_input.len().min(max_len as usize);
                if !charge_host_bytes(&mut caller, to_copy) {
                    return ABI_ERR_OUT_OF_FUEL;
                }

                let dst = dst_ptr as usize;
                let Some(end) = dst.checked_add(to_copy) else {
                    return ABI_ERR_INVALID_ARG;
                };

                let (mem_bytes, state) = memory.data_and_store_mut(&mut caller);
                if end > mem_bytes.len() {
                    return ABI_ERR_INVALID_ARG;
                }
                mem_bytes[dst..end].copy_from_slice(&state.effective_input[..to_copy]);
                i32::try_from(to_copy).unwrap_or(ABI_ERR_TOO_LARGE)
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_metadata_len",
            |mut caller: Caller<'_, SandboxState>| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                let st = caller.data_mut();
                if !st.has_cap(PluginCapability::DocumentReadMetadata) {
                    st.record_denial(PluginCapability::DocumentReadMetadata);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                i32::try_from(st.metadata_bytes.len()).unwrap_or(ABI_ERR_TOO_LARGE)
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_read_metadata",
            |mut caller: Caller<'_, SandboxState>, dst_ptr: i32, max_len: i32| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                if dst_ptr < 0 || max_len < 0 {
                    return ABI_ERR_INVALID_ARG;
                }
                if !caller
                    .data()
                    .has_cap(PluginCapability::DocumentReadMetadata)
                {
                    caller
                        .data_mut()
                        .record_denial(PluginCapability::DocumentReadMetadata);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return ABI_ERR_INVALID_ARG;
                };

                let to_copy = caller.data().metadata_bytes.len().min(max_len as usize);
                if !charge_host_bytes(&mut caller, to_copy) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                let dst = dst_ptr as usize;
                let Some(end) = dst.checked_add(to_copy) else {
                    return ABI_ERR_INVALID_ARG;
                };
                let (mem_bytes, state) = memory.data_and_store_mut(&mut caller);
                if end > mem_bytes.len() {
                    return ABI_ERR_INVALID_ARG;
                }
                mem_bytes[dst..end].copy_from_slice(&state.metadata_bytes[..to_copy]);
                i32::try_from(to_copy).unwrap_or(ABI_ERR_TOO_LARGE)
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_write_output",
            |mut caller: Caller<'_, SandboxState>, src_ptr: i32, len: i32| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                if src_ptr < 0 || len < 0 {
                    return ABI_ERR_INVALID_ARG;
                }
                let req = caller.data().required_write_cap();
                if !caller.data().has_cap(req) {
                    caller.data_mut().record_denial(req);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                let byte_len = len as usize;
                if byte_len > HOST_MAX_OUTPUT_BYTES {
                    return ABI_ERR_TOO_LARGE;
                }
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return ABI_ERR_INVALID_ARG;
                };

                let src = src_ptr as usize;
                let Some(end) = src.checked_add(byte_len) else {
                    return ABI_ERR_INVALID_ARG;
                };
                if end > memory.data_size(&caller) {
                    return ABI_ERR_INVALID_ARG;
                }
                if !charge_host_bytes(&mut caller, byte_len) {
                    return ABI_ERR_OUT_OF_FUEL;
                }

                let slice = &memory.data(&caller)[src..end];
                match std::str::from_utf8(slice) {
                    Ok(s) => {
                        let owned = s.to_owned();
                        if caller.data().denied_capability.is_none() {
                            caller.data_mut().output_text = Some(owned);
                        }
                        ABI_OK
                    }
                    Err(_) => ABI_ERR_INVALID_UTF8,
                }
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_set_notice",
            |mut caller: Caller<'_, SandboxState>, src_ptr: i32, len: i32| -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                if src_ptr < 0 || len < 0 {
                    return ABI_ERR_INVALID_ARG;
                }
                if !caller.data().has_cap(PluginCapability::UiStatusNotice) {
                    caller
                        .data_mut()
                        .record_denial(PluginCapability::UiStatusNotice);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                let byte_len = (len as usize).min(HOST_MAX_NOTICE_BYTES);
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return ABI_ERR_INVALID_ARG;
                };

                let src = src_ptr as usize;
                let Some(end) = src.checked_add(byte_len) else {
                    return ABI_ERR_INVALID_ARG;
                };
                if end > memory.data_size(&caller) {
                    return ABI_ERR_INVALID_ARG;
                }
                if !charge_host_bytes(&mut caller, byte_len) {
                    return ABI_ERR_OUT_OF_FUEL;
                }

                let slice = &memory.data(&caller)[src..end];
                match std::str::from_utf8(slice) {
                    Ok(s) => {
                        let clean = sanitize_ui_text(s);
                        if !clean.is_empty() {
                            caller.data_mut().notice = Some(clean);
                        }
                        ABI_OK
                    }
                    Err(_) => ABI_ERR_INVALID_UTF8,
                }
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    linker
        .func_wrap(
            "notepadrs",
            "host_emit_diagnostic",
            |mut caller: Caller<'_, SandboxState>,
             severity: i32,
             line: i32,
             col: i32,
             msg_ptr: i32,
             msg_len: i32|
             -> i32 {
                if !charge_host_fuel(&mut caller, 0) {
                    return ABI_ERR_OUT_OF_FUEL;
                }
                if msg_ptr < 0 || msg_len < 0 {
                    return ABI_ERR_INVALID_ARG;
                }
                if !caller.data().has_cap(PluginCapability::UiDiagnostics) {
                    caller
                        .data_mut()
                        .record_denial(PluginCapability::UiDiagnostics);
                    return ABI_ERR_PERMISSION_DENIED;
                }
                if caller.data().diagnostics.len() >= HOST_MAX_DIAGNOSTICS {
                    return ABI_ERR_TOO_LARGE;
                }
                let byte_len = (msg_len as usize).min(HOST_MAX_DIAGNOSTIC_MESSAGE_BYTES);
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return ABI_ERR_INVALID_ARG;
                };
                let src = msg_ptr as usize;
                let Some(end) = src.checked_add(byte_len) else {
                    return ABI_ERR_INVALID_ARG;
                };
                if end > memory.data_size(&caller) {
                    return ABI_ERR_INVALID_ARG;
                }
                if !charge_host_bytes(&mut caller, byte_len) {
                    return ABI_ERR_OUT_OF_FUEL;
                }

                let slice = &memory.data(&caller)[src..end];
                match std::str::from_utf8(slice) {
                    Ok(s) => {
                        let clean = sanitize_ui_text(s);
                        if !clean.is_empty() && caller.data().denied_capability.is_none() {
                            caller.data_mut().diagnostics.push(PluginDiagnostic {
                                severity: DiagnosticSeverity::from_abi(severity),
                                line: line.max(1) as u32,
                                col: col.max(1) as u32,
                                message: clean,
                            });
                        }
                        ABI_OK
                    }
                    Err(_) => ABI_ERR_INVALID_UTF8,
                }
            },
        )
        .map_err(|e| PluginRuntimeError::Trap(e.to_string()))?;

    Ok(())
}

fn classify_wasmi_error(err: wasmi::Error, max_fuel: u64) -> PluginRuntimeError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("out of fuel") || lower.contains("fuel") {
        PluginRuntimeError::FuelExhausted { max_fuel }
    } else if lower.contains("memory")
        && (lower.contains("limit") || lower.contains("grow") || lower.contains("minimum"))
    {
        PluginRuntimeError::MemoryLimitExceeded(msg)
    } else if lower.contains("import") || lower.contains("unknown") {
        PluginRuntimeError::UnauthorizedImport(msg)
    } else {
        PluginRuntimeError::Trap(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile_wat(src: &str) -> Vec<u8> {
        wat::parse_str(src).expect("valid test WAT")
    }

    #[test]
    fn rejects_raw_wat_text_in_production_runtime() {
        let wat_text = br#"(module (func (export "cmd") (result i32) i32.const 0))"#;
        let err = execute_wasm_command(
            wat_text,
            "cmd",
            &BTreeSet::new(),
            &PluginLimits::default(),
            &PluginInput::default(),
        )
        .unwrap_err();
        assert!(matches!(err, PluginRuntimeError::InvalidModule(_)));
    }

    #[test]
    fn terminates_infinite_loop_via_fuel_metering() {
        let wasm = compile_wat(
            r#"
            (module
              (memory (export "memory") 1)
              (func (export "cmd_hang") (result i32)
                (loop $l
                  br $l
                )
                i32.const 0
              )
            )
        "#,
        );
        let limits = PluginLimits {
            max_memory_mb: 1,
            max_fuel: 25_000,
        };
        let err = execute_wasm_command(
            &wasm,
            "cmd_hang",
            &BTreeSet::new(),
            &limits,
            &PluginInput::default(),
        )
        .unwrap_err();
        assert!(matches!(err, PluginRuntimeError::FuelExhausted { .. }));
    }

    #[test]
    fn blocks_unauthorized_wasi_imports() {
        let wasm = compile_wat(
            r#"
            (module
              (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
              (memory (export "memory") 1)
              (func (export "cmd_evil") (result i32)
                i32.const 1
                call $exit
                i32.const 0
              )
            )
        "#,
        );
        let err = execute_wasm_command(
            &wasm,
            "cmd_evil",
            &BTreeSet::new(),
            &PluginLimits::default(),
            &PluginInput::default(),
        )
        .unwrap_err();
        assert!(matches!(err, PluginRuntimeError::UnauthorizedImport(_)));
    }

    #[test]
    fn blocks_memory_bomb_exceeding_sandbox_limit() {
        let wasm = compile_wat(
            r#"
            (module
              (memory (export "memory") 64)
              (func (export "cmd_oom") (result i32)
                i32.const 0
              )
            )
        "#,
        );
        let limits = PluginLimits {
            max_memory_mb: 1,
            max_fuel: 100_000,
        };
        let err = execute_wasm_command(
            &wasm,
            "cmd_oom",
            &BTreeSet::new(),
            &limits,
            &PluginInput::default(),
        )
        .unwrap_err();
        assert!(matches!(
            err,
            PluginRuntimeError::MemoryLimitExceeded(_) | PluginRuntimeError::Trap(_)
        ));
    }

    #[test]
    fn enforces_capability_denial_when_plugin_tries_ungranted_write() {
        let wasm = compile_wat(
            r#"
            (module
              (import "notepadrs" "host_write_output" (func $write (param i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "hijacked")
              (func (export "cmd_overwrite") (result i32)
                i32.const 0
                i32.const 8
                call $write
                drop
                i32.const 0
              )
            )
        "#,
        );
        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentReadActive);

        let err = execute_wasm_command(
            &wasm,
            "cmd_overwrite",
            &caps,
            &PluginLimits::default(),
            &PluginInput {
                document_text: "safe".to_owned(),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert_eq!(
            err,
            PluginRuntimeError::CapabilityDenied(PluginCapability::DocumentEditActive)
        );
    }

    #[test]
    fn metadata_exposes_basename_only_and_diagnostics_are_sanitized_and_capped() {
        let wasm = compile_wat(
            r#"
            (module
              (import "notepadrs" "host_metadata_len" (func $mlen (result i32)))
              (import "notepadrs" "host_read_metadata" (func $mread (param i32 i32) (result i32)))
              (import "notepadrs" "host_emit_diagnostic" (func $diag (param i32 i32 i32 i32 i32) (result i32)))
              (memory (export "memory") 1)
              (func (export "cmd_meta_diag") (result i32)
                (local $len i32)
                (local.set $len (call $mlen))
                (drop (call $mread (i32.const 0) (local.get $len)))
                (drop (call $diag (i32.const 2) (i32.const 7) (i32.const 3) (i32.const 0) (local.get $len)))
                (i32.const 0)
              )
            )
        "#,
        );
        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentReadMetadata);
        caps.insert(PluginCapability::UiDiagnostics);

        let out = execute_wasm_command(
            &wasm,
            "cmd_meta_diag",
            &caps,
            &PluginLimits::default(),
            &PluginInput {
                metadata: DocumentMetadata {
                    filename: "/home/alice/secrets/config.json".to_owned(),
                    language: "JSON".to_owned(),
                    cursor_line: 4,
                    cursor_col: 9,
                },
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(out.diagnostics.len(), 1);
        assert_eq!(out.diagnostics[0].severity, DiagnosticSeverity::Error);
        assert_eq!(out.diagnostics[0].line, 7);
        assert_eq!(out.diagnostics[0].col, 3);
        // Must contain basename "config.json" and NEVER leak "/home/alice/secrets"!
        assert!(out.diagnostics[0].message.contains("config.json"));
        assert!(!out.diagnostics[0].message.contains("alice"));
    }

    #[test]
    fn rejects_out_of_bounds_write_without_allocating_and_sanitizes_bidi_notices() {
        let wasm = compile_wat(
            r#"
            (module
              (import "notepadrs" "host_write_output" (func $write (param i32 i32) (result i32)))
              (import "notepadrs" "host_set_notice" (func $notice (param i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "OK\e2\80\aeSPOOF\07\nLINE2")
              (func (export "cmd_probe") (result i32)
                i32.const 0
                i32.const 10485760
                call $write
                drop
                i32.const 0
                i32.const 17
                call $notice
                drop
                i32.const 0
              )
            )
        "#,
        );
        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentEditActive);
        caps.insert(PluginCapability::UiStatusNotice);

        let out = execute_wasm_command(
            &wasm,
            "cmd_probe",
            &caps,
            &PluginLimits::default(),
            &PluginInput::default(),
        )
        .unwrap();
        assert!(out.replacement.is_none());
        assert_eq!(out.notice.as_deref(), Some("OKSPOOF LINE2"));
    }

    #[test]
    fn executes_valid_sandboxed_transform_with_notice() {
        let wasm = compile_wat(
            r#"
            (module
              (import "notepadrs" "host_write_output" (func $write (param i32 i32) (result i32)))
              (import "notepadrs" "host_set_notice" (func $notice (param i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "HELLO FROM WASM")
              (data (i32.const 32) "Transformed!")
              (func (export "cmd_hello") (result i32)
                i32.const 0
                i32.const 15
                call $write
                drop
                i32.const 32
                i32.const 12
                call $notice
                drop
                i32.const 0
              )
            )
        "#,
        );
        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentReadActive);
        caps.insert(PluginCapability::DocumentEditActive);
        caps.insert(PluginCapability::UiStatusNotice);

        let out = execute_wasm_command(
            &wasm,
            "cmd_hello",
            &caps,
            &PluginLimits::default(),
            &PluginInput {
                document_text: "hello".to_owned(),
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(
            out.replacement,
            Some((OutputTarget::ReplaceDocument, "HELLO FROM WASM".to_owned()))
        );
        assert_eq!(out.notice.as_deref(), Some("Transformed!"));
        assert!(out.fuel_consumed > 0);
    }

    #[test]
    fn rejects_oversized_wasm_module_directly() {
        let mut huge = vec![0u8; (crate::plugins::manifest::MAX_WASM_BYTES as usize) + 1];
        huge[..4].copy_from_slice(b"\0asm");
        let err = execute_wasm_command(
            &huge,
            "cmd_noop",
            &BTreeSet::new(),
            &PluginLimits::default(),
            &PluginInput::default(),
        )
        .unwrap_err();
        assert!(matches!(err, PluginRuntimeError::InvalidModule(_)));
    }
}

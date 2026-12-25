//! Minimal safe Rust wrapper over the NotepadRS sandboxed WASM host ABI.
//!
//! Plugins compiled with this SDK run inside `wasmi` with zero OS, filesystem,
//! or network access—communicating exclusively through the narrow `"notepadrs"`
//! capability-gated host functions.

/// Diagnostic severity constants matching NotepadRS's host ABI.
pub const DIAG_INFO: i32 = 0;
pub const DIAG_WARN: i32 = 1;
pub const DIAG_ERROR: i32 = 2;

#[link(wasm_import_module = "notepadrs")]
extern "C" {
    fn host_has_selection() -> i32;
    fn host_input_len() -> i32;
    fn host_read_input(dst_ptr: i32, max_len: i32) -> i32;
    fn host_metadata_len() -> i32;
    fn host_read_metadata(dst_ptr: i32, max_len: i32) -> i32;
    fn host_write_output(src_ptr: i32, len: i32) -> i32;
    fn host_set_notice(src_ptr: i32, len: i32) -> i32;
    fn host_emit_diagnostic(severity: i32, line: i32, col: i32, msg_ptr: i32, msg_len: i32) -> i32;
}

/// Returns `true` when the active input comes from the user's current text selection.
pub fn has_selection() -> bool {
    unsafe { host_has_selection() == 1 }
}

/// Reads the UTF-8 input text (selection if granted & present, otherwise active document).
pub fn read_input() -> Result<String, i32> {
    let len = unsafe { host_input_len() };
    if len < 0 {
        return Err(len);
    }
    let mut buf = vec![0u8; len as usize];
    if len > 0 {
        let written = unsafe { host_read_input(buf.as_mut_ptr() as i32, len) };
        if written < 0 {
            return Err(written);
        }
        buf.truncate(written as usize);
    }
    String::from_utf8(buf).map_err(|_| -422)
}

/// Reads basename-only document metadata JSON (`filename`, `language`, `cursor_line`, `cursor_col`).
/// Requires the `document:read_metadata` capability.
pub fn read_metadata_json() -> Result<String, i32> {
    let len = unsafe { host_metadata_len() };
    if len < 0 {
        return Err(len);
    }
    let mut buf = vec![0u8; len as usize];
    if len > 0 {
        let written = unsafe { host_read_metadata(buf.as_mut_ptr() as i32, len) };
        if written < 0 {
            return Err(written);
        }
        buf.truncate(written as usize);
    }
    String::from_utf8(buf).map_err(|_| -422)
}

/// Sends replacement UTF-8 text back to the active NotepadRS document or selection.
pub fn write_output(text: &str) -> Result<(), i32> {
    let code = unsafe { host_write_output(text.as_ptr() as i32, text.len() as i32) };
    if code == 0 {
        Ok(())
    } else {
        Err(code)
    }
}

/// Displays a short notification message in NotepadRS's status bar.
pub fn set_notice(msg: &str) -> Result<(), i32> {
    let code = unsafe { host_set_notice(msg.as_ptr() as i32, msg.len() as i32) };
    if code == 0 {
        Ok(())
    } else {
        Err(code)
    }
}

/// Emits a clickable diagnostic into NotepadRS's Diagnostics panel.
/// Requires the `ui:diagnostics` capability.
pub fn emit_diagnostic(severity: i32, line: u32, col: u32, msg: &str) -> Result<(), i32> {
    let line_i32 = i32::try_from(line).unwrap_or(i32::MAX);
    let col_i32 = i32::try_from(col).unwrap_or(i32::MAX);
    let code = unsafe {
        host_emit_diagnostic(
            severity,
            line_i32,
            col_i32,
            msg.as_ptr() as i32,
            msg.len() as i32,
        )
    };
    if code == 0 {
        Ok(())
    } else {
        Err(code)
    }
}

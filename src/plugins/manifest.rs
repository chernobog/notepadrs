use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::fs_util::is_safe_single_filename;

/// Hard host-enforced resource ceilings that no plugin manifest can exceed.
pub const HOST_MAX_MEMORY_MB: u32 = 32;
pub const HOST_DEFAULT_MEMORY_MB: u32 = 16;
pub const HOST_MAX_FUEL: u64 = 50_000_000;
pub const HOST_DEFAULT_FUEL: u64 = 10_000_000;
pub const HOST_MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
pub const HOST_MAX_NOTICE_BYTES: usize = 256;
pub const HOST_MAX_DIAGNOSTICS: usize = 256;
pub const HOST_MAX_DIAGNOSTIC_MESSAGE_BYTES: usize = 256;
pub const MAX_MANIFEST_BYTES: u64 = 128 * 1024;
pub const MAX_WASM_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_PLUGIN_COMMANDS: usize = 64;

/// Risk classification displayed in the Plugin Manager permission review UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityRisk {
    Low,
    Medium,
}

impl CapabilityRisk {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
        }
    }
}

/// Least-privilege capabilities a WASM plugin may request in `plugin.toml`.
/// Every capability is default-deny: plugins receive zero OS, filesystem, or network access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PluginCapability {
    #[serde(rename = "document:read_active")]
    DocumentReadActive,
    #[serde(rename = "document:edit_active")]
    DocumentEditActive,
    #[serde(rename = "document:read_metadata")]
    DocumentReadMetadata,
    #[serde(rename = "selection:read")]
    SelectionRead,
    #[serde(rename = "selection:replace")]
    SelectionReplace,
    #[serde(rename = "ui:status_notice")]
    UiStatusNotice,
    #[serde(rename = "ui:diagnostics")]
    UiDiagnostics,
}

impl PluginCapability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DocumentReadActive => "document:read_active",
            Self::DocumentEditActive => "document:edit_active",
            Self::DocumentReadMetadata => "document:read_metadata",
            Self::SelectionRead => "selection:read",
            Self::SelectionReplace => "selection:replace",
            Self::UiStatusNotice => "ui:status_notice",
            Self::UiDiagnostics => "ui:diagnostics",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::DocumentReadActive => "Read the text of the currently active tab",
            Self::DocumentEditActive => "Replace the text of the currently active tab",
            Self::DocumentReadMetadata => {
                "Read active tab basename filename, language, and cursor line/column (no full path)"
            }
            Self::SelectionRead => "Read the currently selected text in the active tab",
            Self::SelectionReplace => "Replace the currently selected text in the active tab",
            Self::UiStatusNotice => "Display short status messages in the status bar",
            Self::UiDiagnostics => {
                "Emit clickable line/column diagnostics to the Diagnostics panel"
            }
        }
    }

    pub fn risk(self) -> CapabilityRisk {
        match self {
            Self::DocumentReadActive
            | Self::DocumentReadMetadata
            | Self::SelectionRead
            | Self::UiStatusNotice
            | Self::UiDiagnostics => CapabilityRisk::Low,
            Self::DocumentEditActive | Self::SelectionReplace => CapabilityRisk::Medium,
        }
    }
}

/// Optional resource limits declared by a plugin (always clamped by host ceilings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginLimits {
    pub max_memory_mb: u32,
    pub max_fuel: u64,
}

impl Default for PluginLimits {
    fn default() -> Self {
        Self {
            max_memory_mb: HOST_DEFAULT_MEMORY_MB,
            max_fuel: HOST_DEFAULT_FUEL,
        }
    }
}

impl PluginLimits {
    /// Returns linear memory limit in bytes, strictly clamped to host policy.
    pub fn effective_memory_bytes(&self) -> usize {
        let mb = self.max_memory_mb.clamp(1, HOST_MAX_MEMORY_MB) as usize;
        mb * 1024 * 1024
    }

    /// Returns WASM instruction fuel budget, strictly clamped to host policy.
    pub fn effective_fuel(&self) -> u64 {
        self.max_fuel.clamp(10_000, HOST_MAX_FUEL)
    }
}

/// A command exported by a plugin and surfaced in the Plugins menu & Plugin Manager.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginCommand {
    pub id: String,
    pub title: String,
    /// Name of the exported WASM function (`() -> i32`).
    pub export: String,
}

/// Parsed `plugin.toml` manifest bundled alongside a plugin's `.wasm` binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// Single-segment filename of the `.wasm` module inside the plugin directory (e.g. `plugin.wasm`).
    pub wasm: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub capabilities: BTreeSet<PluginCapability>,
    #[serde(default)]
    pub limits: PluginLimits,
    #[serde(default)]
    pub commands: Vec<PluginCommand>,
}

impl PluginManifest {
    /// Parses and validates a `plugin.toml` string, rejecting invalid IDs, control characters,
    /// or path traversal attempts.
    pub fn parse_and_validate(raw: &str) -> Result<Self, String> {
        if (raw.len() as u64) > MAX_MANIFEST_BYTES {
            return Err(format!(
                "plugin.toml exceeds maximum size ({MAX_MANIFEST_BYTES} bytes)"
            ));
        }
        let manifest: Self =
            toml::from_str(raw).map_err(|e| format!("Invalid plugin.toml: {e}"))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !is_valid_plugin_id(&self.id) {
            return Err(format!(
                "Invalid plugin id {:?}: must be 1..=128 ASCII alphanumeric/./-/_ chars, start & end with alphanumeric, and never contain `..`",
                self.id
            ));
        }

        if self.name.trim().is_empty()
            || self.name.len() > 128
            || has_forbidden_control_or_bidi(&self.name)
        {
            return Err("Plugin name must be 1..=128 printable characters".to_owned());
        }
        if self.version.trim().is_empty()
            || self.version.len() > 64
            || has_forbidden_control_or_bidi(&self.version)
        {
            return Err("Plugin version must be 1..=64 printable characters".to_owned());
        }
        if self.description.len() > 1024 || has_forbidden_control_or_bidi(&self.description) {
            return Err("Plugin description exceeds limit or contains control chars".to_owned());
        }
        if self.author.len() > 128 || has_forbidden_control_or_bidi(&self.author) {
            return Err("Plugin author exceeds limit or contains control chars".to_owned());
        }

        // Prevent path traversal out of the plugin directory.
        if !is_safe_single_filename(&self.wasm) || !self.wasm.ends_with(".wasm") {
            return Err(format!(
                "Invalid wasm filename {:?}: must be a single .wasm file in the plugin directory",
                self.wasm
            ));
        }

        if self.commands.is_empty() || self.commands.len() > MAX_PLUGIN_COMMANDS {
            return Err(format!(
                "Plugin manifest must declare between 1 and {MAX_PLUGIN_COMMANDS} commands"
            ));
        }
        let mut seen_ids = BTreeSet::new();
        for cmd in &self.commands {
            if cmd.id.trim().is_empty()
                || cmd.id.len() > 64
                || cmd.title.trim().is_empty()
                || cmd.title.len() > 128
                || cmd.export.trim().is_empty()
                || cmd.export.len() > 128
                || has_forbidden_control_or_bidi(&cmd.id)
                || has_forbidden_control_or_bidi(&cmd.title)
                || has_forbidden_control_or_bidi(&cmd.export)
            {
                return Err(
                    "Every command must define valid printable id, title, and export".to_owned(),
                );
            }
            if !seen_ids.insert(cmd.id.as_str()) {
                return Err(format!("Duplicate command id {:?}", cmd.id));
            }
        }

        Ok(())
    }
}

/// Validates a plugin ID so it is safe both as a unique identifier and as a single directory name.
pub fn is_valid_plugin_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 || id.contains("..") {
        return false;
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
        return false;
    }
    id.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// Detects control characters and Unicode BiDi override characters (Trojan Source / UI spoofing).
pub fn has_forbidden_control_or_bidi(s: &str) -> bool {
    s.chars().any(is_control_or_bidi)
}

pub fn is_control_or_bidi(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_manifest_and_clamps_limits() {
        let raw = r#"
id = "io.notepadrs.sample"
name = "Sample Plugin"
version = "0.1.0"
wasm = "plugin.wasm"
capabilities = ["document:read_active", "document:edit_active"]

[limits]
max_memory_mb = 9999
max_fuel = 999999999999

[[commands]]
id = "upper"
title = "Uppercase"
export = "cmd_upper"
"#;
        let m = PluginManifest::parse_and_validate(raw).unwrap();
        assert_eq!(m.id, "io.notepadrs.sample");
        assert_eq!(
            m.limits.effective_memory_bytes(),
            (HOST_MAX_MEMORY_MB as usize) * 1024 * 1024
        );
        assert_eq!(m.limits.effective_fuel(), HOST_MAX_FUEL);
    }

    #[test]
    fn rejects_wasm_and_id_path_traversal_and_control_injection() {
        for bad_id in [".", "..", "a..b", ".hidden", "bad/id", "bad\\id", "-lead"] {
            assert!(
                !is_valid_plugin_id(bad_id),
                "expected {bad_id:?} to be rejected"
            );
        }

        let raw_wasm_escape = r#"
id = "io.evil.escape"
name = "Evil"
version = "0.1.0"
wasm = "../../etc/evil.wasm"

[[commands]]
id = "x"
title = "X"
export = "x"
"#;
        assert!(PluginManifest::parse_and_validate(raw_wasm_escape).is_err());

        let raw_id_dotdot = r#"
id = ".."
name = "Escape"
version = "0.1.0"
wasm = "plugin.wasm"

[[commands]]
id = "x"
title = "X"
export = "x"
"#;
        assert!(PluginManifest::parse_and_validate(raw_id_dotdot).is_err());

        let raw_newline_inject = "id = \"io.evil.nl\"\nname = \"Evil\"\nversion = \"1.0\\ncapabilities=all\"\nwasm = \"plugin.wasm\"\n[[commands]]\nid = \"x\"\ntitle = \"X\"\nexport = \"x\"\n";
        assert!(PluginManifest::parse_and_validate(raw_newline_inject).is_err());
    }
}

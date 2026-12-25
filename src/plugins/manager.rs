use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::plugins::manifest::PluginManifest;
use crate::plugins::runtime::{execute_wasm_command, PluginInput, PluginOutput};
use crate::plugins::security::{
    evaluate_trust, verify_plugin_package, LockedPluginEntry, PluginLockfile, TrustStatus,
    VerificationStatus,
};

/// A discovered plugin directory paired with its verification and lockfile trust state.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    pub verification: VerificationStatus,
    pub trust: TrustStatus,
}

/// Manages discovery, verification, lockfile pinning, and sandboxed execution of plugins.
#[derive(Debug)]
pub struct PluginManager {
    plugins_dir: PathBuf,
    lockfile_path: PathBuf,
    pub lockfile: PluginLockfile,
    pub plugins: Vec<DiscoveredPlugin>,
    pub load_errors: Vec<String>,
    pub safe_mode: bool,
}

impl PluginManager {
    /// Creates a `PluginManager` rooted at the platform-standard NotepadRS data directory.
    pub fn default_location(safe_mode: bool) -> Self {
        let base = ProjectDirs::from("io", "notepadrs", "notepadrs")
            .map(|d| d.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".notepadrs_session"));
        Self::with_root(base, safe_mode)
    }

    /// Creates a `PluginManager` rooted at a specific directory (for tests or portable mode).
    pub fn with_root(data_root: PathBuf, safe_mode: bool) -> Self {
        let plugins_dir = data_root.join("plugins");
        let lockfile_path = data_root.join("plugins.lock.json");
        let lockfile = PluginLockfile::load(&lockfile_path);

        let mut mgr = Self {
            plugins_dir,
            lockfile_path,
            lockfile,
            plugins: Vec::new(),
            load_errors: Vec::new(),
            safe_mode,
        };
        mgr.reload();
        mgr
    }

    pub fn plugins_dir(&self) -> &Path {
        &self.plugins_dir
    }

    pub fn developer_mode(&self) -> bool {
        self.lockfile.developer_mode
    }

    pub fn set_developer_mode(&mut self, enabled: bool) {
        self.lockfile.developer_mode = enabled;
        let _ = self.lockfile.save(&self.lockfile_path);
        self.reevaluate_trust();
    }

    /// Scans `plugins_dir` for `<subdir>/plugin.toml` bundles, verifies hashes & Ed25519 signatures,
    /// and evaluates lockfile trust. Never executes plugin code during discovery.
    pub fn reload(&mut self) {
        self.plugins.clear();
        self.load_errors.clear();

        if !self.plugins_dir.is_dir() {
            return;
        }

        let Ok(entries) = fs::read_dir(&self.plugins_dir) else {
            return;
        };

        let mut subdirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        subdirs.sort();

        for dir in subdirs {
            let manifest_path = dir.join("plugin.toml");
            if !manifest_path.is_file() {
                continue;
            }
            let raw_manifest = match fs::read_to_string(&manifest_path) {
                Ok(s) => s,
                Err(e) => {
                    self.load_errors
                        .push(format!("Failed to read {}: {e}", manifest_path.display()));
                    continue;
                }
            };
            let manifest = match PluginManifest::parse_and_validate(&raw_manifest) {
                Ok(m) => m,
                Err(e) => {
                    self.load_errors
                        .push(format!("{}: {e}", manifest_path.display()));
                    continue;
                }
            };
            let wasm_path = dir.join(&manifest.wasm);
            let wasm_bytes = match fs::read(&wasm_path) {
                Ok(b) => b,
                Err(e) => {
                    self.load_errors.push(format!(
                        "Plugin `{}` missing WASM binary {}: {e}",
                        manifest.id,
                        wasm_path.display()
                    ));
                    continue;
                }
            };

            let verification = verify_plugin_package(&manifest, &wasm_bytes);
            let trust = evaluate_trust(&manifest, &verification, &self.lockfile);

            self.plugins.push(DiscoveredPlugin {
                dir,
                manifest,
                verification,
                trust,
            });
        }
    }

    fn reevaluate_trust(&mut self) {
        for p in &mut self.plugins {
            p.trust = evaluate_trust(&p.manifest, &p.verification, &self.lockfile);
        }
    }

    /// Installs a plugin folder into `plugins_dir/<plugin_id>`, keeping it in `PendingApproval`
    /// until the user reviews its signature and capabilities and clicks Approve.
    pub fn install_from_folder(&mut self, src_dir: &Path) -> Result<String, String> {
        let manifest_path = src_dir.join("plugin.toml");
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| format!("Could not read plugin.toml: {e}"))?;
        let manifest = PluginManifest::parse_and_validate(&raw)?;
        let wasm_src = src_dir.join(&manifest.wasm);
        let wasm_bytes =
            fs::read(&wasm_src).map_err(|e| format!("Could not read {}: {e}", manifest.wasm))?;

        let verification = verify_plugin_package(&manifest, &wasm_bytes);
        if verification.is_hard_blocked() {
            return Err(format!(
                "Refused to install tampered/invalid plugin `{}`: {:?}",
                manifest.id, verification
            ));
        }

        let dest_dir = self.plugins_dir.join(&manifest.id);
        fs::create_dir_all(&dest_dir).map_err(|e| format!("Could not create plugin dir: {e}"))?;
        fs::write(dest_dir.join("plugin.toml"), raw)
            .map_err(|e| format!("Failed to write plugin.toml: {e}"))?;
        fs::write(dest_dir.join(&manifest.wasm), wasm_bytes)
            .map_err(|e| format!("Failed to write {}: {e}", manifest.wasm))?;

        self.reload();
        Ok(manifest.id)
    }

    /// Explicitly approves and pins a plugin's current SHA-256, signer key, and capabilities.
    pub fn approve_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        let Some(plugin) = self.plugins.iter().find(|p| p.manifest.id == plugin_id) else {
            return Err(format!("Plugin `{plugin_id}` not found"));
        };
        if plugin.verification.is_hard_blocked() {
            return Err(format!(
                "Cannot approve `{plugin_id}`: cryptographic verification failed"
            ));
        }
        let is_unsigned = matches!(plugin.verification, VerificationStatus::Unsigned { .. });
        if is_unsigned && !self.lockfile.developer_mode {
            return Err(
                "Unsigned plugins cannot be approved unless Developer Mode is enabled".to_owned(),
            );
        }

        let sha256 = plugin
            .verification
            .sha256()
            .ok_or_else(|| "Missing SHA-256 digest".to_owned())?
            .to_owned();

        let entry = LockedPluginEntry {
            version: plugin.manifest.version.clone(),
            sha256,
            public_key: plugin.verification.public_key().map(str::to_owned),
            approved_capabilities: plugin.manifest.capabilities.clone(),
            enabled: true,
            allow_unsigned: is_unsigned,
        };

        self.lockfile.plugins.insert(plugin_id.to_owned(), entry);
        self.lockfile
            .save(&self.lockfile_path)
            .map_err(|e| format!("Failed to save plugins.lock.json: {e}"))?;
        self.reevaluate_trust();
        Ok(())
    }

    /// Toggles a previously approved plugin on or off while keeping its pinned hashes intact.
    pub fn set_enabled(&mut self, plugin_id: &str, enabled: bool) -> Result<(), String> {
        let Some(entry) = self.lockfile.plugins.get_mut(plugin_id) else {
            return Err(format!("Plugin `{plugin_id}` is not approved yet"));
        };
        entry.enabled = enabled;
        self.lockfile
            .save(&self.lockfile_path)
            .map_err(|e| format!("Failed to save plugins.lock.json: {e}"))?;
        self.reevaluate_trust();
        Ok(())
    }

    /// Revokes trust for a plugin by removing it from `plugins.lock.json`.
    pub fn revoke_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        self.lockfile.plugins.remove(plugin_id);
        self.lockfile
            .save(&self.lockfile_path)
            .map_err(|e| format!("Failed to save plugins.lock.json: {e}"))?;
        self.reevaluate_trust();
        Ok(())
    }

    /// Re-verifies the plugin on disk against `plugins.lock.json` (TOCTOU protection)
    /// and executes the requested command inside a fresh `wasmi` sandbox.
    pub fn run_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        input: &PluginInput,
    ) -> Result<PluginOutput, String> {
        if self.safe_mode {
            return Err("Safe Mode is active: all plugins are disabled".to_owned());
        }

        let Some(plugin) = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .cloned()
        else {
            return Err(format!("Plugin `{plugin_id}` not found"));
        };

        // Re-read & re-verify from disk right before execution to defeat post-load file swaps.
        let wasm_path = plugin.dir.join(&plugin.manifest.wasm);
        let wasm_bytes =
            fs::read(&wasm_path).map_err(|e| format!("Failed to read plugin WASM: {e}"))?;
        let fresh_verification = verify_plugin_package(&plugin.manifest, &wasm_bytes);
        let fresh_trust = evaluate_trust(&plugin.manifest, &fresh_verification, &self.lockfile);
        if !fresh_trust.can_execute() {
            self.reload();
            return Err(format!(
                "Execution blocked for `{plugin_id}`: trust state is {fresh_trust:?}"
            ));
        }

        let command = plugin
            .manifest
            .commands
            .iter()
            .find(|c| c.id == command_id)
            .ok_or_else(|| format!("Command `{command_id}` not found in `{plugin_id}`"))?;

        let approved_caps = self
            .lockfile
            .plugins
            .get(plugin_id)
            .map(|e| e.approved_capabilities.clone())
            .unwrap_or_default();

        execute_wasm_command(
            &wasm_bytes,
            &command.export,
            &approved_caps,
            &plugin.manifest.limits,
            input,
        )
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::manifest::PluginCapability;
    use crate::plugins::security::{generate_keypair, sign_plugin};
    use tempfile::tempdir;

    #[test]
    fn install_approve_execute_and_detect_disk_tampering() {
        let dir = tempdir().unwrap();
        let data_root = dir.path().join("data");
        let staging = dir.path().join("staging_plugin");
        fs::create_dir_all(&staging).unwrap();

        let wat = r#"
            (module
              (import "notepadrs" "host_write_output" (func $write (param i32 i32) (result i32)))
              (memory (export "memory") 1)
              (data (i32.const 0) "SIGNED_OK")
              (func (export "cmd_test") (result i32)
                i32.const 0
                i32.const 9
                call $write
                drop
                i32.const 0
              )
            )
        "#;
        let wasm_bytes = wat.as_bytes();
        let keys = generate_keypair().unwrap();

        let unsigned_toml = r#"
id = "io.notepadrs.demo"
name = "Demo Plugin"
version = "0.1.0"
wasm = "plugin.wasm"
capabilities = ["document:read_active", "document:edit_active"]

[[commands]]
id = "run"
title = "Run Demo"
export = "cmd_test"
"#;
        let mut manifest = PluginManifest::parse_and_validate(unsigned_toml).unwrap();
        let sig = sign_plugin(&manifest, wasm_bytes, &keys.secret_key_hex).unwrap();
        manifest.sha256 = Some(sig.sha256);
        manifest.public_key = Some(sig.public_key);
        manifest.signature = Some(sig.signature);

        fs::write(
            staging.join("plugin.toml"),
            toml::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(staging.join("plugin.wasm"), wasm_bytes).unwrap();

        let mut mgr = PluginManager::with_root(data_root, false);
        let id = mgr.install_from_folder(&staging).unwrap();
        assert_eq!(id, "io.notepadrs.demo");
        assert_eq!(mgr.plugins.len(), 1);
        assert_eq!(mgr.plugins[0].trust, TrustStatus::PendingApproval);

        // Cannot execute before explicit user approval!
        let input = PluginInput {
            document_text: "before".to_owned(),
            selection_text: None,
        };
        assert!(mgr.run_command(&id, "run", &input).is_err());

        // Approve & execute cleanly.
        mgr.approve_plugin(&id).unwrap();
        assert_eq!(mgr.plugins[0].trust, TrustStatus::Trusted);
        let out = mgr.run_command(&id, "run", &input).unwrap();
        assert_eq!(out.replacement.unwrap().1, "SIGNED_OK");

        // Post-approval tampering on disk is caught at execution time (TOCTOU protection)!
        let installed_wasm = mgr.plugins_dir().join(&id).join("plugin.wasm");
        fs::write(&installed_wasm, b"tampered bytes").unwrap();
        assert!(mgr.run_command(&id, "run", &input).is_err());
        assert!(matches!(mgr.plugins[0].trust, TrustStatus::Tampered(_)));

        // Verify capability list remained strict.
        assert!(!mgr.lockfile.plugins[&id]
            .approved_capabilities
            .contains(&PluginCapability::UiStatusNotice));
    }
}

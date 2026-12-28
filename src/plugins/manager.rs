use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::fs_util::{atomic_write_private, ensure_private_dir, read_regular_file_bounded};
use crate::plugins::manifest::{
    PluginCapability, PluginLimits, PluginManifest, MAX_MANIFEST_BYTES, MAX_WASM_BYTES,
};
use crate::plugins::registry::{
    ConfiguredRegistry, RegistryStore, SignedRegistryIndex, VerifiedRegistryBundle,
};
use crate::plugins::runtime::{execute_wasm_command, PluginInput, PluginOutput};
use crate::plugins::security::{
    evaluate_trust, parse_verifying_key_hex, verify_plugin_package, LockedPluginEntry,
    PluginLockfile, TrustStatus, VerificationStatus,
};

/// Verified, immutable plugin execution payload safe to send to a background worker thread.
#[derive(Debug, Clone)]
pub struct PreparedPluginRun {
    pub plugin_id: String,
    pub plugin_name: String,
    pub command_title: String,
    pub wasm_bytes: Vec<u8>,
    pub export_name: String,
    pub approved_caps: BTreeSet<PluginCapability>,
    pub limits: PluginLimits,
}

/// A discovered plugin directory paired with its verification and lockfile trust state.
#[derive(Debug, Clone)]
pub struct DiscoveredPlugin {
    pub dir: PathBuf,
    pub manifest: PluginManifest,
    pub verification: VerificationStatus,
    pub trust: TrustStatus,
}

/// Manages discovery, verification, lockfile pinning, signed registries, and sandboxed execution.
#[derive(Debug)]
pub struct PluginManager {
    plugins_dir: PathBuf,
    lockfile_path: PathBuf,
    registries_path: PathBuf,
    pub lockfile: PluginLockfile,
    pub registry_store: RegistryStore,
    pub cached_registries: Vec<(String, SignedRegistryIndex)>,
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
        let registries_path = data_root.join("registries.lock.json");
        let (lockfile, lock_warning) = PluginLockfile::load_with_warning(&lockfile_path);
        let (registry_store, registry_warning) = RegistryStore::load_with_warning(&registries_path);

        let mut mgr = Self {
            plugins_dir,
            lockfile_path,
            registries_path,
            lockfile,
            registry_store,
            cached_registries: Vec::new(),
            plugins: Vec::new(),
            load_errors: Vec::new(),
            safe_mode,
        };
        mgr.reload();
        if let Some(warn) = registry_warning {
            mgr.load_errors.insert(0, warn);
        }
        if let Some(warn) = lock_warning {
            mgr.load_errors.insert(0, warn);
        }
        mgr
    }

    pub fn add_registry(&mut self, reg: ConfiguredRegistry) -> Result<(), String> {
        let name = reg.name.trim();
        let source = reg.index_source.trim();
        let pk = reg.pinned_public_key.trim().to_ascii_lowercase();

        if name.is_empty()
            || name.len() > 128
            || crate::plugins::manifest::has_forbidden_control_or_bidi(name)
        {
            return Err("Registry name must be 1..=128 printable characters".to_owned());
        }
        if source.is_empty()
            || source.len() > 1024
            || crate::plugins::manifest::has_forbidden_control_or_bidi(source)
        {
            return Err("Registry index URL/path is invalid".to_owned());
        }
        if source.contains("://") && !source.starts_with("https://") {
            return Err("Remote registry URLs must use https://".to_owned());
        }
        if let Err(e) = parse_verifying_key_hex(&pk) {
            return Err(format!(
                "Pinned registry Ed25519 public key is invalid: {e}"
            ));
        }
        if self
            .registry_store
            .registries
            .iter()
            .any(|existing| existing.index_source == source)
        {
            return Err("That registry URL/path is already configured".to_owned());
        }
        self.registry_store.registries.push(ConfiguredRegistry {
            name: name.to_owned(),
            index_source: source.to_owned(),
            pinned_public_key: pk,
            last_sequence: 0,
        });
        self.registry_store
            .save(&self.registries_path)
            .map_err(|e| format!("Failed to save registries.lock.json: {e}"))
    }

    pub fn remove_registry(&mut self, idx: usize) {
        if idx < self.registry_store.registries.len() {
            let removed_src = self.registry_store.registries.remove(idx).index_source;
            self.cached_registries
                .retain(|(src, _)| src != &removed_src);
            let _ = self.registry_store.save(&self.registries_path);
        }
    }

    /// Updates anti-rollback sequence pin and caches a freshly verified registry index.
    pub fn record_verified_registry(&mut self, index_source: String, index: SignedRegistryIndex) {
        if let Some(cfg) = self
            .registry_store
            .registries
            .iter_mut()
            .find(|r| r.index_source == index_source)
        {
            if index.sequence > cfg.last_sequence {
                cfg.last_sequence = index.sequence;
                let _ = self.registry_store.save(&self.registries_path);
            }
        }
        self.cached_registries
            .retain(|(src, _)| src != &index_source);
        self.cached_registries.push((index_source, index));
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

    /// Scans `plugins_dir` for `<plugin_id>/plugin.toml` bundles, rejecting symlinks, oversized
    /// files, and directory-name/ID mismatches (preventing duplicate-ID shadowing).
    /// Never executes plugin code during discovery.
    pub fn reload(&mut self) {
        self.plugins.clear();
        self.load_errors.clear();

        let Ok(root_meta) = fs::symlink_metadata(&self.plugins_dir) else {
            return;
        };
        if root_meta.file_type().is_symlink() || !root_meta.file_type().is_dir() {
            self.load_errors.push(format!(
                "Plugins directory {} is a symlink or not a directory; refusing to scan",
                self.plugins_dir.display()
            ));
            return;
        }

        let Ok(entries) = fs::read_dir(&self.plugins_dir) else {
            return;
        };

        let mut subdirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        subdirs.sort();

        let mut seen_ids = BTreeSet::new();

        for dir in subdirs {
            let Ok(meta) = fs::symlink_metadata(&dir) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                self.load_errors.push(format!(
                    "Ignored symlinked plugin directory: {}",
                    dir.display()
                ));
                continue;
            }
            if !meta.file_type().is_dir() {
                continue;
            }

            let manifest_path = dir.join("plugin.toml");
            if fs::symlink_metadata(&manifest_path).is_err() {
                continue;
            }
            let manifest_bytes = match read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
            {
                Ok(b) => b,
                Err(e) => {
                    self.load_errors
                        .push(format!("Rejected {}: {e}", manifest_path.display()));
                    continue;
                }
            };
            let raw_manifest = match String::from_utf8(manifest_bytes) {
                Ok(s) => s,
                Err(_) => {
                    self.load_errors
                        .push(format!("{} is not valid UTF-8", manifest_path.display()));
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

            // Enforce directory name == manifest.id so one directory can never shadow another plugin ID.
            let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if dir_name != manifest.id {
                self.load_errors.push(format!(
                    "Rejected plugin `{}` in `{dir_name}`: folder name must match plugin id",
                    manifest.id
                ));
                continue;
            }
            if !seen_ids.insert(manifest.id.clone()) {
                self.load_errors
                    .push(format!("Rejected duplicate plugin id `{}`", manifest.id));
                continue;
            }

            let wasm_path = dir.join(&manifest.wasm);
            let wasm_bytes = match read_regular_file_bounded(&wasm_path, MAX_WASM_BYTES) {
                Ok(b) => b,
                Err(e) => {
                    self.load_errors.push(format!(
                        "Plugin `{}` rejected WASM binary {}: {e}",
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

    /// Installs a plugin folder into `plugins_dir/<plugin_id>`, rejecting symlinks, oversized
    /// files, and tampered packages, and keeping it in `PendingApproval` until user review.
    pub fn install_from_folder(&mut self, src_dir: &Path) -> Result<String, String> {
        let src_meta = fs::symlink_metadata(src_dir)
            .map_err(|e| format!("Could not inspect source folder: {e}"))?;
        if src_meta.file_type().is_symlink() || !src_meta.file_type().is_dir() {
            return Err(
                "Source plugin path must be a regular directory (not a symlink)".to_owned(),
            );
        }

        let manifest_path = src_dir.join("plugin.toml");
        let raw_bytes = read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
            .map_err(|e| format!("Could not safely read plugin.toml: {e}"))?;
        let raw = String::from_utf8(raw_bytes)
            .map_err(|_| "plugin.toml must be valid UTF-8".to_owned())?;
        let manifest = PluginManifest::parse_and_validate(&raw)?;

        let wasm_src = src_dir.join(&manifest.wasm);
        let wasm_bytes = read_regular_file_bounded(&wasm_src, MAX_WASM_BYTES)
            .map_err(|e| format!("Could not safely read {}: {e}", manifest.wasm))?;

        let verification = verify_plugin_package(&manifest, &wasm_bytes);
        if verification.is_hard_blocked() {
            return Err(format!(
                "Refused to install tampered/invalid plugin `{}`: {:?}",
                manifest.id, verification
            ));
        }

        ensure_private_dir(&self.plugins_dir)
            .map_err(|e| format!("Could not create plugins dir: {e}"))?;
        let dest_dir = self.plugins_dir.join(&manifest.id);
        if dest_dir.parent() != Some(self.plugins_dir.as_path()) {
            return Err("Invalid plugin destination path".to_owned());
        }
        if let Ok(meta) = fs::symlink_metadata(&dest_dir) {
            if meta.file_type().is_symlink() {
                return Err("Refusing to install into symlinked plugin directory".to_owned());
            }
        }
        ensure_private_dir(&dest_dir).map_err(|e| format!("Could not create plugin dir: {e}"))?;

        atomic_write_private(&dest_dir.join("plugin.toml"), raw.as_bytes())
            .map_err(|e| format!("Failed to write plugin.toml: {e}"))?;
        atomic_write_private(&dest_dir.join(&manifest.wasm), &wasm_bytes)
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

    /// Installs an already dual-key-verified registry bundle into `plugins_dir/<plugin_id>`.
    /// Never auto-approves: the installed plugin enters `PendingApproval` (or upgrade diff state).
    /// Re-validates the manifest, WASM bounds, and Ed25519 signature defensively before writing.
    pub fn install_verified_bundle(
        &mut self,
        bundle: VerifiedRegistryBundle,
    ) -> Result<String, String> {
        let parsed = PluginManifest::parse_and_validate(&bundle.manifest_raw)?;
        if parsed.id != bundle.manifest.id || parsed.wasm != bundle.manifest.wasm {
            return Err("Registry bundle manifest metadata does not match manifest_raw".to_owned());
        }
        if (bundle.wasm_bytes.len() as u64) > MAX_WASM_BYTES {
            return Err(format!(
                "Registry bundle WASM binary exceeds maximum size ({MAX_WASM_BYTES} bytes)"
            ));
        }
        if !matches!(
            verify_plugin_package(&parsed, &bundle.wasm_bytes),
            VerificationStatus::VerifiedSigned { .. }
        ) {
            return Err(
                "Refused to install registry bundle: Ed25519 signature verification failed"
                    .to_owned(),
            );
        }

        ensure_private_dir(&self.plugins_dir)
            .map_err(|e| format!("Could not create plugins dir: {e}"))?;
        let dest_dir = self.plugins_dir.join(&parsed.id);
        if dest_dir.parent() != Some(self.plugins_dir.as_path()) {
            return Err("Invalid plugin destination path".to_owned());
        }
        if let Ok(meta) = fs::symlink_metadata(&dest_dir) {
            if meta.file_type().is_symlink() {
                return Err("Refusing to install into symlinked plugin directory".to_owned());
            }
        }
        ensure_private_dir(&dest_dir).map_err(|e| format!("Could not create plugin dir: {e}"))?;

        atomic_write_private(
            &dest_dir.join("plugin.toml"),
            bundle.manifest_raw.as_bytes(),
        )
        .map_err(|e| format!("Failed to write plugin.toml: {e}"))?;
        atomic_write_private(&dest_dir.join(&parsed.wasm), &bundle.wasm_bytes)
            .map_err(|e| format!("Failed to write {}: {e}", parsed.wasm))?;

        let id = parsed.id;
        self.reload();
        Ok(id)
    }

    /// Re-reads and re-verifies BOTH `plugin.toml` AND the `.wasm` binary from disk right before
    /// execution (full TOCTOU protection) and returns a `PreparedPluginRun` ready for a worker thread.
    pub fn prepare_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
    ) -> Result<PreparedPluginRun, String> {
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

        let dir_meta = fs::symlink_metadata(&plugin.dir)
            .map_err(|e| format!("Failed to inspect plugin dir: {e}"))?;
        if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
            self.reload();
            return Err(format!("Blocked symlinked plugin directory `{plugin_id}`"));
        }

        let manifest_path = plugin.dir.join("plugin.toml");
        let manifest_bytes = read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
            .map_err(|e| format!("Failed to read plugin.toml: {e}"))?;
        let manifest_str = String::from_utf8(manifest_bytes)
            .map_err(|_| "plugin.toml is not valid UTF-8".to_owned())?;
        let fresh_manifest = PluginManifest::parse_and_validate(&manifest_str)?;
        if fresh_manifest.id != plugin_id {
            self.reload();
            return Err(format!(
                "Execution blocked: plugin.toml id changed from `{plugin_id}` to `{}`",
                fresh_manifest.id
            ));
        }

        let wasm_path = plugin.dir.join(&fresh_manifest.wasm);
        let wasm_bytes = read_regular_file_bounded(&wasm_path, MAX_WASM_BYTES)
            .map_err(|e| format!("Failed to read plugin WASM: {e}"))?;
        let fresh_verification = verify_plugin_package(&fresh_manifest, &wasm_bytes);
        let fresh_trust = evaluate_trust(&fresh_manifest, &fresh_verification, &self.lockfile);
        if !fresh_trust.can_execute() {
            self.reload();
            return Err(format!(
                "Execution blocked for `{plugin_id}`: trust state is {fresh_trust:?}"
            ));
        }

        let command = fresh_manifest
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

        Ok(PreparedPluginRun {
            plugin_id: fresh_manifest.id,
            plugin_name: fresh_manifest.name,
            command_title: command.title.clone(),
            wasm_bytes,
            export_name: command.export.clone(),
            approved_caps,
            limits: fresh_manifest.limits,
        })
    }

    /// Synchronously prepares (with full TOCTOU verification) and executes a plugin command.
    pub fn run_command(
        &mut self,
        plugin_id: &str,
        command_id: &str,
        input: &PluginInput,
    ) -> Result<PluginOutput, String> {
        let prepared = self.prepare_command(plugin_id, command_id)?;
        execute_wasm_command(
            &prepared.wasm_bytes,
            &prepared.export_name,
            &prepared.approved_caps,
            &prepared.limits,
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

    fn sample_wasm() -> Vec<u8> {
        wat::parse_str(
            r#"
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
        "#,
        )
        .unwrap()
    }

    #[test]
    fn install_approve_execute_and_detect_disk_tampering_of_wasm_and_manifest() {
        let dir = tempdir().unwrap();
        let data_root = dir.path().join("data");
        let staging = dir.path().join("staging_plugin");
        fs::create_dir_all(&staging).unwrap();

        let wasm_bytes = sample_wasm();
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
        let sig = sign_plugin(&manifest, &wasm_bytes, &keys.secret_key_hex).unwrap();
        manifest.sha256 = Some(sig.sha256);
        manifest.public_key = Some(sig.public_key);
        manifest.signature = Some(sig.signature);

        fs::write(
            staging.join("plugin.toml"),
            toml::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(staging.join("plugin.wasm"), &wasm_bytes).unwrap();

        let mut mgr = PluginManager::with_root(data_root, false);
        let id = mgr.install_from_folder(&staging).unwrap();
        assert_eq!(id, "io.notepadrs.demo");
        assert_eq!(mgr.plugins.len(), 1);
        assert_eq!(mgr.plugins[0].trust, TrustStatus::PendingApproval);

        // Cannot execute before explicit user approval!
        let input = PluginInput {
            document_text: "before".to_owned(),
            selection_text: None,
            ..Default::default()
        };
        assert!(mgr.run_command(&id, "run", &input).is_err());

        // Approve & execute cleanly.
        mgr.approve_plugin(&id).unwrap();
        assert_eq!(mgr.plugins[0].trust, TrustStatus::Trusted);
        let out = mgr.run_command(&id, "run", &input).unwrap();
        assert_eq!(out.replacement.unwrap().1, "SIGNED_OK");

        // Post-approval manifest tampering on disk (e.g. changing command export) is caught at run time!
        let installed_toml = mgr.plugins_dir().join(&id).join("plugin.toml");
        let mut tampered_manifest = manifest.clone();
        tampered_manifest.commands[0].export = "cmd_hijack".to_owned();
        fs::write(
            &installed_toml,
            toml::to_string_pretty(&tampered_manifest).unwrap(),
        )
        .unwrap();
        assert!(mgr.run_command(&id, "run", &input).is_err());
        assert!(matches!(mgr.plugins[0].trust, TrustStatus::Tampered(_)));

        // Restore valid manifest, then tamper WASM bytes -> also caught!
        fs::write(&installed_toml, toml::to_string_pretty(&manifest).unwrap()).unwrap();
        mgr.reload();
        let installed_wasm = mgr.plugins_dir().join(&id).join("plugin.wasm");
        fs::write(&installed_wasm, b"\0asmtampered").unwrap();
        assert!(mgr.run_command(&id, "run", &input).is_err());
        assert!(matches!(mgr.plugins[0].trust, TrustStatus::Tampered(_)));

        // Verify capability list remained strict.
        assert!(!mgr.lockfile.plugins[&id]
            .approved_capabilities
            .contains(&PluginCapability::UiStatusNotice));
    }

    #[test]
    fn rejects_mismatched_folder_name_to_prevent_duplicate_id_shadowing() {
        let dir = tempdir().unwrap();
        let data_root = dir.path().join("data");
        let wrong_dir = data_root.join("plugins").join("a_shadow_dir");
        fs::create_dir_all(&wrong_dir).unwrap();

        let wasm_bytes = sample_wasm();
        let raw_toml = r#"
id = "io.notepadrs.real"
name = "Shadow"
version = "0.1.0"
wasm = "plugin.wasm"
capabilities = ["document:read_active"]

[[commands]]
id = "run"
title = "Run"
export = "cmd_test"
"#;
        fs::write(wrong_dir.join("plugin.toml"), raw_toml).unwrap();
        fs::write(wrong_dir.join("plugin.wasm"), &wasm_bytes).unwrap();

        let mgr = PluginManager::with_root(data_root, false);
        assert!(mgr.plugins.is_empty());
        assert!(mgr
            .load_errors
            .iter()
            .any(|e| e.contains("folder name must match plugin id")));
    }

    #[test]
    fn add_registry_rejects_http_control_chars_and_duplicates() {
        let dir = tempdir().unwrap();
        let mut mgr = PluginManager::with_root(dir.path().join("data"), false);
        let kp = generate_keypair().unwrap();

        // Plain http:// must be rejected upfront.
        assert!(mgr
            .add_registry(ConfiguredRegistry {
                name: "Insecure".to_owned(),
                index_source: "http://example.com/registry.json".to_owned(),
                pinned_public_key: kp.public_key_hex.clone(),
                last_sequence: 0,
            })
            .is_err());

        // BiDi / control characters in name must be rejected.
        assert!(mgr
            .add_registry(ConfiguredRegistry {
                name: "Spoof\u{202E}Feed".to_owned(),
                index_source: "https://example.com/registry.json".to_owned(),
                pinned_public_key: kp.public_key_hex.clone(),
                last_sequence: 0,
            })
            .is_err());

        // Off-curve 64-hex Ed25519 key must be rejected immediately on add.
        assert!(mgr
            .add_registry(ConfiguredRegistry {
                name: "BadKey".to_owned(),
                index_source: "https://example.com/bad-key-registry.json".to_owned(),
                pinned_public_key: "ff".repeat(32),
                last_sequence: 0,
            })
            .is_err());

        // Valid HTTPS registry succeeds once, then duplicate source is rejected.
        let valid = ConfiguredRegistry {
            name: "Official".to_owned(),
            index_source: "https://plugins.notepadrs.dev/registry.json".to_owned(),
            pinned_public_key: kp.public_key_hex.clone(),
            last_sequence: 0,
        };
        mgr.add_registry(valid.clone()).unwrap();
        assert!(mgr.add_registry(valid).is_err());
        assert_eq!(mgr.registry_store.registries.len(), 1);
    }

    #[test]
    fn install_verified_bundle_rejects_forged_or_unsigned_bundle_and_surfaces_corrupt_registry_lock(
    ) {
        let dir = tempdir().unwrap();
        let data_root = dir.path().join("data");
        fs::create_dir_all(&data_root).unwrap();
        fs::write(data_root.join("registries.lock.json"), b"{corrupt").unwrap();

        let mut mgr = PluginManager::with_root(data_root, false);
        assert!(
            mgr.load_errors
                .iter()
                .any(|e| e.contains("registries.lock.json")),
            "expected registries.lock.json warning in load_errors: {:?}",
            mgr.load_errors
        );

        let raw = r#"
id = "io.notepadrs.forged"
name = "Forged"
version = "0.1.0"
wasm = "plugin.wasm"
capabilities = ["document:read_active"]

[[commands]]
id = "run"
title = "Run"
export = "cmd_test"
"#;
        let manifest = PluginManifest::parse_and_validate(raw).unwrap();
        let forged = VerifiedRegistryBundle {
            manifest_raw: raw.to_owned(),
            manifest,
            wasm_bytes: sample_wasm(),
        };
        assert!(mgr.install_verified_bundle(forged).is_err());
        assert!(mgr.plugins.is_empty());
    }
}

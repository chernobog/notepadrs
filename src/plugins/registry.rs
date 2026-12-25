use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::fs_util::{atomic_write_private, read_regular_file_bounded};
use crate::plugins::manifest::{
    has_forbidden_control_or_bidi, is_valid_plugin_id, PluginCapability, PluginManifest,
    MAX_MANIFEST_BYTES, MAX_WASM_BYTES,
};
use crate::plugins::security::{verify_plugin_package, VerificationStatus};

pub const REGISTRY_SCHEMA_VERSION: u32 = 1;
pub const MAX_REGISTRY_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_REGISTRY_ENTRIES: usize = 512;
pub const MAX_INDEX_LIFETIME_SECS: u64 = 90 * 86_400;
const CLOCK_SKEW_SECS: u64 = 300;
const HTTP_TIMEOUT_SECS: u64 = 20;

/// Single plugin listing inside a signed registry index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryPluginEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    /// HTTPS URL (or relative filename inside a local directory registry) to `plugin.toml`.
    pub manifest_url: String,
    /// HTTPS URL (or relative filename inside a local directory registry) to `plugin.wasm`.
    pub wasm_url: String,
    /// Expected lowercase hex SHA-256 of the `.wasm` binary.
    pub wasm_sha256: String,
    /// Expected lowercase hex Ed25519 public key of the plugin author (independent of registry key!).
    pub author_public_key: String,
    #[serde(default)]
    pub capabilities: BTreeSet<PluginCapability>,
    #[serde(default)]
    pub source_repo: Option<String>,
}

/// TUF-inspired signed registry index (`registry.json`) with expiration and anti-rollback sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRegistryIndex {
    pub schema_version: u32,
    pub registry_id: String,
    pub name: String,
    pub sequence: u64,
    pub issued_at_unix: u64,
    pub expires_at_unix: u64,
    pub entries: Vec<RegistryPluginEntry>,
    #[serde(default)]
    pub registry_public_key: Option<String>,
    #[serde(default)]
    pub registry_signature: Option<String>,
}

/// User-configured registry pinned in `registries.lock.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfiguredRegistry {
    pub name: String,
    /// Either an `https://.../registry.json` URL or a local directory/file path (for air-gapped feeds).
    pub index_source: String,
    /// Pinned 64-hex-char Ed25519 verifying key of the registry operator.
    pub pinned_public_key: String,
    /// Highest verified monotonic sequence number seen from this registry (anti-rollback).
    #[serde(default)]
    pub last_sequence: u64,
}

/// Persistent lockfile storing configured registries and their anti-rollback sequence counters.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RegistryStore {
    pub registries: Vec<ConfiguredRegistry>,
}

impl RegistryStore {
    pub fn load(path: &Path) -> Self {
        if fs::symlink_metadata(path).is_err() {
            return Self::default();
        }
        read_regular_file_bounded(path, MAX_REGISTRY_BYTES)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write_private(path, json.as_bytes())
    }
}

/// Verified downloaded plugin bundle ready to be installed into `PluginManager` as `PendingApproval`.
#[derive(Debug, Clone)]
pub struct VerifiedRegistryBundle {
    pub manifest_raw: String,
    pub manifest: PluginManifest,
    pub wasm_bytes: Vec<u8>,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Domain-separated canonical payload signed by the registry operator's Ed25519 key.
pub fn canonical_registry_payload(index: &SignedRegistryIndex) -> Vec<u8> {
    let mut sorted_entries = index.entries.clone();
    sorted_entries.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.version.cmp(&b.version)));

    let mut body = format!(
        "notepadrs-registry-v1\nschema={}\nregistry_id={}\nname={}\nsequence={}\nissued_at={}\nexpires_at={}\n",
        index.schema_version,
        index.registry_id,
        index.name,
        index.sequence,
        index.issued_at_unix,
        index.expires_at_unix,
    );

    for e in &sorted_entries {
        let caps: Vec<&str> = e.capabilities.iter().map(|c| c.as_str()).collect();
        body.push_str(&format!(
            "entry\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            e.id,
            e.version,
            e.name,
            e.manifest_url,
            e.wasm_url,
            e.wasm_sha256.to_ascii_lowercase(),
            e.author_public_key.to_ascii_lowercase(),
            caps.join(","),
            e.source_repo.as_deref().unwrap_or("")
        ));
    }

    body.into_bytes()
}

/// Signs a `SignedRegistryIndex` with the registry operator's 32-byte hex Ed25519 secret key.
pub fn sign_registry_index(
    index: &mut SignedRegistryIndex,
    secret_key_hex: &str,
) -> Result<String, String> {
    validate_registry_structure(index)?;

    let mut secret_vec =
        hex::decode(secret_key_hex.trim()).map_err(|e| format!("Invalid secret key hex: {e}"))?;
    let mut secret_arr: [u8; 32] = match secret_vec.as_slice().try_into() {
        Ok(arr) => arr,
        Err(_) => {
            secret_vec.zeroize();
            return Err("Ed25519 secret key must be 32 bytes (64 hex chars)".to_owned());
        }
    };
    secret_vec.zeroize();

    let signing_key = SigningKey::from_bytes(&secret_arr);
    secret_arr.zeroize();

    let pk_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let payload = canonical_registry_payload(index);
    let sig = signing_key.sign(&payload);

    index.registry_public_key = Some(pk_hex.clone());
    index.registry_signature = Some(hex::encode(sig.to_bytes()));
    Ok(pk_hex)
}

/// Verifies a registry index against a pinned Ed25519 public key, monotonic anti-rollback
/// sequence floor, and expiration window.
pub fn verify_registry_index(
    index: &SignedRegistryIndex,
    pinned_public_key_hex: &str,
    min_sequence: u64,
    now_unix: u64,
) -> Result<(), String> {
    validate_registry_structure(index)?;

    if index.sequence < min_sequence {
        return Err(format!(
            "Rollback detected: registry sequence {} is older than pinned sequence {min_sequence}",
            index.sequence
        ));
    }
    if now_unix > index.expires_at_unix {
        return Err(format!(
            "Registry index expired (expires_at={}, now={now_unix}); refusing stale catalog",
            index.expires_at_unix
        ));
    }
    if index.issued_at_unix > now_unix.saturating_add(CLOCK_SKEW_SECS) {
        return Err("Registry index issued_at is too far in the future".to_owned());
    }

    let expected_pk = pinned_public_key_hex.trim().to_ascii_lowercase();
    let declared_pk = index
        .registry_public_key
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| "Registry index is missing registry_public_key".to_owned())?;
    if declared_pk != expected_pk {
        return Err("Registry public key does not match pinned key".to_owned());
    }

    let sig_hex = index
        .registry_signature
        .as_deref()
        .ok_or_else(|| "Registry index is missing registry_signature".to_owned())?;

    let pk_bytes =
        hex::decode(&expected_pk).map_err(|e| format!("Invalid pinned public key hex: {e}"))?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| "Pinned public key must be 32 bytes (64 hex chars)".to_owned())?;
    let vk = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| format!("Invalid Ed25519 pinned public key: {e}"))?;

    let sig_bytes =
        hex::decode(sig_hex.trim()).map_err(|e| format!("Invalid registry signature hex: {e}"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "Registry signature must be 64 bytes (128 hex chars)".to_owned())?;
    let signature = Signature::from_bytes(&sig_arr);

    let payload = canonical_registry_payload(index);
    vk.verify_strict(&payload, &signature)
        .map_err(|e| format!("Registry Ed25519 signature verification failed: {e}"))?;

    Ok(())
}

fn validate_registry_structure(index: &SignedRegistryIndex) -> Result<(), String> {
    if index.schema_version != REGISTRY_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported registry schema_version {} (expected {REGISTRY_SCHEMA_VERSION})",
            index.schema_version
        ));
    }
    if !is_valid_plugin_id(&index.registry_id) {
        return Err(format!("Invalid registry_id {:?}", index.registry_id));
    }
    if index.name.trim().is_empty()
        || index.name.len() > 128
        || has_forbidden_control_or_bidi(&index.name)
    {
        return Err("Invalid registry name".to_owned());
    }
    if index.sequence == 0 {
        return Err("Registry sequence must be >= 1".to_owned());
    }
    if index.expires_at_unix <= index.issued_at_unix {
        return Err("Registry expires_at must be greater than issued_at".to_owned());
    }
    if index.expires_at_unix - index.issued_at_unix > MAX_INDEX_LIFETIME_SECS {
        return Err("Registry expiration window exceeds 90-day maximum".to_owned());
    }
    if index.entries.len() > MAX_REGISTRY_ENTRIES {
        return Err(format!(
            "Registry exceeds maximum entry count ({MAX_REGISTRY_ENTRIES})"
        ));
    }

    let mut seen = BTreeSet::new();
    for e in &index.entries {
        if !is_valid_plugin_id(&e.id) {
            return Err(format!("Invalid entry plugin id {:?}", e.id));
        }
        if !seen.insert(&e.id) {
            return Err(format!("Duplicate plugin id {:?} in registry", e.id));
        }
        if e.name.trim().is_empty()
            || e.name.len() > 128
            || e.version.trim().is_empty()
            || e.version.len() > 64
            || e.description.len() > 1024
            || e.author.len() > 128
            || has_forbidden_control_or_bidi(&e.name)
            || has_forbidden_control_or_bidi(&e.version)
            || has_forbidden_control_or_bidi(&e.description)
            || has_forbidden_control_or_bidi(&e.author)
            || has_forbidden_control_or_bidi(&e.manifest_url)
            || has_forbidden_control_or_bidi(&e.wasm_url)
        {
            return Err(format!(
                "Entry `{}` contains oversized or forbidden control characters",
                e.id
            ));
        }
        if e.wasm_sha256.len() != 64 || hex::decode(&e.wasm_sha256).is_err() {
            return Err(format!("Entry `{}` has invalid wasm_sha256", e.id));
        }
        if e.author_public_key.len() != 64 || hex::decode(&e.author_public_key).is_err() {
            return Err(format!("Entry `{}` has invalid author_public_key", e.id));
        }
        if let Some(ref repo) = e.source_repo {
            if repo.len() > 1024
                || has_forbidden_control_or_bidi(repo)
                || !repo.starts_with("https://")
            {
                return Err(format!(
                    "Entry `{}` has invalid source_repo (must be an https:// URL <= 1024 bytes without control chars)",
                    e.id
                ));
            }
        }
        validate_artifact_locator(&e.manifest_url)?;
        validate_artifact_locator(&e.wasm_url)?;
    }

    Ok(())
}

/// Validates that an artifact locator is either an `https://` URL or a safe relative path
/// (never plain `http://`, never `..`, never absolute local paths).
pub fn validate_artifact_locator(loc: &str) -> Result<(), String> {
    if loc.is_empty() || loc.len() > 1024 || has_forbidden_control_or_bidi(loc) {
        return Err("Invalid artifact locator".to_owned());
    }
    if loc.starts_with("https://") {
        return Ok(());
    }
    if loc.contains("://") {
        return Err(format!(
            "Refused insecure/unsupported URL scheme in `{loc}`: only https:// is allowed"
        ));
    }
    if loc.starts_with('/') || loc.starts_with('\\') || loc.contains("..") {
        return Err(format!(
            "Invalid relative artifact path `{loc}`: traversal or absolute paths are forbidden"
        ));
    }
    Ok(())
}

/// Fetches and cryptographically verifies a signed registry index from an `https://` URL
/// or local file path.
pub fn fetch_verified_registry_index(
    reg: &ConfiguredRegistry,
    now_unix: u64,
) -> Result<SignedRegistryIndex, String> {
    let bytes = fetch_source_bytes(&reg.index_source, None, MAX_REGISTRY_BYTES)?;
    let index: SignedRegistryIndex =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid registry JSON: {e}"))?;
    verify_registry_index(&index, &reg.pinned_public_key, reg.last_sequence, now_unix)?;
    Ok(index)
}

/// Downloads a plugin's `plugin.toml` and `.wasm` from a verified registry entry and performs
/// dual-key verification (registry pinning + author Ed25519 signature + exact capability match)
/// strictly in memory before anything is written to disk.
pub fn fetch_and_verify_registry_plugin(
    registry_index_source: &str,
    entry: &RegistryPluginEntry,
) -> Result<VerifiedRegistryBundle, String> {
    let base_dir = if !registry_index_source.contains("://") {
        Path::new(registry_index_source).parent()
    } else {
        None
    };

    let manifest_bytes = fetch_source_bytes(&entry.manifest_url, base_dir, MAX_MANIFEST_BYTES)?;
    let manifest_raw = String::from_utf8(manifest_bytes)
        .map_err(|_| "Downloaded plugin.toml is not valid UTF-8".to_owned())?;
    let manifest = PluginManifest::parse_and_validate(&manifest_raw)?;

    // Cross-check manifest identity & declared capabilities against the signed registry listing.
    if manifest.id != entry.id {
        return Err(format!(
            "Manifest id mismatch: registry listed `{}`, downloaded `{}`",
            entry.id, manifest.id
        ));
    }
    if manifest.version != entry.version {
        return Err(format!(
            "Manifest version mismatch: registry listed `{}`, downloaded `{}`",
            entry.version, manifest.version
        ));
    }
    if manifest.capabilities != entry.capabilities {
        return Err(
            "Capability mismatch between registry index and downloaded plugin.toml (blocked)"
                .to_owned(),
        );
    }

    let wasm_bytes = fetch_source_bytes(&entry.wasm_url, base_dir, MAX_WASM_BYTES)?;

    match verify_plugin_package(&manifest, &wasm_bytes) {
        VerificationStatus::VerifiedSigned { sha256, public_key } => {
            if sha256 != entry.wasm_sha256.to_ascii_lowercase() {
                return Err(
                    "Downloaded WASM SHA-256 does not match signed registry entry".to_owned(),
                );
            }
            if public_key != entry.author_public_key.to_ascii_lowercase() {
                return Err(
                    "Downloaded plugin author Ed25519 key does not match signed registry entry"
                        .to_owned(),
                );
            }
            Ok(VerifiedRegistryBundle {
                manifest_raw,
                manifest,
                wasm_bytes,
            })
        }
        other => Err(format!(
            "Downloaded plugin failed author Ed25519 verification: {other:?}"
        )),
    }
}

fn fetch_source_bytes(
    source: &str,
    local_base_dir: Option<&Path>,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    if source.starts_with("https://") {
        return fetch_https_bounded(source, max_bytes);
    }
    if source.contains("://") {
        return Err(format!(
            "Refused non-HTTPS URL `{source}` (only https:// is permitted)"
        ));
    }
    let path = if let Some(base) = local_base_dir {
        if source.starts_with('/') || source.starts_with('\\') || source.contains("..") {
            return Err(format!("Rejected unsafe relative path `{source}`"));
        }
        base.join(source)
    } else {
        Path::new(source).to_path_buf()
    };
    read_regular_file_bounded(&path, max_bytes)
        .map_err(|e| format!("Failed to read `{}`: {e}", path.display()))
}

fn fetch_https_bounded(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)))
        .max_redirects(5)
        .https_only(true)
        .build();
    let agent: ureq::Agent = config.into();

    let response = agent
        .get(url)
        .header("User-Agent", "NotepadRS-PluginAdmin/0.1")
        .call()
        .map_err(|e| format!("HTTPS fetch failed for `{url}`: {e}"))?;

    let mut reader = response.into_body().into_reader().take(max_bytes + 1);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed reading response body from `{url}`: {e}"))?;
    if (buf.len() as u64) > max_bytes {
        return Err(format!(
            "Remote payload from `{url}` exceeded maximum allowed size ({max_bytes} bytes)"
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::manifest::{PluginCommand, PluginLimits};
    use crate::plugins::security::{generate_keypair, sign_plugin};
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn build_signed_fixture(
        dir: &Path,
        author_sk: &str,
        registry_sk: &str,
        sequence: u64,
        expires_at_unix: u64,
    ) -> (PathBuf, String, SignedRegistryIndex) {
        let wasm = wat::parse_str(
            r#"(module (memory (export "memory") 1) (func (export "cmd_ok") (result i32) i32.const 0))"#,
        )
        .unwrap();

        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentReadActive);

        let mut manifest = PluginManifest {
            id: "io.notepadrs.sample".to_owned(),
            name: "Sample".to_owned(),
            version: "1.0.0".to_owned(),
            description: "Sample plugin".to_owned(),
            author: "Author".to_owned(),
            wasm: "plugin.wasm".to_owned(),
            sha256: None,
            public_key: None,
            signature: None,
            capabilities: caps.clone(),
            limits: PluginLimits::default(),
            commands: vec![PluginCommand {
                id: "ok".to_owned(),
                title: "OK".to_owned(),
                export: "cmd_ok".to_owned(),
            }],
        };
        let sig = sign_plugin(&manifest, &wasm, author_sk).unwrap();
        manifest.sha256 = Some(sig.sha256.clone());
        manifest.public_key = Some(sig.public_key.clone());
        manifest.signature = Some(sig.signature.clone());

        let pkg_dir = dir.join("pkg");
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::write(
            pkg_dir.join("plugin.toml"),
            toml::to_string_pretty(&manifest).unwrap(),
        )
        .unwrap();
        fs::write(pkg_dir.join("plugin.wasm"), &wasm).unwrap();

        let mut index = SignedRegistryIndex {
            schema_version: REGISTRY_SCHEMA_VERSION,
            registry_id: "io.notepadrs.official".to_owned(),
            name: "Official Registry".to_owned(),
            sequence,
            issued_at_unix: 1_700_000_000,
            expires_at_unix,
            entries: vec![RegistryPluginEntry {
                id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: manifest.version.clone(),
                description: manifest.description.clone(),
                author: manifest.author.clone(),
                manifest_url: "pkg/plugin.toml".to_owned(),
                wasm_url: "pkg/plugin.wasm".to_owned(),
                wasm_sha256: sig.sha256,
                author_public_key: sig.public_key,
                capabilities: caps,
                source_repo: Some("https://github.com/chernobog/notepadrs".to_owned()),
            }],
            registry_public_key: None,
            registry_signature: None,
        };
        let reg_pk = sign_registry_index(&mut index, registry_sk).unwrap();
        let index_path = dir.join("registry.json");
        fs::write(&index_path, serde_json::to_string_pretty(&index).unwrap()).unwrap();
        (index_path, reg_pk, index)
    }

    #[test]
    fn verifies_dual_key_registry_and_blocks_rollback_expiry_http_and_capability_lies() {
        let dir = tempdir().unwrap();
        let author = generate_keypair().unwrap();
        let registry = generate_keypair().unwrap();
        let attacker = generate_keypair().unwrap();
        let now = 1_700_001_000;

        let (index_path, reg_pk, mut index) = build_signed_fixture(
            dir.path(),
            &author.secret_key_hex,
            &registry.secret_key_hex,
            5,
            1_700_500_000,
        );

        let cfg = ConfiguredRegistry {
            name: "Official".to_owned(),
            index_source: index_path.display().to_string(),
            pinned_public_key: reg_pk.clone(),
            last_sequence: 5,
        };

        // 1. Valid fetch + dual-key plugin download succeeds.
        let verified_idx = fetch_verified_registry_index(&cfg, now).unwrap();
        let bundle =
            fetch_and_verify_registry_plugin(&cfg.index_source, &verified_idx.entries[0]).unwrap();
        assert_eq!(bundle.manifest.id, "io.notepadrs.sample");

        // 2. Rollback attack (sequence 5 < pinned 6) rejected!
        assert!(verify_registry_index(&index, &reg_pk, 6, now).is_err());

        // 3. Expired index rejected!
        assert!(verify_registry_index(&index, &reg_pk, 5, 1_700_600_000).is_err());

        // 4. Wrong pinned key rejected!
        assert!(verify_registry_index(&index, &attacker.public_key_hex, 5, now).is_err());

        // 5. Non-HTTPS URL rejected!
        assert!(validate_artifact_locator("http://evil.example/plugin.wasm").is_err());
        assert!(validate_artifact_locator("https://example.com/plugin.wasm").is_ok());

        // 6. Tampered registry entry breaks Ed25519 signature!
        index.entries[0].wasm_url = "https://evil.example/pwn.wasm".to_owned();
        assert!(verify_registry_index(&index, &reg_pk, 5, now).is_err());

        // 7. Author key mismatch or capability lie between registry and downloaded manifest rejected!
        let mut lying_entry = verified_idx.entries[0].clone();
        lying_entry.author_public_key = attacker.public_key_hex.clone();
        assert!(fetch_and_verify_registry_plugin(&cfg.index_source, &lying_entry).is_err());

        let mut cap_lie = verified_idx.entries[0].clone();
        cap_lie
            .capabilities
            .insert(PluginCapability::DocumentEditActive);
        assert!(fetch_and_verify_registry_plugin(&cfg.index_source, &cap_lie).is_err());

        // 8. Malicious or non-HTTPS source_repo (delimiter injection / http://) rejected!
        let mut bad_repo = verified_idx.clone();
        bad_repo.entries[0].source_repo =
            Some("https://example.com/repo\nentry\tinjected".to_owned());
        assert!(sign_registry_index(&mut bad_repo, &registry.secret_key_hex).is_err());

        let mut http_repo = verified_idx;
        http_repo.entries[0].source_repo = Some("http://insecure.example/repo".to_owned());
        assert!(sign_registry_index(&mut http_repo, &registry.secret_key_hex).is_err());
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

use crate::fs_util::{atomic_write_private, read_regular_file_bounded};
use crate::plugins::manifest::{PluginCapability, PluginManifest};

const MAX_LOCKFILE_BYTES: u64 = 2 * 1024 * 1024;

/// Cryptographic verification outcome for a plugin directory on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationStatus {
    /// Both SHA-256 hash and strict Ed25519 signature over the full canonical manifest payload passed.
    VerifiedSigned { sha256: String, public_key: String },
    /// No signature present (optional `sha256` matched if provided). Only runnable in Developer Mode.
    Unsigned { sha256: String },
    /// Declared `sha256` did not match the `.wasm` bytes on disk (hard block).
    HashMismatch { expected: String, actual: String },
    /// Signature or public key was malformed or failed strict Ed25519 verification (hard block).
    InvalidSignature { reason: String },
}

impl VerificationStatus {
    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::VerifiedSigned { sha256, .. } | Self::Unsigned { sha256 } => Some(sha256),
            Self::HashMismatch { actual, .. } => Some(actual),
            Self::InvalidSignature { .. } => None,
        }
    }

    pub fn public_key(&self) -> Option<&str> {
        match self {
            Self::VerifiedSigned { public_key, .. } => Some(public_key),
            _ => None,
        }
    }

    pub fn is_hard_blocked(&self) -> bool {
        matches!(
            self,
            Self::HashMismatch { .. } | Self::InvalidSignature { .. }
        )
    }
}

/// Trust evaluation combining cryptographic verification with `plugins.lock.json` pinning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustStatus {
    /// Verified, pinned in lockfile, capabilities unchanged, and enabled.
    Trusted,
    /// Pinned in lockfile, but toggled off by the user.
    Disabled,
    /// Newly discovered plugin that has not yet been approved by the user.
    PendingApproval,
    /// Hard-blocked due to hash mismatch or invalid signature.
    Tampered(String),
    /// Unsigned plugin while Developer Mode is off.
    UnsignedBlocked,
    /// Pinned plugin's `.wasm` hash changed on disk without re-approval.
    BinaryChanged {
        pinned_sha256: String,
        actual_sha256: String,
    },
    /// Pinned plugin's signing key changed (potential account/key takeover!).
    SignerChanged {
        pinned_key: Option<String>,
        actual_key: Option<String>,
    },
    /// Plugin requested capabilities beyond those approved in `plugins.lock.json`.
    CapabilityEscalation { added: Vec<PluginCapability> },
}

impl TrustStatus {
    pub fn can_execute(&self) -> bool {
        matches!(self, Self::Trusted)
    }
}

/// Side-by-side comparison between previously pinned capabilities and a candidate version's
/// requested capabilities (used during plugin upgrade review and Signed Registry browsing).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CapabilityDiff {
    pub added: Vec<PluginCapability>,
    pub removed: Vec<PluginCapability>,
    pub unchanged: Vec<PluginCapability>,
}

impl CapabilityDiff {
    pub fn compute(
        pinned: &BTreeSet<PluginCapability>,
        candidate: &BTreeSet<PluginCapability>,
    ) -> Self {
        let added = candidate.difference(pinned).copied().collect();
        let removed = pinned.difference(candidate).copied().collect();
        let unchanged = pinned.intersection(candidate).copied().collect();
        Self {
            added,
            removed,
            unchanged,
        }
    }

    pub fn has_changes(&self) -> bool {
        !self.added.is_empty() || !self.removed.is_empty()
    }

    pub fn has_escalation(&self) -> bool {
        !self.added.is_empty()
    }
}

/// Generated Ed25519 keypair encoded as hex strings.
#[derive(Debug, Clone)]
pub struct GeneratedKeypair {
    pub secret_key_hex: String,
    pub public_key_hex: String,
}

impl Drop for GeneratedKeypair {
    fn drop(&mut self) {
        self.secret_key_hex.zeroize();
    }
}

/// Signature metadata produced when signing a plugin package.
#[derive(Debug, Clone)]
pub struct PluginSignatureBundle {
    pub sha256: String,
    pub public_key: String,
    pub signature: String,
}

/// Pinned record stored in `plugins.lock.json` to prevent silent swaps or privilege escalation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedPluginEntry {
    pub version: String,
    pub sha256: String,
    pub public_key: Option<String>,
    pub approved_capabilities: BTreeSet<PluginCapability>,
    pub enabled: bool,
    #[serde(default)]
    pub allow_unsigned: bool,
}

/// Persistent lockfile storing pinned hashes, signer keys, and approved capabilities.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginLockfile {
    pub developer_mode: bool,
    pub plugins: BTreeMap<String, LockedPluginEntry>,
}

impl PluginLockfile {
    /// Loads `plugins.lock.json`, returning a warning message if the file exists but could not be parsed.
    pub fn load_with_warning(path: &Path) -> (Self, Option<String>) {
        if fs::symlink_metadata(path).is_err() {
            return (Self::default(), None);
        }
        let bytes = match read_regular_file_bounded(path, MAX_LOCKFILE_BYTES) {
            Ok(b) => b,
            Err(e) => {
                return (
                    Self::default(),
                    Some(format!(
                        "Could not read plugins.lock.json safely (failing closed): {e}"
                    )),
                );
            }
        };
        match serde_json::from_slice(&bytes) {
            Ok(lock) => (lock, None),
            Err(e) => (
                Self::default(),
                Some(format!(
                    "Corrupt plugins.lock.json (failing closed; re-approval required): {e}"
                )),
            ),
        }
    }

    pub fn load(path: &Path) -> Self {
        Self::load_with_warning(path).0
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        atomic_write_private(path, json.as_bytes())
    }
}

/// Computes lowercase hex SHA-256 digest of raw bytes.
pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Parses and cryptographically validates a 64-hex-char Ed25519 verifying key
/// (must be a canonical `y < 2^255 - 19`, on-curve, non-weak point).
pub fn parse_verifying_key_hex(pk_hex: &str) -> Result<VerifyingKey, String> {
    let trimmed = pk_hex.trim();
    let pk_bytes = hex::decode(trimmed).map_err(|e| format!("Malformed public_key hex: {e}"))?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| "Ed25519 public key must be 32 bytes (64 hex chars)".to_owned())?;
    // Reject non-canonical y-coordinates (y >= p = 2^255 - 19 = 0x7fff...ffed in little-endian).
    let non_canonical_y = pk_arr[0] >= 0xed
        && pk_arr[1..31].iter().all(|&b| b == 0xff)
        && (pk_arr[31] & 0x7f) == 0x7f;
    if non_canonical_y {
        return Err("Non-canonical Ed25519 public key encoding (y >= p)".to_owned());
    }
    let vk = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| format!("Invalid Ed25519 public key: {e}"))?;
    if vk.is_weak() {
        return Err("Weak (small-order) Ed25519 public key rejected".to_owned());
    }
    Ok(vk)
}

/// Builds the canonical domain-separated payload signed by Ed25519 (`notepadrs-plugin-v3`).
///
/// Binds `id`, `name`, `version`, `author`, `description`, `wasm` filename, `wasm_sha256`,
/// sorted `capabilities`, `limits`, and sorted `commands` (`id`, `export`, `title`) so an
/// attacker cannot tamper with ANY security- or identity-relevant field of `plugin.toml`
/// (including UI approval metadata) without invalidating the Ed25519 signature.
pub fn canonical_signing_payload(manifest: &PluginManifest, wasm_sha256: &str) -> Vec<u8> {
    let caps: Vec<&str> = manifest.capabilities.iter().map(|c| c.as_str()).collect();
    let mut cmds: Vec<String> = manifest
        .commands
        .iter()
        .map(|c| {
            format!(
                "{}:{}\t{}:{}\t{}:{}",
                c.id.len(),
                c.id,
                c.export.len(),
                c.export,
                c.title.len(),
                c.title
            )
        })
        .collect();
    cmds.sort();

    let payload = format!(
        "notepadrs-plugin-v3\nid={}\nname={}:{}\nversion={}\nauthor={}:{}\ndescription={}:{}\nwasm={}\nwasm_sha256={}\ncapabilities={}\nmax_memory_mb={}\nmax_fuel={}\ncommands={}\n",
        manifest.id,
        manifest.name.len(),
        manifest.name,
        manifest.version,
        manifest.author.len(),
        manifest.author,
        manifest.description.len(),
        manifest.description,
        manifest.wasm,
        wasm_sha256.to_ascii_lowercase(),
        caps.join(","),
        manifest.limits.max_memory_mb,
        manifest.limits.max_fuel,
        cmds.join("\n  ")
    );
    payload.into_bytes()
}

/// Generates a fresh Ed25519 signing keypair using OS cryptographic randomness.
pub fn generate_keypair() -> Result<GeneratedKeypair, String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| format!("CSPRNG error: {e}"))?;
    let signing_key = SigningKey::from_bytes(&secret);
    secret.zeroize();
    let verifying_key = signing_key.verifying_key();
    Ok(GeneratedKeypair {
        secret_key_hex: hex::encode(signing_key.to_bytes()),
        public_key_hex: hex::encode(verifying_key.to_bytes()),
    })
}

/// Signs a plugin manifest + WASM binary using a 32-byte hex-encoded Ed25519 secret key.
pub fn sign_plugin(
    manifest: &PluginManifest,
    wasm_bytes: &[u8],
    secret_key_hex: &str,
) -> Result<PluginSignatureBundle, String> {
    manifest.validate()?;

    let mut secret_vec =
        hex::decode(secret_key_hex.trim()).map_err(|e| format!("Invalid secret key hex: {e}"))?;
    let mut secret_arr: [u8; 32] = match secret_vec.as_slice().try_into() {
        Ok(arr) => arr,
        Err(_) => {
            secret_vec.zeroize();
            return Err("Ed25519 secret key must be exactly 32 bytes (64 hex chars)".to_owned());
        }
    };
    secret_vec.zeroize();

    let signing_key = SigningKey::from_bytes(&secret_arr);
    secret_arr.zeroize();

    let verifying_key = signing_key.verifying_key();
    let sha256 = compute_sha256_hex(wasm_bytes);
    let payload = canonical_signing_payload(manifest, &sha256);
    let sig = signing_key.sign(&payload);

    Ok(PluginSignatureBundle {
        sha256,
        public_key: hex::encode(verifying_key.to_bytes()),
        signature: hex::encode(sig.to_bytes()),
    })
}

/// Verifies a plugin's SHA-256 digest and (if present) strict Ed25519 signature.
pub fn verify_plugin_package(manifest: &PluginManifest, wasm_bytes: &[u8]) -> VerificationStatus {
    if let Err(reason) = manifest.validate() {
        return VerificationStatus::InvalidSignature {
            reason: format!("Invalid plugin manifest: {reason}"),
        };
    }

    let actual_sha256 = compute_sha256_hex(wasm_bytes);

    if let Some(expected) = &manifest.sha256 {
        let expected_norm = expected.trim().to_ascii_lowercase();
        if expected_norm != actual_sha256 {
            return VerificationStatus::HashMismatch {
                expected: expected_norm,
                actual: actual_sha256,
            };
        }
    }

    match (&manifest.public_key, &manifest.signature) {
        (Some(pk_hex), Some(sig_hex)) => {
            let verifying_key = match parse_verifying_key_hex(pk_hex) {
                Ok(vk) => vk,
                Err(reason) => {
                    return VerificationStatus::InvalidSignature { reason };
                }
            };

            let sig_bytes = match hex::decode(sig_hex.trim()) {
                Ok(b) => b,
                Err(e) => {
                    return VerificationStatus::InvalidSignature {
                        reason: format!("Malformed signature hex: {e}"),
                    };
                }
            };
            let sig_arr: [u8; 64] = match sig_bytes.try_into() {
                Ok(a) => a,
                Err(_) => {
                    return VerificationStatus::InvalidSignature {
                        reason: "signature must be 64 bytes (128 hex chars)".to_owned(),
                    };
                }
            };
            let signature = Signature::from_bytes(&sig_arr);
            let payload = canonical_signing_payload(manifest, &actual_sha256);

            if let Err(e) = verifying_key.verify_strict(&payload, &signature) {
                return VerificationStatus::InvalidSignature {
                    reason: format!("Ed25519 signature verification failed: {e}"),
                };
            }

            VerificationStatus::VerifiedSigned {
                sha256: actual_sha256,
                public_key: pk_hex.trim().to_ascii_lowercase(),
            }
        }
        (None, None) => VerificationStatus::Unsigned {
            sha256: actual_sha256,
        },
        _ => VerificationStatus::InvalidSignature {
            reason: "Both public_key and signature must be provided together".to_owned(),
        },
    }
}

/// Evaluates whether a plugin is trusted to execute given its cryptographic verification and lockfile pin.
pub fn evaluate_trust(
    manifest: &PluginManifest,
    verification: &VerificationStatus,
    lockfile: &PluginLockfile,
) -> TrustStatus {
    match verification {
        VerificationStatus::HashMismatch { expected, actual } => {
            return TrustStatus::Tampered(format!(
                "SHA-256 mismatch (expected {expected}, got {actual})"
            ));
        }
        VerificationStatus::InvalidSignature { reason } => {
            return TrustStatus::Tampered(reason.clone());
        }
        VerificationStatus::Unsigned { .. } if !lockfile.developer_mode => {
            return TrustStatus::UnsignedBlocked;
        }
        _ => {}
    }

    let Some(entry) = lockfile.plugins.get(&manifest.id) else {
        return TrustStatus::PendingApproval;
    };

    if matches!(verification, VerificationStatus::Unsigned { .. }) && !entry.allow_unsigned {
        return TrustStatus::PendingApproval;
    }

    let actual_key = verification.public_key().map(str::to_owned);
    if entry.public_key != actual_key {
        return TrustStatus::SignerChanged {
            pinned_key: entry.public_key.clone(),
            actual_key,
        };
    }

    let added_caps: Vec<PluginCapability> = manifest
        .capabilities
        .difference(&entry.approved_capabilities)
        .copied()
        .collect();
    if !added_caps.is_empty() {
        return TrustStatus::CapabilityEscalation { added: added_caps };
    }

    let actual_sha = verification.sha256().unwrap_or_default().to_owned();
    if entry.sha256 != actual_sha {
        return TrustStatus::BinaryChanged {
            pinned_sha256: entry.sha256.clone(),
            actual_sha256: actual_sha,
        };
    }

    if !entry.enabled {
        return TrustStatus::Disabled;
    }

    TrustStatus::Trusted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::manifest::{PluginCommand, PluginLimits};

    fn sample_manifest() -> PluginManifest {
        let mut caps = BTreeSet::new();
        caps.insert(PluginCapability::DocumentReadActive);
        PluginManifest {
            id: "io.notepadrs.test".to_owned(),
            name: "Test".to_owned(),
            version: "0.1.0".to_owned(),
            description: String::new(),
            author: String::new(),
            wasm: "plugin.wasm".to_owned(),
            sha256: None,
            public_key: None,
            signature: None,
            capabilities: caps,
            limits: PluginLimits::default(),
            commands: vec![PluginCommand {
                id: "run".to_owned(),
                title: "Run".to_owned(),
                export: "cmd_run".to_owned(),
            }],
        }
    }

    #[test]
    fn signed_plugin_verifies_and_detects_tampered_binary_capabilities_commands_or_limits() {
        let keys = generate_keypair().unwrap();
        let wasm = b"\0asm\x01\0\0\0";
        let mut manifest = sample_manifest();

        let bundle = sign_plugin(&manifest, wasm, &keys.secret_key_hex).unwrap();
        manifest.sha256 = Some(bundle.sha256.clone());
        manifest.public_key = Some(bundle.public_key.clone());
        manifest.signature = Some(bundle.signature.clone());

        let v = verify_plugin_package(&manifest, wasm);
        assert!(matches!(v, VerificationStatus::VerifiedSigned { .. }));

        // Tampering with WASM bytes is caught immediately.
        let tampered_wasm = b"\0asm\x01\0\0\x01";
        assert!(matches!(
            verify_plugin_package(&manifest, tampered_wasm),
            VerificationStatus::HashMismatch { .. }
        ));

        // Tampering with capabilities in plugin.toml breaks Ed25519 signature.
        let mut escalated = manifest.clone();
        escalated
            .capabilities
            .insert(PluginCapability::DocumentEditActive);
        assert!(matches!(
            verify_plugin_package(&escalated, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        // Tampering with command export target breaks Ed25519 signature (F-03).
        let mut remapped = manifest.clone();
        remapped.commands[0].export = "cmd_secret_export".to_owned();
        assert!(matches!(
            verify_plugin_package(&remapped, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        // Tampering with resource limits breaks Ed25519 signature (F-03).
        let mut raised_limits = manifest.clone();
        raised_limits.limits.max_fuel = 49_000_000;
        assert!(matches!(
            verify_plugin_package(&raised_limits, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        // Tampering with UI display metadata (name, author, description) breaks Ed25519 signature.
        let mut spoofed_name = manifest.clone();
        spoofed_name.name = "Official Trusted Formatter".to_owned();
        assert!(matches!(
            verify_plugin_package(&spoofed_name, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        let mut spoofed_author = manifest.clone();
        spoofed_author.author = "NotepadRS Maintainers".to_owned();
        assert!(matches!(
            verify_plugin_package(&spoofed_author, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        let mut spoofed_desc = manifest.clone();
        spoofed_desc.description = "Completely safe description".to_owned();
        assert!(matches!(
            verify_plugin_package(&spoofed_desc, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));

        // Non-canonical / off-curve 64-hex public key is rejected by parse_verifying_key_hex.
        assert!(parse_verifying_key_hex(&"ff".repeat(32)).is_err());
        assert!(parse_verifying_key_hex(&keys.public_key_hex).is_ok());
    }

    #[test]
    fn lockfile_blocks_unapproved_binary_swaps_signer_changes_and_capability_escalation() {
        let keys_a = generate_keypair().unwrap();
        let keys_b = generate_keypair().unwrap();
        let wasm_v1 = b"\0asm\x01\0\0\0";
        let wasm_v2 = b"\0asm\x01\0\0\x02";

        let mut manifest = sample_manifest();
        let sig1 = sign_plugin(&manifest, wasm_v1, &keys_a.secret_key_hex).unwrap();
        manifest.sha256 = Some(sig1.sha256.clone());
        manifest.public_key = Some(sig1.public_key.clone());
        manifest.signature = Some(sig1.signature.clone());

        let mut lockfile = PluginLockfile::default();
        let v1 = verify_plugin_package(&manifest, wasm_v1);
        assert_eq!(
            evaluate_trust(&manifest, &v1, &lockfile),
            TrustStatus::PendingApproval
        );

        // User approves v1
        lockfile.plugins.insert(
            manifest.id.clone(),
            LockedPluginEntry {
                version: manifest.version.clone(),
                sha256: sig1.sha256.clone(),
                public_key: Some(sig1.public_key.clone()),
                approved_capabilities: manifest.capabilities.clone(),
                enabled: true,
                allow_unsigned: false,
            },
        );
        assert_eq!(
            evaluate_trust(&manifest, &v1, &lockfile),
            TrustStatus::Trusted
        );

        // 1. Validly re-signed binary swap by same key -> BinaryChanged!
        let mut m_v2 = manifest.clone();
        let sig2 = sign_plugin(&m_v2, wasm_v2, &keys_a.secret_key_hex).unwrap();
        m_v2.sha256 = Some(sig2.sha256);
        m_v2.signature = Some(sig2.signature);
        let v2 = verify_plugin_package(&m_v2, wasm_v2);
        assert!(matches!(
            evaluate_trust(&m_v2, &v2, &lockfile),
            TrustStatus::BinaryChanged { .. }
        ));

        // 2. Validly signed update requesting a NEW capability -> CapabilityEscalation!
        let mut m_esc = manifest.clone();
        m_esc
            .capabilities
            .insert(PluginCapability::DocumentEditActive);
        let sig_esc = sign_plugin(&m_esc, wasm_v1, &keys_a.secret_key_hex).unwrap();
        m_esc.signature = Some(sig_esc.signature);
        let v_esc = verify_plugin_package(&m_esc, wasm_v1);
        assert!(matches!(
            evaluate_trust(&m_esc, &v_esc, &lockfile),
            TrustStatus::CapabilityEscalation { .. }
        ));

        // 3. Re-signed by a DIFFERENT key (supply-chain key takeover) -> SignerChanged!
        let mut m_key = manifest.clone();
        let sig_b = sign_plugin(&m_key, wasm_v1, &keys_b.secret_key_hex).unwrap();
        m_key.public_key = Some(sig_b.public_key);
        m_key.signature = Some(sig_b.signature);
        let v_key = verify_plugin_package(&m_key, wasm_v1);
        assert!(matches!(
            evaluate_trust(&m_key, &v_key, &lockfile),
            TrustStatus::SignerChanged { .. }
        ));
    }

    #[test]
    fn capability_diff_partitions_added_removed_and_unchanged() {
        let pinned: BTreeSet<PluginCapability> = [
            PluginCapability::DocumentReadActive,
            PluginCapability::SelectionRead,
            PluginCapability::UiStatusNotice,
        ]
        .into_iter()
        .collect();
        let candidate: BTreeSet<PluginCapability> = [
            PluginCapability::DocumentReadActive,
            PluginCapability::DocumentEditActive,
            PluginCapability::UiDiagnostics,
            PluginCapability::UiStatusNotice,
        ]
        .into_iter()
        .collect();

        let diff = CapabilityDiff::compute(&pinned, &candidate);
        assert!(diff.has_changes());
        assert!(diff.has_escalation());
        assert_eq!(
            diff.added,
            vec![
                PluginCapability::DocumentEditActive,
                PluginCapability::UiDiagnostics,
            ]
        );
        assert_eq!(diff.removed, vec![PluginCapability::SelectionRead]);
        assert_eq!(
            diff.unchanged,
            vec![
                PluginCapability::DocumentReadActive,
                PluginCapability::UiStatusNotice,
            ]
        );

        let same = CapabilityDiff::compute(&pinned, &pinned);
        assert!(!same.has_changes());
        assert!(!same.has_escalation());
        assert_eq!(same.unchanged.len(), 3);
    }
}

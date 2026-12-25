use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::Path;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::plugins::manifest::{PluginCapability, PluginManifest};

/// Cryptographic verification outcome for a plugin directory on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationStatus {
    /// Both SHA-256 hash and strict Ed25519 signature over `(id, version, sha256, capabilities)` passed.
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

/// Generated Ed25519 keypair encoded as hex strings.
#[derive(Debug, Clone)]
pub struct GeneratedKeypair {
    pub secret_key_hex: String,
    pub public_key_hex: String,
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
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Computes lowercase hex SHA-256 digest of raw bytes.
pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Builds the canonical domain-separated payload signed by Ed25519.
/// Binding `id`, `version`, `wasm_sha256`, and sorted `capabilities` guarantees
/// an attacker cannot edit `plugin.toml` to escalate permissions or spoof identity.
pub fn canonical_signing_payload(manifest: &PluginManifest, wasm_sha256: &str) -> Vec<u8> {
    let caps: Vec<&str> = manifest.capabilities.iter().map(|c| c.as_str()).collect();
    let payload = format!(
        "notepadrs-plugin-v1\nid={}\nversion={}\nwasm_sha256={}\ncapabilities={}\n",
        manifest.id,
        manifest.version,
        wasm_sha256.to_ascii_lowercase(),
        caps.join(",")
    );
    payload.into_bytes()
}

/// Generates a fresh Ed25519 signing keypair using OS cryptographic randomness.
pub fn generate_keypair() -> Result<GeneratedKeypair, String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| format!("CSPRNG error: {e}"))?;
    let signing_key = SigningKey::from_bytes(&secret);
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
    let secret_vec =
        hex::decode(secret_key_hex.trim()).map_err(|e| format!("Invalid secret key hex: {e}"))?;
    let secret_arr: [u8; 32] = secret_vec
        .try_into()
        .map_err(|_| "Ed25519 secret key must be exactly 32 bytes (64 hex chars)".to_owned())?;

    let signing_key = SigningKey::from_bytes(&secret_arr);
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
            let pk_bytes = match hex::decode(pk_hex.trim()) {
                Ok(b) => b,
                Err(e) => {
                    return VerificationStatus::InvalidSignature {
                        reason: format!("Malformed public_key hex: {e}"),
                    };
                }
            };
            let pk_arr: [u8; 32] = match pk_bytes.try_into() {
                Ok(a) => a,
                Err(_) => {
                    return VerificationStatus::InvalidSignature {
                        reason: "public_key must be 32 bytes (64 hex chars)".to_owned(),
                    };
                }
            };
            let verifying_key = match VerifyingKey::from_bytes(&pk_arr) {
                Ok(vk) => vk,
                Err(e) => {
                    return VerificationStatus::InvalidSignature {
                        reason: format!("Invalid Ed25519 public key: {e}"),
                    };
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
    fn signed_plugin_verifies_and_detects_tampered_binary_or_capability_escalation() {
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

        // Tampering with capabilities in plugin.toml breaks Ed25519 signature!
        let mut escalated = manifest.clone();
        escalated
            .capabilities
            .insert(PluginCapability::DocumentEditActive);
        assert!(matches!(
            verify_plugin_package(&escalated, wasm),
            VerificationStatus::InvalidSignature { .. }
        ));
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
}

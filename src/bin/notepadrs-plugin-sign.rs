use std::env;
use std::path::Path;
use std::process::ExitCode;

use zeroize::Zeroize;

use notepadrs::fs_util::{
    atomic_write_private, create_new_private_file, read_regular_file_bounded,
};
use notepadrs::plugins::manifest::{PluginManifest, MAX_MANIFEST_BYTES, MAX_WASM_BYTES};
use notepadrs::plugins::registry::{
    now_unix_secs, sign_registry_index, verify_registry_index, SignedRegistryIndex,
    MAX_REGISTRY_BYTES,
};
use notepadrs::plugins::security::{
    generate_keypair, sign_plugin, verify_plugin_package, VerificationStatus,
};

const MAX_KEYFILE_BYTES: u64 = 1024;

fn usage() {
    eprintln!(
        "Usage:
  notepadrs-plugin-sign keygen <secret-key-output-file>
  notepadrs-plugin-sign sign <plugin-dir> <secret-key-file>
  notepadrs-plugin-sign verify <plugin-dir>
  notepadrs-plugin-sign sign-registry <registry.json> <secret-key-file>
  notepadrs-plugin-sign verify-registry <registry.json> <pinned-pubkey-hex>"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("keygen") => {
            let Some(out_path) = args.get(1) else {
                usage();
                return ExitCode::FAILURE;
            };
            match generate_keypair() {
                Ok(kp) => {
                    let mut key_content = format!("{}\n", kp.secret_key_hex);
                    let res = create_new_private_file(Path::new(out_path), key_content.as_bytes());
                    key_content.zeroize();
                    if let Err(e) = res {
                        eprintln!("Failed to create secret key file (refusing to overwrite existing files or symlinks): {e}");
                        return ExitCode::FAILURE;
                    }
                    println!("Saved Ed25519 secret key to {out_path} with 0600 permissions (keep this private!)");
                    println!("Public key: {}", kp.public_key_hex);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Keygen failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("sign") => {
            let (Some(plugin_dir), Some(key_file)) = (args.get(1), args.get(2)) else {
                usage();
                return ExitCode::FAILURE;
            };
            if let Err(e) = cmd_sign(Path::new(plugin_dir), Path::new(key_file)) {
                eprintln!("Sign failed: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Some("verify") => {
            let Some(plugin_dir) = args.get(1) else {
                usage();
                return ExitCode::FAILURE;
            };
            if let Err(e) = cmd_verify(Path::new(plugin_dir)) {
                eprintln!("Verification failed: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Some("sign-registry") => {
            let (Some(reg_file), Some(key_file)) = (args.get(1), args.get(2)) else {
                usage();
                return ExitCode::FAILURE;
            };
            if let Err(e) = cmd_sign_registry(Path::new(reg_file), Path::new(key_file)) {
                eprintln!("Sign registry failed: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Some("verify-registry") => {
            let (Some(reg_file), Some(pinned_pk)) = (args.get(1), args.get(2)) else {
                usage();
                return ExitCode::FAILURE;
            };
            if let Err(e) = cmd_verify_registry(Path::new(reg_file), pinned_pk) {
                eprintln!("Verify registry failed: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        _ => {
            usage();
            ExitCode::FAILURE
        }
    }
}

fn read_secret_key_hex(key_file: &Path) -> Result<String, String> {
    let mut secret_bytes = read_regular_file_bounded(key_file, MAX_KEYFILE_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", key_file.display()))?;
    let secret_hex = String::from_utf8(secret_bytes.clone())
        .map_err(|_| format!("{} is not valid UTF-8", key_file.display()));
    secret_bytes.zeroize();
    secret_hex
}

fn cmd_sign(plugin_dir: &Path, key_file: &Path) -> Result<(), String> {
    let manifest_path = plugin_dir.join("plugin.toml");
    let raw_bytes = read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", manifest_path.display()))?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|_| format!("{} is not valid UTF-8", manifest_path.display()))?;
    let mut manifest = PluginManifest::parse_and_validate(&raw)?;

    let wasm_path = plugin_dir.join(&manifest.wasm);
    let wasm_bytes = read_regular_file_bounded(&wasm_path, MAX_WASM_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", wasm_path.display()))?;
    let mut secret_hex = read_secret_key_hex(key_file)?;

    let bundle_res = sign_plugin(&manifest, &wasm_bytes, &secret_hex);
    secret_hex.zeroize();
    let bundle = bundle_res?;

    manifest.sha256 = Some(bundle.sha256.clone());
    manifest.public_key = Some(bundle.public_key.clone());
    manifest.signature = Some(bundle.signature.clone());

    let serialized = toml::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize plugin.toml: {e}"))?;
    atomic_write_private(&manifest_path, serialized.as_bytes())
        .map_err(|e| format!("Failed to update {}: {e}", manifest_path.display()))?;

    println!("Signed plugin `{}` v{}", manifest.id, manifest.version);
    println!("  SHA-256:    {}", bundle.sha256);
    println!("  Public Key: {}", bundle.public_key);
    Ok(())
}

fn cmd_verify(plugin_dir: &Path) -> Result<(), String> {
    let manifest_path = plugin_dir.join("plugin.toml");
    let raw_bytes = read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", manifest_path.display()))?;
    let raw = String::from_utf8(raw_bytes)
        .map_err(|_| format!("{} is not valid UTF-8", manifest_path.display()))?;
    let manifest = PluginManifest::parse_and_validate(&raw)?;
    let wasm_path = plugin_dir.join(&manifest.wasm);
    let wasm_bytes = read_regular_file_bounded(&wasm_path, MAX_WASM_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", wasm_path.display()))?;

    match verify_plugin_package(&manifest, &wasm_bytes) {
        VerificationStatus::VerifiedSigned { sha256, public_key } => {
            println!("VERIFIED (Ed25519): {} v{}", manifest.id, manifest.version);
            println!("  SHA-256:    {sha256}");
            println!("  Public Key: {public_key}");
            Ok(())
        }
        VerificationStatus::Unsigned { sha256 } => Err(format!(
            "Plugin is unsigned (SHA-256: {sha256}). Sign with `notepadrs-plugin-sign sign`."
        )),
        VerificationStatus::HashMismatch { expected, actual } => Err(format!(
            "SHA-256 mismatch! Expected {expected}, actual {actual}"
        )),
        VerificationStatus::InvalidSignature { reason } => Err(reason),
    }
}

fn cmd_sign_registry(reg_file: &Path, key_file: &Path) -> Result<(), String> {
    let raw_bytes = read_regular_file_bounded(reg_file, MAX_REGISTRY_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", reg_file.display()))?;
    let mut index: SignedRegistryIndex =
        serde_json::from_slice(&raw_bytes).map_err(|e| format!("Invalid registry JSON: {e}"))?;

    let mut secret_hex = read_secret_key_hex(key_file)?;
    let sign_res = sign_registry_index(&mut index, &secret_hex);
    secret_hex.zeroize();
    let pk_hex = sign_res?;

    let serialized = serde_json::to_string_pretty(&index)
        .map_err(|e| format!("Failed to serialize registry JSON: {e}"))?;
    atomic_write_private(reg_file, serialized.as_bytes())
        .map_err(|e| format!("Failed to write {}: {e}", reg_file.display()))?;

    println!(
        "Signed registry `{}` (seq={}, entries={})",
        index.registry_id,
        index.sequence,
        index.entries.len()
    );
    println!("  Registry Public Key: {pk_hex}");
    println!("  Expires (Unix):      {}", index.expires_at_unix);
    Ok(())
}

fn cmd_verify_registry(reg_file: &Path, pinned_pk: &str) -> Result<(), String> {
    let raw_bytes = read_regular_file_bounded(reg_file, MAX_REGISTRY_BYTES)
        .map_err(|e| format!("Could not read {}: {e}", reg_file.display()))?;
    let index: SignedRegistryIndex =
        serde_json::from_slice(&raw_bytes).map_err(|e| format!("Invalid registry JSON: {e}"))?;

    verify_registry_index(&index, pinned_pk, 1, now_unix_secs())?;
    println!(
        "VERIFIED REGISTRY (Ed25519): {} ({}) seq={} entries={}",
        index.name,
        index.registry_id,
        index.sequence,
        index.entries.len()
    );
    Ok(())
}

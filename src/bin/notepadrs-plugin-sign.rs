use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_dalek::SigningKey;
use zeroize::Zeroize;

use notepadrs::fs_util::{
    atomic_write_private, create_new_private_file, read_regular_file_bounded,
};
use notepadrs::plugins::manifest::{PluginManifest, MAX_MANIFEST_BYTES, MAX_WASM_BYTES};
use notepadrs::plugins::registry::{
    now_unix_secs, sign_registry_index, verify_registry_index, RegistryPluginEntry,
    SignedRegistryIndex, MAX_INDEX_LIFETIME_SECS, MAX_REGISTRY_BYTES, REGISTRY_SCHEMA_VERSION,
};
use notepadrs::plugins::security::{
    generate_keypair, sign_plugin, verify_plugin_package, VerificationStatus,
};

const MAX_KEYFILE_BYTES: u64 = 1024;

fn usage() {
    eprintln!(
        "Usage:
  notepadrs-plugin-sign keygen <secret-key-output-file>
  notepadrs-plugin-sign pubkey <secret-key-file>
  notepadrs-plugin-sign sign <plugin-dir> <secret-key-file>
  notepadrs-plugin-sign verify <plugin-dir>
  notepadrs-plugin-sign build-registry \\
      --registry-id <id> --name <display-name> --sequence <u64> \\
      --base-url <https://...> --plugins-dir <dir> --key <registry-key-file> --out <registry.json> \\
      [--flat-assets] [--source-repo <https://...>] [--ttl-days <1..=90>]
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
        Some("pubkey") => {
            let Some(key_file) = args.get(1) else {
                usage();
                return ExitCode::FAILURE;
            };
            match cmd_pubkey(Path::new(key_file)) {
                Ok(pk) => {
                    println!("{pk}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Pubkey failed: {e}");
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
        Some("build-registry") => {
            if let Err(e) = cmd_build_registry(&args[1..]) {
                eprintln!("Build registry failed: {e}");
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

fn cmd_pubkey(key_file: &Path) -> Result<String, String> {
    let mut secret_hex = read_secret_key_hex(key_file)?;
    let decoded = hex::decode(secret_hex.trim());
    secret_hex.zeroize();
    let mut secret_vec = decoded.map_err(|e| format!("Invalid secret key hex: {e}"))?;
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
    Ok(hex::encode(signing_key.verifying_key().to_bytes()))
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

fn cmd_build_registry(args: &[String]) -> Result<(), String> {
    let mut registry_id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut sequence: Option<u64> = None;
    let mut base_url: Option<String> = None;
    let mut plugins_dir: Option<PathBuf> = None;
    let mut key_file: Option<PathBuf> = None;
    let mut out_file: Option<PathBuf> = None;
    let mut source_repo: Option<String> = None;
    let mut flat_assets = false;
    let mut ttl_days: u64 = 90;

    let mut i = 0usize;
    while i < args.len() {
        let flag = args[i].as_str();
        let next_val = |idx: usize| -> Result<String, String> {
            args.get(idx + 1)
                .cloned()
                .ok_or_else(|| format!("Missing value for {flag}"))
        };
        match flag {
            "--registry-id" => {
                registry_id = Some(next_val(i)?);
                i += 2;
            }
            "--name" => {
                name = Some(next_val(i)?);
                i += 2;
            }
            "--sequence" => {
                let raw = next_val(i)?;
                sequence = Some(
                    raw.parse::<u64>()
                        .map_err(|_| format!("Invalid --sequence value '{raw}'"))?,
                );
                i += 2;
            }
            "--base-url" => {
                base_url = Some(next_val(i)?);
                i += 2;
            }
            "--plugins-dir" => {
                plugins_dir = Some(PathBuf::from(next_val(i)?));
                i += 2;
            }
            "--key" => {
                key_file = Some(PathBuf::from(next_val(i)?));
                i += 2;
            }
            "--out" => {
                out_file = Some(PathBuf::from(next_val(i)?));
                i += 2;
            }
            "--source-repo" => {
                source_repo = Some(next_val(i)?);
                i += 2;
            }
            "--ttl-days" => {
                let raw = next_val(i)?;
                ttl_days = raw
                    .parse::<u64>()
                    .map_err(|_| format!("Invalid --ttl-days value '{raw}'"))?;
                if ttl_days == 0 || ttl_days * 86_400 > MAX_INDEX_LIFETIME_SECS {
                    return Err("--ttl-days must be between 1 and 90".to_owned());
                }
                i += 2;
            }
            "--flat-assets" => {
                flat_assets = true;
                i += 1;
            }
            other => {
                return Err(format!("Unknown argument: {other}"));
            }
        }
    }

    let registry_id = registry_id.ok_or("Missing required flag --registry-id")?;
    let name = name.ok_or("Missing required flag --name")?;
    let sequence = sequence.ok_or("Missing required flag --sequence")?;
    let base_url = base_url
        .ok_or("Missing required flag --base-url")?
        .trim_end_matches('/')
        .to_owned();
    let plugins_dir = plugins_dir.ok_or("Missing required flag --plugins-dir")?;
    let key_file = key_file.ok_or("Missing required flag --key")?;
    let out_file = out_file.ok_or("Missing required flag --out")?;

    let mut subdirs: Vec<PathBuf> = Vec::new();
    let read_dir = fs::read_dir(&plugins_dir).map_err(|e| {
        format!(
            "Could not read --plugins-dir {}: {e}",
            plugins_dir.display()
        )
    })?;
    for entry in read_dir {
        let entry = entry.map_err(|e| format!("Directory iteration error: {e}"))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("Could not stat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "Refusing symlink inside plugins directory: {}",
                path.display()
            ));
        }
        if meta.is_dir() && path.join("plugin.toml").exists() {
            subdirs.push(path);
        }
    }
    subdirs.sort();
    if subdirs.is_empty() {
        return Err(format!(
            "No plugin subdirectories containing plugin.toml found in {}",
            plugins_dir.display()
        ));
    }

    let mut entries = Vec::with_capacity(subdirs.len());
    for dir in subdirs {
        let dir_name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("Invalid UTF-8 plugin directory name: {}", dir.display()))?;
        let manifest_path = dir.join("plugin.toml");
        let raw_bytes = read_regular_file_bounded(&manifest_path, MAX_MANIFEST_BYTES)
            .map_err(|e| format!("Could not read {}: {e}", manifest_path.display()))?;
        let raw = String::from_utf8(raw_bytes)
            .map_err(|_| format!("{} is not valid UTF-8", manifest_path.display()))?;
        let manifest = PluginManifest::parse_and_validate(&raw)?;

        let wasm_path = dir.join(&manifest.wasm);
        let wasm_bytes = read_regular_file_bounded(&wasm_path, MAX_WASM_BYTES)
            .map_err(|e| format!("Could not read {}: {e}", wasm_path.display()))?;

        // Fail closed: every plugin added to a signed registry MUST carry a valid Ed25519 signature.
        let (wasm_sha256, author_public_key) = match verify_plugin_package(&manifest, &wasm_bytes) {
            VerificationStatus::VerifiedSigned { sha256, public_key } => (sha256, public_key),
            VerificationStatus::Unsigned { .. } => {
                return Err(format!(
                    "Refusing unsigned plugin `{}` in {} — sign with an author key first",
                    manifest.id,
                    dir.display()
                ));
            }
            VerificationStatus::HashMismatch { expected, actual } => {
                return Err(format!(
                    "Plugin `{}` SHA-256 mismatch (expected {expected}, actual {actual})",
                    manifest.id
                ));
            }
            VerificationStatus::InvalidSignature { reason } => {
                return Err(format!(
                    "Plugin `{}` failed signature verification: {reason}",
                    manifest.id
                ));
            }
        };

        let (manifest_url, wasm_url) = if flat_assets {
            (
                format!("{base_url}/{dir_name}-plugin.toml"),
                format!("{base_url}/{dir_name}-plugin.wasm"),
            )
        } else {
            (
                format!("{base_url}/{dir_name}/plugin.toml"),
                format!("{base_url}/{dir_name}/{}", manifest.wasm),
            )
        };

        entries.push(RegistryPluginEntry {
            id: manifest.id,
            name: manifest.name,
            version: manifest.version,
            description: manifest.description,
            author: manifest.author,
            manifest_url,
            wasm_url,
            wasm_sha256,
            author_public_key,
            capabilities: manifest.capabilities,
            source_repo: source_repo.clone(),
        });
    }

    let now = now_unix_secs();
    let mut index = SignedRegistryIndex {
        schema_version: REGISTRY_SCHEMA_VERSION,
        registry_id,
        name,
        sequence,
        issued_at_unix: now,
        expires_at_unix: now.saturating_add(ttl_days * 86_400),
        entries,
        registry_public_key: None,
        registry_signature: None,
    };

    let mut secret_hex = read_secret_key_hex(&key_file)?;
    let sign_res = sign_registry_index(&mut index, &secret_hex);
    secret_hex.zeroize();
    let pk_hex = sign_res?;

    // Self-verify before writing to disk.
    verify_registry_index(&index, &pk_hex, sequence, now)?;

    let serialized = serde_json::to_string_pretty(&index)
        .map_err(|e| format!("Failed to serialize registry JSON: {e}"))?;
    atomic_write_private(&out_file, serialized.as_bytes())
        .map_err(|e| format!("Failed to write {}: {e}", out_file.display()))?;

    println!(
        "Built & signed registry `{}` (seq={}, entries={})",
        index.registry_id,
        index.sequence,
        index.entries.len()
    );
    println!("  Output:              {}", out_file.display());
    println!("  Registry Public Key: {pk_hex}");
    println!("  Expires (Unix):      {}", index.expires_at_unix);
    Ok(())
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

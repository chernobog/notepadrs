use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use notepadrs::plugins::manifest::PluginManifest;
use notepadrs::plugins::security::{
    generate_keypair, sign_plugin, verify_plugin_package, VerificationStatus,
};

fn usage() {
    eprintln!(
        "Usage:
  notepadrs-plugin-sign keygen <secret-key-output-file>
  notepadrs-plugin-sign sign <plugin-dir> <secret-key-file>
  notepadrs-plugin-sign verify <plugin-dir>"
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
                    if let Err(e) = fs::write(out_path, format!("{}\n", kp.secret_key_hex)) {
                        eprintln!("Failed to write secret key: {e}");
                        return ExitCode::FAILURE;
                    }
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(out_path, fs::Permissions::from_mode(0o600));
                    }
                    println!("Saved Ed25519 secret key to {out_path} (keep this private!)");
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
        _ => {
            usage();
            ExitCode::FAILURE
        }
    }
}

fn cmd_sign(plugin_dir: &Path, key_file: &Path) -> Result<(), String> {
    let manifest_path = plugin_dir.join("plugin.toml");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Could not read {}: {e}", manifest_path.display()))?;
    let mut manifest = PluginManifest::parse_and_validate(&raw)?;

    let wasm_path = plugin_dir.join(&manifest.wasm);
    let wasm_bytes =
        fs::read(&wasm_path).map_err(|e| format!("Could not read {}: {e}", wasm_path.display()))?;
    let secret_hex = fs::read_to_string(key_file)
        .map_err(|e| format!("Could not read {}: {e}", key_file.display()))?;

    let bundle = sign_plugin(&manifest, &wasm_bytes, &secret_hex)?;
    manifest.sha256 = Some(bundle.sha256.clone());
    manifest.public_key = Some(bundle.public_key.clone());
    manifest.signature = Some(bundle.signature.clone());

    let serialized = toml::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed to serialize plugin.toml: {e}"))?;
    fs::write(&manifest_path, serialized)
        .map_err(|e| format!("Failed to update {}: {e}", manifest_path.display()))?;

    println!("Signed plugin `{}` v{}", manifest.id, manifest.version);
    println!("  SHA-256:    {}", bundle.sha256);
    println!("  Public Key: {}", bundle.public_key);
    Ok(())
}

fn cmd_verify(plugin_dir: &Path) -> Result<(), String> {
    let manifest_path = plugin_dir.join("plugin.toml");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Could not read {}: {e}", manifest_path.display()))?;
    let manifest = PluginManifest::parse_and_validate(&raw)?;
    let wasm_path = plugin_dir.join(&manifest.wasm);
    let wasm_bytes =
        fs::read(&wasm_path).map_err(|e| format!("Could not read {}: {e}", wasm_path.display()))?;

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

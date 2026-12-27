use std::fs;
use std::path::Path;
use std::process::ExitCode;

use notepadrs::icon::{encode_icns, encode_ico, encode_png_rgba, render_icon_rgba};

fn main() -> ExitCode {
    if let Err(err) = run() {
        eprintln!("Failed to generate icons: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> Result<(), String> {
    let png_path = Path::new("assets/packaging/notepadrs.png");
    let ico_path = Path::new("assets/packaging/windows/notepadrs.ico");
    let icns_path = Path::new("assets/packaging/macos/NotepadRS.icns");

    for path in [png_path, ico_path, icns_path] {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
    }

    let rgba_256 = render_icon_rgba(256);
    let png_bytes = encode_png_rgba(256, 256, &rgba_256)?;
    fs::write(png_path, &png_bytes)
        .map_err(|e| format!("Could not write {}: {e}", png_path.display()))?;

    let ico_bytes = encode_ico(&[16, 32, 48, 256])?;
    fs::write(ico_path, &ico_bytes)
        .map_err(|e| format!("Could not write {}: {e}", ico_path.display()))?;

    let icns_bytes = encode_icns()?;
    fs::write(icns_path, &icns_bytes)
        .map_err(|e| format!("Could not write {}: {e}", icns_path.display()))?;

    println!(
        "Generated native icons:\n  {} ({} bytes)\n  {} ({} bytes)\n  {} ({} bytes)",
        png_path.display(),
        png_bytes.len(),
        ico_path.display(),
        ico_bytes.len(),
        icns_path.display(),
        icns_bytes.len()
    );
    Ok(())
}

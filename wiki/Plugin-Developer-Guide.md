# Plugin Developer Guide

NotepadRS plugins are standard `wasm32-unknown-unknown` WebAssembly modules paired with a declarative `plugin.toml` manifest. Using the zero-dependency `notepadrs-plugin-sdk` crate, you can write a safe, cross-platform Rust plugin in under 50 lines of code.

---

## Quick Start: Creating a Plugin

### 1. Create a `cdylib` Crate

`Cargo.toml`:
```toml
[package]
name = "my-notepadrs-plugin"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
notepadrs-plugin-sdk = { path = "../notepadrs-plugin-sdk" }

[profile.release]
opt-level = "z"
lto = true
strip = true
```

### 2. Implement Exported Commands

Every command export must use `#[no_mangle] pub extern "C" fn <name>() -> i32`, returning `0` on success or a non-zero error code on failure.

`src/lib.rs`:
```rust
use notepadrs_plugin_sdk::{
    emit_diagnostic, read_input, read_metadata_json, set_notice, write_output, DIAG_INFO,
};

#[no_mangle]
pub extern "C" fn cmd_reverse_lines() -> i32 {
    let input = match read_input() {
        Ok(text) => text,
        Err(code) => return code,
    };

    let reversed = input.lines().rev().collect::<Vec<_>>().join("\n");
    if let Err(code) = write_output(&reversed) {
        return code;
    }

    let _ = set_notice("Reversed lines");
    0
}

#[no_mangle]
pub extern "C" fn cmd_check_todos() -> i32 {
    let input = match read_input() {
        Ok(text) => text,
        Err(code) => return code,
    };
    let meta = read_metadata_json().unwrap_or_default();

    let mut found = 0usize;
    for (idx, line) in input.lines().enumerate() {
        if let Some(col) = line.find("TODO") {
            found += 1;
            let _ = emit_diagnostic(DIAG_INFO, (idx + 1) as u32, (col + 1) as u32, line.trim());
        }
    }
    let _ = set_notice(&format!("Found {found} TODO(s) ({meta})"));
    0
}
```

### 3. Write `plugin.toml`

```toml
id = "com.example.line-helpers"
name = "Line Helpers"
version = "0.1.0"
description = "Reverse lines and list TODO diagnostics."
author = "Your Name"
wasm = "plugin.wasm"
capabilities = [
    "document:read_active",
    "document:edit_active",
    "document:read_metadata",
    "selection:read",
    "selection:replace",
    "ui:status_notice",
    "ui:diagnostics",
]

[limits]
max_memory_mb = 16
max_fuel = 20000000

[[commands]]
id = "reverse_lines"
title = "Reverse Lines"
export = "cmd_reverse_lines"

[[commands]]
id = "check_todos"
title = "List TODOs (Diagnostics)"
export = "cmd_check_todos"
```

### 4. Compile & Sign

```bash
# Compile to compact binary WebAssembly
rustup target add wasm32-unknown-unknown
cargo build --target wasm32-unknown-unknown --release

# Assemble distribution folder
mkdir -p dist/line-helpers
cp plugin.toml dist/line-helpers/
cp target/wasm32-unknown-unknown/release/my_notepadrs_plugin.wasm dist/line-helpers/plugin.wasm

# Generate an Ed25519 author keypair (once) and sign the bundle
notepadrs-plugin-sign keygen author.key
notepadrs-plugin-sign sign dist/line-helpers author.key
notepadrs-plugin-sign verify dist/line-helpers
```

Install `dist/line-helpers` in NotepadRS via **Plugins -> Plugin Manager... -> Install Plugin Folder...**, review its capabilities, and click **Approve & Enable**.

---

## `notepadrs-plugin-sdk` API & Host ABI Reference

All host imports live in the `"notepadrs"` WASM import module. Calling any function without its required capability returns `-403` (`ABI_ERR_PERMISSION_DENIED`) and records a capability denial.

| SDK Function | Underlying Host Import | Required Capability | Behavior |
|---|---|---|---|
| `has_selection() -> bool` | `host_has_selection() -> i32` | *(none)* | Returns `true` when input comes from the user's active selection |
| `read_input() -> Result<String, i32>` | `host_input_len()`, `host_read_input(ptr, max)` | `selection:read` or `document:read_active` | Reads active selection (if granted & non-empty) or active document UTF-8 text |
| `read_metadata_json() -> Result<String, i32>` | `host_metadata_len()`, `host_read_metadata(ptr, max)` | `document:read_metadata` | Returns JSON `{"filename":"...","language":"...","cursor_line":1,"cursor_col":1}` (basename only) |
| `write_output(text: &str) -> Result<(), i32>` | `host_write_output(ptr, len)` | `selection:replace` or `document:edit_active` | Replaces active selection (if input was selection) or whole document (≤ 16 MB) |
| `set_notice(msg: &str) -> Result<(), i32>` | `host_set_notice(ptr, len)` | `ui:status_notice` | Sets status bar notice (≤ 256 bytes, BiDi & control chars stripped) |
| `emit_diagnostic(sev, line, col, msg)` | `host_emit_diagnostic(sev, line, col, ptr, len)` | `ui:diagnostics` | Appends a clickable diagnostic (`DIAG_INFO=0`, `DIAG_WARN=1`, `DIAG_ERROR=2`; max 256 per run, msg ≤ 256 bytes). Return `0` from your exported command so NotepadRS opens the Diagnostics panel with your emitted items. |

---

## Host-Enforced Constraints & Ceilings

No manifest can bypass these hard host limits:
- `id`: 1–128 ASCII chars (`A-Z`, `a-z`, `0-9`, `.`, `-`, `_`), starting and ending with an ASCII alphanumeric character, and never containing `..` (prevents path traversal).
- `wasm`: single filename ending in `.wasm` (no subdirectories or `..`).
- `plugin.toml` size: ≤ 128 KB; `plugin.wasm` size: ≤ 16 MB; commands per plugin: 1–64.
- `max_memory_mb`: clamped to `1..=32` MB (default `16` MB).
- `max_fuel`: clamped to `10_000..=50_000_000` (default `10_000_000`).
- **No WASI**: Make sure your plugin builds for `wasm32-unknown-unknown` and does not pull in WASI or OS-dependent crates.

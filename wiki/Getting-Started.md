# Getting Started

This guide walks through installing NotepadRS, opening files and folders, and understanding where NotepadRS stores your session and plugin data.

---

## Option 1: Download a Prebuilt Release

Prebuilt archives for **Linux (`x86_64`)**, **macOS (`aarch64`)**, and **Windows (`x86_64`)** are published on the [GitHub Releases](https://github.com/chernobog/notepadrs/releases) page whenever a `v*` tag is released.

Each archive contains:
- `notepadrs` (Linux binary + `notepadrs.desktop`), `NotepadRS.app` (macOS app bundle with `Info.plist`), or `notepadrs.exe` (Windows) — the desktop editor
- `notepadrs-plugin-sign` (or `notepadrs-plugin-sign.exe`) — the Ed25519 plugin and registry signing CLI
- `plugins/` — the 4 bundled starter WASM plugins (`text-tools`, `json-base64-tools`, `hash-uuid-tools`, and `markdown-csv-tools`)
- `README.md`

Verify archive integrity before unpacking using the `SHA256SUMS.txt` file attached to the release:

```bash
# Linux
sha256sum -c SHA256SUMS.txt --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```powershell
# Windows (PowerShell)
Get-FileHash .\notepadrs-*.zip -Algorithm SHA256
```

---

## Option 2: Build from Source

### Prerequisites

- **Rust toolchain** (stable, installed via [rustup](https://rustup.rs/))
- On Linux, standard desktop GUI build dependencies for `eframe` / OpenSSL (`pkg-config`, `libssl-dev`, `libxkbcommon-dev`, `libgtk-3-dev` / `libwayland-dev` as applicable on your distro)
- Optional (to compile the starter WASM plugins): `rustup target add wasm32-unknown-unknown`

### Clone & Run

```bash
git clone https://github.com/chernobog/notepadrs.git
cd notepadrs

# Run in release mode for instant startup and smooth scrolling
cargo run --release

# Run tests and lints
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

### Build & Sign the Starter WASM Plugins (Optional)

Four starter plugins live under `plugins/` (`text-tools`, `json-base64-tools`, `hash-uuid-tools`, and `markdown-csv-tools`), built on the zero-dependency `plugins/notepadrs-plugin-sdk` crate:

```bash
# 1. Install the WebAssembly target once
rustup target add wasm32-unknown-unknown

# 2. Build all 4 starter plugins into plugins/dist/
bash plugins/build_plugins.sh

# 3. Generate an Ed25519 signing keypair and sign each plugin
cargo run --bin notepadrs-plugin-sign -- keygen author.key
cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/text-tools author.key
cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/json-base64-tools author.key
cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/hash-uuid-tools author.key
cargo run --bin notepadrs-plugin-sign -- sign plugins/dist/markdown-csv-tools author.key

# 4. Verify plugin signatures
cargo run --bin notepadrs-plugin-sign -- verify plugins/dist/text-tools
```

Then open **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`) to click **Install Plugin Folder...** locally, or switch to the **Signed Registries** tab to subscribe to any signed feed. See [[Plugin System & Security|Plugin-System-and-Security]] and [[Signed Registries & Distribution|Signed-Registries-and-Distribution]] for full details.

---

## Launching from the Command Line & Single-Instance Handoff

You can pass files, folders, and flags directly to `notepadrs`. By default, if another NotepadRS window is already running, launching `notepadrs` again forwards any file/folder arguments directly to the existing window (authenticated over loopback TCP with a private `0600` 256-bit token in `instance.lock`) and focuses it:

```bash
# Open one or more files in tabs (forwards to running window if open)
notepadrs README.md notes/todo.md

# Open a folder directly into the Notes Sidebar
notepadrs ~/Documents/notes

# Combine a folder and specific files
notepadrs ~/Documents/notes ~/Documents/notes/scratch.md

# Force a separate independent window instead of forwarding to an existing instance
notepadrs --new-instance notes.md

# Launch in Safe Mode (all plugin execution is disabled)
notepadrs --safe-mode
```

### Drag-and-Drop

You can also drag files or folders from your OS file manager directly onto the NotepadRS window:
- Dropping a **file** opens it in a new tab (or focuses the existing tab if it is already open).
- Dropping a **folder** sets it as the active workspace folder and opens the Notes Sidebar.

---

## Where NotepadRS Stores Your Data

NotepadRS stores all persistent state inside your operating system's standard local application data directory (falling back to `.notepadrs_session/` in the current directory only if the OS data directory cannot be resolved):

| Platform | Default Data Directory |
|---|---|
| **Linux** | `~/.local/share/notepadrs/` (or `$XDG_DATA_HOME/notepadrs/`) |
| **macOS** | `~/Library/Application Support/io.notepadrs.notepadrs/` |
| **Windows** | `%LOCALAPPDATA%\notepadrs\notepadrs\data\` |

Inside this directory (created with private `0700`/`0600` owner-only permissions on Unix):

| Path | Purpose |
|---|---|
| `session.json` | Open tabs, active tab, per-tab bookmarks, preferences (tab width, spaces vs tabs, syntax theme, font), and workspace folder path |
| `backups/` | Atomic text backups for unsaved scratchpads and dirty file tabs |
| `instance.lock` | Ephemeral loopback port + 256-bit CSPRNG auth token (`0600`) for single-instance window handoff (removed on clean exit) |
| `plugins/<plugin-id>/` | Installed WASM plugin bundles (`plugin.toml` + `plugin.wasm`) |
| `plugins.lock.json` | Approved plugin pins (SHA-256 hash, signer public key, approved capabilities, enabled state, Developer Mode flag) |
| `registries.lock.json` | Subscribed signed plugin registries, pinned Ed25519 keys, and monotonic anti-rollback sequence numbers |

> **Tip:** Because all session and plugin files live cleanly in one directory, backing up or migrating your NotepadRS setup is as simple as copying that folder.

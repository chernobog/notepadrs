# Getting Started

This guide walks through installing NotepadRS, opening files and folders, and understanding where NotepadRS stores your session and plugin data.

---

## Option 1: Download a Prebuilt Release

Prebuilt archives for **Linux (`x86_64`)**, **macOS (`aarch64`)**, and **Windows (`x86_64`)** are published on the [GitHub Releases](https://github.com/chernobog/notepadrs/releases) page whenever a `v*` tag is released.

Each archive contains:
- `notepadrs` (or `notepadrs.exe`) — the desktop editor
- `notepadrs-plugin-sign` (or `notepadrs-plugin-sign.exe`) — the Ed25519 plugin and registry signing CLI
- `plugins/` — the bundled starter WASM plugins (`text-tools` and `json-base64-tools`)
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
```

### Build the Starter WASM Plugins (Optional)

```bash
rustup target add wasm32-unknown-unknown
bash plugins/build_plugins.sh
```

The compiled plugin folders are placed in `plugins/dist/text-tools` and `plugins/dist/json-base64-tools`. See [[Plugin System & Security|Plugin-System-and-Security]] for signing and installing them.

---

## Launching from the Command Line

You can pass files, folders, and flags directly to `notepadrs`:

```bash
# Open one or more files in tabs
notepadrs README.md notes/todo.md

# Open a folder directly into the Notes Sidebar
notepadrs ~/Documents/notes

# Combine a folder and specific files
notepadrs ~/Documents/notes ~/Documents/notes/scratch.md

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
| `session.json` | Open tabs, active tab, window/editor settings, and workspace folder path |
| `backups/` | Atomic text backups for unsaved scratchpads and dirty file tabs |
| `plugins/<plugin-id>/` | Installed WASM plugin bundles (`plugin.toml` + `plugin.wasm`) |
| `plugins.lock.json` | Approved plugin pins (SHA-256 hash, signer public key, approved capabilities, enabled state, Developer Mode flag) |
| `registries.lock.json` | Subscribed signed plugin registries, pinned Ed25519 keys, and monotonic anti-rollback sequence numbers |

> **Tip:** Because all session and plugin files live cleanly in one directory, backing up or migrating your NotepadRS setup is as simple as copying that folder.

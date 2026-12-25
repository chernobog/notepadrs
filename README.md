# NotepadRS

A fast, lightweight, cross-platform evolution of **Notepad++** written in pure Rust with [`egui`](https://github.com/emilk/egui) / `eframe`, [`ropey`](https://github.com/cessen/ropey), [`syntect`](https://github.com/trishume/syntect), [`pulldown-cmark`](https://github.com/pulldown-cmark/pulldown-cmark), and a hardened [`wasmi`](https://github.com/wasmi-labs/wasmi) WebAssembly plugin sandbox.

> **Full User & Developer Documentation:** Read the [NotepadRS Wiki](https://github.com/chernobog/notepadrs/wiki) (source pages live under [`wiki/`](wiki/Home.md)).

## Features

- **Multi-Tab Editing, Single-Instance IPC & Drag-to-Reorder**: Open unlimited tabs (`new 1`, `new 2`, ...) and files with active/split accent indicators, unsaved dirty dots, pointer drag-and-drop tab reordering, middle-click close, right-click context menu, drag-and-drop file/folder opening, and authenticated single-instance window handoff (pass `--new-instance` to opt out).
- **Preferences & Editor Customization (`Ctrl+,`)**: Configure tab width (`1–8` columns), Spaces vs Hard Tabs (`\t`), built-in `syntect` syntax color themes (or `Auto` matching dark/light mode), `Monospace` / `Proportional` editor font family, font size, word wrap, and line numbers.
- **Core Editor Polish & Large-File Performance**:
  - **Bounded Undo/Redo (`Ctrl+Z` / `Ctrl+Y`)**: Coalesced typing snapshots and single-step undo across programmatic edits (Find/Replace, Bulk Replace in Open Tabs, Bookmarked Line deletion, Duplicate Line, Trim Whitespace, Indent/Unindent, Markdown task checkboxes, and WASM plugin transforms).
  - **Classic Notepad++ Bookmarks**: Toggle per-line bookmarks with `Ctrl+F2` or by clicking the line-number gutter, jump with `F2` / `Shift+F2`, Copy or Delete Bookmarked Lines, and persist bookmarks across sessions.
  - **Smart Indentation & Bracket Matching**: Auto-indent on `Enter`, `Tab` / `Shift+Tab` multi-line block indent & unindent (respecting your Preferences tab width and Spaces vs Tabs setting), and live matching bracket highlighting for `()`, `[]`, and `{}`.
  - **Rope Line Indexing & O(1) Highlight Cache**: Synchronized `ropey::Rope` index for fast line/column lookups plus `doc_revision`-keyed highlight caching on large files (>256 KB).
  - **External File-Change Detection**: Non-intrusive reload banner whenever an open file changes on disk outside NotepadRS, letting you **Reload from Disk** or **Keep Mine**.
- **Automatic Session Restore**: Close the app anytime without saving—unsaved scratchpad tabs, in-memory edits to open files, bookmarks, workspace folder, and preferences are backed up atomically to your local app-data directory and restored automatically on next launch.
- **Split View (Side-by-Side Panes)**: Edit two tabs side-by-side (or compare two sections of the same file) in resizable panes with independent scrollbars, quick tab selector, and Swap Panes (`Ctrl+\`).
- **Notes Sidebar, Quick Switcher & Unified Command Palette**:
  - Toggleable resizable Explorer sidebar (`Ctrl+B`) listing open notes/scratchpads and a filterable recursive folder tree with inline Markdown note creation.
  - Fuzzy file Quick Switcher (`Ctrl+P`) and Unified **Command Palette (`Ctrl+Shift+P`)** searching all built-in editor actions and trusted WASM plugin commands.
- **Live Markdown Preview**: Side-by-side GFM Markdown preview (`Ctrl+Shift+M`) supporting headings, tables, blockquotes, syntax-highlighted fenced code blocks, and interactive task-list checkboxes that toggle `[ ]` / `[x]` directly in your note.
- **Find & Replace + Bulk Replace Across Tabs & Files**:
  - Single-file Find/Replace bar (`Ctrl+F` / `Ctrl+H`) with case sensitivity, whole-word matching, regular expressions (including capture-group replacement like `$1`), wrap-around navigation, and in-editor match highlighting.
  - Dockable bottom **Search Results** panel (`Ctrl+Shift+F`) for searching across all open tabs or recursively across a folder with wildcard filename filters (`*.rs, *.md`), binary/symlink/build-dir skipping, clickable highlighted line previews, undoable **Replace in Open Tabs**, and two-step preview-then-confirm **Replace in Files** (preserving original text encoding, line endings, and atomic writes).
- **Secure Sandboxed WASM Plugin System & Signed Registries (`Ctrl+Shift+X`)**:
  - **Zero-trust WebAssembly sandbox (`wasmi`)**: Plugins execute off the UI thread in a pure-Rust interpreter with no JIT/RWX memory, zero WASI/filesystem/network/process imports, CPU fuel metering, and strict linear memory ceilings.
  - **Richer Sandboxed Host ABI**: Capability-gated `document:read_metadata` (basename-only, never leaking host paths) and `ui:diagnostics` feeding a clickable bottom **Diagnostics** panel that jumps straight to `(line, col)`.
  - **Decentralized Signed Registries ("Plugin Admin")**: TUF-style signed `registry.json` feeds with Ed25519 signature verification, expiration windows (≤ 90 days), monotonic anti-rollback sequence numbers (`registries.lock.json`), HTTPS-only remote fetches (plus air-gapped local file registries with safe relative paths), bounded downloads, **dual-key trust separation**, **Update Check summary** across subscribed feeds, and a **Side-by-Side Capability & Provenance Diff Viewer** comparing pinned vs new versions, hashes, signer keys, and `+ added` / `- removed` capabilities before approval.
  - **Supply-chain hardening**: Every plugin is verified with **SHA-256** + strict **Ed25519** signatures binding `(id, version, wasm_sha256, capabilities, commands, limits)`, pinned in `plugins.lock.json`, and re-verified on disk before every execution (TOCTOU protection).
  - **Safe Mode**: Launch with `--safe-mode` to disable all plugin execution.
- **Syntax Highlighting & Pixel-Aligned Line Numbers**: Built-in `syntect` highlighting with automatic extension/shebang detection, selectable color themes, frame-level `LayoutJob` caching, word wrap, and a dynamic clickable bookmark gutter that stays aligned even on wrapped lines.
- **Classic Status Bar**: Displays quick Sidebar/Split/Preview toggles, clickable Language/EOL/Encoding/Zoom indicators, plus live `length`, `lines`, `words`, and `Ln / Col / Sel`.

## Keyboard Shortcuts

| Shortcut (Linux/Windows / macOS) | Action |
|---|---|
| `Ctrl+N` / `Cmd+N` | New scratchpad tab |
| `Ctrl+O` / `Cmd+O` | Open file(s) |
| `Ctrl+S` / `Cmd+S` | Save current tab |
| `Ctrl+Shift+S` / `Cmd+Shift+S` | Save As |
| `Ctrl+W` / `Cmd+W` | Close current tab |
| `Ctrl+Z` / `Ctrl+Y` (`Cmd+Shift+Z`) | Undo / Redo |
| `Ctrl+,` / `Cmd+,` | Open Preferences (tabs, themes, font) |
| `Tab` / `Shift+Tab` | Indent selected lines (or insert configured indent) / unindent |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle open tabs |
| `Ctrl+Shift+P` / `Cmd+Shift+P` | Unified Command Palette (built-in & plugin commands) |
| `Ctrl+P` / `Cmd+P` | Quick Switcher (open tabs & workspace files) |
| `Ctrl+B` / `Cmd+B` | Toggle Notes Sidebar |
| `Ctrl+\` / `Cmd+\` | Toggle Split View |
| `Ctrl+Shift+M` / `Cmd+Shift+M` | Toggle Live Markdown Preview |
| `Ctrl+Shift+X` / `Cmd+Shift+X` | Open Plugin Manager & Signed Registries |
| `Ctrl+F` / `Cmd+F` | Find in current file |
| `Ctrl+H` / `Cmd+H` | Find & Replace |
| `Ctrl+Shift+F` / `Cmd+Shift+F` | Find / Replace in Open Tabs or Files |
| `F3` / `Shift+F3` | Find Next / Previous |
| `Ctrl+F2` / `Cmd+F2` | Toggle Bookmark on current line (or click gutter) |
| `F2` / `Shift+F2` | Next Bookmark / Previous Bookmark |
| `Ctrl+G` / `Cmd+G` | Go to Line |
| `Ctrl+D` / `Cmd+D` | Duplicate current line |
| `Alt+Z` | Toggle Word Wrap |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `Esc` | Close active palette, Preferences, Find bar, Diagnostics, or dialog |

## Building & Running

```bash
# Run in release mode for snappy startup and editing
cargo run --release

# Open specific files or a notes folder (forwards to an existing window automatically)
cargo run --release -- ~/notes README.md

# Open a separate independent window instead of forwarding to an existing instance
cargo run --release -- --new-instance notes.md

# Launch with all plugins disabled
cargo run --release -- --safe-mode

# Run tests and lints
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

## Building & Signing WASM Plugins & Registries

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

# 5. Sign and verify a decentralized registry.json feed (for Plugin Admin)
cargo run --bin notepadrs-plugin-sign -- keygen registry.key
cargo run --bin notepadrs-plugin-sign -- sign-registry registry.json registry.key
cargo run --bin notepadrs-plugin-sign -- verify-registry registry.json <registry-pubkey-hex>
```

Then open **Plugins -> Plugin Manager...** (`Ctrl+Shift+X`) to either click **Install Plugin Folder...** locally or switch to the **Signed Registries** tab to subscribe to any signed HTTPS (or air-gapped local) registry feed.

## Releases & Security CI

- `.github/workflows/ci.yml` runs `rustfmt`, `cargo-deny` (`deny.toml` advisories, yanked crates, license, and source checks), `clippy --target wasm32-unknown-unknown -- -D warnings` on the plugin SDK & all 4 starter WASM plugins + starter builds + Ed25519 signing/registry smoke tests, and cross-platform Clippy + test + release builds on Linux, macOS, and Windows.
- `.github/workflows/release.yml` builds cross-platform release archives (`tar.gz` with Linux `.desktop` entry / macOS `NotepadRS.app` bundle, and Windows `zip`) with all 4 starter WASM plugins and `SHA256SUMS.txt`, and publishes a GitHub Release automatically when pushing a `v*` tag (e.g. `git tag v0.1.0 && git push origin v0.1.0`). Optionally configure the `PLUGIN_SIGNING_KEY` repository secret to sign bundled first-party plugins in CI.

## Project Structure

- `src/document.rs` — Document buffer model, synchronized `ropey::Rope` line/char index, bookmarks, bounded Undo/Redo history, smart indent/bracket helpers, external change fingerprinting, encoding & EOL conversion
- `src/fs_util.rs` — Hardened file I/O helpers (symlink rejection, bounded reads, `0600`/`0700` private atomic writes, regular-file atomic writes preserving existing permissions)
- `src/ipc.rs` — Cross-platform single-instance loopback TCP IPC authenticated with a `0600` CSPRNG token (`instance.lock`)
- `src/icon.rs` — Procedural 64×64 RGBA application icon for native window chrome
- `src/session.rs` — Atomic Notepad++-style session, bookmark, preferences, and scratchpad backup persistence
- `src/search.rs` — Single-file Find/Replace, Find in Open Tabs, recursive Find in Files, and symlink/binary-safe atomic Replace in Files engine
- `src/syntax.rs` — `syntect` syntax highlighter with selectable color themes, O(1) large-file `LayoutJob` caching, search highlights, and matching bracket overlays
- `src/plugins/` — Hardened WASM plugin system:
  - `manifest.rs` — `plugin.toml` schema, capability definitions, and host resource ceilings
  - `security.rs` — SHA-256 hashing, strict Ed25519 signing/verification (`notepadrs-plugin-v2`), `CapabilityDiff`, and `plugins.lock.json` policy
  - `registry.rs` — TUF-style signed `registry.json` verification, anti-rollback sequence pinning, HTTPS-only bounded fetches, and dual-key verification
  - `runtime.rs` — `wasmi` sandbox host ABI with fuel metering, memory limits, metadata/diagnostics ABI, and import filtering
  - `manager.rs` — Discovery, install, lockfile pinning, TOCTOU re-verification, registry store, and Safe Mode
- `src/bin/notepadrs-plugin-sign.rs` — CLI tool for Ed25519 keygen, plugin signing/verification, and registry signing/verification
- `plugins/` — Zero-dependency `notepadrs-plugin-sdk` and 4 starter WASM plugins (`text-tools`, `json-base64-tools`, `hash-uuid-tools`, `markdown-csv-tools`)
- `assets/packaging/` — Linux `.desktop` entry (`notepadrs.desktop`) and macOS app bundle manifest (`macos/Info.plist`)
- `src/ui/` — `egui`/`eframe` desktop UI (menu bar, tab bar, editor + bookmark gutter, Preferences modal, Find/Replace, Search & Bulk Replace Results, Diagnostics panel, Notes Sidebar, Quick Switcher, Command Palette, Markdown Preview, Plugin Manager with Capability Diff Viewer & Signed Registries, status bar)

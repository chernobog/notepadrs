# Changelog

All notable changes to **NotepadRS** are documented in this file.

## [0.1.0] - 2026-12-27

Initial cross-platform release of **NotepadRS**, a fast, Notepad++-inspired note & code editor written in pure Rust (`egui`/`eframe`, `ropey`, `syntect`, `pulldown-cmark`, and a zero-trust `wasmi` WebAssembly plugin sandbox).

### Editor & Workspace
- **Multi-Tab & Scratchpad Session Restore**: Unlimited tabs with drag-to-reorder, middle-click close, dirty indicators, unsaved close confirmation, automatic debounced + exit atomic session & scratchpad backup (`session.json` + `backups/`), **Reopen Closed Tab (`Ctrl+Shift+T`)**, and persistent **Recent Files** (`File -> Recent Files`).
- **Power-User Editing**:
  - Synchronized `ropey::Rope` line/char indexing with cached word counts and bounded Undo/Redo (200 entries / 16 MB per tab).
  - **Move Line Up / Down (`Alt+Up` / `Alt+Down`)**, **Toggle Line Comment (`Ctrl+/`)** across 35+ syntax languages, **Duplicate Line (`Ctrl+D`)**, **Trim Trailing Whitespace**, smart `Enter` auto-indentation, and `Tab` / `Shift+Tab` block indent/unindent.
  - **Show Whitespace & EOL Symbols** (`View -> Show Whitespace & EOL`): visible-row space dots (`·`), tab arrows (`→`), and `LF`/`CRLF`/`CR` end-of-line pills.
  - Classic Notepad++ **Bookmarks** (`Ctrl+F2` / `F2` / `Shift+F2`, clickable gutter dots, copy/delete/clear bookmarked lines).
  - Matching bracket highlighting (`()`, `[]`, `{}`), selectable `syntect` syntax themes and fonts in **Preferences (`Ctrl+,`)**, and external file-change detection.
- **Built-In Diff / Compare View**: Pure-Rust bounded Myers O(ND) side-by-side comparison (`Search -> Compare Active Tab with Saved` and `Compare Two Tabs...`) with **Swap**, **Prev/Next Diff**, and **Only Changes** filtering.
- **Modern Panes**: Side-by-side **Split View (`Ctrl+\`)**, collapsible **Notes & Folder Sidebar (`Ctrl+B`)**, live **GFM Markdown Preview (`Ctrl+Shift+M`)** with interactive task checkboxes, **Quick Switcher (`Ctrl+P`)**, and unified **Command Palette (`Ctrl+Shift+P`)**.
- **Large-File Fast Mode**: Files **≥ 4 MB** (up to 64 MB) automatically open in an instant O(log N) Rope-backed read-only virtualized viewport with bookmarks, search-match highlights, Go to Line (`Ctrl+G`), and a one-click **"Switch to Full Editor"** toggle.
- **Cross-Platform Text & Single-Instance Handoff**: Round-trip UTF-8, UTF-8-BOM, UTF-16 LE/BE, Windows-1252, and LF/CRLF/CR line endings; authenticated event-driven loopback IPC (`--new-instance` opt-out).

### Search & Bulk Replace
- Single-file literal and regex **Find & Replace (`Ctrl+F` / `Ctrl+H`)** with capture groups, whole-word, case-sensitive, and wrap-around toggles.
- **Find & Replace in Open Tabs (`Ctrl+Shift+F`)** with per-tab undo support.
- **Non-Blocking Find & Two-Step Replace in Files**: Runs on cancellable background threads with live scanned/matched counters, a **Cancel** button, symlink & binary skipping, encoding/EOL preservation, and atomic writes.

### Zero-Trust WASM Plugin Sandbox & Signed Registries
- Pure-Rust `wasmi` interpreter sandbox with zero WASI, filesystem, or network imports, strict CPU fuel metering (including host copy calls), and linear memory ceilings.
- Full-envelope Ed25519 signatures (`notepadrs-plugin-v2`), `plugins.lock.json` hash/signer/capability pinning, TOCTOU pre-run re-verification, **Side-by-Side Capability & Provenance Diff Viewer**, and `--safe-mode`.
- Decentralized TUF-inspired **Signed Registries** (`notepadrs-registry-v1`) with dual-key separation (Registry Key ≠ Author Key), anti-rollback sequence counters, ≤ 90-day expiry, HTTPS-only bounded downloads, and an optional Official Starter Registry preset.
- Four zero-dependency starter WASM plugins: `text-tools`, `json-base64-tools`, `hash-uuid-tools`, and `markdown-csv-tools`.
- Bundled `notepadrs-plugin-sign` CLI (`keygen`, `pubkey`, `sign`, `verify`, `build-registry`, `sign-registry`, `verify-registry`).

### Packaging & Licensing
- Dual-licensed under **MIT** (`LICENSE-MIT`) or **Apache-2.0** (`LICENSE-APACHE`).
- Supersampled native icons for Linux (`notepadrs.png` + `notepadrs.desktop`), macOS (`NotepadRS.app` with `NotepadRS.icns`), and Windows (embedded `notepadrs.ico` via `build.rs`).

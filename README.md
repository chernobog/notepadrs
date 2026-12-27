# NotepadRS

A fast, lightweight, cross-platform evolution of **Notepad++** written in pure Rust with [`egui`](https://github.com/emilk/egui) / `eframe`, [`ropey`](https://github.com/cessen/ropey), [`syntect`](https://github.com/trishume/syntect), [`pulldown-cmark`](https://github.com/pulldown-cmark/pulldown-cmark), and a hardened [`wasmi`](https://github.com/wasmi-labs/wasmi) WebAssembly plugin sandbox.

## Highlights

- **Effortless Multi-Tab & Scratchpad Workflow**: Drag-to-reorder tabs, **Reopen Closed Tab (`Ctrl+Shift+T`)**, **Recent Files**, automatic atomic session & unsaved scratchpad restore, event-driven single-instance window handoff, and external file-change detection.
- **Power-User Editing & Large-File Performance**: Synchronized `Rope` indexing, **Virtualized Large-File Fast Mode (4–64 MB)**, LRU-cached `syntect` syntax highlighting with selectable color themes (`Ctrl+,`), **Move Line Up/Down (`Alt+Up`/`Alt+Down`)**, **Toggle Line Comment (`Ctrl+/`)**, **Show Whitespace & EOL**, clickable gutter bookmarks (`Ctrl+F2` / `F2`), smart indentation, bracket matching, and bounded Undo/Redo.
- **Modern Workspace & Built-In Compare**: Built-in side-by-side **Diff / Compare View** (compare against saved disk version or any two tabs), Split View (`Ctrl+\`), collapsible Notes & Folder Sidebar (`Ctrl+B`), live GFM Markdown Preview with interactive checkboxes (`Ctrl+Shift+M`), fuzzy Quick Switcher (`Ctrl+P`), and unified Command Palette (`Ctrl+Shift+P`).
- **Fast Non-Blocking Search & Safe Bulk Replace**: Regex Find & Replace (`Ctrl+F` / `Ctrl+H`), Find & Replace in Open Tabs, and cancellable background Find & two-step Replace in Files (`Ctrl+Shift+F`) preserving encodings and line endings.
- **Zero-Trust Sandboxed WASM Plugins & Signed Registries**: Pure-Rust `wasmi` interpreter (zero WASI/filesystem/network access, strict CPU fuel & memory caps), full-envelope Ed25519 signatures, lockfile pinning with TOCTOU checks, decentralized dual-key registries, and a side-by-side Capability Diff Viewer (`Ctrl+Shift+X`).
- **Cross-Platform Native**: Runs on Linux, macOS (`NotepadRS.app`), and Windows (embedded `.ico`) with UTF-8/UTF-16/Windows-1252 and LF/CRLF/CR round-tripping.

## Quick Start

```bash
git clone https://github.com/chernobog/notepadrs.git
cd notepadrs
cargo run --release
```

For prebuilt releases, CLI flags (`--new-instance`, `--safe-mode`), building/signing the 4 starter WASM plugins, and data directory paths, see **[Getting Started](https://github.com/chernobog/notepadrs/wiki/Getting-Started)**.

## Documentation

Full user and developer documentation lives in the **[NotepadRS Wiki](https://github.com/chernobog/notepadrs/wiki)** (source markdown under [`wiki/`](wiki/Home.md)):

| Guide | Topics |
|---|---|
| **[Getting Started](https://github.com/chernobog/notepadrs/wiki/Getting-Started)** | Prebuilt archives, building from source, starter WASM plugins, CLI flags, and data locations |
| **[Editor & Workspace Guide](https://github.com/chernobog/notepadrs/wiki/Editor-and-Workspace-Guide)** | Tabs, Reopen Closed Tabs, Recent Files, Preferences (`Ctrl+,`), Bookmarks, Move Lines, Comments, Whitespace, Large-File Fast Mode, Split View, Markdown Preview |
| **[Search & Navigation](https://github.com/chernobog/notepadrs/wiki/Search-and-Navigation)** | Command Palette, Quick Switcher, Find & Replace (Regex), Non-Blocking Find/Replace in Files, Side-by-Side Diff/Compare, Go to Line, Diagnostics |
| **[Keyboard Shortcuts](https://github.com/chernobog/notepadrs/wiki/Keyboard-Shortcuts)** | Complete Linux/Windows and macOS shortcut reference |
| **[Plugin System & Security](https://github.com/chernobog/notepadrs/wiki/Plugin-System-and-Security)** | `wasmi` sandbox, Ed25519 verification, capabilities, Capability Diff Viewer, 4 starter plugins, Safe Mode |
| **[Signed Registries & Distribution](https://github.com/chernobog/notepadrs/wiki/Signed-Registries-and-Distribution)** | Subscribing to signed catalogs, update checks, and hosting your own dual-key registry |
| **[Plugin Developer Guide](https://github.com/chernobog/notepadrs/wiki/Plugin-Developer-Guide)** | Writing, compiling, and signing Rust WASM plugins with `notepadrs-plugin-sdk` + Host ABI reference |
| **[Architecture & Troubleshooting](https://github.com/chernobog/notepadrs/wiki/Architecture-and-Troubleshooting)** | Module layout, CI & release packaging, and troubleshooting |

## Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

Engineering and security standards for contributors live in [`GEMINI.md`](GEMINI.md) and **[Architecture & Troubleshooting](https://github.com/chernobog/notepadrs/wiki/Architecture-and-Troubleshooting)**.

## License

Dual-licensed under either **[MIT](LICENSE-MIT)** or **[Apache-2.0](LICENSE-APACHE)** at your option.

# Welcome to the NotepadRS Wiki

**NotepadRS** is a fast, lightweight, cross-platform note and code editor written in pure Rust—inspired by **Notepad++** and designed to run natively on **Linux, macOS, and Windows** with modern workspace ergonomics and a zero-trust WebAssembly plugin sandbox.

---

## Why NotepadRS?

Notepad++ set the gold standard for instant-launch scratchpads, effortless session restore, multi-tab editing, and powerful find/replace—but remained Windows-only and relied on native DLL plugins that execute with full OS privileges.

NotepadRS brings that same snappy philosophy to every desktop OS while modernizing the foundation:

- **Instant scratchpads & bulletproof session restore**: Close the app at any time without saving; every untitled tab, unsaved edit, open folder, and layout preference is persisted atomically and restored on next launch.
- **Familiar, uncluttered workspace**: Multi-tab bar with drag-to-reorder, side-by-side **Split View**, collapsible **Notes Sidebar**, live **Markdown Preview** with clickable checkboxes, fuzzy **Quick Switcher**, and a unified **Command Palette**.
- **Core editing ergonomics**: Syntax highlighting (`syntect`), pixel-aligned line numbers (even with word wrap), bounded **Undo/Redo** across both typing and bulk/plugin operations, auto-indent, `Tab`/`Shift+Tab` block indentation, matching bracket highlighting, and external file-change detection.
- **Zero-trust WASM plugins**: Plugins run off the UI thread inside a pure-Rust WebAssembly interpreter (`wasmi`) with zero filesystem, network, or OS access, enforced CPU/memory caps, Ed25519 signature verification, and decentralized signed registries.

---

## How the Pieces Fit Together

```mermaid
flowchart LR
    UI["egui / eframe Desktop UI\n(Tabs, Split View, Sidebar, Markdown Preview,\nCommand Palette, Diagnostics)"]
    Doc["Document Buffer\n(Undo/Redo, Indent, Brackets,\nEOL/Encoding, Disk Fingerprint)"]
    Session["Atomic Session Store\n(session.json + backups/)"]
    Search["Search Engine\n(Find/Replace, Regex,\nOpen Tabs, Find in Files)"]
    PM["Plugin Manager & Signed Registries\n(Ed25519, plugins.lock.json, Anti-Rollback)"]
    Wasm["Sandboxed WASM Worker\n(wasmi Interpreter, Fuel & Memory Caps)"]

    UI <--> Doc
    UI <--> Search
    Doc <--> Session
    UI <--> PM
    PM --> Wasm
    Wasm -->|"Validated edits / Diagnostics / Notices"| UI
```

---

## Documentation Map

| Guide | What You'll Learn |
|---|---|
| **[[Getting Started\|Getting-Started]]** | Download prebuilt binaries or build from source, CLI arguments, `--safe-mode`, and local data locations. |
| **[[Editor & Workspace Guide\|Editor-and-Workspace-Guide]]** | Tabs, automatic session restore, Split View, Notes Sidebar, Live Markdown Preview, Undo/Redo, indentation, brackets, external reload, and encodings/EOL. |
| **[[Search & Navigation\|Search-and-Navigation]]** | Command Palette (`Ctrl+Shift+P`), Quick Switcher (`Ctrl+P`), Find & Replace with Regex, Find in Open Tabs / Files, Go to Line, and clickable Diagnostics. |
| **[[Plugin System & Security\|Plugin-System-and-Security]]** | How the `wasmi` sandbox, Ed25519 signing, `plugins.lock.json`, TOCTOU verification, capabilities, and Safe Mode prevent supply-chain attacks. |
| **[[Signed Registries & Distribution\|Signed-Registries-and-Distribution]]** | How decentralized "Plugin Admin" feeds work, dual-key trust separation, subscribing to catalogs, and publishing your own signed registry. |
| **[[Plugin Developer Guide\|Plugin-Developer-Guide]]** | Build, sign, and test your own Rust WASM plugin with `notepadrs-plugin-sdk` and the full Host ABI reference. |
| **[[Keyboard Shortcuts\|Keyboard-Shortcuts]]** | Complete Linux/Windows and macOS shortcut cheat sheet. |
| **[[Architecture & Troubleshooting\|Architecture-and-Troubleshooting]]** | Codebase layout, on-disk storage format, and solutions to common issues. |

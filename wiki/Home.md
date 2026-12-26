# Welcome to the NotepadRS Wiki

**NotepadRS** is a fast, lightweight, cross-platform note and code editor written in pure Rust—inspired by **Notepad++** and designed to run natively on **Linux, macOS, and Windows** with modern workspace ergonomics and a zero-trust WebAssembly plugin sandbox.

---

## Why NotepadRS?

Notepad++ set the gold standard for instant-launch scratchpads, effortless session restore, multi-tab editing, and powerful find/replace—but remained Windows-only and relied on native DLL plugins that execute with full OS privileges.

NotepadRS brings that same snappy philosophy to every desktop OS while modernizing the foundation:

- **Instant scratchpads & bulletproof session restore**: Close the app at any time without saving; every untitled tab, unsaved edit, bookmark, open folder, and preference is persisted atomically and restored on next launch—with authenticated single-instance window handoff (`--new-instance` to opt out).
- **Familiar, uncluttered workspace**: Multi-tab bar with drag-to-reorder, side-by-side **Split View**, collapsible **Notes Sidebar**, **Preferences** (`Ctrl+,`) for tabs/themes/fonts, live **Markdown Preview** with clickable checkboxes, fuzzy **Quick Switcher**, and a unified **Command Palette**.
- **Power-user editing & large-file performance**: Syntax highlighting (`syntect`) with selectable color themes and LRU caching, synchronized `ropey::Rope` line indexing, pixel-aligned line numbers with clickable **Bookmarks** (`Ctrl+F2` / `F2`), bounded **Undo/Redo**, smart auto-indent, bracket matching, bulk **Replace in Open Tabs / Replace in Files**, and external file-change detection.
- **Zero-trust WASM plugins**: Plugins run off the UI thread inside a pure-Rust WebAssembly interpreter (`wasmi`) with zero filesystem, network, or OS access, enforced CPU/memory caps, Ed25519 signature verification, decentralized signed registries, and a side-by-side **Capability & Provenance Diff Viewer**.

---

## How the Pieces Fit Together

```mermaid
flowchart LR
    UI["egui / eframe Desktop UI\n(Tabs, Split View, Sidebar, Preferences,\nMarkdown Preview, Command Palette, Diagnostics)"]
    Doc["Document Buffer\n(Rope Index, Bookmarks, Undo/Redo,\nIndent, Brackets, EOL/Encoding)"]
    Session["Atomic Session Store\n(session.json + backups/ + instance.lock)"]
    Search["Search & Bulk Replace Engine\n(Find/Replace, Regex,\nOpen Tabs, Replace in Files)"]
    PM["Plugin Manager & Signed Registries\n(Ed25519, plugins.lock.json, Capability Diff)"]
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
| **[[Getting Started\|Getting-Started]]** | Download prebuilt binaries or build from source, build & sign the 4 starter WASM plugins, CLI flags (`--new-instance`, `--safe-mode`), and local data locations. |
| **[[Editor & Workspace Guide\|Editor-and-Workspace-Guide]]** | Tabs, automatic session restore, Preferences (`Ctrl+,`), Bookmarks, Split View, Notes Sidebar, Live Markdown Preview, Undo/Redo, indentation, brackets, Rope performance, external reload, and encodings/EOL. |
| **[[Search & Navigation\|Search-and-Navigation]]** | Command Palette (`Ctrl+Shift+P`), Quick Switcher (`Ctrl+P`), Find & Replace with Regex, Find/Replace in Open Tabs & Files, Bookmarks, Go to Line, and clickable Diagnostics. |
| **[[Plugin System & Security\|Plugin-System-and-Security]]** | How the `wasmi` sandbox, Ed25519 signing, `plugins.lock.json`, side-by-side Capability Diff Viewer, TOCTOU verification, 4 starter plugins, and Safe Mode prevent supply-chain attacks. |
| **[[Signed Registries & Distribution\|Signed-Registries-and-Distribution]]** | How decentralized "Plugin Admin" feeds work, dual-key trust separation, checking for updates, subscribing to catalogs, and publishing your own signed registry. |
| **[[Plugin Developer Guide\|Plugin-Developer-Guide]]** | Build, sign, and test your own Rust WASM plugin with `notepadrs-plugin-sdk` and the full Host ABI reference. |
| **[[Keyboard Shortcuts\|Keyboard-Shortcuts]]** | Complete Linux/Windows and macOS shortcut cheat sheet. |
| **[[Architecture & Troubleshooting\|Architecture-and-Troubleshooting]]** | Codebase layout, CI/release packaging, and solutions to common issues. |

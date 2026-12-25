# Rustpad

A fast, lightweight, cross-platform, Notepad++-inspired note and text editor written in pure Rust with [`egui`](https://github.com/emilk/egui) / `eframe`, [`syntect`](https://github.com/trishume/syntect), and [`pulldown-cmark`](https://github.com/pulldown-cmark/pulldown-cmark).

## Features

- **Multi-Tab Editing & Drag-to-Reorder**: Open unlimited tabs (`new 1`, `new 2`, ...) and files with active/split accent indicators, unsaved dirty dots, pointer drag-and-drop tab reordering, middle-click close, right-click context menu, and drag-and-drop file/folder opening.
- **Automatic Session Restore**: Close the app anytime without saving—unsaved scratchpad tabs, in-memory edits to open files, workspace folder, and layout preferences are backed up atomically to your local app-data directory and restored automatically on next launch.
- **Split View (Side-by-Side Panes)**: Edit two tabs side-by-side (or compare two sections of the same file) in resizable panes with independent scrollbars, quick tab selector, and Swap Panes (`Ctrl+\`).
- **Notes Sidebar & Quick Switcher**: Toggleable resizable Explorer sidebar (`Ctrl+B`) listing open notes/scratchpads and a filterable recursive folder tree with inline Markdown note creation, paired with a fuzzy command-palette Quick Switcher (`Ctrl+P`).
- **Live Markdown Preview**: Side-by-side GFM Markdown preview (`Ctrl+Shift+M`) supporting headings, tables, blockquotes, syntax-highlighted fenced code blocks, and interactive task-list checkboxes that toggle `[ ]` / `[x]` directly in your note.
- **Find & Replace + Find in Open Tabs / Find in Files**:
  - Single-file Find/Replace bar (`Ctrl+F` / `Ctrl+H`) with case sensitivity, whole-word matching, regular expressions (including capture-group replacement like `$1`), wrap-around navigation, and in-editor match highlighting.
  - Dockable bottom **Search Results** panel (`Ctrl+Shift+F`) for searching across all open tabs or recursively across a folder with wildcard filename filters (`*.rs, *.md`), binary/build-dir skipping, and clickable highlighted line previews.
- **Syntax Highlighting & Pixel-Aligned Line Numbers**: Built-in `syntect` highlighting with automatic extension/shebang detection, frame-level `LayoutJob` caching, word wrap, and a dynamic gutter that stays aligned even on wrapped lines.
- **Classic Status Bar**: Displays quick Sidebar/Split/Preview toggles, clickable Language/EOL/Encoding/Zoom indicators, plus live `length`, `lines`, `words`, and `Ln / Col / Sel`.

## Keyboard Shortcuts

| Shortcut (Linux/Windows / macOS) | Action |
|---|---|
| `Ctrl+N` / `Cmd+N` | New scratchpad tab |
| `Ctrl+O` / `Cmd+O` | Open file(s) |
| `Ctrl+S` / `Cmd+S` | Save current tab |
| `Ctrl+Shift+S` / `Cmd+Shift+S` | Save As |
| `Ctrl+W` / `Cmd+W` | Close current tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle open tabs |
| `Ctrl+P` / `Cmd+P` | Quick Switcher (open tabs & workspace files) |
| `Ctrl+B` / `Cmd+B` | Toggle Notes Sidebar |
| `Ctrl+\` / `Cmd+\` | Toggle Split View |
| `Ctrl+Shift+M` / `Cmd+Shift+M` | Toggle Live Markdown Preview |
| `Ctrl+F` / `Cmd+F` | Find in current file |
| `Ctrl+H` / `Cmd+H` | Find & Replace |
| `Ctrl+Shift+F` / `Cmd+Shift+F` | Find in All Open Tabs / Find in Files |
| `F3` / `Shift+F3` | Find Next / Previous |
| `Ctrl+G` / `Cmd+G` | Go to Line |
| `Ctrl+D` / `Cmd+D` | Duplicate current line |
| `Alt+Z` | Toggle Word Wrap |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `Esc` | Close active palette, Find bar, or dialog |

## Building & Running

```bash
# Run in release mode for snappy startup and editing
cargo run --release

# Open specific files or a notes folder directly from the command line
cargo run --release -- ~/notes README.md

# Run tests and lints
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

## Project Structure

- `src/document.rs` — Document buffer model, encoding & EOL detection/conversion, cursor/stats helpers
- `src/session.rs` — Atomic Notepad++-style session & scratchpad backup persistence
- `src/search.rs` — Single-file Find/Replace, Find in Open Tabs, and recursive Find in Files engine
- `src/syntax.rs` — `syntect` syntax highlighter with memoized `LayoutJob` caching and search overlays
- `src/ui/` — `egui`/`eframe` desktop UI:
  - `mod.rs` — Main application state, Split View orchestration, shortcuts, and modals
  - `menu_bar.rs` — Top menu bar
  - `tab_bar.rs` — Multi-tab bar with draggable reordering and Split View context actions
  - `editor.rs` — Multi-pane code editor with pixel-aligned line-number gutter
  - `find_bar.rs` — Dockable Find/Replace bar
  - `search_results.rs` — Bottom Search Results panel for multi-tab and directory search
  - `sidebar.rs` — Notes & Folder Explorer sidebar
  - `quick_switcher.rs` — Fuzzy `Ctrl+P` Quick Switcher palette
  - `markdown_preview.rs` — Live GFM Markdown preview with interactive task checkboxes
  - `status_bar.rs` — Classic Notepad++-style status bar

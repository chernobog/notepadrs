# Rustpad

A fast, lightweight, cross-platform, Notepad++-inspired note and text editor written in pure Rust with [`egui`](https://github.com/emilk/egui) / `eframe` and [`syntect`](https://github.com/trishume/syntect).

## Features

- **Multi-Tab Editing**: Open unlimited tabs (`new 1`, `new 2`, ...) and files with active tab accent indicator, unsaved dirty dot, middle-click close, right-click context menu, and drag-and-drop file opening.
- **Automatic Session Restore**: Close the app anytime without saving—unsaved scratchpad tabs and in-memory edits to open files are backed up atomically to your local app-data directory and restored automatically on next launch.
- **Syntax Highlighting**: Built-in highlighting for dozens of languages via `syntect` (Rust, Python, Markdown, JSON, JavaScript, HTML, CSS, C++, YAML, SQL, Bash, and more) with automatic extension/shebang detection and frame-level layout caching.
- **Find & Replace**: Docked Find/Replace panel supporting case sensitivity, whole-word matching, regular expressions (including capture-group replacement like `$1`), wrap-around navigation, live match counts (`3 / 12`), and in-editor match highlighting.
- **Pixel-Aligned Line Numbers & Word Wrap**: Dynamic line-number gutter that stays aligned even with word wrap enabled, plus active line highlighting and Go to Line.
- **Classic Status Bar**: Displays live `length`, `lines`, `words`, `Ln / Col / Sel`, clickable line-ending converter (`Unix (LF)`, `Windows (CRLF)`, `Macintosh (CR)`), clickable encoding switcher (`UTF-8`, `UTF-8-BOM`, `UTF-16 LE/BE`, `ANSI / Windows-1252`), clickable language picker, and zoom level.
- **Dark & Light Themes**: Toggle seamlessly between dark and light UI + syntax themes.

## Keyboard Shortcuts

| Shortcut (Linux/Windows / macOS) | Action |
|---|---|
| `Ctrl+N` / `Cmd+N` | New scratchpad tab |
| `Ctrl+O` / `Cmd+O` | Open file(s) |
| `Ctrl+S` / `Cmd+S` | Save current tab |
| `Ctrl+Shift+S` / `Cmd+Shift+S` | Save As |
| `Ctrl+W` / `Cmd+W` | Close current tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle open tabs |
| `Ctrl+F` / `Cmd+F` | Find |
| `Ctrl+H` / `Cmd+H` | Find & Replace |
| `F3` / `Shift+F3` | Find Next / Previous |
| `Ctrl+G` / `Cmd+G` | Go to Line |
| `Ctrl+D` / `Cmd+D` | Duplicate current line |
| `Alt+Z` | Toggle Word Wrap |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom In / Out / Reset |
| `Esc` | Close Find bar or dialog |

## Building & Running

```bash
# Run in release mode for snappy startup and editing
cargo run --release

# Open specific files directly from the command line
cargo run --release -- README.md src/main.rs

# Run the test suite
cargo test
```

## Project Structure

- `src/document.rs` — Document buffer model, encoding & EOL detection/conversion, cursor/stats helpers
- `src/session.rs` — Atomic Notepad++-style session & scratchpad backup persistence
- `src/search.rs` — Plain-text and regex Find & Replace engine
- `src/syntax.rs` — `syntect` syntax highlighter with memoized `LayoutJob` caching and search overlays
- `src/ui/` — `egui`/`eframe` desktop UI (menu bar, tab bar, Find/Replace bar, editor + gutter, status bar)

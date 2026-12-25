# Search & Navigation

NotepadRS provides fast keyboard-first navigation across commands, files, open tabs, directories, and plugin diagnostics.

---

## Unified Command Palette (`Ctrl+Shift+P`)

Press `Ctrl+Shift+P` (`Cmd+Shift+P` on macOS) or choose **Search -> Command Palette...** to open the fuzzy command launcher:
- Searches built-in commands across **File**, **Edit**, **Search**, **View**, and **Plugins**, **plus every command exposed by your approved WASM plugins** (unless running in `--safe-mode`).
- Navigate with `Up` / `Down`, run with `Enter`, or dismiss with `Esc`.
- Displays category badges (`[File]`, `[Edit]`, `[Search]`, `[View]`, `[Plugins]`, and `[Plugin]` with `<Plugin Name>: <Command Title>`) and keyboard shortcut hints right beside each entry.

---

## Fuzzy Quick Switcher (`Ctrl+P`)

Press `Ctrl+P` (`Cmd+P` on macOS) to jump instantly to:
- Any **currently open tab** (including unsaved scratchpads)
- Any **file inside your workspace folder** (when a folder is open in the Notes Sidebar)

Fuzzy scoring prioritizes word boundaries and exact prefix matches so typing a few letters like `plmgr` or `readme` jumps straight to the file you want.

---

## Single-File Find & Replace (`Ctrl+F` / `Ctrl+H`)

Press `Ctrl+F` for the compact **Find** bar, or `Ctrl+H` to expand the **Replace** row:
- **Pre-populated query**: If you have single-line text selected (up to 200 bytes) when opening Find, it is automatically filled into the search box.
- **Live highlighting**: All matches in the focused editor pane are highlighted, with a distinct highlight on the currently active match.
- **Options**:
  - **Match Case** (`Aa`)
  - **Match Whole Word** (`\b`)
  - **Regular Expression** (`.*`) — supports Rust regular expressions, including capture-group replacements like `$1`, `$2`, or `${name}` (in literal mode, `$` is never expanded).
  - **Wrap Around** (`↻`) — enabled by default; continues seamlessly from the top/bottom of the file.
- **Navigation**: Press `F3` / `Shift+F3` (or `Enter` / `Shift+Enter` inside the Find box) to step forward/backward through matches. Pressing `Enter` inside the Replace box replaces the current match and advances.
- **Undoable Replacements**: Both **Replace** and **Replace All** push clean Undo entries onto the document's history.

---

## Find & Replace in Open Tabs and Files (`Ctrl+Shift+F`)

Press `Ctrl+Shift+F` (`Cmd+Shift+F`) or use **Search -> Find in All Open Tabs...** / **Search -> Find in Files...** to open the dockable bottom **Search Results** panel:

- **Scope toggle**:
  - **Open Tabs**: Searches across every currently open tab, including unsaved scratchpads and dirty edits (capped at 5,000 hits).
  - **In Files**: Recursively searches a chosen folder on disk (defaults to your workspace folder or active file's parent directory).
- **Wildcard File Filter**: Filter directory searches with comma-, semicolon-, or whitespace-separated patterns like `*.rs, *.md, *.toml`.
- **Smart Safety Guards**: Automatically skips binary files, common VCS/build directories (`.git`, `target`, `node_modules`, `.hg`, `.svn`, `__pycache__`, `.venv`), symlinks, and files larger than 2 MB.
- **Clickable Previews**: Results are grouped by file with line numbers and highlighted match snippets—clicking any hit opens (or focuses) the file and selects the exact match.
- **Bulk Replace in Open Tabs**: Enter replacement text in the **Replace:** bar and click **Replace in Open Tabs** to update every open tab cleanly (each modified tab pushes an Undo entry so `Ctrl+Z` reverts it).
- **Two-Step Replace in Files**: In **In Files** mode, click **Preview Replace in Files** first to run a dry-run scan showing exact replacement and file counts, then click **Confirm Replace** (or **Cancel**). Replacements write atomically while preserving each file's original text encoding (`UTF-8`, `UTF-8-BOM`, `UTF-16 LE/BE`, `Windows-1252`), line endings (`LF`/`CRLF`/`CR`), and Unix permissions, and automatically reload clean open tabs (or flag dirty tabs with the external-change banner).

---

## Bookmarks & Go to Line (`Ctrl+F2`, `F2`, `Ctrl+G`)

- **Toggle Bookmark (`Ctrl+F2` / gutter click)**: Marks or unmarks the current line with a blue gutter dot (saved with your session).
- **Next / Previous Bookmark (`F2` / `Shift+F2`)**: Cycles forward or backward through bookmarked lines in the active tab.
- **Go to Line (`Ctrl+G`)**: Type a 1-based line number and press `Enter` to jump directly to the start of that line in the active pane.

---

## Clickable Diagnostics Panel

When a sandboxed plugin (such as `json-base64-tools`'s **Validate JSON (Diagnostics)** or `markdown-csv-tools`'s **Validate CSV Columns (Diagnostics)**) emits diagnostics via the `ui:diagnostics` capability, NotepadRS opens the dockable bottom **Diagnostics** panel:
- Displays severity badges (`ERROR`, `WARN`, `INFO`), exact `Ln X, Col Y` coordinates, and sanitized messages.
- **Click any diagnostic row** to jump your cursor straight to that exact line and column in the active editor.
- Toggle visibility anytime via **View -> Diagnostics Panel** or press `Esc` to close it.

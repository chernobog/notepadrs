# Search & Navigation

NotepadRS provides fast keyboard-first navigation across commands, files, open tabs, directories, and plugin diagnostics.

---

## Unified Command Palette (`Ctrl+Shift+P`)

Press `Ctrl+Shift+P` (`Cmd+Shift+P` on macOS) or choose **Search -> Command Palette...** to open the fuzzy command launcher:
- Searches **every built-in editor action** (File, Edit, Search, View, Encoding, Plugin Manager, etc.) **and every command exposed by your approved WASM plugins**.
- Navigate with `Up` / `Down`, run with `Enter`, or dismiss with `Esc`.
- Displays category badges (`[File]`, `[Edit]`, `[View]`, `[Plugin: Text Tools]`, ...) and keyboard shortcut hints right beside each entry.

---

## Fuzzy Quick Switcher (`Ctrl+P`)

Press `Ctrl+P` (`Cmd+P` on macOS) to jump instantly to:
- Any **currently open tab** (including unsaved scratchpads)
- Any **file inside your workspace folder** (when a folder is open in the Notes Sidebar)

Fuzzy scoring prioritizes word boundaries and exact prefix matches so typing a few letters like `plmgr` or `readme` jumps straight to the file you want.

---

## Single-File Find & Replace (`Ctrl+F` / `Ctrl+H`)

Press `Ctrl+F` for the compact **Find** bar, or `Ctrl+H` to expand the **Replace** row:
- **Pre-populated query**: If you have single-line text selected when opening Find, it is automatically filled into the search box.
- **Live highlighting**: All matches in the focused editor pane are highlighted, with a distinct highlight on the currently active match.
- **Options**:
  - **Match Case** (`Aa`)
  - **Whole Word** (`\b`)
  - **Regex** (`.*`) — supports Rust regular expressions, including capture-group replacements like `$1`, `$2`, or `${name}` (in literal mode, `$` is never expanded).
  - **Wrap Around** — continues seamlessly from the top/bottom of the file.
- **Navigation**: Press `F3` / `Shift+F3` (or `Enter` in the Find box) to step forward/backward through matches.
- **Undoable Replacements**: Both **Replace** and **Replace All** push clean Undo entries onto the document's history.

---

## Find in Open Tabs & Find in Files (`Ctrl+Shift+F`)

Press `Ctrl+Shift+F` (`Cmd+Shift+F`) or use **Search -> Find in All Open Tabs...** / **Search -> Find in Files...** to open the dockable bottom **Search Results** panel:

- **Scope toggle**:
  - **Open Tabs**: Searches across every currently open tab, including unsaved scratchpads and dirty edits.
  - **Directory (Find in Files)**: Recursively searches a chosen folder on disk (defaults to your workspace folder or active file's parent directory).
- **Wildcard File Filter**: Filter directory searches with comma-separated patterns like `*.rs, *.md, *.toml`.
- **Smart Safety Guards**: Automatically skips binary files, hidden/build directories (`.git`, `target`, `node_modules`, etc.), symlinks, and oversized files.
- **Clickable Previews**: Results are grouped by file with line numbers and highlighted match snippets—clicking any hit opens (or focuses) the file and selects the exact match.

---

## Go to Line (`Ctrl+G`)

Press `Ctrl+G` (`Cmd+G`), type a 1-based line number, and press `Enter` to jump directly to the start of that line in the active pane.

---

## Clickable Diagnostics Panel

When a sandboxed plugin (such as `json-base64-tools`'s **Validate JSON (Diagnostics)** command) emits diagnostics via the `ui:diagnostics` capability, NotepadRS opens the dockable bottom **Diagnostics** panel:
- Displays severity badges (`ERROR`, `WARN`, `INFO`), exact `Ln X, Col Y` coordinates, and sanitized messages.
- **Click any diagnostic row** to jump your cursor straight to that exact line and column in the active editor.
- Toggle visibility anytime via **View -> Diagnostics Panel** or press `Esc` to close it.

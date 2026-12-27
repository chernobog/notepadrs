# Editor & Workspace Guide

NotepadRS combines Notepad++'s effortless scratchpad workflow with modern side-by-side panes, Markdown previewing, and core code-editor ergonomics.

---

## Multi-Tab Editing

- **Unlimited Tabs**: Open as many files and untitled scratchpad tabs (`new 1`, `new 2`, ...) as you like. Opening a file when only a single untouched empty `new 1` tab is open cleanly replaces that placeholder tab.
- **Deduplication**: Opening a file that is already open focuses its existing tab rather than creating duplicates.
- **Drag-to-Reorder**: Click and drag any tab left or right in the tab bar to reorder your tabs. Active and split-view tab indices stay synchronized automatically.
- **Quick Actions**:
  - **Middle-click** any tab to close it.
  - **Reopen Closed Tab (`Ctrl+Shift+T`)**: Restores the most recently closed disk file or unsaved scratchpad (bounded history of up to 20 tabs / 8 MB in memory).
  - **Recent Files (`File -> Recent Files`)**: Remembers up to 15 recently opened or saved file paths across restarts, with one-click reopen and **Clear Recent Files**.
  - **Right-click** any tab for a context menu (**Open in Split View**, **Copy Full Path**, **Close**, **Close Others**, **Close All**).
  - Unsaved changes show a **dirty indicator dot** (`●`) on the tab and a leading `*` in the window title.
  - Explicitly closing a tab with unsaved changes opens a confirmation dialog (**Save**, **Don't Save**, **Cancel**).

---

## Automatic Session Restore (Never Lose Scratchpads)

Just like Notepad++, you never have to save a temporary note before closing NotepadRS:

1. While you edit, NotepadRS debounces session writes (every ~1.2 seconds) and also performs a final save automatically on exit.
2. Untitled scratchpads and unsaved edits to disk-backed files are written atomically to `backups/` alongside `session.json`.
3. On next launch, NotepadRS restores all open tabs, unsaved scratchpad contents, dirty file buffers, per-tab bookmarks, recent files, your workspace folder, and Preferences (dark/light UI mode, syntax theme, font family, font size, tab width, spaces vs hard tabs, word wrap, line numbers, whitespace & EOL symbols, sidebar, split view, and Markdown preview state).

---

## Preferences & Customization (`Ctrl+,`)

Press `Ctrl+,` (`Cmd+,` on macOS) or choose **Edit -> Preferences...** to customize your editing environment:
- **Indentation**: Set **Tab width** (`1–8` columns, with quick `2` / `4` / `8` presets) and choose between **Spaces** (default) or **Hard Tabs (`\t`)**.
- **Syntax Color Theme**: Keep **Auto (Follow Dark/Light)** or pick any built-in `syntect` color scheme (such as `base16-ocean.dark`, `Solarized (dark)`, `Solarized (light)`, `InspiredGitHub`, `base16-eighties.dark`, `base16-mocha.dark`, or `base16-ocean.light`).
- **Typography & Display**: Toggle **Monospace** vs **Proportional** font family, adjust **Font size** (`9–36 pt`), **Dark UI Mode**, **Word Wrap**, **Line Numbers**, and **Show Whitespace & EOL**, or click **Reset Defaults**.

---

## Core Editing Ergonomics

### Bounded Undo & Redo (`Ctrl+Z` / `Ctrl+Y` or `Cmd+Shift+Z`)

NotepadRS maintains a per-tab bounded undo/redo stack (up to **200 entries** or **16 MB** per tab):
- Continuous typing within a 750ms window is automatically coalesced into clean undo steps.
- `Ctrl+Z` / `Ctrl+Y` (`Cmd+Shift+Z`) applies to the active document when an editor pane has focus (or no text input is focused), leaving native input undo intact while typing in the Find bar, Replace box, Sidebar filter, or Plugin Manager fields.
- Every programmatic edit participates in the exact same undo history—so you can cleanly undo:
  - **Replace**, **Replace All**, and **Replace in Open Tabs**
  - **Move Line Up / Down** (`Alt+Up` / `Alt+Down`) and **Toggle Line Comment** (`Ctrl+/`)
  - **Delete Bookmarked Lines**
  - **Duplicate Current Line** (`Ctrl+D`)
  - **Trim Trailing Whitespace**
  - **Tab / Shift+Tab** block indentation and **Enter** auto-indentation
  - Clicking a **Markdown task checkbox** in the preview pane
  - Applying a **WASM plugin** transform
  - **Reload from Disk**

### Move Line Up / Down (`Alt+Up` / `Alt+Down`) & Toggle Line Comment (`Ctrl+/`)

- **Move Line Up / Down**: Press `Alt+Up` or `Alt+Down` (or use the **Edit** menu / Command Palette) to shift the current line or multi-line selection up or down while preserving your selection span.
- **Toggle Line Comment**: Press `Ctrl+/` (`Cmd+/` on macOS) to comment or uncomment the active line or selection using the syntax-detected language's comment token (`//` for Rust/C/C++/JS/TS/Go/Java, `#` for Python/Shell/YAML/TOML/Ruby/Makefile/INI, `--` for SQL/Lua/Haskell, `;` for Lisp/Clojure, `%` for LaTeX). Mixed-indentation blocks align comments cleanly at the minimum common indent.

### Show Whitespace & EOL Symbols

Toggle **View -> Show Whitespace & EOL** (or inside **Preferences**, `Ctrl+,`) to display subtle low-contrast visual markers on visible lines without altering document text:
- Centered dots (`·`) for spaces
- Arrows (`→`) for hard tabs (`\t`)
- Compact `LF` / `CRLF` / `CR` end-of-line pills at the end of every real newline

### Classic Notepad++ Bookmarks (`Ctrl+F2` / `F2` / `Shift+F2`)

Mark important lines while navigating long logs or source files:
- **Toggle Bookmark**: Press `Ctrl+F2` (`Cmd+F2`) or click directly in the line-number gutter beside any line. Bookmarked lines display a blue circular indicator dot in the gutter and persist across sessions in `session.json`.
- **Navigate Bookmarks**: Press `F2` to jump to the next bookmark (wrapping around to the top) or `Shift+F2` to jump to the previous bookmark.
- **Bulk Bookmark Actions** (**Search -> Bookmarks** or via Command Palette):
  - **Copy Bookmarked Lines**: Copies all bookmarked lines in order to your clipboard.
  - **Delete Bookmarked Lines**: Removes all bookmarked lines in a single undoable edit.
  - **Clear All Bookmarks**: Removes all bookmark markers from the active tab.

### Auto-Indent & Block Indent / Unindent

- **Auto-Indent on `Enter`**: Pressing `Enter` preserves the current line's leading whitespace. If the text before the cursor ends with an opening delimiter (`{`, `(`, `[`, or `:`), NotepadRS automatically adds one extra indentation level (using your configured Tab Width and Spaces vs Tabs preference).
- **Block Indent (`Tab`)**: With any text selected (single- or multi-line), pressing `Tab` indents every touched line by one indent unit while keeping the selection aligned (leaving a trailing untouched line unindented if the selection ends right after a newline). With no selection, `Tab` inserts your configured spaces or `\t` at the cursor.
- **Block Unindent (`Shift+Tab`)**: Removes up to one tab-width of leading spaces (or a leading `\t`) from the current line or every line touched by the active selection.

### Matching Bracket Highlighting

Place your cursor adjacent to any `(`, `)`, `[`, `]`, `{`, or `}` to highlight both the bracket and its matching counterpart directly inside the syntax-highlighted editor (scanning up to 128 KB from the cursor).

### External File-Change Detection

Every 2 seconds, NotepadRS checks the on-disk `(modified timestamp, byte length)` fingerprint of the currently focused disk-backed file (background tabs are checked as soon as you switch focus to them):
- If another program (like `git checkout`, a formatter, or a build script) modifies the file on disk, a non-intrusive warning banner (`⚠ "<filename>" was modified on disk outside NotepadRS.`) appears at the top of the editor:
  - **Reload from Disk**: Loads the new disk contents (and records the previous buffer in Undo history in case you change your mind).
  - **Keep Mine**: Dismisses the banner, updates the tracked disk fingerprint, and marks your local buffer dirty so your version is preserved when you save.
- You can also trigger a manual reload anytime via **File -> Reload from Disk**.

---

## Split View (`Ctrl+\`)

Click **Split** in the status bar, press `Ctrl+\` (`Cmd+\`), or right-click a tab -> **Open in Split View**:
- View and edit **two different tabs side-by-side**, or open the **same tab** in both panes to compare two parts of a long file with independent scroll positions.
- Use the right pane's compact header bar to switch its displayed tab, **Swap Left and Right Views (`⇄`)**, or close Split View (`×`).
- Focused-document shortcuts (Save, Find, Undo/Redo, Bookmarks, Go to Line, Plugin commands) apply to whichever pane currently has focus.

---

## Notes Sidebar (`Ctrl+B`)

Toggle the resizable left sidebar with `Ctrl+B` (`Cmd+B`) or **File -> Open Notes Folder...**:
- **Open Notes / Scratchpads**: Shows all currently open tabs at the top for quick jumping.
- **Workspace Folder Tree**: Recursively displays your selected notes/project folder (up to depth 8 / 4,000 entries) with an instant filename filter box, automatic skipping of common build/VCS directories (`.git`, `target`, `node_modules`, `.hg`, `.svn`, `__pycache__`, `.venv`), and a **Refresh (`↻`)** button.
- **Create Note Inline (`+ Note`)**: When a workspace folder is open, clicking **`+ Note`** opens an inline filename field—omitting an extension automatically appends `.md`, or you can enter a custom filename with an extension (validated as a single filename with no path traversal). When no folder is open, **`+ Note`** opens a new scratchpad tab.

---

## Live Markdown Preview (`Ctrl+Shift+M`)

Toggle the resizable right-hand GFM Markdown preview with `Ctrl+Shift+M` (`Cmd+Shift+M`) or the status bar **Preview** button:
- Renders headings, bold/italic/strikethrough text, inline code, bullet/numbered lists, tables, blockquotes, styled links (rendered as underlined link-colored text; display-only rather than launching an external browser), horizontal rules, and **syntax-highlighted fenced code blocks** (powered by `syntect`).
- **Interactive Task Checkboxes**: Clicking any `- [ ]` or `- [x]` checkbox in the preview toggles it directly in your Markdown document and pushes an Undo entry.

---

## Syntax Highlighting, Large-File Fast Mode, Line Endings, Encodings & Status Bar

- **Syntax Highlighting & Large-File Fast Mode**: Automatic language detection by file extension and `#!` shebang lines, selectable `syntect` themes in **Preferences (`Ctrl+,`)**, and manual language override via the **Language** menu or status bar. Each document maintains a synchronized **`ropey::Rope`** index for `O(log N)` line/column calculations and an 8-entry LRU `LayoutJob` cache (using `O(1)` `doc_revision` keys above 256 KB). Files **≥ 4 MB** (up to the 64 MB cap) automatically open in the instant **Read-Only Virtualized Large-File Viewer**—rendering only visible rows per frame while preserving clickable gutter bookmarks, inline search-match highlighting, Go to Line (`Ctrl+G`), and right-click Copy Line—with a one-click **"Switch to Full Editor"** button whenever you want full editing.
- **Pixel-Aligned Line Numbers & Bookmark Gutter**: Dynamic gutter width scales automatically with line count, renders clickable blue bookmark dots, and stays visually aligned with wrapped lines when **Word Wrap** (`Alt+Z`) is enabled.
- **Line Endings (EOL)**: Detects and preserves **Unix (`LF`)**, **Windows (`CRLF`)**, and **Macintosh (`CR`)**. Convert anytime via **Edit -> EOL Conversion** or the status bar.
- **Text Encodings**: Detects and round-trips **UTF-8**, **UTF-8-BOM**, **UTF-16 LE**, **UTF-16 BE**, and **ANSI (Windows-1252)**. Change anytime via the **Encoding** menu or status bar.
- **Status Bar**: Displays live document metrics (`length`, `lines`, `words`), caret & selection info (`Ln`, `Col`, `Sel`), quick toggles (**Sidebar**, **Split**, **Preview**), clickable **Language / EOL / Encoding / Zoom** controls, and transient status notices from editor actions and plugins.

# Editor & Workspace Guide

NotepadRS combines Notepad++'s effortless scratchpad workflow with modern side-by-side panes, Markdown previewing, and core code-editor ergonomics.

---

## Multi-Tab Editing

- **Unlimited Tabs**: Open as many files and untitled scratchpad tabs (`new 1`, `new 2`, ...) as you like. Opening a file when only a single untouched empty `new 1` tab is open cleanly replaces that placeholder tab.
- **Deduplication**: Opening a file that is already open focuses its existing tab rather than creating duplicates.
- **Drag-to-Reorder**: Click and drag any tab left or right in the tab bar to reorder your tabs. Active and split-view tab indices stay synchronized automatically.
- **Quick Actions**:
  - **Middle-click** any tab to close it.
  - **Right-click** any tab for a context menu (**Open in Split View**, **Copy Full Path**, **Close**, **Close Others**, **Close All**).
  - Unsaved changes show a **dirty indicator dot** (`●`) on the tab and a leading `*` in the window title.
  - Explicitly closing a tab with unsaved changes opens a confirmation dialog (**Save**, **Don't Save**, **Cancel**).

---

## Automatic Session Restore (Never Lose Scratchpads)

Just like Notepad++, you never have to save a temporary note before closing NotepadRS:

1. While you edit, NotepadRS debounces session writes (every ~1.2 seconds) and also performs a final save automatically on exit.
2. Untitled scratchpads and unsaved edits to disk-backed files are written atomically to `backups/` alongside `session.json`.
3. On next launch, NotepadRS restores all open tabs, unsaved scratchpad contents, dirty file buffers, your workspace folder, and UI settings (dark/light theme, font size, word wrap, line numbers, sidebar, split view, and Markdown preview state).

---

## Core Editing Ergonomics

### Bounded Undo & Redo (`Ctrl+Z` / `Ctrl+Y` or `Cmd+Shift+Z`)

NotepadRS maintains a per-tab bounded undo/redo stack (up to **200 entries** or **16 MB** per tab):
- Continuous typing within a 750ms window is automatically coalesced into clean undo steps.
- Every programmatic edit participates in the exact same undo history—so you can cleanly undo:
  - **Replace** and **Replace All**
  - **Duplicate Current Line** (`Ctrl+D`)
  - **Trim Trailing Whitespace**
  - **Tab / Shift+Tab** block indentation and **Enter** auto-indentation
  - Clicking a **Markdown task checkbox** in the preview pane
  - Applying a **WASM plugin** transform
  - **Reload from Disk**

### Auto-Indent & Block Indent / Unindent

- **Auto-Indent on `Enter`**: Pressing `Enter` preserves the current line's leading whitespace. If the line ends with an opening delimiter (`{`, `(`, `[`, or `:`), NotepadRS automatically adds one extra indentation level (4 spaces).
- **Block Indent (`Tab`)**: With a multi-line selection active, pressing `Tab` indents every selected line by 4 spaces while keeping the selection aligned. With a single caret, `Tab` inserts 4 spaces.
- **Block Unindent (`Shift+Tab`)**: Removes up to 4 leading spaces (or a leading `\t`) from the current line or every line in the active selection.

### Matching Bracket Highlighting

Place your cursor adjacent to any `(`, `)`, `[`, `]`, `{`, or `}` to highlight both the bracket and its matching counterpart directly inside the syntax-highlighted editor.

### External File-Change Detection

Every 2 seconds, NotepadRS checks the on-disk `(modified timestamp, byte length)` fingerprint of open disk-backed files:
- If another program (like `git checkout`, a formatter, or a build script) modifies the file on disk, a non-intrusive warning banner appears at the top of the editor:
  - **Reload from Disk**: Loads the new disk contents (and records the previous buffer in Undo history in case you change your mind).
  - **Keep Mine**: Dismisses the banner, updates the tracked disk fingerprint, and marks your local buffer dirty so your version is preserved when you save.
- You can also trigger a manual reload anytime via **File -> Reload from Disk**.

---

## Split View (`Ctrl+\`)

Click **Split** in the status bar, press `Ctrl+\` (`Cmd+\`), or right-click a tab -> **Open in Split View**:
- View and edit **two different tabs side-by-side**, or open the **same tab** in both panes to compare two parts of a long file with independent scroll positions.
- Use the right pane's compact header bar to switch its displayed tab, **Swap Left and Right Views (`⇄`)**, or close Split View (`×`).
- Keyboard shortcuts (Save, Find, Undo/Redo, Plugin commands) always apply to whichever pane currently has focus.

---

## Notes Sidebar (`Ctrl+B`)

Toggle the resizable left sidebar with `Ctrl+B` (`Cmd+B`) or **File -> Open Notes Folder...**:
- **Open Notes / Scratchpads**: Shows all currently open tabs at the top for quick jumping.
- **Workspace Folder Tree**: Recursively displays your selected notes/project folder with an instant filename filter box, automatic skipping of noisy build/VCS directories (`.git`, `target`, `node_modules`), and a **Refresh** button.
- **Create Note Inline**: Create new `.md` notes directly inside the workspace folder (validated against path traversal so notes always stay inside your workspace).

---

## Live Markdown Preview (`Ctrl+Shift+M`)

Toggle the resizable right-hand GFM Markdown preview with `Ctrl+Shift+M` (`Cmd+Shift+M`) or the status bar **Preview** button:
- Renders headings, bold/italic/strikethrough text, bullet/numbered lists, tables, blockquotes, links, horizontal rules, and **syntax-highlighted fenced code blocks** (powered by `syntect`).
- **Interactive Task Checkboxes**: Clicking any `- [ ]` or `- [x]` checkbox in the preview toggles it directly in your Markdown document and pushes an Undo entry.

---

## Syntax Highlighting, Line Endings, Encodings & Status Bar

- **Syntax Highlighting**: Automatic language detection by file extension and `#!` shebang lines, with manual override via the **Language** menu or clickable language selector in the status bar. Highlighted `LayoutJob`s are cached per frame for smooth editing even on large files.
- **Pixel-Aligned Line Numbers**: Dynamic gutter width scales automatically with line count and stays visually aligned with wrapped lines when **Word Wrap** (`Alt+Z`) is enabled.
- **Line Endings (EOL)**: Detects and preserves **Unix (`LF`)**, **Windows (`CRLF`)**, and **Macintosh (`CR`)**. Convert anytime via **Edit -> EOL Conversion** or the status bar.
- **Text Encodings**: Detects and round-trips **UTF-8**, **UTF-8-BOM**, **UTF-16 LE**, **UTF-16 BE**, and **ANSI (Windows-1252)**. Change anytime via the **Encoding** menu or status bar.
- **Status Bar**: Displays live document metrics (`length`, `lines`, `words`), caret & selection info (`Ln`, `Col`, `Sel`), quick toggles (**Sidebar**, **Split**, **Preview**), clickable **Language / EOL / Encoding / Zoom** controls, and transient status notices from editor actions and plugins.

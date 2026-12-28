use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1252};
use ropey::Rope;
use serde::{Deserialize, Serialize};

const MAX_UNDO_ENTRIES: usize = 200;
const MAX_UNDO_TOTAL_BYTES: usize = 16 * 1024 * 1024;
const UNDO_COALESCE_WINDOW: Duration = Duration::from_millis(750);
const MAX_BRACKET_SCAN_BYTES: usize = 128 * 1024;

/// Line ending style used when reading and saving a document.
/// Internally, `Document::content` always uses `\n` (LF) for consistent editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub fn platform_default() -> Self {
        if cfg!(windows) {
            Self::CrLf
        } else {
            Self::Lf
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "Unix (LF)",
            Self::CrLf => "Windows (CRLF)",
            Self::Cr => "Macintosh (CR)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
            Self::Cr => "CR",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }

    pub fn all() -> &'static [Self] {
        &[Self::Lf, Self::CrLf, Self::Cr]
    }
}

/// Character encoding supported when opening and saving files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl TextEncoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8-BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "ANSI (Windows-1252)",
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::Utf8,
            Self::Utf8Bom,
            Self::Utf16Le,
            Self::Utf16Be,
            Self::Windows1252,
        ]
    }
}

/// Snapshot of a file's on-disk `(modified, len)` used to detect external changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskFingerprint {
    pub modified: SystemTime,
    pub len: u64,
}

impl DiskFingerprint {
    pub fn read(path: &Path) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        Some(Self {
            modified,
            len: meta.len(),
        })
    }
}

/// Snapshot stored inside a document's bounded undo/redo history.
#[derive(Debug, Clone)]
pub struct UndoSnapshot {
    pub content: String,
    pub cursor_char_index: usize,
}

/// Bounded undo/redo stack supporting coalesced typing and programmatic edits
/// (Find/Replace All, Indent/Unindent, Duplicate Line, Markdown toggle, WASM plugins).
#[derive(Debug, Clone, Default)]
pub struct UndoHistory {
    undo_stack: VecDeque<UndoSnapshot>,
    redo_stack: Vec<UndoSnapshot>,
    total_bytes: usize,
    last_typing_push: Option<Instant>,
}

impl UndoHistory {
    pub fn push_snapshot(&mut self, content: String, cursor_char_index: usize) {
        if let Some(last) = self.undo_stack.back() {
            if last.content == content {
                return;
            }
        }
        self.clear_redo();
        self.push_undo_internal(UndoSnapshot {
            content,
            cursor_char_index,
        });
        self.last_typing_push = None;
    }

    /// Pushes a snapshot before a typing edit, coalescing rapid keystrokes within `UNDO_COALESCE_WINDOW`.
    pub fn push_typing_snapshot(&mut self, prev_content: String, prev_cursor: usize) {
        let now = Instant::now();
        let within_window = self
            .last_typing_push
            .is_some_and(|ts| now.saturating_duration_since(ts) < UNDO_COALESCE_WINDOW);

        self.clear_redo();
        if within_window && !self.undo_stack.is_empty() {
            self.last_typing_push = Some(now);
            return;
        }
        if let Some(last) = self.undo_stack.back() {
            if last.content == prev_content {
                self.last_typing_push = Some(now);
                return;
            }
        }
        self.push_undo_internal(UndoSnapshot {
            content: prev_content,
            cursor_char_index: prev_cursor,
        });
        self.last_typing_push = Some(now);
    }

    pub fn undo(
        &mut self,
        current_content: &mut String,
        current_cursor: &mut usize,
    ) -> Option<usize> {
        let prev = self.undo_stack.pop_back()?;
        self.total_bytes = self.total_bytes.saturating_sub(prev.content.len());
        let current_snap = UndoSnapshot {
            content: std::mem::replace(current_content, prev.content),
            cursor_char_index: *current_cursor,
        };
        self.total_bytes = self.total_bytes.saturating_add(current_snap.content.len());
        self.redo_stack.push(current_snap);
        *current_cursor = prev.cursor_char_index;
        self.last_typing_push = None;
        self.enforce_limits();
        Some(prev.cursor_char_index)
    }

    pub fn redo(
        &mut self,
        current_content: &mut String,
        current_cursor: &mut usize,
    ) -> Option<usize> {
        let next = self.redo_stack.pop()?;
        self.total_bytes = self.total_bytes.saturating_sub(next.content.len());
        let current_snap = UndoSnapshot {
            content: std::mem::replace(current_content, next.content),
            cursor_char_index: *current_cursor,
        };
        self.push_undo_internal(current_snap);
        *current_cursor = next.cursor_char_index;
        self.last_typing_push = None;
        Some(next.cursor_char_index)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    fn push_undo_internal(&mut self, snap: UndoSnapshot) {
        self.total_bytes = self.total_bytes.saturating_add(snap.content.len());
        self.undo_stack.push_back(snap);
        self.enforce_limits();
    }

    fn clear_redo(&mut self) {
        for snap in self.redo_stack.drain(..) {
            self.total_bytes = self.total_bytes.saturating_sub(snap.content.len());
        }
    }

    fn enforce_limits(&mut self) {
        while self.undo_stack.len() > MAX_UNDO_ENTRIES
            || (self.total_bytes > MAX_UNDO_TOTAL_BYTES && self.undo_stack.len() > 1)
        {
            if let Some(evicted) = self.undo_stack.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.content.len());
            } else {
                break;
            }
        }
    }
}

/// Computed metrics for displaying in the Notepad++-style status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DocumentStats {
    pub byte_length: usize,
    pub char_count: usize,
    pub line_count: usize,
    pub word_count: usize,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub selected_chars: usize,
    pub selected_lines: usize,
}

/// A single open editor tab / document buffer.
#[derive(Debug, Clone)]
pub struct Document {
    pub id: u64,
    pub title: String,
    pub path: Option<PathBuf>,
    /// Cached canonicalized path computed once on open/restore/save to avoid per-frame syscalls.
    pub canonical_path: Option<PathBuf>,
    pub content: String,
    pub is_dirty: bool,
    pub line_ending: LineEnding,
    pub encoding: TextEncoding,
    pub language: String,
    pub cursor_char_index: usize,
    pub selection_char_range: Option<(usize, usize)>,
    pub revision: u64,
    pub undo: UndoHistory,
    pub disk_fingerprint: Option<DiskFingerprint>,
    pub externally_modified: bool,
    /// 1-based bookmarked line numbers (Notepad++ `Ctrl+F2` / `F2`).
    pub bookmarks: BTreeSet<usize>,
    /// When true, bypasses the read-only Virtualized Large-File Viewer for files above the threshold.
    pub force_full_editor: bool,
    rope: Rope,
    rope_revision: u64,
    cached_word_count: usize,
}

const MAX_WORD_COUNT_BYTES: usize = 2 * 1024 * 1024;

fn compute_word_count(text: &str) -> usize {
    if text.len() <= MAX_WORD_COUNT_BYTES {
        text.split_whitespace().count()
    } else {
        0
    }
}

fn canonicalize_lossy(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

impl Document {
    /// Creates a fresh unnamed scratchpad tab (`new 1`, `new 2`, ...).
    pub fn new_untitled(id: u64, untitled_number: usize) -> Self {
        Self {
            id,
            title: format!("new {untitled_number}"),
            path: None,
            canonical_path: None,
            content: String::new(),
            is_dirty: false,
            line_ending: LineEnding::platform_default(),
            encoding: TextEncoding::Utf8,
            language: "Plain Text".to_owned(),
            cursor_char_index: 0,
            selection_char_range: None,
            revision: 0,
            undo: UndoHistory::default(),
            disk_fingerprint: None,
            externally_modified: false,
            bookmarks: BTreeSet::new(),
            force_full_editor: false,
            rope: Rope::new(),
            rope_revision: 0,
            cached_word_count: 0,
        }
    }

    /// Constructs a `Document` restored from `session.json` with a synchronized `Rope` index.
    #[allow(clippy::too_many_arguments)]
    pub fn from_restored(
        id: u64,
        title: String,
        path: Option<PathBuf>,
        content: String,
        is_dirty: bool,
        line_ending: LineEnding,
        encoding: TextEncoding,
        language: String,
        cursor_char_index: usize,
        disk_fingerprint: Option<DiskFingerprint>,
        bookmarks: BTreeSet<usize>,
    ) -> Self {
        let canonical_path = path.as_deref().map(canonicalize_lossy);
        let rope = Rope::from_str(&content);
        let char_len = rope.len_chars();
        let cached_word_count = compute_word_count(&content);
        Self {
            id,
            title,
            path,
            canonical_path,
            content,
            is_dirty,
            line_ending,
            encoding,
            language,
            cursor_char_index: cursor_char_index.min(char_len),
            selection_char_range: None,
            revision: 0,
            undo: UndoHistory::default(),
            disk_fingerprint,
            externally_modified: false,
            bookmarks,
            force_full_editor: false,
            rope,
            rope_revision: 0,
            cached_word_count,
        }
    }

    /// Maximum file size opened directly into the in-memory editor buffer (64 MB).
    pub const MAX_OPEN_FILE_BYTES: u64 = 64 * 1024 * 1024;

    /// Loads a document from disk, rejecting non-regular special files (FIFOs/devices/sockets),
    /// enforcing size bounds, and auto-detecting encoding and line endings.
    pub fn open_from_path(id: u64, path: PathBuf, detected_language: String) -> io::Result<Self> {
        use std::io::Read;

        let meta = fs::metadata(&path)?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Cannot open non-regular file (directory, FIFO/pipe, socket, or device)",
            ));
        }
        if meta.len() > Self::MAX_OPEN_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "File is too large ({} MB; limit is {} MB)",
                    meta.len() / (1024 * 1024),
                    Self::MAX_OPEN_FILE_BYTES / (1024 * 1024)
                ),
            ));
        }

        let file = fs::File::open(&path)?;
        let fd_meta = file.metadata()?;
        if !fd_meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Cannot open non-regular file (directory, FIFO/pipe, socket, or device)",
            ));
        }
        if fd_meta.len() > Self::MAX_OPEN_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "File is too large ({} MB; limit is {} MB)",
                    fd_meta.len() / (1024 * 1024),
                    Self::MAX_OPEN_FILE_BYTES / (1024 * 1024)
                ),
            ));
        }

        let mut bytes = Vec::with_capacity(fd_meta.len().min(Self::MAX_OPEN_FILE_BYTES) as usize);
        file.take(Self::MAX_OPEN_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if (bytes.len() as u64) > Self::MAX_OPEN_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File grew past maximum allowed size while reading",
            ));
        }

        let disk_fingerprint = DiskFingerprint::read(&path);
        let (content, encoding, line_ending) = decode_bytes(&bytes);
        let rope = Rope::from_str(&content);
        let cached_word_count = compute_word_count(&content);
        let canonical_path = Some(canonicalize_lossy(&path));
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());

        Ok(Self {
            id,
            title,
            path: Some(path),
            canonical_path,
            content,
            is_dirty: false,
            line_ending,
            encoding,
            language: detected_language,
            cursor_char_index: 0,
            selection_char_range: None,
            revision: 0,
            undo: UndoHistory::default(),
            disk_fingerprint,
            externally_modified: false,
            bookmarks: BTreeSet::new(),
            force_full_editor: false,
            rope,
            rope_revision: 0,
            cached_word_count,
        })
    }

    /// Synchronizes the internal `ropey::Rope` index and cached word count after `content` changes.
    pub fn sync_rope(&mut self) {
        if self.rope_revision != self.revision || self.rope.len_bytes() != self.content.len() {
            self.rope = Rope::from_str(&self.content);
            self.cached_word_count = compute_word_count(&self.content);
            self.rope_revision = self.revision;
        }
    }

    fn rope_is_current(&self) -> bool {
        self.rope_revision == self.revision && self.rope.len_bytes() == self.content.len()
    }

    /// Fast O(1) line count via the synchronized `Rope` index.
    pub fn line_count(&self) -> usize {
        if self.rope_is_current() {
            self.rope.len_lines().max(1)
        } else {
            self.content.bytes().filter(|&b| b == b'\n').count() + 1
        }
    }

    /// Fast O(1) character count via the synchronized `Rope` index.
    pub fn char_count(&self) -> usize {
        if self.rope_is_current() {
            self.rope.len_chars()
        } else {
            self.content.chars().count()
        }
    }

    /// Fast O(log N) conversion from a 0-based char offset to a UTF-8 byte offset.
    pub fn char_to_byte(&self, char_idx: usize) -> usize {
        if self.rope_is_current() {
            let clamped = char_idx.min(self.rope.len_chars());
            self.rope.char_to_byte(clamped)
        } else {
            char_to_byte_index(&self.content, char_idx)
        }
    }

    /// Fast O(log N) conversion from a 0-based char offset to 1-based `(line, col)`.
    pub fn char_to_line_col(&self, char_idx: usize) -> (usize, usize) {
        if self.rope_is_current() {
            let clamped = char_idx.min(self.rope.len_chars());
            let line_0 = self.rope.char_to_line(clamped);
            let line_start = self.rope.line_to_char(line_0);
            (line_0 + 1, clamped.saturating_sub(line_start) + 1)
        } else {
            char_index_to_line_col(&self.content, char_idx)
        }
    }

    /// Fast O(log N) conversion from a 1-based line number to its starting 0-based char offset.
    pub fn line_to_char(&self, line_1based: usize) -> usize {
        if self.rope_is_current() {
            let line_0 = line_1based
                .saturating_sub(1)
                .min(self.rope.len_lines().saturating_sub(1));
            self.rope.line_to_char(line_0)
        } else {
            line_to_char_index(&self.content, line_1based)
        }
    }

    /// Fast O(log N) retrieval of a 0-based line without its trailing newline.
    pub fn rope_line(&self, line_0based: usize) -> Option<String> {
        if self.rope_is_current() {
            if line_0based >= self.rope.len_lines() {
                return None;
            }
            let slice = self.rope.line(line_0based);
            let mut s = slice.to_string();
            if s.ends_with('\n') {
                s.pop();
            }
            if s.ends_with('\r') {
                s.pop();
            }
            Some(s)
        } else {
            self.content
                .split('\n')
                .nth(line_0based)
                .map(|l| l.strip_suffix('\r').unwrap_or(l).to_owned())
        }
    }

    /// Atomically saves the document to its current path (or a new path for Save As),
    /// preserving valid symlink targets while preventing partial writes on crash.
    pub fn save_to_path(&mut self, path: &Path) -> io::Result<()> {
        let bytes = encode_text(&self.content, self.encoding, self.line_ending);
        crate::fs_util::atomic_write_document_preserving_symlink(path, &bytes)?;
        self.path = Some(path.to_path_buf());
        self.canonical_path = Some(canonicalize_lossy(path));
        if let Some(name) = path.file_name() {
            self.title = name.to_string_lossy().into_owned();
        }
        self.is_dirty = false;
        self.disk_fingerprint = DiskFingerprint::read(path);
        self.externally_modified = false;
        Ok(())
    }

    /// Reloads the document from its on-disk path, pushing an undo snapshot so reloading is reversible.
    pub fn reload_from_disk(&mut self) -> io::Result<()> {
        let Some(path) = self.path.clone() else {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Document is not backed by a file on disk",
            ));
        };
        let fresh = Self::open_from_path(self.id, path, self.language.clone())?;
        self.undo
            .push_snapshot(self.content.clone(), self.cursor_char_index);
        self.content = fresh.content;
        self.encoding = fresh.encoding;
        self.line_ending = fresh.line_ending;
        self.disk_fingerprint = fresh.disk_fingerprint;
        self.is_dirty = false;
        self.externally_modified = false;
        self.selection_char_range = None;
        self.revision = self.revision.wrapping_add(1);
        self.sync_rope();
        self.cursor_char_index = self.cursor_char_index.min(self.char_count());
        let max_line = self.line_count();
        self.bookmarks.retain(|&l| l >= 1 && l <= max_line);
        Ok(())
    }

    /// Checks whether the backing file on disk changed since the document was last opened or saved.
    pub fn check_external_modification(&mut self) -> bool {
        let (Some(path), Some(saved_fp)) = (&self.path, self.disk_fingerprint) else {
            return false;
        };
        if let Some(current_fp) = DiskFingerprint::read(path) {
            if current_fp != saved_fp {
                self.externally_modified = true;
                return true;
            }
        }
        false
    }

    /// Records the current state in undo history and applies a programmatic content replacement.
    pub fn apply_edit(&mut self, new_content: String, new_cursor: Option<usize>) {
        if new_content == self.content {
            return;
        }
        self.undo
            .push_snapshot(self.content.clone(), self.cursor_char_index);
        self.content = new_content;
        self.is_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.sync_rope();
        let total_chars = self.char_count();
        if let Some(c) = new_cursor {
            self.cursor_char_index = c.min(total_chars);
        } else {
            self.cursor_char_index = self.cursor_char_index.min(total_chars);
        }
        let max_line = self.line_count();
        self.bookmarks.retain(|&l| l >= 1 && l <= max_line);
    }

    /// Undoes the most recent edit, returning the restored caret position.
    pub fn perform_undo(&mut self) -> Option<usize> {
        let caret = self
            .undo
            .undo(&mut self.content, &mut self.cursor_char_index)?;
        self.selection_char_range = None;
        self.is_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.sync_rope();
        let max_line = self.line_count();
        self.bookmarks.retain(|&l| l >= 1 && l <= max_line);
        Some(caret)
    }

    /// Redoes the most recently undone edit, returning the restored caret position.
    pub fn perform_redo(&mut self) -> Option<usize> {
        let caret = self
            .undo
            .redo(&mut self.content, &mut self.cursor_char_index)?;
        self.selection_char_range = None;
        self.is_dirty = true;
        self.revision = self.revision.wrapping_add(1);
        self.sync_rope();
        let max_line = self.line_count();
        self.bookmarks.retain(|&l| l >= 1 && l <= max_line);
        Some(caret)
    }

    /// Toggles a classic Notepad++ bookmark on a 1-based line number. Returns `true` if now bookmarked.
    pub fn toggle_bookmark(&mut self, line_1based: usize) -> bool {
        let line = line_1based.clamp(1, self.line_count());
        if self.bookmarks.contains(&line) {
            self.bookmarks.remove(&line);
            false
        } else {
            self.bookmarks.insert(line);
            true
        }
    }

    /// Returns the next bookmarked 1-based line after `current_line`, wrapping to the first bookmark.
    pub fn next_bookmark(&self, current_line: usize) -> Option<usize> {
        self.bookmarks
            .range((current_line.saturating_add(1))..)
            .next()
            .copied()
            .or_else(|| self.bookmarks.iter().next().copied())
    }

    /// Returns the previous bookmarked 1-based line before `current_line`, wrapping to the last bookmark.
    pub fn prev_bookmark(&self, current_line: usize) -> Option<usize> {
        if current_line > 1 {
            if let Some(&prev) = self.bookmarks.range(..current_line).next_back() {
                return Some(prev);
            }
        }
        self.bookmarks.iter().next_back().copied()
    }

    /// Collects all bookmarked lines joined with `\n` (for "Copy Bookmarked Lines").
    pub fn bookmarked_lines_text(&self) -> Option<String> {
        if self.bookmarks.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for (idx, line) in self.content.split('\n').enumerate() {
            if self.bookmarks.contains(&(idx + 1)) {
                out.push(line);
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out.join("\n"))
        }
    }

    /// Deletes all bookmarked lines (undoable via `apply_edit`) and clears bookmarks.
    /// Returns the number of lines deleted.
    pub fn delete_bookmarked_lines(&mut self) -> usize {
        if self.bookmarks.is_empty() {
            return 0;
        }
        let mut removed = 0usize;
        let kept: Vec<&str> = self
            .content
            .split('\n')
            .enumerate()
            .filter_map(|(idx, line)| {
                if self.bookmarks.contains(&(idx + 1)) {
                    removed += 1;
                    None
                } else {
                    Some(line)
                }
            })
            .collect();
        if removed == 0 {
            return 0;
        }
        let updated = kept.join("\n");
        self.bookmarks.clear();
        self.apply_edit(updated, None);
        removed
    }

    pub fn clear_bookmarks(&mut self) {
        self.bookmarks.clear();
    }

    /// Whether this tab should be backed up to the session directory.
    /// Like Notepad++, unsaved scratchpads with text and dirty disk files are backed up.
    pub fn needs_backup(&self) -> bool {
        self.is_dirty || (self.path.is_none() && !self.content.is_empty())
    }

    /// Computes live stats for the status bar using the O(1)/O(log N) Rope & cached word count.
    pub fn stats(&self) -> DocumentStats {
        let char_count = self.char_count();
        let line_count = self.line_count();
        let word_count = if self.rope_is_current() {
            self.cached_word_count
        } else {
            compute_word_count(&self.content)
        };
        let (cursor_line, cursor_col) = self.char_to_line_col(self.cursor_char_index);

        let (selected_chars, selected_lines) = match self.selection_char_range {
            Some((start, end)) if end > start => {
                if self.rope_is_current() {
                    let s = start.min(char_count);
                    let e = end.min(char_count);
                    let start_line = self.rope.char_to_line(s);
                    let end_line = self.rope.char_to_line(e);
                    (e.saturating_sub(s), end_line.saturating_sub(start_line) + 1)
                } else {
                    let b_start = char_to_byte_index(&self.content, start);
                    let b_end = char_to_byte_index(&self.content, end);
                    let slice = &self.content[b_start..b_end];
                    let lines = slice.bytes().filter(|&b| b == b'\n').count() + 1;
                    (end - start, lines)
                }
            }
            _ => (0, 0),
        };

        // Compute byte length matching the active line-ending convention.
        let extra_cr = if self.line_ending == LineEnding::CrLf {
            line_count.saturating_sub(1)
        } else {
            0
        };

        DocumentStats {
            byte_length: self.content.len() + extra_cr,
            char_count,
            line_count,
            word_count,
            cursor_line,
            cursor_col,
            selected_chars,
            selected_lines,
        }
    }
}

/// Indents either a single caret position or every line spanned by `(start_char, end_char)`
/// using either `tab_width` spaces (`insert_spaces = true`) or a hard `\t` (`insert_spaces = false`).
pub fn indent_text(
    text: &str,
    range: (usize, usize),
    tab_width: usize,
    insert_spaces: bool,
) -> (String, (usize, usize)) {
    let indent = if insert_spaces {
        " ".repeat(tab_width.clamp(1, 16))
    } else {
        "\t".to_owned()
    };
    let indent_chars = indent.chars().count();
    let (start_char, end_char) = (range.0.min(range.1), range.0.max(range.1));

    if start_char == end_char {
        let b_pos = char_to_byte_index(text, start_char);
        let mut out = String::with_capacity(text.len() + indent.len());
        out.push_str(&text[..b_pos]);
        out.push_str(&indent);
        out.push_str(&text[b_pos..]);
        let new_pos = start_char + indent_chars;
        return (out, (new_pos, new_pos));
    }

    let b_start = char_to_byte_index(text, start_char);
    let b_end = char_to_byte_index(text, end_char);
    let block_start = text[..b_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    // If selection ends exactly at start of a new line, don't indent that trailing untouched line.
    let effective_end = if b_end > block_start && text.as_bytes().get(b_end - 1) == Some(&b'\n') {
        b_end - 1
    } else {
        b_end
    };
    let block_end = text[effective_end..]
        .find('\n')
        .map(|i| effective_end + i)
        .unwrap_or(text.len());

    let block = &text[block_start..block_end];
    let mut new_block = String::with_capacity(block.len() + 64);
    let mut lines_indented = 0usize;
    for (idx, line) in block.split('\n').enumerate() {
        if idx > 0 {
            new_block.push('\n');
        }
        new_block.push_str(&indent);
        new_block.push_str(line);
        lines_indented += 1;
    }

    let mut out = String::with_capacity(text.len() + lines_indented * indent.len());
    out.push_str(&text[..block_start]);
    out.push_str(&new_block);
    out.push_str(&text[block_end..]);

    let new_start = start_char + indent_chars;
    let new_end = end_char + lines_indented * indent_chars;
    (out, (new_start, new_end))
}

/// Unindents every line touched by `(start_char, end_char)` by up to `tab_width` spaces or one `\t`.
pub fn unindent_text(
    text: &str,
    range: (usize, usize),
    tab_width: usize,
) -> (String, (usize, usize)) {
    let (start_char, end_char) = (range.0.min(range.1), range.0.max(range.1));
    let b_start = char_to_byte_index(text, start_char);
    let b_end = char_to_byte_index(text, end_char);
    let block_start = text[..b_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let effective_end = if b_end > block_start && text.as_bytes().get(b_end - 1) == Some(&b'\n') {
        b_end - 1
    } else {
        b_end
    };
    let block_end = text[effective_end..]
        .find('\n')
        .map(|i| effective_end + i)
        .unwrap_or(text.len());

    let block = &text[block_start..block_end];
    let mut new_block = String::with_capacity(block.len());
    let mut first_line_removed = 0usize;
    let mut total_removed = 0usize;

    for (idx, line) in block.split('\n').enumerate() {
        if idx > 0 {
            new_block.push('\n');
        }
        let remove = if line.starts_with('\t') {
            1
        } else {
            line.bytes()
                .take(tab_width.clamp(1, 16))
                .take_while(|&b| b == b' ')
                .count()
        };
        if idx == 0 {
            first_line_removed = remove;
        }
        total_removed += remove;
        new_block.push_str(&line[remove..]);
    }

    if total_removed == 0 {
        return (text.to_owned(), (start_char, end_char));
    }

    let mut out = String::with_capacity(text.len().saturating_sub(total_removed));
    out.push_str(&text[..block_start]);
    out.push_str(&new_block);
    out.push_str(&text[block_end..]);

    let first_line_start_char = byte_to_char_index(text, block_start);
    let new_start = start_char
        .saturating_sub(first_line_removed)
        .max(first_line_start_char);
    let new_end = if start_char == end_char {
        new_start
    } else {
        end_char.saturating_sub(total_removed).max(new_start)
    };
    (out, (new_start, new_end))
}

/// Inserts a newline at `range` preserving the current line's leading indentation,
/// adding one extra indent level when the trimmed prefix ends with `{`, `[`, `(`, or `:`.
pub fn auto_indent_newline(
    text: &str,
    range: (usize, usize),
    tab_width: usize,
    insert_spaces: bool,
) -> (String, usize) {
    let (start_char, end_char) = (range.0.min(range.1), range.0.max(range.1));
    let b_start = char_to_byte_index(text, start_char);
    let b_end = char_to_byte_index(text, end_char);

    let line_start = text[..b_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_prefix = &text[line_start..b_start];
    let leading_ws: String = line_prefix
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect();

    let extra_indent = if matches!(
        line_prefix.trim_end().chars().last(),
        Some('{' | '[' | '(' | ':')
    ) {
        if insert_spaces {
            " ".repeat(tab_width.clamp(1, 16))
        } else {
            "\t".to_owned()
        }
    } else {
        String::new()
    };

    let inserted = format!("\n{leading_ws}{extra_indent}");
    let mut out = String::with_capacity(text.len() + inserted.len());
    out.push_str(&text[..b_start]);
    out.push_str(&inserted);
    out.push_str(&text[b_end..]);

    let new_caret = start_char + inserted.chars().count();
    (out, new_caret)
}

fn line_block_byte_bounds(text: &str, range: (usize, usize)) -> (usize, usize, usize, usize) {
    let (start_char, end_char) = (range.0.min(range.1), range.0.max(range.1));
    let b_start = char_to_byte_index(text, start_char);
    let b_end = char_to_byte_index(text, end_char);
    let block_start = text[..b_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let effective_end = if b_end > block_start && text.as_bytes().get(b_end - 1) == Some(&b'\n') {
        b_end - 1
    } else {
        b_end
    };
    let block_end = text[effective_end..]
        .find('\n')
        .map(|i| effective_end + i)
        .unwrap_or(text.len());
    (start_char, end_char, block_start, block_end)
}

/// Moves the active line (or every line spanned by `range`) one line upward,
/// returning the updated text and shifted `(start_char, end_char)` selection/caret range.
pub fn move_lines_up(text: &str, range: (usize, usize)) -> (String, (usize, usize)) {
    let (start_char, end_char, block_start, block_end) = line_block_byte_bounds(text, range);
    if block_start == 0 {
        return (text.to_owned(), (start_char, end_char));
    }

    let prev_line_end = block_start - 1;
    let prev_line_start = text[..prev_line_end]
        .rfind('\n')
        .map(|i| i + 1)
        .unwrap_or(0);
    let prev_line = &text[prev_line_start..prev_line_end];
    let block = &text[block_start..block_end];

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..prev_line_start]);
    out.push_str(block);
    out.push('\n');
    out.push_str(prev_line);
    out.push_str(&text[block_end..]);

    let delta_chars = prev_line.chars().count() + 1;
    (
        out,
        (
            start_char.saturating_sub(delta_chars),
            end_char.saturating_sub(delta_chars),
        ),
    )
}

/// Moves the active line (or every line spanned by `range`) one line downward,
/// returning the updated text and shifted `(start_char, end_char)` selection/caret range.
pub fn move_lines_down(text: &str, range: (usize, usize)) -> (String, (usize, usize)) {
    let (start_char, end_char, block_start, block_end) = line_block_byte_bounds(text, range);
    if block_end >= text.len() {
        return (text.to_owned(), (start_char, end_char));
    }

    let next_line_start = block_end + 1;
    let next_line_end = text[next_line_start..]
        .find('\n')
        .map(|i| next_line_start + i)
        .unwrap_or(text.len());
    let next_line = &text[next_line_start..next_line_end];
    let block = &text[block_start..block_end];

    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..block_start]);
    out.push_str(next_line);
    out.push('\n');
    out.push_str(block);
    out.push_str(&text[next_line_end..]);

    let delta_chars = next_line.chars().count() + 1;
    (out, (start_char + delta_chars, end_char + delta_chars))
}

/// Maps a `syntect` language name to its single-line comment prefix.
pub fn line_comment_prefix(language: &str) -> Option<&'static str> {
    let lower = language.trim().to_ascii_lowercase();
    if lower.is_empty() || lower == "plain text" || lower.starts_with("markdown") {
        return None;
    }
    if lower.contains("html") || lower.contains("xml") || lower.contains("svg") {
        return None;
    }
    if lower.starts_with("rust")
        || lower == "c"
        || lower.starts_with("c++")
        || lower.starts_with("c#")
        || lower.starts_with("java")
        || lower.starts_with("javascript")
        || lower.starts_with("typescript")
        || lower.starts_with("go")
        || lower.starts_with("swift")
        || lower.starts_with("kotlin")
        || lower.starts_with("scala")
        || lower.starts_with("dart")
        || lower.starts_with("php")
        || lower.starts_with("objective-c")
        || lower.starts_with("groovy")
        || lower.starts_with("zig")
        || lower.starts_with("scss")
        || lower.starts_with("less")
        || lower == "d"
        || lower == "json"
    {
        return Some("//");
    }
    if lower.starts_with("python")
        || lower.starts_with("ruby")
        || lower.starts_with("shell")
        || lower.starts_with("bash")
        || lower.starts_with("sh")
        || lower.starts_with("yaml")
        || lower.starts_with("toml")
        || lower.starts_with("perl")
        || lower == "r"
        || lower.starts_with("dockerfile")
        || lower.starts_with("makefile")
        || lower.starts_with("ini")
        || lower.starts_with("properties")
        || lower.starts_with("powershell")
        || lower.starts_with("cmake")
        || lower.starts_with("elixir")
        || lower.starts_with("nix")
        || lower.starts_with("gitignore")
    {
        return Some("#");
    }
    if lower.starts_with("sql")
        || lower.starts_with("lua")
        || lower.starts_with("haskell")
        || lower.starts_with("ada")
        || lower.starts_with("elm")
        || lower.starts_with("vhdl")
    {
        return Some("--");
    }
    if lower.starts_with("lisp")
        || lower.starts_with("clojure")
        || lower.starts_with("scheme")
        || lower.starts_with("assembly")
        || lower.starts_with("nasm")
    {
        return Some(";");
    }
    if lower.starts_with("tex")
        || lower.starts_with("latex")
        || lower.starts_with("erlang")
        || lower.starts_with("matlab")
    {
        return Some("%");
    }
    None
}

/// Toggles single-line comments on every line spanned by `range` for the active syntax language.
/// If every non-blank line already starts with the comment prefix (after indentation), uncomments;
/// otherwise comments at the minimum common indentation column.
pub fn toggle_line_comment(
    text: &str,
    range: (usize, usize),
    language: &str,
) -> (String, (usize, usize)) {
    let (start_char, end_char, block_start, block_end) = line_block_byte_bounds(text, range);
    let Some(prefix) = line_comment_prefix(language) else {
        return (text.to_owned(), (start_char, end_char));
    };

    let block = &text[block_start..block_end];
    let lines: Vec<&str> = block.split('\n').collect();
    let non_empty: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| !l.trim().is_empty())
        .collect();

    let uncomment = !non_empty.is_empty()
        && non_empty
            .iter()
            .all(|l| l.trim_start_matches([' ', '\t']).starts_with(prefix));

    let prefix_chars = prefix.chars().count();
    let mut new_block = String::with_capacity(block.len() + lines.len() * (prefix.len() + 1));
    let mut first_line_delta: isize = 0;
    let mut total_delta: isize = 0;

    if uncomment {
        for (idx, line) in lines.iter().enumerate() {
            if idx > 0 {
                new_block.push('\n');
            }
            if line.trim().is_empty() {
                new_block.push_str(line);
                continue;
            }
            let ws_bytes = line
                .bytes()
                .take_while(|&b| b == b' ' || b == b'\t')
                .count();
            let rest = &line[ws_bytes..];
            if let Some(after_prefix) = rest.strip_prefix(prefix) {
                let (stripped, removed_chars) =
                    if let Some(after_space) = after_prefix.strip_prefix(' ') {
                        (after_space, prefix_chars + 1)
                    } else {
                        (after_prefix, prefix_chars)
                    };
                new_block.push_str(&line[..ws_bytes]);
                new_block.push_str(stripped);
                let delta = -(removed_chars as isize);
                if idx == 0 {
                    first_line_delta = delta;
                }
                total_delta += delta;
            } else {
                new_block.push_str(line);
            }
        }
    } else {
        let min_indent = non_empty
            .iter()
            .map(|l| l.bytes().take_while(|&b| b == b' ' || b == b'\t').count())
            .min()
            .unwrap_or(0);
        let all_blank = non_empty.is_empty();

        for (idx, line) in lines.iter().enumerate() {
            if idx > 0 {
                new_block.push('\n');
            }
            if !all_blank && line.trim().is_empty() {
                new_block.push_str(line);
                continue;
            }
            let split_at = if all_blank {
                0
            } else {
                min_indent.min(line.len())
            };
            new_block.push_str(&line[..split_at]);
            new_block.push_str(prefix);
            new_block.push(' ');
            new_block.push_str(&line[split_at..]);
            let delta = (prefix_chars + 1) as isize;
            if idx == 0 {
                first_line_delta = delta;
            }
            total_delta += delta;
        }
    }

    let mut out = String::with_capacity(
        (text.len() as isize + total_delta).max(0) as usize + lines.len() * 2,
    );
    out.push_str(&text[..block_start]);
    out.push_str(&new_block);
    out.push_str(&text[block_end..]);

    let first_line_start_char = byte_to_char_index(text, block_start);
    let new_start =
        (start_char as isize + first_line_delta).max(first_line_start_char as isize) as usize;
    let new_end = if start_char == end_char {
        new_start
    } else {
        (end_char as isize + total_delta).max(new_start as isize) as usize
    };
    (out, (new_start, new_end))
}

/// Finds the byte offsets `(open_byte, close_byte)` of a matching bracket pair (`()`, `[]`, `{}`)
/// adjacent to `cursor_char` (checking the character right before or right at the cursor).
pub fn find_matching_bracket(text: &str, cursor_char: usize) -> Option<(usize, usize)> {
    let cursor_byte = char_to_byte_index(text, cursor_char);
    find_matching_bracket_at_byte(text, cursor_byte)
}

/// Same as [`find_matching_bracket`], taking a precomputed UTF-8 byte offset (`Document::char_to_byte`)
/// to avoid O(N) character scanning on every frame.
pub fn find_matching_bracket_at_byte(text: &str, cursor_byte: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let cursor_byte = cursor_byte.min(bytes.len());

    // Prefer checking the bracket right before the cursor (just typed), then at the cursor.
    let candidates = [cursor_byte.checked_sub(1), Some(cursor_byte)];
    for pos in candidates.into_iter().flatten() {
        let Some(&ch) = bytes.get(pos) else {
            continue;
        };
        match ch {
            b'(' | b'[' | b'{' => {
                let target = match ch {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                };
                if let Some(match_pos) = scan_bracket_forward(bytes, pos, ch, target) {
                    return Some((pos, match_pos));
                }
            }
            b')' | b']' | b'}' => {
                let target = match ch {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if let Some(match_pos) = scan_bracket_backward(bytes, pos, target, ch) {
                    return Some((match_pos, pos));
                }
            }
            _ => {}
        }
    }
    None
}

fn scan_bracket_forward(bytes: &[u8], start: usize, open: u8, close: u8) -> Option<usize> {
    let limit = (start + MAX_BRACKET_SCAN_BYTES).min(bytes.len());
    let mut depth = 0usize;
    for (idx, &b) in bytes.iter().enumerate().take(limit).skip(start) {
        if b == open {
            depth += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

fn scan_bracket_backward(bytes: &[u8], start: usize, open: u8, close: u8) -> Option<usize> {
    let min_idx = start.saturating_sub(MAX_BRACKET_SCAN_BYTES);
    let mut depth = 0usize;
    for idx in (min_idx..=start).rev() {
        let b = bytes[idx];
        if b == close {
            depth += 1;
        } else if b == open {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

/// Decodes raw file bytes into normalized LF text, returning detected encoding and line ending.
pub fn decode_bytes(bytes: &[u8]) -> (String, TextEncoding, LineEnding) {
    let (raw_text, encoding) = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        (
            String::from_utf8_lossy(rest).into_owned(),
            TextEncoding::Utf8Bom,
        )
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, _) = UTF_16LE.decode(rest);
        (cow.into_owned(), TextEncoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, _) = UTF_16BE.decode(rest);
        (cow.into_owned(), TextEncoding::Utf16Be)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_owned(), TextEncoding::Utf8)
    } else {
        let (cow, _, _) = WINDOWS_1252.decode(bytes);
        (cow.into_owned(), TextEncoding::Windows1252)
    };

    let line_ending = detect_line_ending(&raw_text);
    let normalized = normalize_line_endings(&raw_text);
    (normalized, encoding, line_ending)
}

/// Detects the dominant line-ending convention in raw text.
pub fn detect_line_ending(raw: &str) -> LineEnding {
    let mut crlf = 0usize;
    let mut lf = 0usize;
    let mut cr = 0usize;

    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    crlf += 1;
                    i += 2;
                    continue;
                } else {
                    cr += 1;
                }
            }
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }

    if crlf == 0 && lf == 0 && cr == 0 {
        LineEnding::platform_default()
    } else if crlf >= lf && crlf >= cr {
        LineEnding::CrLf
    } else if lf >= cr {
        LineEnding::Lf
    } else {
        LineEnding::Cr
    }
}

/// Normalizes CRLF and CR line endings to LF (`\n`).
pub fn normalize_line_endings(raw: &str) -> String {
    if !raw.contains('\r') {
        return raw.to_owned();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Encodes normalized LF text to raw bytes with the requested encoding and line-ending style.
pub fn encode_text(text: &str, encoding: TextEncoding, line_ending: LineEnding) -> Vec<u8> {
    let converted = match line_ending {
        LineEnding::Lf => text.to_owned(),
        LineEnding::CrLf => text.replace('\n', "\r\n"),
        LineEnding::Cr => text.replace('\n', "\r"),
    };

    match encoding {
        TextEncoding::Utf8 => converted.into_bytes(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(3 + converted.len());
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(converted.as_bytes());
            out
        }
        TextEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(2 + converted.len() * 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for unit in converted.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(2 + converted.len() * 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for unit in converted.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
        TextEncoding::Windows1252 => {
            let (cow, _, _) = WINDOWS_1252.encode(&converted);
            cow.into_owned()
        }
    }
}

/// Converts a 0-based character index to 1-based `(line, column)`.
pub fn char_index_to_line_col(text: &str, char_idx: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;

    for (i, ch) in text.chars().enumerate() {
        if i >= char_idx {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Returns the 0-based character index of the start of a 1-based line number.
pub fn line_to_char_index(text: &str, target_line_1based: usize) -> usize {
    if target_line_1based <= 1 {
        return 0;
    }
    let mut current_line = 1usize;
    for (i, ch) in text.chars().enumerate() {
        if ch == '\n' {
            current_line += 1;
            if current_line == target_line_1based {
                return i + 1;
            }
        }
    }
    text.chars().count()
}

/// Converts a 0-based character index into a UTF-8 byte offset in `text`.
pub fn char_to_byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map(|(byte_idx, _)| byte_idx)
        .unwrap_or(text.len())
}

/// Converts a UTF-8 byte offset into a 0-based character index in `text`.
pub fn byte_to_char_index(text: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(text.len());
    text[..clamped].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn round_trip_encodings_and_line_endings() {
        let sample = "Hello, NotepadRS!\nLine 2: café\nLine 3";

        for encoding in TextEncoding::all() {
            for le in LineEnding::all() {
                let bytes = encode_text(sample, *encoding, *le);
                let (decoded, detected_enc, detected_le) = decode_bytes(&bytes);
                assert_eq!(decoded, sample, "failed for {encoding:?} / {le:?}");
                assert_eq!(detected_le, *le, "line ending mismatch for {encoding:?}");
                if *encoding != TextEncoding::Windows1252 {
                    assert_eq!(detected_enc, *encoding);
                } else {
                    assert_eq!(detected_enc, TextEncoding::Windows1252);
                }
            }
        }
    }

    #[test]
    fn line_and_col_calculations() {
        let text = "abc\ndef\nghi";
        assert_eq!(char_index_to_line_col(text, 0), (1, 1));
        assert_eq!(char_index_to_line_col(text, 3), (1, 4));
        assert_eq!(char_index_to_line_col(text, 4), (2, 1));
        assert_eq!(char_index_to_line_col(text, 9), (3, 2));

        assert_eq!(line_to_char_index(text, 1), 0);
        assert_eq!(line_to_char_index(text, 2), 4);
        assert_eq!(line_to_char_index(text, 3), 8);
        assert_eq!(line_to_char_index(text, 99), 11);
    }

    #[test]
    fn document_stats_with_selection() {
        let mut doc = Document::new_untitled(1, 1);
        doc.content = "hello world\nsecond line".to_owned();
        doc.line_ending = LineEnding::CrLf;
        doc.cursor_char_index = 14;
        doc.selection_char_range = Some((6, 18));

        let stats = doc.stats();
        assert_eq!(stats.line_count, 2);
        assert_eq!(stats.word_count, 4);
        assert_eq!(stats.cursor_line, 2);
        assert_eq!(stats.cursor_col, 3);
        assert_eq!(stats.selected_chars, 12);
        assert_eq!(stats.selected_lines, 2);
        assert_eq!(stats.byte_length, doc.content.len() + 1);
    }

    #[test]
    fn undo_and_redo_work_across_edits() {
        let mut doc = Document::new_untitled(1, 1);
        doc.content = "initial".to_owned();
        doc.apply_edit("second".to_owned(), Some(6));
        doc.apply_edit("third".to_owned(), Some(5));
        assert!(doc.undo.can_undo());

        assert_eq!(doc.perform_undo(), Some(6));
        assert_eq!(doc.content, "second");
        assert!(doc.undo.can_redo());

        assert_eq!(doc.perform_undo(), Some(0));
        assert_eq!(doc.content, "initial");

        assert_eq!(doc.perform_redo(), Some(6));
        assert_eq!(doc.content, "second");
    }

    #[test]
    fn block_indent_unindent_and_auto_indent() {
        let src = "line1\nline2\nline3";
        let (indented, range) = indent_text(src, (0, 11), 4, true);
        assert_eq!(indented, "    line1\n    line2\nline3");
        let (unindented, _) = unindent_text(&indented, range, 4);
        assert_eq!(unindented, src);

        // Hard-tab mode
        let (tab_indented, tab_range) = indent_text(src, (0, 11), 4, false);
        assert_eq!(tab_indented, "\tline1\n\tline2\nline3");
        let (tab_unindented, _) = unindent_text(&tab_indented, tab_range, 4);
        assert_eq!(tab_unindented, src);

        let fn_line = "    fn main() {";
        let (after_enter, caret) =
            auto_indent_newline(fn_line, (fn_line.len(), fn_line.len()), 4, true);
        assert_eq!(after_enter, "    fn main() {\n        ");
        assert_eq!(caret, after_enter.len());

        let (tab_enter, _) = auto_indent_newline("\tfn f() {", (9, 9), 4, false);
        assert_eq!(tab_enter, "\tfn f() {\n\t\t");
    }

    #[test]
    fn bookmarks_and_rope_indexing_work() {
        let mut doc = Document::new_untitled(1, 1);
        doc.apply_edit("alpha\nbeta\ngamma\ndelta\nepsilon".to_owned(), Some(0));
        assert_eq!(doc.line_count(), 5);
        assert_eq!(doc.line_to_char(3), 11);
        assert_eq!(doc.char_to_line_col(13), (3, 3));

        assert!(doc.toggle_bookmark(2));
        assert!(doc.toggle_bookmark(4));
        assert_eq!(doc.next_bookmark(1), Some(2));
        assert_eq!(doc.next_bookmark(2), Some(4));
        assert_eq!(doc.next_bookmark(4), Some(2)); // wraps around
        assert_eq!(doc.prev_bookmark(2), Some(4)); // wraps backward
        assert_eq!(doc.prev_bookmark(4), Some(2));

        assert_eq!(doc.bookmarked_lines_text().as_deref(), Some("beta\ndelta"));
        assert_eq!(doc.delete_bookmarked_lines(), 2);
        assert_eq!(doc.content, "alpha\ngamma\nepsilon");
        assert!(doc.bookmarks.is_empty());

        // Undo restores deleted bookmarked lines!
        doc.perform_undo();
        assert_eq!(doc.content, "alpha\nbeta\ngamma\ndelta\nepsilon");
    }

    #[test]
    fn bracket_matcher_handles_nested_and_unmatched() {
        let code = "fn foo(a: [i32; 2]) { bar((1 + 2)); }";
        // Outer `bar(...)`: `(` at 25, `)` at 33 (cursor at 34 right after closing `)`)
        assert_eq!(find_matching_bracket(code, 34), Some((25, 33)));
        // Inner `(1 + 2)`: `(` at 26 (cursor right after at 27), `)` at 32 (cursor right after at 33)
        assert_eq!(find_matching_bracket(code, 27), Some((26, 32)));
        assert_eq!(find_matching_bracket(code, 33), Some((26, 32)));
        // Cursor at opening `{` at index 20
        assert_eq!(find_matching_bracket(code, 20), Some((20, 36)));
        // Unmatched bracket
        assert_eq!(find_matching_bracket("((unclosed", 0), None);
    }

    #[test]
    fn detects_external_file_modification_and_reloads() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("note.txt");
        fs::write(&file, "v1").unwrap();

        let mut doc = Document::open_from_path(1, file.clone(), "Plain Text".to_owned()).unwrap();
        assert!(!doc.check_external_modification());

        fs::write(&file, "v2_longer_content").unwrap();
        assert!(doc.check_external_modification());
        assert!(doc.externally_modified);

        doc.reload_from_disk().unwrap();
        assert_eq!(doc.content, "v2_longer_content");
        assert!(!doc.externally_modified);
        // Reload is undoable!
        doc.perform_undo();
        assert_eq!(doc.content, "v1");
    }

    #[test]
    fn move_lines_up_and_down_clamps_boundaries_and_moves_blocks() {
        let src = "one\ntwo\nthree\nfour";
        // Moving first line up is a no-op
        let (unchanged, rng) = move_lines_up(src, (1, 1));
        assert_eq!(unchanged, src);
        assert_eq!(rng, (1, 1));

        // Moving last line down is a no-op
        let (unchanged_end, rng_end) = move_lines_down(src, (15, 15));
        assert_eq!(unchanged_end, src);
        assert_eq!(rng_end, (15, 15));

        // Move lines 2..=3 ("two\nthree") up above "one"
        let (moved_up, up_rng) = move_lines_up(src, (4, 12));
        assert_eq!(moved_up, "two\nthree\none\nfour");
        assert_eq!(up_rng, (0, 8));

        // Move them right back down
        let (moved_down, down_rng) = move_lines_down(&moved_up, up_rng);
        assert_eq!(moved_down, src);
        assert_eq!(down_rng, (4, 12));
    }

    #[test]
    fn toggle_line_comment_round_trips_across_languages() {
        let rust_code = "fn main() {\n    let a = 1;\n\n    let b = 2;\n}";
        // Select lines 2..=4 (mixed blank line + indented lines)
        let (commented, rng) = toggle_line_comment(rust_code, (16, 40), "Rust");
        assert_eq!(
            commented,
            "fn main() {\n    // let a = 1;\n\n    // let b = 2;\n}"
        );
        let (uncommented, _) = toggle_line_comment(&commented, rng, "Rust");
        assert_eq!(uncommented, rust_code);

        // Python `#` and SQL `--`
        let (py, py_rng) = toggle_line_comment("x = 1\ny = 2", (0, 10), "Python");
        assert_eq!(py, "# x = 1\n# y = 2");
        let (py_back, _) = toggle_line_comment(&py, py_rng, "Python");
        assert_eq!(py_back, "x = 1\ny = 2");

        let (sql, _) = toggle_line_comment("SELECT 1;", (0, 0), "SQL");
        assert_eq!(sql, "-- SELECT 1;");

        // Plain Text has no single-line prefix -> unchanged
        let (plain, _) = toggle_line_comment("hello", (0, 0), "Plain Text");
        assert_eq!(plain, "hello");
    }

    #[test]
    fn rope_line_handles_utf8_and_bounds() {
        let mut doc = Document::new_untitled(1, 1);
        doc.apply_edit("héllo\n🦀 rust\nlast".to_owned(), Some(0));
        assert_eq!(doc.rope_line(0).as_deref(), Some("héllo"));
        assert_eq!(doc.rope_line(1).as_deref(), Some("🦀 rust"));
        assert_eq!(doc.rope_line(2).as_deref(), Some("last"));
        assert_eq!(doc.rope_line(3), None);
    }

    #[test]
    fn open_from_path_rejects_directories_and_unix_devices_and_save_preserves_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        // Opening a directory must fail cleanly.
        assert!(
            Document::open_from_path(1, dir.path().to_path_buf(), "Plain Text".to_owned()).is_err()
        );

        #[cfg(unix)]
        {
            // Opening a character device like /dev/zero must fail immediately without blocking.
            let dev_zero = PathBuf::from("/dev/zero");
            if dev_zero.exists() {
                let err =
                    Document::open_from_path(2, dev_zero, "Plain Text".to_owned()).unwrap_err();
                assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
            }

            // Saving through a symlink updates the target atomically without clobbering the link.
            let real = dir.path().join("target.txt");
            fs::write(&real, "original").unwrap();
            let link = dir.path().join("linked.txt");
            std::os::unix::fs::symlink(&real, &link).unwrap();

            let mut doc =
                Document::open_from_path(3, link.clone(), "Plain Text".to_owned()).unwrap();
            doc.apply_edit("updated via link".to_owned(), None);
            doc.save_to_path(&link).unwrap();

            assert!(fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink());
            assert_eq!(fs::read_to_string(&real).unwrap(), "updated via link");
        }
    }
}

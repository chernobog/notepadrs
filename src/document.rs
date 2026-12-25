use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1252};
use serde::{Deserialize, Serialize};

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
    pub content: String,
    pub is_dirty: bool,
    pub line_ending: LineEnding,
    pub encoding: TextEncoding,
    pub language: String,
    pub cursor_char_index: usize,
    pub selection_char_range: Option<(usize, usize)>,
}

impl Document {
    /// Creates a fresh unnamed scratchpad tab (`new 1`, `new 2`, ...).
    pub fn new_untitled(id: u64, untitled_number: usize) -> Self {
        Self {
            id,
            title: format!("new {untitled_number}"),
            path: None,
            content: String::new(),
            is_dirty: false,
            line_ending: LineEnding::platform_default(),
            encoding: TextEncoding::Utf8,
            language: "Plain Text".to_owned(),
            cursor_char_index: 0,
            selection_char_range: None,
        }
    }

    /// Maximum file size opened directly into the in-memory editor buffer (64 MB).
    pub const MAX_OPEN_FILE_BYTES: u64 = 64 * 1024 * 1024;

    /// Loads a document from disk, enforcing size bounds and auto-detecting encoding and line endings.
    pub fn open_from_path(id: u64, path: PathBuf, detected_language: String) -> io::Result<Self> {
        use std::io::Read;

        let meta = fs::metadata(&path)?;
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
        let mut bytes = Vec::with_capacity(meta.len().min(Self::MAX_OPEN_FILE_BYTES) as usize);
        file.take(Self::MAX_OPEN_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if (bytes.len() as u64) > Self::MAX_OPEN_FILE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "File grew past maximum allowed size while reading",
            ));
        }

        let (content, encoding, line_ending) = decode_bytes(&bytes);
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());

        Ok(Self {
            id,
            title,
            path: Some(path),
            content,
            is_dirty: false,
            line_ending,
            encoding,
            language: detected_language,
            cursor_char_index: 0,
            selection_char_range: None,
        })
    }

    /// Saves the document to its current path (or a new path for Save As).
    pub fn save_to_path(&mut self, path: &Path) -> io::Result<()> {
        let bytes = encode_text(&self.content, self.encoding, self.line_ending);
        fs::write(path, bytes)?;
        self.path = Some(path.to_path_buf());
        if let Some(name) = path.file_name() {
            self.title = name.to_string_lossy().into_owned();
        }
        self.is_dirty = false;
        Ok(())
    }

    /// Whether this tab should be backed up to the session directory.
    /// Like Notepad++, unsaved scratchpads with text and dirty disk files are backed up.
    pub fn needs_backup(&self) -> bool {
        self.is_dirty || (self.path.is_none() && !self.content.is_empty())
    }

    /// Computes live stats for the status bar.
    pub fn stats(&self) -> DocumentStats {
        let char_count = self.content.chars().count();
        let line_count = self.content.bytes().filter(|&b| b == b'\n').count() + 1;
        let word_count = self.content.split_whitespace().count();
        let (cursor_line, cursor_col) =
            char_index_to_line_col(&self.content, self.cursor_char_index);

        let (selected_chars, selected_lines) = match self.selection_char_range {
            Some((start, end)) if end > start => {
                let b_start = char_to_byte_index(&self.content, start);
                let b_end = char_to_byte_index(&self.content, end);
                let slice = &self.content[b_start..b_end];
                let lines = slice.bytes().filter(|&b| b == b'\n').count() + 1;
                (end - start, lines)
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
                    // Windows-1252 contains non-UTF-8 byte 0xE9 for 'é', so it detects Windows1252.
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
}

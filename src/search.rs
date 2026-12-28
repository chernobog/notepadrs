use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use regex::{Regex, RegexBuilder};
use walkdir::WalkDir;

use crate::document::{byte_to_char_index, decode_bytes, encode_text, Document};
use crate::fs_util::{atomic_write_regular_file, read_regular_file_bounded};

/// Thread-safe progress counters and cancellation flag for background directory scans/replaces.
#[derive(Debug, Default)]
pub struct SearchProgress {
    pub files_scanned: AtomicUsize,
    pub files_matched: AtomicUsize,
    pub hits_or_replacements: AtomicUsize,
    pub cancelled: AtomicBool,
}

impl SearchProgress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// Configuration for Find & Replace operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchOptions {
    pub query: String,
    pub replace_with: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub use_regex: bool,
    pub wrap_around: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            query: String::new(),
            replace_with: String::new(),
            case_sensitive: false,
            whole_word: false,
            use_regex: false,
            wrap_around: true,
        }
    }
}

/// A single match within a document buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub byte_start: usize,
    pub byte_end: usize,
    pub char_start: usize,
    pub char_end: usize,
    pub line: usize,
}

/// Outcome of running a search over a document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchResult {
    pub matches: Vec<SearchMatch>,
    pub error: Option<String>,
}

/// Identifies where a multi-document search hit lives.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SearchTarget {
    OpenTab {
        doc_id: u64,
        title: String,
        path: Option<PathBuf>,
    },
    DiskFile {
        path: PathBuf,
    },
}

impl SearchTarget {
    pub fn display_label(&self) -> String {
        match self {
            Self::OpenTab { title, path, .. } => {
                if let Some(p) = path {
                    format!("{title}  ({})", p.display())
                } else {
                    format!("{title}  (unsaved)")
                }
            }
            Self::DiskFile { path } => path.display().to_string(),
        }
    }
}

/// A single search hit inside either an open tab or a file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSearchHit {
    pub target: SearchTarget,
    pub line: usize,
    pub col: usize,
    pub char_start: usize,
    pub char_end: usize,
    /// Trimmed single-line context around the hit.
    pub line_preview: String,
    /// Byte span `(start, end)` of the matched text within `line_preview`.
    pub preview_match_range: (usize, usize),
}

/// Aggregated results for Find in Open Tabs / Find in Files.
#[derive(Debug, Clone, Default)]
pub struct MultiSearchReport {
    pub query: String,
    pub hits: Vec<FileSearchHit>,
    pub files_searched: usize,
    pub files_matched: usize,
    pub truncated: bool,
    pub cancelled: bool,
    pub error: Option<String>,
}

/// Configuration for recursive Find in Files.
#[derive(Debug, Clone)]
pub struct FindInFilesOptions {
    pub search: SearchOptions,
    pub directory: PathBuf,
    /// Optional comma/semicolon/whitespace separated patterns like `*.rs, *.md`.
    pub file_filter: String,
    pub max_file_size_bytes: u64,
    pub max_hits: usize,
}

impl Default for FindInFilesOptions {
    fn default() -> Self {
        Self {
            search: SearchOptions::default(),
            directory: PathBuf::new(),
            file_filter: String::new(),
            max_file_size_bytes: 2 * 1024 * 1024,
            max_hits: 2000,
        }
    }
}

/// Builds a compiled regex representing the user's search options.
fn build_regex(opts: &SearchOptions) -> Result<Regex, String> {
    let base = if opts.use_regex {
        opts.query.clone()
    } else {
        regex::escape(&opts.query)
    };

    let pattern = if opts.whole_word {
        format!(r"\b(?:{base})\b")
    } else {
        base
    };

    RegexBuilder::new(&pattern)
        .case_insensitive(!opts.case_sensitive)
        .multi_line(true)
        .size_limit(4 * 1024 * 1024)
        .dfa_size_limit(4 * 1024 * 1024)
        .build()
        .map_err(|e| e.to_string())
}

/// Finds all non-overlapping matches in `text` matching `opts`.
pub fn find_all(text: &str, opts: &SearchOptions) -> SearchResult {
    if opts.query.is_empty() {
        return SearchResult::default();
    }

    let re = match build_regex(opts) {
        Ok(re) => re,
        Err(err) => {
            return SearchResult {
                matches: Vec::new(),
                error: Some(err),
            };
        }
    };

    SearchResult {
        matches: find_all_with_regex(text, &re),
        error: None,
    }
}

fn find_all_with_regex(text: &str, re: &Regex) -> Vec<SearchMatch> {
    let mut matches = Vec::new();
    let mut last_byte = 0usize;
    let mut last_char = 0usize;
    let mut last_line = 1usize;

    for m in re.find_iter(text) {
        // Skip zero-length matches (e.g., regex `^` or `.*` edge cases) to avoid infinite loops.
        if m.start() == m.end() {
            continue;
        }

        let prefix = &text[last_byte..m.start()];
        last_char += prefix.chars().count();
        last_line += prefix.bytes().filter(|&b| b == b'\n').count();
        let char_start = last_char;
        let line = last_line;

        let matched_slice = &text[m.start()..m.end()];
        last_char += matched_slice.chars().count();
        last_line += matched_slice.bytes().filter(|&b| b == b'\n').count();
        let char_end = last_char;
        last_byte = m.end();

        matches.push(SearchMatch {
            byte_start: m.start(),
            byte_end: m.end(),
            char_start,
            char_end,
            line,
        });
    }

    matches
}

/// Builds a concise single-line preview snippet for a match and returns `(preview, (match_start, match_end), col_1based)`.
fn build_line_preview(text: &str, m: &SearchMatch) -> (String, (usize, usize), usize) {
    let line_start = text[..m.byte_start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[m.byte_start..]
        .find('\n')
        .map(|i| m.byte_start + i)
        .unwrap_or(text.len());

    let col = text[line_start..m.byte_start].chars().count() + 1;
    let full_line = &text[line_start..line_end];

    let trimmed_start_bytes = full_line.len() - full_line.trim_start().len();
    let effective_start = line_start + trimmed_start_bytes;
    let snippet_source = &text[effective_start..line_end];

    let rel_start = m.byte_start.saturating_sub(effective_start);
    let rel_end = m.byte_end.min(line_end).saturating_sub(effective_start);

    // Cap very long minified lines cleanly around the match.
    const MAX_PREVIEW_CHARS: usize = 160;
    if snippet_source.chars().count() <= MAX_PREVIEW_CHARS {
        return (
            snippet_source.to_owned(),
            (
                rel_start.min(snippet_source.len()),
                rel_end.min(snippet_source.len()),
            ),
            col,
        );
    }

    let match_char_offset = snippet_source[..rel_start.min(snippet_source.len())]
        .chars()
        .count();
    let window_char_start = match_char_offset.saturating_sub(40);
    let win_byte_start = snippet_source
        .char_indices()
        .nth(window_char_start)
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    let win_byte_end = snippet_source[win_byte_start..]
        .char_indices()
        .nth(MAX_PREVIEW_CHARS)
        .map(|(idx, _)| win_byte_start + idx)
        .unwrap_or(snippet_source.len());

    let mut preview = String::new();
    let mut prefix_len = 0usize;
    if win_byte_start > 0 {
        preview.push('…');
        prefix_len = '…'.len_utf8();
    }
    preview.push_str(&snippet_source[win_byte_start..win_byte_end]);
    if win_byte_end < snippet_source.len() {
        preview.push('…');
    }

    let preview_len = preview.len();
    let adj_start = (prefix_len + rel_start.saturating_sub(win_byte_start)).min(preview_len);
    let adj_end = (prefix_len + rel_end.saturating_sub(win_byte_start)).min(preview_len);
    (preview, (adj_start, adj_end), col)
}

/// Searches across all currently open tabs (including unsaved scratchpads).
pub fn search_open_tabs(documents: &[Document], opts: &SearchOptions) -> MultiSearchReport {
    let mut report = MultiSearchReport {
        query: opts.query.clone(),
        ..Default::default()
    };
    if opts.query.is_empty() {
        return report;
    }

    let re = match build_regex(opts) {
        Ok(re) => re,
        Err(err) => {
            report.error = Some(err);
            return report;
        }
    };

    const MAX_TAB_HITS: usize = 5000;

    for doc in documents {
        report.files_searched += 1;
        let matches = find_all_with_regex(&doc.content, &re);
        if matches.is_empty() {
            continue;
        }
        report.files_matched += 1;
        let target = SearchTarget::OpenTab {
            doc_id: doc.id,
            title: doc.title.clone(),
            path: doc.path.clone(),
        };

        for m in matches {
            if report.hits.len() >= MAX_TAB_HITS {
                report.truncated = true;
                return report;
            }
            let (line_preview, preview_match_range, col) = build_line_preview(&doc.content, &m);
            report.hits.push(FileSearchHit {
                target: target.clone(),
                line: m.line,
                col,
                char_start: m.char_start,
                char_end: m.char_end,
                line_preview,
                preview_match_range,
            });
        }
    }

    report
}

/// Recursively searches text files in `opts.directory`, skipping binary files and common build dirs.
pub fn search_in_files(opts: &FindInFilesOptions) -> MultiSearchReport {
    search_in_files_with_progress(opts, &SearchProgress::default())
}

/// Cancellable, progress-reporting recursive file search suitable for background worker threads.
pub fn search_in_files_with_progress(
    opts: &FindInFilesOptions,
    progress: &SearchProgress,
) -> MultiSearchReport {
    let mut report = MultiSearchReport {
        query: opts.search.query.clone(),
        ..Default::default()
    };
    if opts.search.query.is_empty() {
        return report;
    }
    if !opts.directory.is_dir() {
        report.error = Some(format!(
            "Directory does not exist: {}",
            opts.directory.display()
        ));
        return report;
    }

    let re = match build_regex(&opts.search) {
        Ok(re) => re,
        Err(err) => {
            report.error = Some(err);
            return report;
        }
    };

    let patterns = parse_filter_patterns(&opts.file_filter);

    let walker = WalkDir::new(&opts.directory)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !is_ignored_dir(e.path(), e.depth()));

    for entry in walker.flatten() {
        if progress.is_cancelled() {
            report.cancelled = true;
            break;
        }
        if entry.path_is_symlink() || !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !matches_file_filter(path, &patterns) {
            continue;
        }
        let Ok(bytes) = read_regular_file_bounded(path, opts.max_file_size_bytes) else {
            continue;
        };
        if is_likely_binary(&bytes) {
            continue;
        }

        report.files_searched += 1;
        progress.files_scanned.fetch_add(1, Ordering::Relaxed);
        let (text, _, _) = decode_bytes(&bytes);
        let matches = find_all_with_regex(&text, &re);
        if matches.is_empty() {
            continue;
        }

        report.files_matched += 1;
        progress.files_matched.fetch_add(1, Ordering::Relaxed);
        let target = SearchTarget::DiskFile {
            path: path.to_path_buf(),
        };

        for m in matches {
            if report.hits.len() >= opts.max_hits {
                report.truncated = true;
                return report;
            }
            let (line_preview, preview_match_range, col) = build_line_preview(&text, &m);
            report.hits.push(FileSearchHit {
                target: target.clone(),
                line: m.line,
                col,
                char_start: m.char_start,
                char_end: m.char_end,
                line_preview,
                preview_match_range,
            });
            progress
                .hits_or_replacements
                .fetch_add(1, Ordering::Relaxed);
        }
    }

    report
}

/// Summary produced by a dry-run preview or live execution of Replace in Files.
#[derive(Debug, Clone, Default)]
pub struct BulkReplaceReport {
    pub files_scanned: usize,
    pub files_modified: usize,
    pub total_replacements: usize,
    pub modified_paths: Vec<PathBuf>,
    pub write_errors: Vec<String>,
    pub cancelled: bool,
    pub error: Option<String>,
}

/// Recursively replaces matches across regular text files in `opts.directory`.
///
/// Security invariants:
/// - Never follows symlinks (neither during directory traversal nor on read/write).
/// - Skips binary files, ignored build/VCS directories, and files exceeding `max_file_size_bytes`.
/// - Preserves each file's detected `TextEncoding` and `LineEnding`.
/// - Writes atomically via `atomic_write_regular_file` when `dry_run == false`.
pub fn replace_in_files(opts: &FindInFilesOptions, dry_run: bool) -> BulkReplaceReport {
    replace_in_files_with_progress(opts, dry_run, &SearchProgress::default())
}

/// Cancellable, progress-reporting recursive Replace in Files suitable for background workers.
/// Cancellation is checked between files so every already-modified file completes atomically.
pub fn replace_in_files_with_progress(
    opts: &FindInFilesOptions,
    dry_run: bool,
    progress: &SearchProgress,
) -> BulkReplaceReport {
    let mut report = BulkReplaceReport::default();
    if opts.search.query.is_empty() {
        return report;
    }
    if !opts.directory.is_dir() {
        report.error = Some(format!(
            "Directory does not exist: {}",
            opts.directory.display()
        ));
        return report;
    }

    let re = match build_regex(&opts.search) {
        Ok(re) => re,
        Err(err) => {
            report.error = Some(err);
            return report;
        }
    };

    let patterns = parse_filter_patterns(&opts.file_filter);
    let walker = WalkDir::new(&opts.directory)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| !is_ignored_dir(e.path(), e.depth()));

    for entry in walker.flatten() {
        if progress.is_cancelled() {
            report.cancelled = true;
            break;
        }
        if entry.path_is_symlink() || !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if !matches_file_filter(path, &patterns) {
            continue;
        }
        let Ok(bytes) = read_regular_file_bounded(path, opts.max_file_size_bytes) else {
            continue;
        };
        if is_likely_binary_full(&bytes) {
            continue;
        }

        report.files_scanned += 1;
        progress.files_scanned.fetch_add(1, Ordering::Relaxed);
        let (text, encoding, line_ending) = decode_bytes(&bytes);

        if dry_run {
            let count = re.find_iter(&text).filter(|m| m.start() != m.end()).count();
            if count > 0 {
                report.files_modified += 1;
                report.total_replacements += count;
                report.modified_paths.push(path.to_path_buf());
                progress.files_matched.fetch_add(1, Ordering::Relaxed);
                progress
                    .hits_or_replacements
                    .fetch_add(count, Ordering::Relaxed);
            }
            continue;
        }

        let (updated, count) =
            replace_all_with_regex(&text, &re, &opts.search.replace_with, opts.search.use_regex);
        if count == 0 {
            continue;
        }

        let encoded = encode_text(&updated, encoding, line_ending);
        match atomic_write_regular_file(path, &encoded) {
            Ok(()) => {
                report.files_modified += 1;
                report.total_replacements += count;
                report.modified_paths.push(path.to_path_buf());
                progress.files_matched.fetch_add(1, Ordering::Relaxed);
                progress
                    .hits_or_replacements
                    .fetch_add(count, Ordering::Relaxed);
            }
            Err(e) => {
                report.write_errors.push(format!("{}: {e}", path.display()));
            }
        }
    }

    report
}

/// Returns true for directories that should be skipped by default during workspace walks/searches.
pub fn is_ignored_dir(path: &Path, depth: usize) -> bool {
    if depth == 0 {
        return false;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    matches!(
        name,
        ".git" | "target" | "node_modules" | ".hg" | ".svn" | "__pycache__" | ".venv"
    )
}

fn parse_filter_patterns(filter: &str) -> Vec<String> {
    filter
        .split([',', ';', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "*" && *s != "*.*")
        .map(|s| s.to_ascii_lowercase())
        .collect()
}

/// Simple wildcard matcher supporting `*` and `?` (case-insensitive) against filenames.
pub fn matches_file_filter(path: &Path, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = file_name.to_ascii_lowercase();
    patterns.iter().any(|pat| wildcard_match(pat, &lower))
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Checks if a buffer appears to be binary (contains NUL bytes in its first 8 KB, outside UTF-16 BOM files).
fn is_likely_binary(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    let check_len = bytes.len().min(8192);
    bytes[..check_len].contains(&0)
}

/// Full-buffer binary check used before destructive Replace in Files writes so hybrid files
/// with >8 KB ASCII headers followed by binary data are never corrupted.
fn is_likely_binary_full(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return false;
    }
    bytes.contains(&0)
}

/// Finds the next or previous match index relative to `cursor_char` using O(log N) binary search.
pub fn next_match_index(
    matches: &[SearchMatch],
    cursor_char: usize,
    forward: bool,
    wrap_around: bool,
) -> Option<usize> {
    if matches.is_empty() {
        return None;
    }

    if forward {
        let idx = matches.partition_point(|m| m.char_start < cursor_char);
        if idx < matches.len() {
            Some(idx)
        } else if wrap_around {
            Some(0)
        } else {
            None
        }
    } else {
        let idx = matches.partition_point(|m| m.char_end <= cursor_char);
        if idx > 0 {
            Some(idx - 1)
        } else if wrap_around {
            Some(matches.len() - 1)
        } else {
            None
        }
    }
}

/// Replaces a single match in `text`, returning the new text and the caret char index right after
/// the replacement. Supports regex capture group expansion (`$1`, etc.) when `opts.use_regex` is true.
pub fn replace_match(
    text: &str,
    m: &SearchMatch,
    opts: &SearchOptions,
) -> Result<(String, usize), String> {
    if m.byte_end > text.len() || m.byte_start > m.byte_end {
        return Err("Match range out of bounds".to_owned());
    }

    let replacement = if opts.use_regex {
        let re = build_regex(opts)?;
        if let Some(caps) = re.captures_at(text, m.byte_start) {
            let mut expanded = String::new();
            caps.expand(&opts.replace_with, &mut expanded);
            expanded
        } else {
            let slice = &text[m.byte_start..m.byte_end];
            re.replace(slice, opts.replace_with.as_str()).into_owned()
        }
    } else {
        opts.replace_with.clone()
    };

    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..m.byte_start]);
    out.push_str(&replacement);
    let caret_byte = out.len();
    out.push_str(&text[m.byte_end..]);

    let caret_char = byte_to_char_index(&out, caret_byte);
    Ok((out, caret_char))
}

/// Single-pass replacement over all non-empty matches of `re`, skipping zero-length matches
/// consistently with [`find_all`] so counts and output always agree.
fn replace_all_with_regex(
    text: &str,
    re: &Regex,
    replace_with: &str,
    use_regex: bool,
) -> (String, usize) {
    let mut out = String::new();
    let mut last_end = 0usize;
    let mut count = 0usize;

    if use_regex {
        for caps in re.captures_iter(text) {
            let Some(m) = caps.get(0) else {
                continue;
            };
            if m.start() == m.end() {
                continue;
            }
            if count == 0 {
                out.reserve(text.len());
            }
            out.push_str(&text[last_end..m.start()]);
            caps.expand(replace_with, &mut out);
            last_end = m.end();
            count += 1;
        }
    } else {
        for m in re.find_iter(text) {
            if m.start() == m.end() {
                continue;
            }
            if count == 0 {
                out.reserve(text.len());
            }
            out.push_str(&text[last_end..m.start()]);
            out.push_str(replace_with);
            last_end = m.end();
            count += 1;
        }
    }

    if count == 0 {
        return (text.to_owned(), 0);
    }
    out.push_str(&text[last_end..]);
    (out, count)
}

/// Replaces all non-empty occurrences in `text`, returning the updated text and replacement count.
pub fn replace_all(text: &str, opts: &SearchOptions) -> Result<(String, usize), String> {
    if opts.query.is_empty() {
        return Ok((text.to_owned(), 0));
    }

    let re = build_regex(opts)?;
    Ok(replace_all_with_regex(
        text,
        &re,
        &opts.replace_with,
        opts.use_regex,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn case_insensitive_and_whole_word_search() {
        let text = "Rust rustfmt RUST_lang rust";
        let mut opts = SearchOptions {
            query: "rust".to_owned(),
            ..Default::default()
        };

        let res = find_all(text, &opts);
        assert!(res.error.is_none());
        assert_eq!(res.matches.len(), 4);

        opts.whole_word = true;
        let res_word = find_all(text, &opts);
        assert_eq!(res_word.matches.len(), 2);
        assert_eq!(res_word.matches[0].char_start, 0);
        assert_eq!(res_word.matches[1].char_start, 23);

        opts.case_sensitive = true;
        let res_exact = find_all(text, &opts);
        assert_eq!(res_exact.matches.len(), 1);
        assert_eq!(res_exact.matches[0].char_start, 23);
    }

    #[test]
    fn regex_search_and_capture_replace_all() {
        let text = "item_1=10\nitem_2=20\n";
        let opts = SearchOptions {
            query: r"item_(\d+)=(\d+)".to_owned(),
            replace_with: "entry[$1]: $2".to_owned(),
            use_regex: true,
            ..Default::default()
        };

        let res = find_all(text, &opts);
        assert_eq!(res.matches.len(), 2);
        assert_eq!(res.matches[1].line, 2);

        let (updated, count) = replace_all(text, &opts).unwrap();
        assert_eq!(count, 2);
        assert_eq!(updated, "entry[1]: 10\nentry[2]: 20\n");
    }

    #[test]
    fn invalid_regex_returns_error_gracefully() {
        let opts = SearchOptions {
            query: "[unclosed".to_owned(),
            use_regex: true,
            ..Default::default()
        };
        let res = find_all("hello", &opts);
        assert!(res.error.is_some());
        assert!(res.matches.is_empty());
    }

    #[test]
    fn literal_replace_does_not_expand_dollar_signs() {
        let opts = SearchOptions {
            query: "PRICE".to_owned(),
            replace_with: "$100".to_owned(),
            use_regex: false,
            ..Default::default()
        };
        let (updated, count) = replace_all("Cost: PRICE", &opts).unwrap();
        assert_eq!(count, 1);
        assert_eq!(updated, "Cost: $100");
    }

    #[test]
    fn search_open_tabs_collects_hits_and_snippets() {
        let mut d1 = Document::new_untitled(1, 1);
        d1.content = "alpha\n  find me here\nomega".to_owned();
        let mut d2 = Document::new_untitled(2, 2);
        d2.content = "nothing matching".to_owned();
        let mut d3 = Document::new_untitled(3, 3);
        d3.content = "FIND again!".to_owned();

        let opts = SearchOptions {
            query: "find".to_owned(),
            ..Default::default()
        };
        let report = search_open_tabs(&[d1, d2, d3], &opts);
        assert_eq!(report.files_searched, 3);
        assert_eq!(report.files_matched, 2);
        assert_eq!(report.hits.len(), 2);
        assert_eq!(report.hits[0].line, 2);
        assert_eq!(report.hits[0].col, 3);
        assert_eq!(report.hits[0].line_preview, "find me here");
        assert_eq!(report.hits[0].preview_match_range, (0, 4));
    }

    #[test]
    fn search_in_files_respects_filter_and_skips_binary_and_ignored_dirs() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("notes.md"), "# Todo\nBuild notepadrs\n").unwrap();
        fs::write(dir.path().join("lib.rs"), "// notepadrs core\n").unwrap();
        fs::write(dir.path().join("binary.bin"), b"\0\x01notepadrs\0").unwrap();
        fs::create_dir(dir.path().join("target")).unwrap();
        fs::write(dir.path().join("target/ignored.rs"), "notepadrs").unwrap();

        let opts = FindInFilesOptions {
            search: SearchOptions {
                query: "notepadrs".to_owned(),
                ..Default::default()
            },
            directory: dir.path().to_path_buf(),
            file_filter: "*.md, *.rs".to_owned(),
            ..Default::default()
        };

        let report = search_in_files(&opts);
        assert!(report.error.is_none());
        assert_eq!(report.files_searched, 2);
        assert_eq!(report.files_matched, 2);
        assert_eq!(report.hits.len(), 2);
    }

    #[test]
    fn replace_in_files_preserves_encoding_skips_symlinks_and_supports_dry_run() {
        let dir = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let secret = outside.path().join("outside.txt");
        fs::write(&secret, "old_token stays safe\n").unwrap();

        let crlf_bom = dir.path().join("win.txt");
        let mut raw = vec![0xEF, 0xBB, 0xBF];
        raw.extend_from_slice(b"first old_token\r\nsecond old_token\r\n");
        fs::write(&crlf_bom, &raw).unwrap();

        let bin_file = dir.path().join("bin.txt");
        fs::write(&bin_file, b"\0\x01old_token\0").unwrap();

        #[cfg(unix)]
        {
            let link = dir.path().join("linked.txt");
            std::os::unix::fs::symlink(&secret, &link).unwrap();
        }

        let opts = FindInFilesOptions {
            search: SearchOptions {
                query: "old_token".to_owned(),
                replace_with: "new_token".to_owned(),
                ..Default::default()
            },
            directory: dir.path().to_path_buf(),
            file_filter: "*.txt".to_owned(),
            ..Default::default()
        };

        // 1. Dry-run reports exact counts without modifying disk.
        let dry = replace_in_files(&opts, true);
        assert!(dry.error.is_none());
        assert_eq!(dry.files_modified, 1);
        assert_eq!(dry.total_replacements, 2);
        assert_eq!(fs::read(&crlf_bom).unwrap(), raw);

        // 2. Live replace updates only the regular text file, preserving UTF-8 BOM + CRLF!
        let live = replace_in_files(&opts, false);
        assert!(live.error.is_none());
        assert!(live.write_errors.is_empty());
        assert_eq!(live.files_modified, 1);
        assert_eq!(live.total_replacements, 2);

        let updated_bytes = fs::read(&crlf_bom).unwrap();
        assert!(updated_bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert_eq!(
            &updated_bytes[3..],
            b"first new_token\r\nsecond new_token\r\n"
        );
        // Symlinked outside file and binary file must be completely untouched!
        assert_eq!(
            fs::read_to_string(&secret).unwrap(),
            "old_token stays safe\n"
        );
        assert_eq!(fs::read(&bin_file).unwrap(), b"\0\x01old_token\0");
    }

    #[test]
    fn replace_all_skips_zero_length_matches_consistently_and_next_match_binary_searches() {
        // Regex `a*` produces zero-length matches between every non-'a' char; only non-empty runs should be replaced.
        let opts = SearchOptions {
            query: "a*".to_owned(),
            replace_with: "X".to_owned(),
            use_regex: true,
            ..Default::default()
        };
        let (updated, count) = replace_all("baab", &opts).unwrap();
        assert_eq!(count, 1);
        assert_eq!(updated, "bXb");

        let res = find_all(
            "one two one three one",
            &SearchOptions {
                query: "one".to_owned(),
                ..Default::default()
            },
        );
        assert_eq!(res.matches.len(), 3);
        assert_eq!(next_match_index(&res.matches, 0, true, true), Some(0));
        assert_eq!(next_match_index(&res.matches, 4, true, true), Some(1));
        assert_eq!(next_match_index(&res.matches, 20, true, true), Some(0));
        assert_eq!(next_match_index(&res.matches, 20, true, false), None);
        assert_eq!(next_match_index(&res.matches, 12, false, true), Some(1));
        assert_eq!(next_match_index(&res.matches, 0, false, true), Some(2));
        assert_eq!(next_match_index(&res.matches, 0, false, false), None);
    }

    #[test]
    fn cancelled_search_and_replace_halt_cleanly_without_partial_writes() {
        let dir = tempdir().unwrap();
        let f1 = dir.path().join("a.txt");
        let f2 = dir.path().join("b.txt");
        fs::write(&f1, "needle one\n").unwrap();
        fs::write(&f2, "needle two\n").unwrap();

        let opts = FindInFilesOptions {
            search: SearchOptions {
                query: "needle".to_owned(),
                replace_with: "replaced".to_owned(),
                ..Default::default()
            },
            directory: dir.path().to_path_buf(),
            ..Default::default()
        };

        let progress = SearchProgress::default();
        progress.cancel();

        let search_rep = search_in_files_with_progress(&opts, &progress);
        assert!(search_rep.cancelled);
        assert_eq!(search_rep.files_searched, 0);
        assert!(search_rep.hits.is_empty());

        let rep = replace_in_files_with_progress(&opts, false, &progress);
        assert!(rep.cancelled);
        assert_eq!(rep.files_modified, 0);
        assert_eq!(fs::read_to_string(&f1).unwrap(), "needle one\n");
        assert_eq!(fs::read_to_string(&f2).unwrap(), "needle two\n");
    }

    #[test]
    fn replace_in_files_skips_hybrid_binary_files_with_nul_after_8kb() {
        let dir = tempdir().unwrap();
        let hybrid = dir.path().join("hybrid.dat");
        let mut content = b"needle ".repeat(1500); // > 8 KB ASCII header containing "needle"
        content.extend_from_slice(&[0x00, 0x01, 0x02, 0x03]);
        fs::write(&hybrid, &content).unwrap();

        let opts = FindInFilesOptions {
            search: SearchOptions {
                query: "needle".to_owned(),
                replace_with: "REPLACED".to_owned(),
                ..Default::default()
            },
            directory: dir.path().to_path_buf(),
            ..Default::default()
        };

        let rep = replace_in_files(&opts, false);
        assert_eq!(rep.files_modified, 0);
        assert_eq!(fs::read(&hybrid).unwrap(), content);
    }
}

use std::collections::hash_map::DefaultHasher;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::Path;

use egui::text::LayoutJob;
use egui::{Color32, FontId, TextFormat};
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::search::SearchMatch;

const MAX_LAYOUT_CACHE_ENTRIES: usize = 8;

/// Key used to memoize highlighted `LayoutJob` output across frames.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CacheKey {
    text_hash: u64,
    text_len: usize,
    language: String,
    dark_mode: bool,
    syntax_theme: String,
    font_size_bits: u32,
    font_family_is_mono: bool,
    wrap_width_bits: u32,
    matches_hash: u64,
    active_match: Option<usize>,
    bracket_pair: Option<(usize, usize)>,
}

/// Syntax highlighting engine backed by `syntect` with a bounded LRU `LayoutJob` cache
/// (so Split View panes and Markdown Preview fenced code blocks do not thrash each other).
pub struct SyntaxHighlighter {
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
    languages: Vec<String>,
    themes: Vec<String>,
    cache: VecDeque<(CacheKey, LayoutJob)>,
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self::new()
    }
}

impl SyntaxHighlighter {
    pub fn new() -> Self {
        let syntax_set = SyntaxSet::load_defaults_newlines();
        let theme_set = ThemeSet::load_defaults();

        let mut names: Vec<String> = syntax_set
            .syntaxes()
            .iter()
            .map(|s| s.name.clone())
            .filter(|n| n != "Plain Text")
            .collect();
        names.sort_unstable();
        names.dedup();

        let mut languages = Vec::with_capacity(names.len() + 1);
        languages.push("Plain Text".to_owned());
        languages.extend(names);

        let mut theme_names: Vec<String> = theme_set.themes.keys().cloned().collect();
        theme_names.sort_unstable();
        let mut themes = Vec::with_capacity(theme_names.len() + 1);
        themes.push("Auto".to_owned());
        themes.extend(theme_names);

        Self {
            syntax_set,
            theme_set,
            languages,
            themes,
            cache: VecDeque::with_capacity(MAX_LAYOUT_CACHE_ENTRIES),
        }
    }

    /// Returns all available syntax language names, starting with `"Plain Text"`.
    pub fn languages(&self) -> &[String] {
        &self.languages
    }

    /// Returns all available syntax theme names, starting with `"Auto"`.
    pub fn themes(&self) -> &[String] {
        &self.themes
    }

    /// Auto-detects a syntax language name from file path extension/filename or first line (shebang).
    pub fn detect_language(&self, path: Option<&Path>, first_line: &str) -> String {
        if let Some(p) = path {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_ascii_lowercase();
                let lookup_ext = match lower.as_str() {
                    "ts" | "tsx" | "mts" | "cts" | "mjs" | "cjs" => "js",
                    "jsx" => "js",
                    "toml" | "cfg" | "conf" => "ini",
                    "jsonl" | "jsonc" => "json",
                    "txt" | "log" => return "Plain Text".to_owned(),
                    other => other,
                };
                if let Some(syntax) = self.syntax_set.find_syntax_by_extension(lookup_ext) {
                    return syntax.name.clone();
                }
            }

            if let Some(file_name) = p.file_name().and_then(|n| n.to_str()) {
                if let Some(syntax) = self.syntax_set.find_syntax_by_extension(file_name) {
                    return syntax.name.clone();
                }
            }
        }

        if !first_line.trim().is_empty() {
            if let Some(syntax) = self.syntax_set.find_syntax_by_first_line(first_line) {
                return syntax.name.clone();
            }
        }

        "Plain Text".to_owned()
    }

    /// Builds (or returns a cached) `egui::text::LayoutJob` with syntax colors,
    /// search match highlights, and matching bracket highlights.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_job(
        &mut self,
        text: &str,
        language: &str,
        dark_mode: bool,
        font_size: f32,
        wrap_width: f32,
        matches: &[SearchMatch],
        active_match: Option<usize>,
        bracket_pair: Option<(usize, usize)>,
    ) -> LayoutJob {
        self.layout_job_with_options(
            text,
            None,
            language,
            dark_mode,
            "Auto",
            egui::FontFamily::Monospace,
            font_size,
            wrap_width,
            matches,
            active_match,
            bracket_pair,
        )
    }

    /// Full layout entry point supporting custom syntax themes, font family, and
    /// O(1) large-file cache keying via `doc_revision`.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_job_with_options(
        &mut self,
        text: &str,
        doc_revision: Option<u64>,
        language: &str,
        dark_mode: bool,
        syntax_theme: &str,
        font_family: egui::FontFamily,
        font_size: f32,
        wrap_width: f32,
        matches: &[SearchMatch],
        active_match: Option<usize>,
        bracket_pair: Option<(usize, usize)>,
    ) -> LayoutJob {
        let text_hash = match doc_revision {
            Some(rev) if text.len() > 256 * 1024 => hash_large_text(rev, text),
            _ => hash_str(text),
        };
        let key = CacheKey {
            text_hash,
            text_len: text.len(),
            language: language.to_owned(),
            dark_mode,
            syntax_theme: syntax_theme.to_owned(),
            font_size_bits: font_size.to_bits(),
            font_family_is_mono: matches!(font_family, egui::FontFamily::Monospace),
            wrap_width_bits: wrap_width.to_bits(),
            matches_hash: hash_matches(matches),
            active_match,
            bracket_pair,
        };

        if let Some(pos) = self.cache.iter().position(|(k, _)| *k == key) {
            if pos > 0 {
                if let Some(entry) = self.cache.remove(pos) {
                    self.cache.push_front(entry);
                }
            }
            if let Some((_, job)) = self.cache.front() {
                return job.clone();
            }
        }

        let job = self.compute_layout_job(
            text,
            language,
            dark_mode,
            syntax_theme,
            font_family,
            font_size,
            wrap_width,
            matches,
            active_match,
            bracket_pair,
        );
        if self.cache.len() >= MAX_LAYOUT_CACHE_ENTRIES {
            self.cache.pop_back();
        }
        self.cache.push_front((key, job.clone()));
        job
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_layout_job(
        &self,
        text: &str,
        language: &str,
        dark_mode: bool,
        syntax_theme: &str,
        font_family: egui::FontFamily,
        font_size: f32,
        wrap_width: f32,
        matches: &[SearchMatch],
        active_match: Option<usize>,
        bracket_pair: Option<(usize, usize)>,
    ) -> LayoutJob {
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap_width;

        let font_id = FontId::new(font_size, font_family);
        let default_fg = if dark_mode {
            Color32::from_rgb(220, 224, 232)
        } else {
            Color32::from_rgb(32, 36, 44)
        };

        if text.is_empty() {
            return job;
        }

        // Fast path for Plain Text or very large documents (>512 KB) to keep typing responsive.
        let use_plain = language == "Plain Text" || text.len() > 512 * 1024;
        if use_plain {
            append_with_overlays(
                &mut job,
                text,
                0,
                TextFormat::simple(font_id, default_fg),
                dark_mode,
                matches,
                active_match,
                bracket_pair,
            );
            return job;
        }

        let syntax = self
            .syntax_set
            .find_syntax_by_name(language)
            .unwrap_or_else(|| self.syntax_set.find_syntax_plain_text());

        let fallback_theme = if dark_mode {
            "base16-ocean.dark"
        } else {
            "InspiredGitHub"
        };
        let requested_theme = if syntax_theme.is_empty() || syntax_theme == "Auto" {
            fallback_theme
        } else {
            syntax_theme
        };
        let theme = self
            .theme_set
            .themes
            .get(requested_theme)
            .or_else(|| self.theme_set.themes.get(fallback_theme))
            .or_else(|| self.theme_set.themes.values().next())
            .expect("syntect default themes should not be empty");

        let mut highlighter = HighlightLines::new(syntax, theme);
        let mut byte_offset = 0usize;

        for line in LinesWithEndings::from(text) {
            match highlighter.highlight_line(line, &self.syntax_set) {
                Ok(ranges) => {
                    for (style, slice) in ranges {
                        let fg = Color32::from_rgb(
                            style.foreground.r,
                            style.foreground.g,
                            style.foreground.b,
                        );
                        let mut format = TextFormat {
                            font_id: font_id.clone(),
                            color: fg,
                            ..Default::default()
                        };
                        if style.font_style.contains(FontStyle::ITALIC) {
                            format.italics = true;
                        }
                        if style.font_style.contains(FontStyle::UNDERLINE) {
                            format.underline = egui::Stroke::new(1.0, fg);
                        }

                        append_with_overlays(
                            &mut job,
                            slice,
                            byte_offset,
                            format,
                            dark_mode,
                            matches,
                            active_match,
                            bracket_pair,
                        );
                        byte_offset += slice.len();
                    }
                }
                Err(_) => {
                    append_with_overlays(
                        &mut job,
                        line,
                        byte_offset,
                        TextFormat::simple(font_id.clone(), default_fg),
                        dark_mode,
                        matches,
                        active_match,
                        bracket_pair,
                    );
                    byte_offset += line.len();
                }
            }
        }

        job
    }
}

/// Appends `slice` with both matching-bracket overlays and search-match overlays.
#[allow(clippy::too_many_arguments)]
fn append_with_overlays(
    job: &mut LayoutJob,
    slice: &str,
    slice_byte_start: usize,
    base_format: TextFormat,
    dark_mode: bool,
    matches: &[SearchMatch],
    active_match: Option<usize>,
    bracket_pair: Option<(usize, usize)>,
) {
    if slice.is_empty() {
        return;
    }
    let slice_byte_end = slice_byte_start + slice.len();

    // Fast path: if no bracket falls in this slice, go straight to search highlight overlay.
    let bracket_in_slice = bracket_pair.is_some_and(|(a, b)| {
        (a >= slice_byte_start && a < slice_byte_end)
            || (b >= slice_byte_start && b < slice_byte_end)
    });

    if !bracket_in_slice {
        append_with_search_highlights(
            job,
            slice,
            slice_byte_start,
            base_format,
            dark_mode,
            matches,
            active_match,
        );
        return;
    }

    let bracket_bg = if dark_mode {
        Color32::from_rgba_unmultiplied(105, 170, 255, 95)
    } else {
        Color32::from_rgb(198, 224, 255)
    };
    let (ba, bb) = bracket_pair.unwrap_or((usize::MAX, usize::MAX));

    let mut positions = Vec::with_capacity(2);
    if ba >= slice_byte_start && ba < slice_byte_end {
        positions.push(ba);
    }
    if bb >= slice_byte_start && bb < slice_byte_end && bb != ba {
        positions.push(bb);
    }
    positions.sort_unstable();

    let mut cursor = slice_byte_start;
    for bpos in positions {
        let rel_start = bpos - slice_byte_start;
        let b_end = (bpos + 1).min(slice_byte_end);
        let rel_end = b_end - slice_byte_start;
        if bpos < cursor
            || !slice.is_char_boundary(rel_start)
            || !slice.is_char_boundary(rel_end)
            || !matches!(
                slice.as_bytes().get(rel_start),
                Some(b'(' | b')' | b'[' | b']' | b'{' | b'}')
            )
        {
            continue;
        }
        if bpos > cursor {
            let before = &slice[(cursor - slice_byte_start)..rel_start];
            append_with_search_highlights(
                job,
                before,
                cursor,
                base_format.clone(),
                dark_mode,
                matches,
                active_match,
            );
        }
        let brk = &slice[rel_start..rel_end];
        let mut brk_fmt = base_format.clone();
        brk_fmt.background = bracket_bg;
        append_with_search_highlights(job, brk, bpos, brk_fmt, dark_mode, matches, active_match);
        cursor = b_end;
    }

    if cursor < slice_byte_end {
        let tail = &slice[(cursor - slice_byte_start)..];
        append_with_search_highlights(
            job,
            tail,
            cursor,
            base_format,
            dark_mode,
            matches,
            active_match,
        );
    }
}

/// Appends `slice` (starting at `slice_byte_start` in the full document) to `job`,
/// splitting it around any overlapping search matches so highlights appear cleanly over syntax tokens.
fn append_with_search_highlights(
    job: &mut LayoutJob,
    slice: &str,
    slice_byte_start: usize,
    base_format: TextFormat,
    dark_mode: bool,
    matches: &[SearchMatch],
    active_match: Option<usize>,
) {
    if slice.is_empty() {
        return;
    }

    if matches.is_empty() {
        job.append(slice, 0.0, base_format);
        return;
    }

    let slice_byte_end = slice_byte_start + slice.len();

    // Binary search for the first match that could overlap [slice_byte_start, slice_byte_end).
    let first_idx = matches.partition_point(|m| m.byte_end <= slice_byte_start);
    if first_idx >= matches.len() || matches[first_idx].byte_start >= slice_byte_end {
        job.append(slice, 0.0, base_format);
        return;
    }

    let match_bg = if dark_mode {
        Color32::from_rgba_unmultiplied(235, 195, 50, 75)
    } else {
        Color32::from_rgb(255, 240, 145)
    };
    let active_bg = if dark_mode {
        Color32::from_rgba_unmultiplied(255, 140, 40, 150)
    } else {
        Color32::from_rgb(255, 180, 70)
    };

    let mut cursor = slice_byte_start;
    for (offset, m) in matches[first_idx..].iter().enumerate() {
        if m.byte_start >= slice_byte_end {
            break;
        }
        let match_idx = first_idx + offset;

        let overlap_start = m.byte_start.max(cursor);
        let overlap_end = m.byte_end.min(slice_byte_end);
        if overlap_end <= overlap_start {
            continue;
        }
        let rel_cursor = cursor - slice_byte_start;
        let rel_start = overlap_start - slice_byte_start;
        let rel_end = overlap_end - slice_byte_start;
        // Guard against stale match byte offsets landing mid-codepoint on a same-frame UTF-8 edit.
        if !slice.is_char_boundary(rel_cursor)
            || !slice.is_char_boundary(rel_start)
            || !slice.is_char_boundary(rel_end)
        {
            continue;
        }

        if overlap_start > cursor {
            let plain = &slice[rel_cursor..rel_start];
            job.append(plain, 0.0, base_format.clone());
        }

        let highlighted = &slice[rel_start..rel_end];
        let mut fmt = base_format.clone();
        fmt.background = if active_match == Some(match_idx) {
            active_bg
        } else {
            match_bg
        };
        job.append(highlighted, 0.0, fmt);
        cursor = overlap_end;
    }

    if cursor < slice_byte_end {
        let rel_cursor = cursor - slice_byte_start;
        if slice.is_char_boundary(rel_cursor) {
            let tail = &slice[rel_cursor..];
            job.append(tail, 0.0, base_format);
        }
    }
}

fn hash_str(s: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn hash_large_text(revision: u64, s: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    revision.hash(&mut hasher);
    s.len().hash(&mut hasher);
    let bytes = s.as_bytes();
    let head = &bytes[..bytes.len().min(64)];
    let tail = &bytes[bytes.len().saturating_sub(64)..];
    head.hash(&mut hasher);
    tail.hash(&mut hasher);
    hasher.finish()
}

fn hash_matches(matches: &[SearchMatch]) -> u64 {
    let mut hasher = DefaultHasher::new();
    matches.len().hash(&mut hasher);
    for m in matches {
        m.byte_start.hash(&mut hasher);
        m.byte_end.hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{find_all, SearchOptions};

    #[test]
    fn detects_languages_from_extensions_and_shebang() {
        let hl = SyntaxHighlighter::new();
        assert_eq!(hl.detect_language(Some(Path::new("main.rs")), ""), "Rust");
        assert_eq!(hl.detect_language(Some(Path::new("app.py")), ""), "Python");
        assert_eq!(
            hl.detect_language(Some(Path::new("readme.md")), ""),
            "Markdown"
        );
        assert_eq!(
            hl.detect_language(Some(Path::new("notes.txt")), ""),
            "Plain Text"
        );
        assert_eq!(
            hl.detect_language(None, "#!/usr/bin/env python3\nprint('hi')"),
            "Python"
        );
    }

    #[test]
    fn layout_job_preserves_full_text_with_syntax_and_search_highlights() {
        let mut hl = SyntaxHighlighter::new();
        let src = "fn main() {\n    println!(\"hello rust\");\n}\n";
        let res = find_all(
            src,
            &SearchOptions {
                query: "rust".to_owned(),
                ..Default::default()
            },
        );
        let job = hl.layout_job(
            src,
            "Rust",
            true,
            14.0,
            f32::INFINITY,
            &res.matches,
            Some(0),
            Some((10, 40)),
        );
        assert_eq!(job.text, src);
        assert!(job.sections.len() > 1);
        assert!(job
            .sections
            .iter()
            .any(|s| s.format.background != Color32::TRANSPARENT));
    }

    #[test]
    fn stale_mid_utf8_search_and_bracket_offsets_never_panic() {
        let mut hl = SyntaxHighlighter::new();
        // '🚀' spans bytes 4..8, 'α' spans bytes 9..11.
        let src = "let 🚀=(α);";
        let stale_matches = vec![SearchMatch {
            byte_start: 5, // inside '🚀'
            byte_end: 10,  // inside 'α'
            char_start: 5,
            char_end: 8,
            line: 1,
        }];
        let job = hl.layout_job(
            src,
            "Rust",
            true,
            14.0,
            f32::INFINITY,
            &stale_matches,
            Some(0),
            Some((6, 10)), // both mid-UTF-8 bytes!
        );
        assert_eq!(job.text, src);
    }

    #[test]
    fn lru_cache_retains_multiple_panes_without_thrashing() {
        let mut hl = SyntaxHighlighter::new();
        for i in 0..10 {
            let text = format!("fn pane_{i}() {{ let x = {i}; }}\n");
            let job = hl.layout_job(&text, "Rust", true, 14.0, f32::INFINITY, &[], None, None);
            assert_eq!(job.text, text);
        }
        assert_eq!(hl.cache.len(), MAX_LAYOUT_CACHE_ENTRIES);

        // Accessing the 2nd most recent pane promotes it to the front without growing cache.
        let prev_text = "fn pane_8() { let x = 8; }\n";
        let hit = hl.layout_job(
            prev_text,
            "Rust",
            true,
            14.0,
            f32::INFINITY,
            &[],
            None,
            None,
        );
        assert_eq!(hit.text, prev_text);
        assert_eq!(hl.cache.len(), MAX_LAYOUT_CACHE_ENTRIES);
        assert_eq!(hl.cache.front().unwrap().1.text, prev_text);
    }
}

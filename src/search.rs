use regex::{Regex, RegexBuilder};

use crate::document::byte_to_char_index;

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

    SearchResult {
        matches,
        error: None,
    }
}

/// Finds the next or previous match index relative to `cursor_char`.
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
        if let Some(idx) = matches.iter().position(|m| m.char_start >= cursor_char) {
            Some(idx)
        } else if wrap_around {
            Some(0)
        } else {
            None
        }
    } else if let Some(idx) = matches.iter().rposition(|m| m.char_end <= cursor_char) {
        Some(idx)
    } else if wrap_around {
        Some(matches.len() - 1)
    } else {
        None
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
        let slice = &text[m.byte_start..m.byte_end];
        re.replace(slice, opts.replace_with.as_str()).into_owned()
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

/// Replaces all occurrences in `text`, returning the updated text and the number of replacements.
pub fn replace_all(text: &str, opts: &SearchOptions) -> Result<(String, usize), String> {
    if opts.query.is_empty() {
        return Ok((text.to_owned(), 0));
    }

    let re = build_regex(opts)?;
    let count = re.find_iter(text).filter(|m| m.start() != m.end()).count();
    if count == 0 {
        return Ok((text.to_owned(), 0));
    }

    let replaced = if opts.use_regex {
        re.replace_all(text, opts.replace_with.as_str()).into_owned()
    } else {
        re.replace_all(text, regex::NoExpand(opts.replace_with.as_str()))
            .into_owned()
    };

    Ok((replaced, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_and_whole_word_search() {
        let text = "Rust rustpad RUST_lang rust";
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
}

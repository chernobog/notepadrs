//! Zero-dependency sandboxed WASM plugin for NotepadRS:
//! - Generate Markdown Table of Contents
//! - Align GitHub-Flavored Markdown (GFM) pipe tables
//! - Convert RFC 4180 CSV into aligned Markdown tables
//! - Validate CSV syntax & column counts with clickable `ui:diagnostics`

use std::collections::HashMap;

use notepadrs_plugin_sdk as sdk;

const MAX_DIAGNOSTICS: usize = 100;

#[no_mangle]
pub extern "C" fn cmd_md_toc() -> i32 {
    let input = match sdk::read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };

    let headings = extract_markdown_headings(&input);
    if headings.is_empty() {
        let _ = sdk::set_notice("No Markdown headings (# ...) found");
        return 0;
    }

    let min_level = headings.iter().map(|(lvl, _)| *lvl).min().unwrap_or(1);
    let mut slug_counts: HashMap<String, usize> = HashMap::new();
    let mut toc_lines = Vec::with_capacity(headings.len());

    for (level, title) in &headings {
        let base_slug = github_slug(title);
        let entry = slug_counts.entry(base_slug.clone()).or_insert(0);
        let slug = if *entry == 0 {
            base_slug
        } else {
            format!("{base_slug}-{}", *entry)
        };
        *entry += 1;

        let indent = "  ".repeat(level.saturating_sub(min_level));
        toc_lines.push(format!("{indent}- [{title}](#{slug})"));
    }

    let output = format!(
        "## Table of Contents\n\n{}\n\n{input}",
        toc_lines.join("\n")
    );
    if let Err(code) = sdk::write_output(&output) {
        return code;
    }
    let _ = sdk::set_notice(&format!(
        "Generated Table of Contents ({} heading(s))",
        headings.len()
    ));
    0
}

#[no_mangle]
pub extern "C" fn cmd_md_format_tables() -> i32 {
    let input = match sdk::read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };

    let (formatted, table_count) = format_markdown_tables(&input);
    if table_count == 0 {
        let _ = sdk::set_notice("No Markdown tables found to align");
        return 0;
    }

    if let Err(code) = sdk::write_output(&formatted) {
        return code;
    }
    let _ = sdk::set_notice(&format!("Aligned {table_count} Markdown table(s)"));
    0
}

#[no_mangle]
pub extern "C" fn cmd_csv_to_md() -> i32 {
    let input = match sdk::read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };

    let parsed = parse_csv(&input);
    if !parsed.errors.is_empty() {
        for err in parsed.errors.iter().take(MAX_DIAGNOSTICS) {
            let _ = sdk::emit_diagnostic(sdk::DIAG_ERROR, err.line, err.col, &err.message);
        }
        let _ = sdk::set_notice("CSV syntax error — see Diagnostics panel");
        return 0;
    }

    if parsed.rows.is_empty() {
        let _ = sdk::set_notice("CSV input is empty");
        return -1;
    }

    let col_count = parsed
        .rows
        .iter()
        .map(|r| r.fields.len())
        .max()
        .unwrap_or(0);
    if col_count == 0 {
        let _ = sdk::set_notice("CSV input has no columns");
        return -1;
    }

    let mut clean_rows: Vec<Vec<String>> = parsed
        .rows
        .into_iter()
        .map(|row| {
            let mut cells: Vec<String> = row
                .fields
                .into_iter()
                .map(|c| {
                    c.replace("\r\n", " ")
                        .replace(['\n', '\r'], " ")
                        .replace('|', "\\|")
                        .trim()
                        .to_owned()
                })
                .collect();
            cells.resize(col_count, String::new());
            cells
        })
        .collect();

    let header = clean_rows.remove(0);
    let alignments = vec![Align::Left; col_count];
    let md_table = render_gfm_table(&header, &alignments, &clean_rows);

    if let Err(code) = sdk::write_output(&md_table) {
        return code;
    }
    let _ = sdk::set_notice(&format!(
        "Converted CSV ({} data row(s), {col_count} column(s)) to Markdown table",
        clean_rows.len()
    ));
    0
}

#[no_mangle]
pub extern "C" fn cmd_csv_validate() -> i32 {
    let input = match sdk::read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };

    if input.trim().is_empty() {
        let _ = sdk::emit_diagnostic(sdk::DIAG_WARN, 1, 1, "CSV document is empty");
        let _ = sdk::set_notice("CSV document is empty");
        return 0;
    }

    let parsed = parse_csv(&input);
    let mut issues = 0usize;

    for err in &parsed.errors {
        if issues < MAX_DIAGNOSTICS {
            let _ = sdk::emit_diagnostic(sdk::DIAG_ERROR, err.line, err.col, &err.message);
        }
        issues += 1;
    }

    if let Some(header) = parsed.rows.first() {
        let expected_cols = header.fields.len();
        for (idx, row) in parsed.rows.iter().enumerate().skip(1) {
            if row.fields.len() != expected_cols {
                if issues < MAX_DIAGNOSTICS {
                    let msg = format!(
                        "Row {} (line {}) has {} column(s), expected {} to match header",
                        idx + 1,
                        row.start_line,
                        row.fields.len(),
                        expected_cols
                    );
                    let _ = sdk::emit_diagnostic(sdk::DIAG_ERROR, row.start_line, 1, &msg);
                }
                issues += 1;
            }
        }

        if issues == 0 {
            let msg = format!(
                "CSV valid: {} row(s), {} column(s)",
                parsed.rows.len(),
                expected_cols
            );
            let _ = sdk::emit_diagnostic(sdk::DIAG_INFO, 1, 1, &msg);
            let _ = sdk::set_notice(&msg);
        } else {
            let _ = sdk::set_notice(&format!(
                "CSV validation found {issues} issue(s) — see Diagnostics"
            ));
        }
    } else if issues > 0 {
        let _ = sdk::set_notice(&format!(
            "CSV validation found {issues} syntax error(s) — see Diagnostics"
        ));
    }

    0
}

// ---------------------------------------------------------------------------
// Markdown helpers
// ---------------------------------------------------------------------------

fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    let leading_spaces = line.len() - trimmed.len();
    if leading_spaces > 3 {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn extract_markdown_headings(input: &str) -> Vec<(usize, String)> {
    let mut headings = Vec::new();
    let mut open_fence: Option<(char, usize)> = None;

    for line in input.lines() {
        if let Some((f_char, f_len)) = open_fence {
            if let Some((c, len)) = fence_marker(line) {
                if c == f_char && len >= f_len && line.trim().chars().all(|ch| ch == f_char) {
                    open_fence = None;
                }
            }
            continue;
        } else if let Some(fence) = fence_marker(line) {
            open_fence = Some(fence);
            continue;
        }

        let trimmed = line.trim_start_matches(' ');
        let leading_spaces = line.len() - trimmed.len();
        if leading_spaces > 3 {
            continue;
        }
        let hashes = trimmed.chars().take_while(|&c| c == '#').count();
        if !(1..=6).contains(&hashes) {
            continue;
        }
        let rest = &trimmed[hashes..];
        if !rest.starts_with(' ') && !rest.starts_with('\t') {
            continue;
        }
        let mut title = rest.trim();
        // Strip optional ATX closing hashes preceded by whitespace.
        let without_trailing_hashes = title.trim_end_matches('#');
        if without_trailing_hashes.len() < title.len()
            && (without_trailing_hashes.is_empty()
                || without_trailing_hashes.ends_with([' ', '\t']))
        {
            title = without_trailing_hashes.trim();
        }
        if !title.is_empty() {
            headings.push((hashes, title.to_owned()));
        }
    }

    headings
}

fn github_slug(title: &str) -> String {
    let mut slug = String::new();
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
        } else if ch == ' ' || ch == '-' {
            slug.push('-');
        } else if ch == '_' {
            slug.push('_');
        }
    }
    let trimmed = slug.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "section".to_owned()
    } else {
        trimmed
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
}

fn split_pipe_row(line: &str) -> Vec<String> {
    let mut trimmed = line.trim();
    if let Some(stripped) = trimmed.strip_prefix('|') {
        trimmed = stripped;
    }
    // Strip unescaped trailing pipe.
    if trimmed.ends_with('|') && !trimmed.ends_with("\\|") {
        trimmed = &trimmed[..trimmed.len() - 1];
    }

    let mut cells = Vec::new();
    let mut current = String::new();
    let mut chars = trimmed.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(&'|') = chars.peek() {
                current.push('\\');
                current.push('|');
                chars.next();
                continue;
            }
        }
        if ch == '|' {
            cells.push(current.trim().to_owned());
            current.clear();
        } else {
            current.push(ch);
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

fn parse_separator_row(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') && !line.contains('-') {
        return None;
    }
    let cells = split_pipe_row(line);
    if cells.is_empty() {
        return None;
    }
    let mut aligns = Vec::with_capacity(cells.len());
    for cell in cells {
        let c = cell.trim();
        if c.is_empty() {
            return None;
        }
        let left_colon = c.starts_with(':');
        let right_colon = c.ends_with(':');
        let inner = c
            .strip_prefix(':')
            .unwrap_or(c)
            .strip_suffix(':')
            .unwrap_or(c);
        if inner.is_empty() || !inner.chars().all(|ch| ch == '-') {
            return None;
        }
        let align = match (left_colon, right_colon) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        };
        aligns.push(align);
    }
    Some(aligns)
}

fn render_gfm_table(header: &[String], alignments: &[Align], rows: &[Vec<String>]) -> String {
    let col_count = header
        .len()
        .max(alignments.len())
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));

    let mut widths = vec![3usize; col_count];
    for (i, cell) in header.iter().enumerate() {
        widths[i] = widths[i].max(cell.chars().count());
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }

    let format_row = |cells: &[String]| -> String {
        let mut line = String::from("|");
        for (i, &w) in widths.iter().enumerate() {
            let text = cells.get(i).map(String::as_str).unwrap_or("");
            let align = alignments.get(i).copied().unwrap_or(Align::Left);
            let len = text.chars().count();
            let pad = w.saturating_sub(len);
            line.push(' ');
            match align {
                Align::Left => {
                    line.push_str(text);
                    for _ in 0..pad {
                        line.push(' ');
                    }
                }
                Align::Right => {
                    for _ in 0..pad {
                        line.push(' ');
                    }
                    line.push_str(text);
                }
                Align::Center => {
                    let left_pad = pad / 2;
                    let right_pad = pad - left_pad;
                    for _ in 0..left_pad {
                        line.push(' ');
                    }
                    line.push_str(text);
                    for _ in 0..right_pad {
                        line.push(' ');
                    }
                }
            }
            line.push_str(" |");
        }
        line
    };

    let mut out = Vec::with_capacity(2 + rows.len());
    out.push(format_row(header));

    let mut sep = String::from("|");
    for (i, &w) in widths.iter().enumerate() {
        let align = alignments.get(i).copied().unwrap_or(Align::Left);
        sep.push(' ');
        match align {
            Align::Left => {
                for _ in 0..w {
                    sep.push('-');
                }
            }
            Align::Right => {
                for _ in 0..w.saturating_sub(1) {
                    sep.push('-');
                }
                sep.push(':');
            }
            Align::Center => {
                sep.push(':');
                for _ in 0..w.saturating_sub(2) {
                    sep.push('-');
                }
                sep.push(':');
            }
        }
        sep.push_str(" |");
    }
    out.push(sep);

    for row in rows {
        out.push(format_row(row));
    }

    out.join("\n")
}

fn format_markdown_tables(input: &str) -> (String, usize) {
    let lines: Vec<&str> = input.lines().collect();
    let trailing_newline = input.ends_with('\n');
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut open_fence: Option<(char, usize)> = None;
    let mut table_count = 0usize;
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if let Some((f_char, f_len)) = open_fence {
            if let Some((c, len)) = fence_marker(line) {
                if c == f_char && len >= f_len && line.trim().chars().all(|ch| ch == f_char) {
                    open_fence = None;
                }
            }
            out.push(line.to_owned());
            i += 1;
            continue;
        } else if let Some(fence) = fence_marker(line) {
            open_fence = Some(fence);
            out.push(line.to_owned());
            i += 1;
            continue;
        }

        if i + 1 < lines.len() && line.contains('|') {
            if let Some(alignments) = parse_separator_row(lines[i + 1]) {
                let header = split_pipe_row(line);
                let mut body = Vec::new();
                let mut j = i + 2;
                while j < lines.len() && !lines[j].trim().is_empty() && lines[j].contains('|') {
                    if fence_marker(lines[j]).is_some() {
                        break;
                    }
                    body.push(split_pipe_row(lines[j]));
                    j += 1;
                }
                out.push(render_gfm_table(&header, &alignments, &body));
                table_count += 1;
                i = j;
                continue;
            }
        }

        out.push(line.to_owned());
        i += 1;
    }

    let mut joined = out.join("\n");
    if trailing_newline {
        joined.push('\n');
    }
    (joined, table_count)
}

// ---------------------------------------------------------------------------
// RFC 4180 CSV parser & validator
// ---------------------------------------------------------------------------

struct CsvRow {
    start_line: u32,
    fields: Vec<String>,
}

struct CsvError {
    line: u32,
    col: u32,
    message: String,
}

struct CsvParseResult {
    rows: Vec<CsvRow>,
    errors: Vec<CsvError>,
}

fn parse_csv(input: &str) -> CsvParseResult {
    let mut rows = Vec::new();
    let mut errors = Vec::new();

    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut col = 1u32;

    while i < len {
        let row_start_line = line;
        let mut fields = Vec::new();

        loop {
            let mut field = String::new();
            if i < len && chars[i] == '"' {
                // Quoted field
                let open_line = line;
                let open_col = col;
                i += 1;
                col += 1;
                let mut closed = false;

                while i < len {
                    let ch = chars[i];
                    if ch == '"' {
                        if i + 1 < len && chars[i + 1] == '"' {
                            field.push('"');
                            i += 2;
                            col += 2;
                        } else {
                            closed = true;
                            i += 1;
                            col += 1;
                            break;
                        }
                    } else if ch == '\r' {
                        field.push('\r');
                        i += 1;
                        if i < len && chars[i] == '\n' {
                            field.push('\n');
                            i += 1;
                        }
                        line += 1;
                        col = 1;
                    } else if ch == '\n' {
                        field.push('\n');
                        i += 1;
                        line += 1;
                        col = 1;
                    } else {
                        field.push(ch);
                        i += 1;
                        col += 1;
                    }
                }

                if !closed {
                    errors.push(CsvError {
                        line: open_line,
                        col: open_col,
                        message: "Unclosed quoted CSV field".to_owned(),
                    });
                } else if i < len && chars[i] != ',' && chars[i] != '\r' && chars[i] != '\n' {
                    errors.push(CsvError {
                        line,
                        col,
                        message: format!(
                            "Unexpected character '{}' after closing quote (expected ',' or end of line)",
                            chars[i]
                        ),
                    });
                    // Consume remainder of malformed field until delimiter or newline.
                    while i < len && chars[i] != ',' && chars[i] != '\r' && chars[i] != '\n' {
                        field.push(chars[i]);
                        i += 1;
                        col += 1;
                    }
                }
            } else {
                // Unquoted field
                while i < len && chars[i] != ',' && chars[i] != '\r' && chars[i] != '\n' {
                    if chars[i] == '"' {
                        errors.push(CsvError {
                            line,
                            col,
                            message: "Unexpected quote inside unquoted CSV field".to_owned(),
                        });
                    }
                    field.push(chars[i]);
                    i += 1;
                    col += 1;
                }
            }

            fields.push(field);

            if i < len && chars[i] == ',' {
                i += 1;
                col += 1;
                // Continue to next field in this row (handles trailing empty field).
                continue;
            }

            // End of row
            if i < len && chars[i] == '\r' {
                i += 1;
                if i < len && chars[i] == '\n' {
                    i += 1;
                }
                line += 1;
                col = 1;
            } else if i < len && chars[i] == '\n' {
                i += 1;
                line += 1;
                col = 1;
            }
            break;
        }

        // Ignore a single empty trailing line if we're at EOF with a single empty field.
        if !(i >= len && fields.len() == 1 && fields[0].is_empty() && !rows.is_empty()) {
            rows.push(CsvRow {
                start_line: row_start_line,
                fields,
            });
        }
    }

    CsvParseResult { rows, errors }
}

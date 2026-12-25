use std::collections::HashSet;

use notepadrs_plugin_sdk::{read_input, set_notice, write_output};

fn run_transform<F>(f: F, notice: &str) -> i32
where
    F: FnOnce(&str) -> String,
{
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let output = f(&input);
    if let Err(code) = write_output(&output) {
        return code;
    }
    let _ = set_notice(notice);
    0
}

#[no_mangle]
pub extern "C" fn cmd_sort_asc() -> i32 {
    run_transform(
        |s| {
            let trailing_nl = s.ends_with('\n');
            let body = s.strip_suffix('\n').unwrap_or(s);
            let mut lines: Vec<&str> = body.split('\n').collect();
            lines.sort_unstable();
            let mut out = lines.join("\n");
            if trailing_nl {
                out.push('\n');
            }
            out
        },
        "Sorted lines (A -> Z)",
    )
}

#[no_mangle]
pub extern "C" fn cmd_sort_desc() -> i32 {
    run_transform(
        |s| {
            let trailing_nl = s.ends_with('\n');
            let body = s.strip_suffix('\n').unwrap_or(s);
            let mut lines: Vec<&str> = body.split('\n').collect();
            lines.sort_unstable_by(|a, b| b.cmp(a));
            let mut out = lines.join("\n");
            if trailing_nl {
                out.push('\n');
            }
            out
        },
        "Sorted lines (Z -> A)",
    )
}

#[no_mangle]
pub extern "C" fn cmd_dedupe_lines() -> i32 {
    run_transform(
        |s| {
            let trailing_nl = s.ends_with('\n');
            let body = s.strip_suffix('\n').unwrap_or(s);
            let mut seen = HashSet::new();
            let mut out_lines = Vec::new();
            for line in body.split('\n') {
                if seen.insert(line) {
                    out_lines.push(line);
                }
            }
            let mut out = out_lines.join("\n");
            if trailing_nl {
                out.push('\n');
            }
            out
        },
        "Removed duplicate lines",
    )
}

#[no_mangle]
pub extern "C" fn cmd_remove_blank_lines() -> i32 {
    run_transform(
        |s| {
            let trailing_nl = s.ends_with('\n');
            let body = s.strip_suffix('\n').unwrap_or(s);
            let out_lines: Vec<&str> = body
                .split('\n')
                .filter(|line| !line.trim().is_empty())
                .collect();
            let mut out = out_lines.join("\n");
            if trailing_nl && !out.is_empty() {
                out.push('\n');
            }
            out
        },
        "Removed blank lines",
    )
}

#[no_mangle]
pub extern "C" fn cmd_uppercase() -> i32 {
    run_transform(|s| s.to_uppercase(), "Converted to UPPERCASE")
}

#[no_mangle]
pub extern "C" fn cmd_lowercase() -> i32 {
    run_transform(|s| s.to_lowercase(), "Converted to lowercase")
}

#[no_mangle]
pub extern "C" fn cmd_word_stats() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let lines = input.bytes().filter(|&b| b == b'\n').count() + 1;
    let words = input.split_whitespace().count();
    let chars = input.chars().count();
    let _ = set_notice(&format!(
        "Stats: {lines} lines, {words} words, {chars} chars"
    ));
    0
}

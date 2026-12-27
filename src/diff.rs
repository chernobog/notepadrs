/// Maximum number of lines per side compared by the diff engine.
/// Inputs larger than this are truncated safely to keep memory and latency bounded.
pub const MAX_DIFF_LINES: usize = 25_000;

/// Maximum Myers edit distance before falling back to a bounded linear alignment.
/// Keeping this at 2,048 bounds worst-case Myers trace memory to ~8 MB.
pub const MAX_DIFF_D: usize = 2_048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Equal,
    Added,
    Removed,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub left_line_no: Option<usize>,
    pub left_text: String,
    pub right_line_no: Option<usize>,
    pub right_text: String,
    pub kind: DiffLineKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffReport {
    pub left_label: String,
    pub right_label: String,
    pub rows: Vec<DiffRow>,
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub truncated: bool,
    /// 0-based indices into `rows` where each contiguous non-Equal hunk starts.
    pub hunk_starts: Vec<usize>,
}

impl DiffReport {
    pub fn total_differences(&self) -> usize {
        self.added + self.removed + self.changed
    }

    pub fn is_identical(&self) -> bool {
        !self.truncated && self.total_differences() == 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RawOp {
    Equal(usize, usize),
    Removed(usize),
    Added(usize),
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

/// Computes a side-by-side line diff between `left` and `right` using Myers' O(ND) algorithm
/// with common prefix/suffix trimming, adjacent change pairing, and strict size/edit bounds.
pub fn compute_diff(
    left_label: impl Into<String>,
    left: &str,
    right_label: impl Into<String>,
    right: &str,
) -> DiffReport {
    let mut left_lines = split_lines(left);
    let mut right_lines = split_lines(right);
    let mut truncated = false;

    if left_lines.len() > MAX_DIFF_LINES {
        left_lines.truncate(MAX_DIFF_LINES);
        truncated = true;
    }
    if right_lines.len() > MAX_DIFF_LINES {
        right_lines.truncate(MAX_DIFF_LINES);
        truncated = true;
    }

    let n = left_lines.len();
    let m = right_lines.len();

    // Trim matching prefix & suffix first so comparing large files with small edits is O(N).
    let mut prefix = 0usize;
    while prefix < n && prefix < m && left_lines[prefix] == right_lines[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix < (n - prefix)
        && suffix < (m - prefix)
        && left_lines[n - 1 - suffix] == right_lines[m - 1 - suffix]
    {
        suffix += 1;
    }

    let a_mid = &left_lines[prefix..n - suffix];
    let b_mid = &right_lines[prefix..m - suffix];

    let (mid_ops, mid_truncated) = myers_diff(a_mid, b_mid);
    if mid_truncated {
        truncated = true;
    }

    let mut all_ops = Vec::with_capacity(prefix + mid_ops.len() + suffix);
    for i in 0..prefix {
        all_ops.push(RawOp::Equal(i, i));
    }
    for op in mid_ops {
        let shifted = match op {
            RawOp::Equal(i, j) => RawOp::Equal(i + prefix, j + prefix),
            RawOp::Removed(i) => RawOp::Removed(i + prefix),
            RawOp::Added(j) => RawOp::Added(j + prefix),
        };
        all_ops.push(shifted);
    }
    for s in 0..suffix {
        all_ops.push(RawOp::Equal(n - suffix + s, m - suffix + s));
    }

    // Build side-by-side rows, pairing adjacent Removed + Added runs into Changed rows.
    let mut rows = Vec::with_capacity(all_ops.len());
    let mut added = 0usize;
    let mut removed = 0usize;
    let mut changed = 0usize;

    let mut idx = 0usize;
    while idx < all_ops.len() {
        match all_ops[idx] {
            RawOp::Equal(li, ri) => {
                rows.push(DiffRow {
                    left_line_no: Some(li + 1),
                    left_text: left_lines[li].to_owned(),
                    right_line_no: Some(ri + 1),
                    right_text: right_lines[ri].to_owned(),
                    kind: DiffLineKind::Equal,
                });
                idx += 1;
            }
            RawOp::Removed(_) | RawOp::Added(_) => {
                let mut rem_run = Vec::new();
                let mut add_run = Vec::new();
                while idx < all_ops.len() {
                    match all_ops[idx] {
                        RawOp::Removed(li) => {
                            rem_run.push(li);
                            idx += 1;
                        }
                        RawOp::Added(ri) => {
                            add_run.push(ri);
                            idx += 1;
                        }
                        RawOp::Equal(_, _) => break,
                    }
                }
                let paired = rem_run.len().min(add_run.len());
                for k in 0..paired {
                    let li = rem_run[k];
                    let ri = add_run[k];
                    rows.push(DiffRow {
                        left_line_no: Some(li + 1),
                        left_text: left_lines[li].to_owned(),
                        right_line_no: Some(ri + 1),
                        right_text: right_lines[ri].to_owned(),
                        kind: DiffLineKind::Changed,
                    });
                    changed += 1;
                }
                for &li in &rem_run[paired..] {
                    rows.push(DiffRow {
                        left_line_no: Some(li + 1),
                        left_text: left_lines[li].to_owned(),
                        right_line_no: None,
                        right_text: String::new(),
                        kind: DiffLineKind::Removed,
                    });
                    removed += 1;
                }
                for &ri in &add_run[paired..] {
                    rows.push(DiffRow {
                        left_line_no: None,
                        left_text: String::new(),
                        right_line_no: Some(ri + 1),
                        right_text: right_lines[ri].to_owned(),
                        kind: DiffLineKind::Added,
                    });
                    added += 1;
                }
            }
        }
    }

    let mut hunk_starts = Vec::new();
    let mut in_hunk = false;
    for (row_idx, row) in rows.iter().enumerate() {
        if row.kind != DiffLineKind::Equal {
            if !in_hunk {
                hunk_starts.push(row_idx);
                in_hunk = true;
            }
        } else {
            in_hunk = false;
        }
    }

    DiffReport {
        left_label: left_label.into(),
        right_label: right_label.into(),
        rows,
        added,
        removed,
        changed,
        truncated,
        hunk_starts,
    }
}

fn myers_diff(a: &[&str], b: &[&str]) -> (Vec<RawOp>, bool) {
    let n = a.len();
    let m = b.len();

    if n == 0 {
        return ((0..m).map(RawOp::Added).collect(), false);
    }
    if m == 0 {
        return ((0..n).map(RawOp::Removed).collect(), false);
    }

    let max_d = (n + m).min(MAX_DIFF_D);
    let offset = max_d;
    let mut v = vec![0u32; 2 * max_d + 1];
    let mut trace: Vec<Vec<u32>> = Vec::with_capacity(max_d.min(256));

    let mut found_d: Option<usize> = None;

    'outer: for d in 0..=max_d {
        let d_isize = d as isize;
        let mut k = -d_isize;
        while k <= d_isize {
            let k_idx = (offset as isize + k) as usize;
            let mut x = if d == 0 {
                0usize
            } else if k == -d_isize || (k != d_isize && v[k_idx - 1] < v[k_idx + 1]) {
                v[k_idx + 1] as usize
            } else {
                v[k_idx - 1] as usize + 1
            };
            let mut y = (x as isize - k) as usize;

            while x < n && y < m && a[x] == b[y] {
                x += 1;
                y += 1;
            }
            v[k_idx] = x as u32;

            if x >= n && y >= m {
                found_d = Some(d);
                break 'outer;
            }
            k += 2;
        }
        trace.push(v[(offset - d)..=(offset + d)].to_vec());
    }

    let Some(final_d) = found_d else {
        // Fallback when edit distance exceeds MAX_DIFF_D: emit deletions followed by additions
        // (paired into Changed rows by the caller) without risking OOM or UI freezes.
        let mut fallback = Vec::with_capacity(n + m);
        for i in 0..n {
            fallback.push(RawOp::Removed(i));
        }
        for j in 0..m {
            fallback.push(RawOp::Added(j));
        }
        return (fallback, true);
    };

    // Backtrack from (n, m) down to (0, 0).
    let mut ops = Vec::with_capacity(n.max(m) + final_d);
    let mut x = n;
    let mut y = m;

    for step in (1..=final_d).rev() {
        let prev_v = &trace[step - 1];
        let prev_offset = (step - 1) as isize;
        let step_isize = step as isize;
        let k = x as isize - y as isize;

        let prev_k = if k == -step_isize
            || (k != step_isize
                && prev_v[(k - 1 + prev_offset) as usize] < prev_v[(k + 1 + prev_offset) as usize])
        {
            k + 1
        } else {
            k - 1
        };

        let prev_x = prev_v[(prev_k + prev_offset) as usize] as usize;
        let prev_y = (prev_x as isize - prev_k) as usize;

        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            ops.push(RawOp::Equal(x, y));
        }

        if x == prev_x {
            y -= 1;
            ops.push(RawOp::Added(y));
        } else {
            x -= 1;
            ops.push(RawOp::Removed(x));
        }
    }

    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        ops.push(RawOp::Equal(x, y));
    }

    ops.reverse();
    (ops, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_inputs_report_no_differences() {
        let report = compute_diff("a", "one\ntwo\nthree", "b", "one\ntwo\nthree");
        assert!(report.is_identical());
        assert_eq!(report.rows.len(), 3);
        assert!(report.hunk_starts.is_empty());
    }

    #[test]
    fn pure_insert_and_delete() {
        let added = compute_diff("empty", "", "filled", "alpha\nbeta");
        assert_eq!(added.added, 2);
        assert_eq!(added.removed, 0);
        assert_eq!(added.changed, 0);
        assert_eq!(added.hunk_starts, vec![0]);

        let removed = compute_diff("filled", "alpha\nbeta", "empty", "");
        assert_eq!(removed.removed, 2);
        assert_eq!(removed.added, 0);
        assert_eq!(removed.hunk_starts, vec![0]);
    }

    #[test]
    fn pairs_adjacent_removals_and_additions_into_changed_rows() {
        let left = "fn main() {\n    let x = 1;\n    let y = 2;\n}\n";
        let right = "fn main() {\n    let x = 10;\n    let z = 3;\n    println!(\"{x}\");\n}\n";
        let report = compute_diff("saved", left, "active", right);
        assert!(!report.truncated);
        assert_eq!(report.changed, 2);
        assert_eq!(report.added, 1);
        assert_eq!(report.removed, 0);
        assert_eq!(report.hunk_starts, vec![1]);
        assert_eq!(report.rows[0].kind, DiffLineKind::Equal);
        assert_eq!(report.rows[1].kind, DiffLineKind::Changed);
        assert_eq!(report.rows[2].kind, DiffLineKind::Changed);
        assert_eq!(report.rows[3].kind, DiffLineKind::Added);
    }

    #[test]
    fn handles_multiple_disjoint_hunks() {
        let left = "a\nb\nc\nd\ne\nf";
        let right = "a\nB\nc\nd\nE\nf";
        let report = compute_diff("l", left, "r", right);
        assert_eq!(report.changed, 2);
        assert_eq!(report.hunk_starts, vec![1, 4]);
    }

    #[test]
    fn adversarial_huge_input_truncates_safely() {
        let mut left = String::new();
        let mut right = String::new();
        for i in 0..(MAX_DIFF_LINES + 500) {
            left.push_str(&format!("left_{i}\n"));
            right.push_str(&format!("right_{i}\n"));
        }
        let report = compute_diff("huge_l", &left, "huge_r", &right);
        assert!(report.truncated);
        assert!(report.rows.len() <= MAX_DIFF_LINES * 2);
    }
}

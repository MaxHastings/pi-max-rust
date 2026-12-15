//! Pure diff rendering for Build proposals.
//!
//! Given the before/after text of a proposed change, produce a unified diff
//! string the user can review. This module never touches the filesystem: it is
//! a pure function over `&str` inputs, so nothing can be written before the
//! user approves the change. The algorithm is an LCS-based line diff over lines
//! that carry their newline flag, implemented in-crate so `cargo test --offline`
//! needs no new dependencies.

use std::fmt::Write as _;

/// Context lines kept around each hunk of a unified diff.
const CONTEXT: usize = 3;

/// Standard marker for a line that is not newline-terminated.
const NO_NEWLINE_MARKER: &str = "\\ No newline at end of file";

/// One line of the text plus whether it ends with a newline. Carrying the flag
/// on the line is what makes "adding or removing just the final newline" a real
/// change instead of an invisible one.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Line<'a> {
    text: &'a str,
    newline: bool,
}

/// Render `before` -> `after` as a unified diff string.
///
/// Returns an empty string when the texts are identical. Each hunk is preceded
/// by the standard `@@ -a,b +c,d @@` header, with `-` for removed lines, `+`
/// for added lines and a leading space for context. When `before` or `after`
/// does not end with a newline, a `\ No newline at end of file` marker follows
/// that line on whichever side shows it, so applying the hunks reproduces
/// `after` exactly - including a change that is only the final newline.
///
/// Identical leading and trailing lines are skipped first and the remaining
/// middle is diffed with Hirschberg's divide-and-conquer LCS, which keeps only
/// two rows alive. An edit in a large file therefore costs a few lines rather
/// than a table the size of the file.
pub fn unified_diff(before: &str, after: &str) -> String {
    reviewed_diff(before, after).0
}

#[derive(Default)]
struct ChangedLines {
    count: usize,
    first: usize,
    last: usize,
}

impl ChangedLines {
    fn record(&mut self, offset: usize, count: usize) {
        if count == 0 {
            return;
        }
        if self.count == 0 {
            self.first = offset + 1;
        }
        self.count += count;
        self.last = offset + count;
    }

    fn describe(&self, action: &str, version: &str) -> String {
        match self.count {
            0 => format!("{action} 0"),
            1 => format!("{action} 1 ({version} line {})", self.first),
            n => format!("{action} {n} ({version} span {}–{})", self.first, self.last),
        }
    }
}

#[derive(Default)]
pub(crate) struct DiffStats {
    removed: ChangedLines,
    added: ChangedLines,
    /// Zero-based original rows removed by this diff, without context.
    pub(crate) removed_rows: Vec<usize>,
    /// Zero-based rows on the proposed side of each displayed hunk.
    pub(crate) proposed_rows: Vec<std::ops::Range<usize>>,
}

impl DiffStats {
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.added.count, self.removed.count)
    }
}

impl std::fmt::Display for DiffStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} · {}",
            self.removed.describe("Removed", "original"),
            self.added.describe("Added", "saved")
        )
    }
}

pub(crate) fn reviewed_diff(before: &str, after: &str) -> (String, DiffStats) {
    bounded_diff(before, after, usize::MAX).expect("unlimited diff")
}

pub(crate) fn bounded_diff(
    before: &str,
    after: &str,
    max_cells: usize,
) -> Option<(String, DiffStats)> {
    if before == after {
        return Some(Default::default());
    }
    let a = split_lines(before);
    let b = split_lines(after);

    // Skip the unchanged head and tail so the work stays proportional to the
    // size of the edit rather than the size of the file.
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head
        && tail < b.len() - head
        && a[a.len() - 1 - tail] == b[b.len() - 1 - tail]
    {
        tail += 1;
    }

    // Hirschberg bounds memory, but two edits at opposite ends can
    // still make the middle quadratic. Never silently truncate a review.
    if (a.len() - head - tail).saturating_mul(b.len() - head - tail) > max_cells {
        return None;
    }
    let mut ops = Vec::with_capacity(a.len() + b.len());
    ops.extend(std::iter::repeat_n(Op::Keep, head));
    diff_ops(&a[head..a.len() - tail], &b[head..b.len() - tail], &mut ops);
    ops.extend(std::iter::repeat_n(Op::Keep, tail));

    Some(render(&ops, &a, &b))
}

fn render(ops: &[Op], a: &[Line<'_>], b: &[Line<'_>]) -> (String, DiffStats) {
    let mut stats = DiffStats::default();
    let hunks = hunk_ranges(ops);
    let mut out = String::new();
    // Cursor over the op stream plus the current line index on each side, so no
    // per-hunk rescan and no second copy of the texts is needed.
    let mut pos = 0;
    let (mut ai, mut bi) = (0, 0);
    for &(start, len) in &hunks {
        while pos < start {
            match ops[pos] {
                Op::Keep => {
                    ai += 1;
                    bi += 1;
                }
                Op::Remove => ai += 1,
                Op::Add => bi += 1,
            }
            pos += 1;
        }
        let mut a_count = 0;
        let mut b_count = 0;
        for op in &ops[start..start + len] {
            match *op {
                Op::Keep => {
                    a_count += 1;
                    b_count += 1;
                }
                Op::Remove => a_count += 1,
                Op::Add => b_count += 1,
            }
        }
        stats.proposed_rows.push(bi..bi + b_count);
        let _ = writeln!(
            out,
            "@@ -{},{} +{},{} @@",
            if a_count == 0 { ai } else { ai + 1 },
            a_count,
            if b_count == 0 { bi } else { bi + 1 },
            b_count,
        );
        let mut i = start;
        while i < start + len {
            match ops[i] {
                Op::Keep => {
                    push_line(&mut out, ' ', &a[ai]);
                    ai += 1;
                    bi += 1;
                    i += 1;
                }
                _ => {
                    // Emit a whole change as its deletions first, then its
                    // additions. That is the unified diff convention, and it is
                    // what keeps a no-newline marker attached to the line it
                    // describes instead of stranded mid-hunk, which patch
                    // rejects.
                    let mut removed = 0;
                    let mut added = 0;
                    while i < start + len {
                        match ops[i] {
                            Op::Remove => removed += 1,
                            Op::Add => added += 1,
                            Op::Keep => break,
                        }
                        i += 1;
                    }
                    stats.removed.record(ai, removed);
                    stats.removed_rows.extend(ai..ai + removed);
                    stats.added.record(bi, added);
                    for _ in 0..removed {
                        push_line(&mut out, '-', &a[ai]);
                        ai += 1;
                    }
                    for _ in 0..added {
                        push_line(&mut out, '+', &b[bi]);
                        bi += 1;
                    }
                }
            }
        }
        pos = start + len;
    }
    (out, stats)
}

/// Split the op stream into hunks: each changed op keeps CONTEXT unchanged
/// lines around it, and overlapping windows merge into one hunk.
fn hunk_ranges(ops: &[Op]) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        if matches!(op, Op::Keep) {
            continue;
        }
        let start = i.saturating_sub(CONTEXT);
        let end = (i + CONTEXT + 1).min(ops.len());
        match ranges.last_mut() {
            Some(last) if last.0 + last.1 >= start => last.1 = last.1.max(end - last.0),
            _ => ranges.push((start, end - start)),
        }
    }
    ranges
}

/// Write one diff line, appending the standard marker when the source line has
/// no trailing newline.
fn push_line(out: &mut String, marker: char, line: &Line<'_>) {
    out.push(marker);
    out.push_str(line.text);
    out.push('\n');
    if !line.newline {
        out.push_str(NO_NEWLINE_MARKER);
        out.push('\n');
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Keep,
    Remove,
    Add,
}

/// Split into lines, keeping each line's newline flag: "a\n" -> [a + newline],
/// "a" -> [a without newline], "" -> [].
fn split_lines(text: &str) -> Vec<Line<'_>> {
    text.split_inclusive('\n')
        .map(|chunk| Line {
            text: chunk.strip_suffix('\n').unwrap_or(chunk),
            newline: chunk.ends_with('\n'),
        })
        .collect()
}

/// Append the LCS-based edit script turning `a` into `b` to `out`.
///
/// Hirschberg's divide and conquer: halving `a` and picking split points from
/// two reused rows keeps memory at O(len(b)) instead of an (n+1)*(m+1) table.
fn diff_ops(a: &[Line<'_>], b: &[Line<'_>], out: &mut Vec<Op>) {
    if a.is_empty() {
        out.extend(std::iter::repeat_n(Op::Add, b.len()));
        return;
    }
    if b.is_empty() {
        out.extend(std::iter::repeat_n(Op::Remove, a.len()));
        return;
    }
    if a.len() == 1 || b.len() == 1 {
        // One side is a single line, so matching it anywhere is optimal. The
        // unmatched lines on the other side are all added or all removed.
        let (needle, haystack, other) = if a.len() == 1 {
            (&a[0], b, Op::Add)
        } else {
            (&b[0], a, Op::Remove)
        };
        let single = if a.len() == 1 { Op::Remove } else { Op::Add };
        match haystack.iter().position(|line| line == needle) {
            Some(at) => {
                out.extend(std::iter::repeat_n(other, at));
                out.push(Op::Keep);
                out.extend(std::iter::repeat_n(other, haystack.len() - at - 1));
            }
            // Nothing matches: the one line on the short side is replaced by
            // every line on the long side.
            None => {
                out.push(single);
                out.extend(std::iter::repeat_n(other, haystack.len()));
            }
        }
        return;
    }

    let mid = a.len() / 2;
    let forward = lcs_row(&a[..mid], b);
    // LCS(a[mid..], b[j..]) is the LCS of the reversed halves, so one reversed
    // row supplies the score for every split point.
    let reversed_a: Vec<Line<'_>> = a[mid..].iter().rev().copied().collect();
    let reversed_b: Vec<Line<'_>> = b.iter().rev().copied().collect();
    let reversed = lcs_row(&reversed_a, &reversed_b);

    let mut split = 0;
    let mut best = 0;
    for j in 0..=b.len() {
        let total = forward[j] + reversed[b.len() - j];
        if total > best {
            best = total;
            split = j;
        }
    }
    diff_ops(&a[..mid], &b[..split], out);
    diff_ops(&a[mid..], &b[split..], out);
}

/// LCS length of `a` against every prefix of `b`: result[j] is the LCS of `a`
/// and `b[..j]`. Two rows are swapped, so memory stays linear.
fn lcs_row(a: &[Line<'_>], b: &[Line<'_>]) -> Vec<u32> {
    let mut previous = vec![0u32; b.len() + 1];
    let mut current = vec![0u32; b.len() + 1];
    for &line in a {
        current[0] = 0;
        for (j, candidate) in b.iter().enumerate() {
            current[j + 1] = if *candidate == line {
                previous[j] + 1
            } else {
                previous[j + 1].max(current[j])
            };
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_tracks_actual_changes_across_hunks_and_shifted_lines() {
        let (diff, stats) = reviewed_diff(
            "a\nb\n1\n2\n3\n4\n5\n6\n7\n8\nz\n",
            "a\nB\nC\n1\n2\n3\n4\n5\n6\n7\n8\nZ\n",
        );
        assert_eq!(diff.matches("@@ -").count(), 2);
        assert_eq!(
            stats.to_string(),
            "Removed 2 (original span 2–11) · Added 3 (saved span 2–12)"
        );
        assert_eq!(
            reviewed_diff("a\n", "a\n+new\n").1.to_string(),
            "Removed 0 · Added 1 (saved line 2)"
        );
        assert_eq!(
            reviewed_diff("-old\na", "a").1.to_string(),
            "Removed 1 (original line 1) · Added 0"
        );
    }

    #[test]
    fn identical_text_yields_no_diff() {
        assert_eq!(unified_diff("hello\n", "hello\n"), "");
    }

    #[test]
    fn changed_line_is_marked_minus_and_plus() {
        let d = unified_diff("a\nb\nc\n", "a\nB\nc\n");
        assert!(d.contains("-b"), "diff should show removed line: {d}");
        assert!(d.contains("+B"), "diff should show added line: {d}");
        assert!(
            d.contains(" a") && d.contains(" c"),
            "diff keeps context: {d}"
        );
        assert!(d.starts_with("@@ "), "diff has a hunk header: {d}");
        // Only readable diff text: no panic, no file involvement.
        assert!(d.chars().all(|c| !c.is_control() || c == '\n'));
    }

    #[test]
    fn pure_addition_and_removal() {
        let d = unified_diff("one\n", "one\ntwo\n");
        assert!(d.contains("+two"), "{d}");
        let d2 = unified_diff("one\ntwo\n", "one\n");
        assert!(d2.contains("-two"), "{d2}");
    }

    #[test]
    fn empty_to_content_and_back() {
        let d = unified_diff("", "first\n");
        assert!(d.contains("+first"), "{d}");
        assert_eq!(unified_diff("", ""), "");
    }

    #[test]
    fn adding_only_the_final_newline_is_a_real_change() {
        let d = unified_diff("a\nb", "a\nb\n");
        assert_eq!(
            d,
            "@@ -1,2 +1,2 @@\n a\n-b\n\\ No newline at end of file\n+b\n"
        );
        assert_eq!(apply("a\nb", &d), "a\nb\n");
    }

    #[test]
    fn removing_only_the_final_newline_is_a_real_change() {
        let d = unified_diff("a\nb\n", "a\nb");
        assert_eq!(
            d,
            "@@ -1,2 +1,2 @@\n a\n-b\n+b\n\\ No newline at end of file\n"
        );
        assert_eq!(apply("a\nb\n", &d), "a\nb");
    }

    #[test]
    fn replacing_the_last_line_keeps_its_missing_newline() {
        let d = unified_diff("こんにちは\n", "\u{1F980}");
        assert_eq!(
            d,
            "@@ -1,1 +1,1 @@\n-こんにちは\n+\u{1F980}\n\\ No newline at end of file\n"
        );
        assert_eq!(apply("こんにちは\n", &d), "\u{1F980}");
        // The other direction keeps the added newline.
        let back = unified_diff("\u{1F980}", "こんにちは\n");
        assert_eq!(apply("\u{1F980}", &back), "こんにちは\n");
    }

    #[test]
    fn a_change_lists_its_deletions_before_its_additions() {
        // Additions emitted first would strand the no-newline marker mid-hunk,
        // which patch rejects as malformed.
        let d = unified_diff("}\nfn main() {\n\n", "}!");
        assert_eq!(
            d,
            "@@ -1,3 +1,1 @@\n-}\n-fn main() {\n-\n+\u{7D}!\n\\ No newline at end of file\n"
        );
        assert_eq!(apply("}\nfn main() {\n\n", &d), "}!");
        let d2 = unified_diff("x\ny", "x\nz\nq\n");
        assert_eq!(
            d2,
            "@@ -1,2 +1,3 @@\n x\n-y\n\\ No newline at end of file\n+z\n+q\n"
        );
        assert_eq!(apply("x\ny", &d2), "x\nz\nq\n");
    }

    #[test]
    fn a_one_character_edit_in_a_large_file_stays_small() {
        let before: String = (0..2_500).map(|i| format!("line {i}\n")).collect();
        let after = before.replacen("line 1250", "LINE 1250", 1);
        let d = unified_diff(&before, &after);
        assert_eq!(
            d.lines().count(),
            9,
            "one hunk of 3+3 context and one change: {d}"
        );
        assert_eq!(d.matches('\n').count(), 9);
        assert!(d.contains("-line 1250") && d.contains("+LINE 1250"), "{d}");
        assert_eq!(apply(&before, &d), after);
    }

    /// One parsed line of a hunk body.
    struct BodyLine {
        kind: u8,
        text: String,
        newline: bool,
    }

    /// One parsed hunk: its old and new ranges plus the body lines.
    struct Hunk {
        old_start: usize,
        old_count: usize,
        new_count: usize,
        body: Vec<BodyLine>,
    }

    /// Rebuild the after text the way a patch applier would, checking the hunk
    /// headers and the no-newline markers instead of trusting them by eye.
    fn apply(before: &str, diff: &str) -> String {
        let source = split_lines(before);
        let mut result = String::new();
        let mut pos = 0;
        for hunk in parse(diff) {
            let shown = hunk
                .body
                .iter()
                .filter(|line| matches!(line.kind, b' ' | b'-'))
                .count();
            assert_eq!(
                shown, hunk.old_count,
                "header count does not match the body"
            );
            let added = hunk
                .body
                .iter()
                .filter(|line| matches!(line.kind, b' ' | b'+'))
                .count();
            assert_eq!(
                added, hunk.new_count,
                "header count does not match the body"
            );
            let target = if hunk.old_count == 0 {
                hunk.old_start
            } else {
                hunk.old_start - 1
            };
            while pos < target {
                push_source(&mut result, &source[pos]);
                pos += 1;
            }
            for line in &hunk.body {
                match line.kind {
                    b' ' => {
                        result.push_str(&line.text);
                        if line.newline {
                            result.push('\n');
                        }
                        pos += 1;
                    }
                    b'-' => pos += 1,
                    b'+' => {
                        result.push_str(&line.text);
                        if line.newline {
                            result.push('\n');
                        }
                    }
                    _ => {}
                }
            }
        }
        while pos < source.len() {
            push_source(&mut result, &source[pos]);
            pos += 1;
        }
        result
    }

    fn push_source(result: &mut String, line: &Line<'_>) {
        result.push_str(line.text);
        if line.newline {
            result.push('\n');
        }
    }

    /// Parse the diff into hunks, keeping each body line's newline state.
    fn parse(diff: &str) -> Vec<Hunk> {
        let mut hunks: Vec<Hunk> = Vec::new();
        for line in diff.lines() {
            if let Some(header) = line.strip_prefix("@@ ") {
                let (old, rest) = header.split_once(' ').expect("hunk header has a new range");
                let new = rest.split(' ').next().expect("hunk header has a new range");
                hunks.push(Hunk {
                    old_start: range_number(old, 0),
                    old_count: range_number(old, 1),
                    new_count: range_number(new, 1),
                    body: Vec::new(),
                });
                continue;
            }
            if line == NO_NEWLINE_MARKER {
                // The marker rewrites the entry above it: that line had no
                // newline, whatever marker introduced it.
                let last = hunks.last_mut().expect("a marker follows a body line");
                if let Some(top) = last.body.last_mut() {
                    top.newline = false;
                }
                continue;
            }
            let Some(kind) = line.as_bytes().first().copied() else {
                continue;
            };
            if !matches!(kind, b' ' | b'-' | b'+') {
                continue;
            }
            let last = hunks.last_mut().expect("a body line follows a hunk header");
            last.body.push(BodyLine {
                kind,
                text: line[1..].to_string(),
                newline: true,
            });
        }
        hunks
    }

    /// Read one part of a `a,b` range; a missing count means a single line.
    fn range_number(range: &str, index: usize) -> usize {
        range
            .trim_start_matches(['-', '+'])
            .split(',')
            .nth(index)
            .and_then(|part| part.parse().ok())
            .unwrap_or(if index == 0 { 0 } else { 1 })
    }
}

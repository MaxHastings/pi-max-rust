//! Match locations guide follow-up reads. Only complete returned source
//! rows go into Evidence, never file counts or line numbers on their own.
use serde_json::json;

pub(super) fn row(path: &str, file: usize, first: bool, n: usize, line: &str) -> String {
    let mut row = String::new();
    if first {
        row = format!("File {} {}\n", file + 1, json!(path));
    }
    row.push_str(&format!("{}\n", json!([n, line])));
    row
}

struct Matches<'a> {
    file: usize,
    count: usize,
    first: usize,
    bytes: usize,
    rows: Vec<(usize, &'a str, usize)>,
}

pub(super) fn find(
    files: &[(String, String)],
    term: &str,
    only: Option<usize>,
    limit: usize,
    mut add: impl FnMut(usize, usize, &str) -> bool,
) -> String {
    let term = term.to_ascii_lowercase();
    let mut hits = Vec::new();
    let mut total = 0;
    let mut truncated = false;
    for (file, (path, source)) in files.iter().enumerate() {
        if only.is_some_and(|id| id != file) {
            continue;
        }
        let mut group = Matches {
            file,
            count: 0,
            first: 0,
            bytes: 0,
            rows: Vec::new(),
        };
        for (i, line) in source.lines().enumerate() {
            if !line.to_ascii_lowercase().contains(&term) {
                continue;
            }
            if group.count == 0 {
                group.first = i + 1;
            }
            group.count += 1;
            // Bound stored rows per file even for very common terms. A long
            // line need not prevent shorter matches later in that file.
            let left = limit - group.bytes;
            if line.len() < left {
                let cost = row(path, file, group.rows.is_empty(), i + 1, line).len();
                if cost <= left {
                    group.bytes += cost;
                    group.rows.push((i + 1, line, cost));
                }
            }
        }
        if group.count > 0 {
            total += group.bytes;
            truncated |= group.count != group.rows.len();
            hits.push(group);
        }
    }
    // Preserve the original wire format when all matching lines fit.
    let mut map = String::new();
    if truncated || total > limit {
        map.push_str("Locations [file,matching lines,first line] (read for context):\n");
        for group in &hits {
            map.push_str(&format!(
                "[{},{},{}]\n",
                group.file + 1,
                group.count,
                group.first
            ));
        }
        if map.len() > limit {
            map = "Matching files: ".into();
            for group in &hits {
                map.push_str(&format!("{} ", group.file + 1));
            }
            map.push('\n');
            if map.len() > limit {
                // Never truncate in the middle of a file number.
                return "…".into();
            }
        }
    }
    let mut remaining = limit.saturating_sub(map.len());
    let mut groups = hits.len();
    for group in hits {
        let mut share = if map.is_empty() {
            remaining
        } else {
            remaining / groups
        };
        for (n, line, cost) in group.rows {
            if cost > share || !add(group.file, n, line) {
                break;
            }
            share -= cost;
            remaining -= cost;
        }
        groups -= 1;
    }
    map
}

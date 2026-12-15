//! Match locations guide follow-up reads. Only complete returned source
//! rows go into Evidence, never file counts or line numbers on their own.
use serde_json::json;
use std::collections::HashMap;

// Split snake_case and lowerCamelCase alike. Only words from the user's
// request and their positions can appear in these navigation hints.
pub(super) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .flat_map(|mut word| {
            std::iter::from_fn(move || {
                if word.is_empty() {
                    return None;
                }
                let end = word
                    .as_bytes()
                    .windows(2)
                    .position(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase())
                    .map_or(word.len(), |i| i + 1);
                let (part, rest) = word.split_at(end);
                word = rest;
                Some(part)
            })
        })
}

// A common word in one large file must not crowd out a caller in a
// different language. Count distinct files, not repeated occurrences.
pub(super) type Locations = (usize, Vec<(String, usize)>);

pub(super) fn locations(files: &[(String, String)], question: &str) -> Vec<Locations> {
    let mut terms = HashMap::new();
    for word in words(question).filter(|s| (4..=40).contains(&s.len())) {
        terms.entry(word.to_ascii_lowercase()).or_insert(0usize);
        if terms.len() == 48 {
            break;
        }
    }
    if terms.is_empty() {
        return vec![];
    }
    let mut hits = Vec::new();
    for (index, (_, text)) in files.iter().enumerate() {
        let mut first = HashMap::new();
        for (i, line) in text.lines().enumerate() {
            for word in words(line).filter(|s| (4..=40).contains(&s.len())) {
                let key = word.to_ascii_lowercase();
                if let Some(count) = terms.get_mut(&key) {
                    first.entry(key).or_insert_with(|| {
                        *count += 1;
                        i + 1
                    });
                }
            }
        }
        if !first.is_empty() {
            hits.push((index + 1, first.into_iter().collect::<Vec<_>>()));
        }
    }
    for (_, matches) in &mut hits {
        matches.sort_by(|a, b| (terms[&a.0], a.1, &a.0).cmp(&(terms[&b.0], b.1, &b.0)));
        matches.truncate(3);
    }
    hits.sort_by_key(|(_, matches)| {
        std::cmp::Reverse(
            matches
                .iter()
                .map(|(word, _)| 1024 / terms[word])
                .sum::<usize>(),
        )
    });
    hits.truncate(8);
    hits
}

pub(super) fn row(path: &str, file: usize, first: bool, n: usize, line: &str) -> String {
    let mut row = String::new();
    if first {
        row = format!("File {} {}\n", file + 1, json!(path));
    }
    row.push_str(&format!("{}\n", json!([n, line])));
    row
}

// Navigation never enters Evidence. Only complete source rows can support
// a citation or authorize an edit. A page cursor is a snapshot file number.
pub(super) fn paths(
    files: &[(String, String)],
    term: &str,
    first: usize,
    limit: usize,
) -> (String, String) {
    let term = term.to_ascii_lowercase();
    let mut page = String::new();
    let mut count = 0;
    for (i, (path, source)) in files.iter().enumerate().skip(first) {
        if !path.to_ascii_lowercase().contains(&term) {
            continue;
        }
        let row = format!("{}\n", json!([i + 1, path, source.lines().count()]));
        if page.len() + row.len() + 64 > limit {
            if count == 0 {
                return (
                    "Path too long for this page. Try a single lookup.\n".into(),
                    "Search · Path too long".into(),
                );
            }
            page.push_str(&format!("More matches. Continue from file {}.\n", i + 1));
            break;
        }
        page.push_str(&row);
        count += 1;
    }
    if count == 0 {
        page.push_str("No matching paths.\n");
    }
    let unit = if count == 1 { "path" } else { "paths" };
    (page, format!("Search · {count} matching {unit}"))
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
                // Keep the result useful when even the IDs don't fit.
                return format!(
                    "{} files matched. Narrow the search or use paths.",
                    hits.len()
                );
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

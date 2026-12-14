//! Local file palette. Only names and metadata are indexed. Opening a
//! selected file reads one snapshot, held until another open or dismissal.
//! This index cannot be used as a disclosure or task grant.
use super::{
    catalog::{entries, Filter, Identity},
    read_file, ID, MAX_BYTES,
};
use serde_json::{json, Value};
use std::{fmt::Write, path::Path, sync::atomic::Ordering};

pub(in crate::desktop) struct Browser {
    id: String,
    names: Vec<(String, Identity)>,
    document: Option<(usize, String)>,
}

impl Browser {
    pub(in crate::desktop) fn list(root: &Path, folder: &str) -> Result<Self, String> {
        Ok(Self {
            id: format!("browser-{}", ID.fetch_add(1, Ordering::Relaxed)),
            names: entries(root, folder, Filter::Browse)?,
            document: None,
        })
    }

    pub(in crate::desktop) fn matches(&self, id: &Value) -> bool {
        id == &self.id
    }

    pub(in crate::desktop) fn search(&self, query: &str) -> Value {
        let query = query.trim().to_ascii_lowercase();
        let terms: Vec<_> = query.split_whitespace().collect();
        if terms.len() > 16 || query.len() > 1024 {
            return json!({"browser":self.id,"error":"Use up to 16 search terms and 1,024 bytes."});
        }
        let abbreviated = terms.len() == 1 && query.chars().count() >= 3;
        let mut hits = Vec::new();
        for (index, (name, _)) in self.names.iter().enumerate() {
            let path = name.to_ascii_lowercase();
            let loose = !terms.iter().all(|term| path.contains(term));
            if loose && !(abbreviated && subsequence(&query, &path)) {
                continue;
            }
            let leaf = path.rsplit('/').next().unwrap_or(&path);
            let rank = if loose {
                6
            } else if query.is_empty() || path == query {
                0
            } else if leaf == query {
                1
            } else if leaf.rsplit_once('.').is_some_and(|(stem, _)| stem == query) {
                2
            } else if leaf.starts_with(&query) {
                3
            } else if leaf.contains(&query) {
                4
            } else {
                5
            };
            hits.push((rank, index));
        }
        let total = hits.len();
        hits.sort_unstable();
        let results: Vec<_> = hits
            .into_iter()
            .take(80)
            .map(|(_, i)| json!([i.to_string(), self.names[i].0]))
            .collect();
        json!({"browser":self.id, "matches":json!(results).to_string(), "count":total.to_string()})
    }

    pub(in crate::desktop) fn page(&mut self, root: &Path, input: &Value) -> Result<Value, String> {
        let index = input["index"]
            .as_str()
            .and_then(|n| n.parse::<usize>().ok())
            .ok_or("Select a file.")?;
        let (name, expected) = self.names.get(index).ok_or("Select a listed file.")?;
        if input["op"] == "browse_open" {
            self.document = None;
            let mut room = MAX_BYTES;
            let text = read_file(&root.join(name), &mut room, Some(expected))?
                .ok_or("File unavailable. List paths again.")?;
            self.document = Some((index, text));
        }
        let (_, text) = self
            .document
            .as_ref()
            .filter(|(i, _)| *i == index)
            .ok_or("Open the file again.")?;
        let line = input["line"]
            .as_str()
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        page(name, text, line, input["find"].as_str().unwrap_or(""))
    }
}

/// Matches a term as an in-order subsequence so an abbreviated query such as
/// `dskbrs` still finds `src/desktop/investigation/browser.rs`.
fn subsequence(term: &str, path: &str) -> bool {
    let mut rest = path.chars();
    term.chars().all(|c| rest.by_ref().any(|h| h == c))
}

fn page(name: &str, text: &str, mut line: usize, find: &str) -> Result<Value, String> {
    let count = text.lines().count();
    if line == 0 || line > count {
        return Err(format!("Choose a line from 1 to {count}."));
    }
    if !find.is_empty() {
        let mut first = None;
        let mut next = None;
        for (i, row) in text.lines().enumerate() {
            if row.contains(find) {
                first.get_or_insert(i + 1);
                if i + 1 > line {
                    next = Some(i + 1);
                    break;
                }
            }
        }
        line = next.or(first).ok_or("No exact match in this snapshot.")?;
    }
    let start = line.saturating_sub(5).max(1);
    let end = (start + 99).min(count);
    let mut lines = String::new();
    let mut excerpt = format!("Local snapshot of {name} (untrusted)\n");
    for (i, row) in text.lines().enumerate().take(end).skip(start - 1) {
        let number = i + 1;
        let mark = if number == line { "›" } else { " " };
        writeln!(lines, "{mark} {number:>5}  {row}").unwrap();
        if number.abs_diff(line) <= 4 {
            writeln!(excerpt, "{number}  {row}").unwrap();
        }
    }
    let mut result = json!({"file":name,"line":line.to_string(),"text":lines,
        "position":format!("Lines {start}–{end} of {count}"),"excerpt":excerpt});
    if start > 1 {
        result["previous"] = json!(line.saturating_sub(95).max(1).to_string());
    }
    if end < count {
        result["next"] = json!((end + 1).to_string());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn local_index_is_broader_than_task_catalog_and_ranks_leaf_matches() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["a/b/c/d", "node_modules", "build", ".hidden", "target"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("notes"), "hello").unwrap();
        }
        fs::write(root.join("note.rs"), "one").unwrap();
        fs::write(root.join("a-note.rs"), "two").unwrap();
        fs::write(root.join("binary"), [255]).unwrap();
        fs::write(root.join("oversize"), vec![0u8; MAX_BYTES + 1]).unwrap();
        fs::hard_link(root.join("binary"), root.join("another")).unwrap();
        symlink(root.join("a"), root.join("shortcut")).unwrap();
        let browser = Browser::list(&root, "").unwrap();
        assert_eq!(browser.names.len(), 3);
        assert_eq!(entries(&root, "", Filter::Sources("")).unwrap().len(), 2);
        let result = browser.search("NOTE");
        assert!(browser.matches(&result["browser"]));
        assert_eq!(result["count"], "3");
        let matches: Value = serde_json::from_str(result["matches"].as_str().unwrap()).unwrap();
        assert_eq!(matches[0][1], "note.rs");
        assert_eq!(browser.search("NOTES c/d")["count"], "1");
        assert!(Browser::list(&root, "shortcut").is_err());
        assert!(Browser::list(&root, "../").is_err());
    }

    #[test]
    fn abbreviated_paths_rank_after_exact_matches_and_keep_multiword_filters() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("src/desktop/investigation")).unwrap();
        fs::write(root.join("src/desktop/investigation/browser.rs"), "x").unwrap();
        fs::write(root.join("dsk.rs"), "x").unwrap();
        fs::create_dir_all(root.join("z/dsk")).unwrap();
        fs::write(root.join("z/dsk/name.rs"), "x").unwrap();
        let browser = Browser::list(&root, "").unwrap();
        let loose = browser.search("DSKBRS");
        assert_eq!(loose["count"], "1");
        let rows: Value = serde_json::from_str(loose["matches"].as_str().unwrap()).unwrap();
        assert_eq!(rows[0][1], "src/desktop/investigation/browser.rs");
        let tight: Value =
            serde_json::from_str(browser.search("dsk")["matches"].as_str().unwrap()).unwrap();
        assert_eq!(tight[0][1], "dsk.rs");
        assert_eq!(tight[1][1], "z/dsk/name.rs");
        assert_eq!(tight[2][1], "src/desktop/investigation/browser.rs");
        assert_eq!(browser.search("dskbrs src")["count"], "0");
        assert_eq!(browser.search("ds")["count"], "2");
    }

    #[test]
    fn paging_and_find_use_one_snapshot_and_a_refresh_requires_new_selection() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let text = format!("hit first\n{}hit last\n", "more\n".repeat(198));
        fs::write(root.join("sample"), text).unwrap();
        let mut browser = Browser::list(&root, "").unwrap();
        let mut request = json!({"index":"0","line":"1","op":"browse_page"});
        assert!(browser.page(&root, &request).is_err());
        request["op"] = json!("browse_open");
        let first = browser.page(&root, &request).unwrap();
        assert_eq!(first["next"], "101");
        assert!(first["previous"].is_null());
        assert_eq!(first["text"].as_str().unwrap().lines().count(), 100);
        assert_eq!(first["excerpt"].as_str().unwrap().lines().count(), 6);
        fs::write(root.join("sample"), "replacement").unwrap();
        request["op"] = json!("browse_page");
        request["find"] = json!("hit");
        let found = browser.page(&root, &request).unwrap();
        assert_eq!(found["line"], "200");
        assert!(found["next"].is_null());
        assert!(found["excerpt"].as_str().unwrap().contains("200  hit last"));
        request["line"] = found["line"].clone();
        assert_eq!(browser.page(&root, &request).unwrap()["line"], "1");
        request["op"] = json!("browse_open");
        assert!(browser.page(&root, &request).is_err());
        let refreshed = Browser::list(&root, "").unwrap();
        let oversized = browser.search(&"word ".repeat(17));
        assert!(oversized["error"].is_string());
        assert!(browser.matches(&oversized["browser"]));
        assert!(!refreshed.matches(&browser.search("")["browser"]));
    }

    #[test]
    fn bounded_results_and_no_link_or_binary_read_after_indexing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for i in 0..510 {
            fs::write(root.join(format!("path{i:03}.rs")), "plain").unwrap();
        }
        fs::write(root.join("binary"), [0]).unwrap();
        assert!(entries(&root, "", Filter::Sources("rs")).is_err());
        let mut browser = Browser::list(&root, ".").unwrap();
        let result = browser.search("");
        assert_eq!(result["count"], "511");
        let rows: Vec<[String; 2]> =
            serde_json::from_str(result["matches"].as_str().unwrap()).unwrap();
        assert_eq!(rows.len(), 80);
        fs::rename(root.join("path000.rs"), root.join("elsewhere")).unwrap();
        symlink(root.join("elsewhere"), root.join("path000.rs")).unwrap();
        for index in ["0", "1", "511"] {
            assert!(browser
                .page(&root, &json!({"op":"browse_open","index":index,"line":"1"}))
                .is_err());
        }
        assert!(browser.document.is_none());
    }
}

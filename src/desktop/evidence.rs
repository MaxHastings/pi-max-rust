//! Local evidence for a reply. The model never selects a path, and listing a
//! folder never opens a child file. Results are copied once, not read on Send.
use crate::{is_hidden_search_entry, read_under_search_cap, MAX_EXCERPT_LENGTH};
use std::{fs, path::Path};

pub(super) fn check_path(name: &str) -> Result<(), String> {
    if name.chars().any(char::is_control)
        || name
            .split('/')
            .any(|part| part.is_empty() || is_hidden_search_entry(part.as_ref()))
    {
        return Err(
            "Use a relative path without hidden entries, target, or parent traversal.".into(),
        );
    }
    Ok(())
}

pub(super) fn directory(root: &Path, name: &str) -> Result<std::path::PathBuf, String> {
    let mut dir = root.to_owned();
    if !name.is_empty() {
        check_path(name)?;
        for part in name.split('/') {
            dir.push(part);
            let meta = dir.symlink_metadata().map_err(|e| e.to_string())?;
            if !meta.is_dir() {
                return Err("Choose a project folder, not a file or link.".into());
            }
        }
    }
    Ok(dir)
}

pub(super) fn folder(root: &Path, name: &str) -> Result<String, String> {
    let dir = directory(root, name)?;
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.file_type().map_err(|e| e.to_string())?;
        if !(kind.is_dir() || kind.is_file()) || is_hidden_search_entry(&entry.file_name()) {
            continue;
        }
        let Ok(mut text) = entry.file_name().into_string() else {
            continue;
        };
        if text.chars().any(char::is_control) {
            continue;
        }
        if kind.is_dir() {
            text.push('/');
        }
        names.push(text);
        if names.len() > 500 {
            return Err("More than 500 entries. Choose a smaller folder.".into());
        }
    }
    names.sort();
    if names.is_empty() {
        return Err("No visible files or folders.".into());
    }
    let folder = if name.is_empty() { "." } else { name };
    bounded(format!(
        "Folder {folder}/ (names only, untrusted):\n{}",
        names.join("\n")
    ))
}

// Suggestions are inert until the user selects a scope and requests a local
// search. A malformed suggestion remains ordinary, untrusted chat text.
pub(super) fn reply_fields(reply: &str) -> serde_json::Value {
    use serde_json::json;
    if let Ok([intent, extension, query, reason]) = serde_json::from_str::<[String; 4]>(reply) {
        if intent == "search"
            && valid_extension(&extension)
            && extension.len() <= 20
            && !query.trim().is_empty()
            && query.chars().count() <= 120
            && !reason.trim().is_empty()
            && reason.chars().count() <= 360
            && !query.chars().chain(reason.chars()).any(char::is_control)
        {
            return json!({"reply":reason,"suffix":extension,"query":query});
        }
    }
    json!({"reply":reply})
}

pub(super) fn valid_extension(suffix: &str) -> bool {
    !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
}

fn literal(query: &str, match_case: bool) -> Result<impl Fn(&str) -> bool + '_, String> {
    if query.trim().is_empty() || query.chars().any(char::is_control) {
        return Err("Enter one literal search term.".into());
    }
    let folded = query.to_ascii_lowercase();
    Ok(move |line: &str| {
        if match_case {
            line.contains(query)
        } else {
            line.to_ascii_lowercase().contains(&folded)
        }
    })
}

pub(super) fn locate(
    root: &Path,
    folder: &str,
    suffix: &str,
    query: &str,
    match_case: bool,
) -> Result<String, String> {
    let suffix = suffix.trim_start_matches('.');
    if !valid_extension(suffix) {
        return Err("Enter one file extension such as rs or swift.".into());
    }
    let matches = literal(query, match_case)?;
    if folder.is_empty() {
        return Err("Name a folder or type . for the whole project.".into());
    }
    let folder = if folder == "." { "" } else { folder };
    let dir = directory(root, folder)?;
    let hits = crate::search_files(
        &dir,
        matches,
        |path| {
            path.extension().and_then(|s| s.to_str()) == Some(suffix)
                && path
                    .to_str()
                    .is_some_and(|s| !s.contains('\\') && !s.chars().any(char::is_control))
        },
        |_| String::new(),
    )
    .map_err(|e| e.to_string())?;
    if hits.is_empty() {
        return Err("No matches in the searchable files in this scope.".into());
    }
    if hits.len() >= crate::MAX_SEARCH_MATCHES {
        return Err("At least 200 matches. Narrow the folder or search term.".into());
    }
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let locations = hits
        .into_iter()
        .map(|hit| format!("{prefix}{}:{}", hit.relative_path, hit.line_number))
        .collect::<Vec<_>>();
    bounded(locations.join("\n"))
}

fn bounded(text: String) -> Result<String, String> {
    if text.encode_utf16().count() > MAX_EXCERPT_LENGTH {
        return Err("Preview too large. Narrow the selection.".into());
    }
    Ok(text)
}

pub(super) fn tail(root: &Path, name: &str) -> Result<String, String> {
    let text = source_text(root, name)?;
    let count = text.lines().count();
    if count == 0 {
        return Err("This file is empty.".into());
    }
    snapshot(
        text.lines()
            .enumerate()
            .skip(count.saturating_sub(10))
            .map(|(i, line)| format!("{name}:{}: {line}", i + 1))
            .collect(),
    )
}

pub(super) fn lines(root: &Path, name: &str, query: &str, range: bool) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() || query.chars().any(char::is_control) {
        return Err("Enter a line range or search text.".into());
    }
    let bounds = if range {
        let (first, last) = query.split_once('-').unwrap_or((query, query));
        let parse = |n: &str| {
            n.trim()
                .parse::<usize>()
                .map_err(|_| "Enter a line number or range such as 12-16.")
        };
        let (a, b) = (parse(first)?, parse(last)?);
        if a == 0 || b < a || b - a >= 10 {
            return Err("Choose 1 to 10 consecutive lines starting at line 1 or later.".into());
        }
        Some(a..=b)
    } else {
        None
    };
    let text = source_text(root, name)?;
    let mut selected = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let n = index + 1;
        if bounds
            .as_ref()
            .map_or_else(|| line.contains(query), |r| r.contains(&n))
        {
            selected.push(format!("{name}:{n}: {line}"));
            if selected.len() > 10 {
                return Err(
                    "More than 10 matches. Use a more specific phrase or line range.".into(),
                );
            }
        }
    }
    if bounds.is_some_and(|r| r.count() != selected.len()) {
        return Err("Range extends beyond this file.".into());
    }
    if selected.is_empty() {
        return Err("No matches in this file.".into());
    }
    snapshot(selected)
}

pub(super) fn source_text(root: &Path, name: &str) -> Result<String, String> {
    check_path(name)?;
    let text = read_under_search_cap(root, Path::new(name)).map_err(|e| e.to_string())?;
    if text.contains('\0') {
        return Err("Choose a text file.".into());
    }
    Ok(text)
}

// Recheck the location in the same snapshot used for the preview.
pub(super) fn context(
    root: &Path,
    location: &str,
    query: &str,
    match_case: bool,
) -> Result<String, String> {
    let (name, number) = location.rsplit_once(':').ok_or("Choose a search result.")?;
    let index = number
        .parse::<usize>()
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or("Invalid line number.")?;
    let matches = literal(query, match_case)?;
    let text = source_text(root, name)?;
    let start = index.saturating_sub(4);
    let lines: Vec<_> = text.lines().skip(start).take(index - start + 5).collect();
    if !lines.get(index - start).is_some_and(|line| matches(line)) {
        return Err("This line no longer matches. Search again for current locations.".into());
    }
    snapshot(
        lines
            .into_iter()
            .enumerate()
            .map(|(i, line)| format!("{name}:{}: {line}", start + i + 1))
            .collect(),
    )
}

fn snapshot(selected: Vec<String>) -> Result<String, String> {
    bounded(format!(
        "Selected project lines (untrusted snapshot):\n{}",
        selected.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_only_prefill_literal_text_and_extension() {
        let valid = reply_fields(r#"["search","rs","event","Check event delivery"]"#);
        assert_eq!(valid["query"], "event");
        assert_eq!(valid["suffix"], "rs");
        assert!(valid.get("folder").is_none());
        for raw in [
            r#"["search","../rs","x","reason"]"#,
            r#"["search","rs","x","reason","src"]"#,
            r#"["search","rs","x\ny","reason"]"#,
            r#"["run","rs","term","reason"]"#,
            r#"["search","rs"," ","reason"]"#,
            "Answer",
        ] {
            assert_eq!(reply_fields(raw), serde_json::json!({"reply":raw}));
        }
    }

    #[test]
    fn log_tail_preserves_line_numbers_and_read_limits() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("check.log");
        let read = || tail(t.path(), "check.log");
        fs::write(
            &path,
            "private\n".to_owned() + &"out\r\n".repeat(9) + "failure\n",
        )
        .unwrap();
        let output = read().unwrap();
        assert!(!output.contains("private"));
        assert_eq!(output.lines().count(), 11);
        assert!(output.ends_with("check.log:11: failure"));
        fs::write(&path, "short").unwrap();
        assert!(read().unwrap().ends_with("check.log:1: short"));
        for invalid in ["".into(), "x".repeat(MAX_EXCERPT_LENGTH), "a\0b".into()] {
            fs::write(&path, invalid).unwrap();
            assert!(read().is_err());
        }
        assert!(tail(t.path(), "../check.log").is_err());
    }

    #[test]
    fn names_do_not_include_contents_or_nested_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/a.rs"), "first\n  send(data);\nlast").unwrap();
        fs::write(root.join(".env"), "secret").unwrap();
        std::os::unix::fs::symlink(root.join("src"), root.join("other")).unwrap();
        assert_eq!(
            folder(root, "").unwrap(),
            "Folder ./ (names only, untrusted):\nsrc/"
        );
        assert!(folder(root, "src").unwrap().ends_with("\na.rs"));
        for path in ["other", "../src", "/src", "src/.."] {
            assert!(folder(root, path).is_err());
        }
        for path in ["other/a.rs", ".env", "../a.rs"] {
            assert!(lines(root, path, "1", true).is_err());
        }
        let snapshot = lines(root, "src/a.rs", "send", false).unwrap();
        assert!(snapshot.ends_with("\nsrc/a.rs:2:   send(data);"));
        assert!(!snapshot.contains("first"));
        assert!(lines(root, "src/a.rs", "1-2", true)
            .unwrap()
            .contains("a.rs:1: first"));
        fs::write(root.join("src/a.rs"), "changed").unwrap();
        assert!(!snapshot.contains("changed"));
    }
    #[test]
    fn locate_lists_only_scoped_locations() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        fs::create_dir_all(r.join("a/sub")).unwrap();
        fs::create_dir_all(r.join("a/target")).unwrap();
        for name in [
            "other.rs",
            "a/.private.rs",
            "a/sub/part.rs",
            "a/sub/part.md",
            "a/target/b.rs",
        ] {
            fs::write(r.join(name), "skip\nprivate marker\n").unwrap();
        }
        std::os::unix::fs::symlink(r.join("other.rs"), r.join("a/sub/link.rs")).unwrap();
        std::os::unix::fs::symlink(r.join("a/sub"), r.join("alias")).unwrap();
        assert_eq!(
            locate(r, "a", ".rs", "marker", true).unwrap(),
            "a/sub/part.rs:2"
        );
        assert_eq!(
            locate(r, ".", "rs", "marker", true).unwrap(),
            "a/sub/part.rs:2\nother.rs:2"
        );
        for path in ["alias", "../outside", "", "a/target"] {
            assert!(locate(r, path, "rs", "marker", true).is_err());
        }
        assert!(locate(r, "a", "*", "marker", true).is_err());
        assert!(locate(r, "a", "rs", "", true).is_err());
        assert!(locate(r, "a", "rs", "MARKER", true).is_err());
        assert_eq!(
            locate(r, "a", "rs", "MaRkEr", false).unwrap(),
            "a/sub/part.rs:2"
        );
        assert!(locate(r, "a", "RS", "marker", false).is_err());
    }

    #[test]
    fn context_checks_the_current_anchor_and_stays_within_four_lines() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let file = r.join("x.rs");
        fs::write(
            &file,
            (1..=11).map(|n| format!("Line {n}\n")).collect::<String>(),
        )
        .unwrap();
        let read = |hit| context(r, hit, "line", false);
        let middle = read("x.rs:6").unwrap();
        assert_eq!(middle.lines().count(), 10);
        assert!(middle.lines().nth(1).unwrap().starts_with("x.rs:2:"));
        assert!(middle.ends_with("x.rs:10: Line 10"));
        for edge in ["x.rs:1", "x.rs:11"] {
            assert_eq!(read(edge).unwrap().lines().count(), 6);
        }
        for invalid in [
            "x.rs:0",
            "x.rs:12",
            "x.rs:18446744073709551615",
            "../x.rs:6",
            "x.rs",
        ] {
            assert!(read(invalid).is_err());
        }
        assert!(context(r, "x.rs:6", "line", true).is_err());
        fs::write(&file, "unrelated").unwrap();
        assert!(read("x.rs:1").unwrap_err().contains("no longer"));
        fs::write(&file, format!("Line {}", "a".repeat(MAX_EXCERPT_LENGTH))).unwrap();
        assert!(read("x.rs:1").is_err());
    }

    #[test]
    fn never_silently_shortens_a_selection() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        fs::write(root.join("file"), "line\n".repeat(11)).unwrap();
        for query in ["0", "2-1", "2-12", "1-11", "1-", ""] {
            assert!(lines(root, "file", query, true).is_err());
        }
        assert!(lines(root, "file", "line", false).is_err());
        assert_eq!(
            lines(root, "file", "2-11", true).unwrap().lines().count(),
            11
        );
        fs::write(root.join("file"), "a".repeat(16000)).unwrap();
        assert!(lines(root, "file", "1", true).is_err());
    }
}

//! Local evidence for a reply. The model never selects a path, and listing a
//! folder never opens a child file. Results are copied once, not read on Send.
use crate::{is_hidden_search_entry, read_under_search_cap, MAX_EXCERPT_LENGTH};
use std::{fs, path::Path};

fn check_path(name: &str) -> Result<(), String> {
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

pub(super) fn folder(root: &Path, name: &str) -> Result<String, String> {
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

fn bounded(text: String) -> Result<String, String> {
    if text.encode_utf16().count() > MAX_EXCERPT_LENGTH {
        return Err("Preview too large. Narrow the selection.".into());
    }
    Ok(text)
}

pub(super) fn lines(root: &Path, name: &str, query: &str, range: bool) -> Result<String, String> {
    check_path(name)?;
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
    let text = read_under_search_cap(root, Path::new(name)).map_err(|e| e.to_string())?;
    if text.contains('\0') {
        return Err("Choose a text file.".into());
    }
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
    bounded(format!(
        "Selected project lines (untrusted snapshot):\n{}",
        selected.join("\n")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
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

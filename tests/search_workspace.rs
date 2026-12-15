use std::fs;
use std::path::{Path, PathBuf};

use pi_max::{search_workspace_text, SearchMatch};

/// Snapshot every file under a root: path -> (bytes, mtime). Used to prove the
/// search created, modified or deleted nothing.
fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    let mut files = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let meta = fs::symlink_metadata(entry.path()).unwrap();
            if meta.is_dir() {
                dirs.push(entry.path());
            } else if meta.is_file() {
                files.push((
                    entry.path(),
                    fs::read(entry.path()).unwrap(),
                    meta.modified().unwrap(),
                ));
            }
        }
    }
    files.sort();
    files
}

fn fixture_parent() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("pi-max-search-")
        .tempdir()
        .unwrap()
}

#[test]
fn finds_match_in_src_lib_rs_with_path_and_line() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/lib.rs"),
        b"fn main() {\n    let needle = HERE;\n}\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join("docs/notes.md"), b"no hit here\n").unwrap();

    let matches = search_workspace_text(&root, "needle").unwrap();
    assert_eq!(
        matches,
        vec![SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 2,
            line: "    let needle = HERE;".to_string(),
        }]
    );
}

#[test]
fn never_returns_match_outside_the_root() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    let outside = parent.path().join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"the needle lives here\n").unwrap();
    fs::write(root.join("readme.md"), b"nothing to see\n").unwrap();

    let matches = search_workspace_text(&root, "needle").unwrap();
    assert!(matches.is_empty());
}

#[test]
fn skips_git_and_target_directories() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(root.join("target")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    // A `.git`-named fixture is denied in some sandboxes, so the skip is
    // covered for `target` here and by the predicate's unit test.
    fs::write(root.join("target/build.rs"), b"needle in build output\n").unwrap();
    fs::write(root.join("src/lib.rs"), b"needle in source\n").unwrap();

    let matches = search_workspace_text(&root, "needle").unwrap();
    assert_eq!(
        matches,
        vec![SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "needle in source".to_string(),
        }]
    );
}

#[test]
fn skips_non_utf8_and_oversized_files_without_failing() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("binary.bin"), b"\xff\xfe needle bytes\n").unwrap();
    fs::write(
        root.join("huge.rs"),
        vec![b'a'; pi_max::MAX_SEARCH_FILE_BYTES],
    )
    .unwrap();
    fs::write(root.join("src.rs"), b"needle found\n").unwrap();

    let matches = search_workspace_text(&root, "needle").unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].relative_path, "src.rs");
}

#[test]
fn searches_files_larger_than_the_preview_ceiling() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(root.join("src")).unwrap();
    // The real case: a headline in a source file bigger than the preview
    // ceiling (MAX_PREVIEW_BYTES) must still be found. Build a file past that
    // ceiling with the headline buried inside.
    let mut body = b"Set this project's direction for the next milestone\n".to_vec();
    while body.len() <= pi_max::MAX_PREVIEW_BYTES {
        body.extend_from_slice(b"fn filler() { let _ = 1; }\n");
    }
    assert!(body.len() > pi_max::MAX_PREVIEW_BYTES);
    fs::write(root.join("src/lib.rs"), &body).unwrap();

    let matches = search_workspace_text(&root, "Set this project's direction for").unwrap();
    assert_eq!(
        matches,
        vec![SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 1,
            line: "Set this project's direction for the next milestone".to_string(),
        }]
    );
}

#[test]
fn search_is_read_only_no_file_created_or_modified() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), b"needle line\n").unwrap();
    fs::write(root.join("README.md"), b"needle doc\n").unwrap();
    // Touch one file with a distinct mtime to make modification detectable.
    fs::write(root.join("README.md"), b"needle doc\n").unwrap();

    let before = snapshot(&root);
    let matches = search_workspace_text(&root, "needle").unwrap();
    let after = snapshot(&root);

    assert_eq!(matches.len(), 2);
    assert_eq!(before, after);
}

#[cfg(unix)]
#[test]
fn each_backslash_match_opens_the_file_it_came_from() {
    let parent = fixture_parent();
    let root = parent.path().join("workspace");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::write(root.join(r"docs\title.rs"), "literal needle").unwrap();
    fs::write(root.join("docs/title.rs"), "nested needle").unwrap();

    let hits = search_workspace_text(&root, "needle").unwrap();
    assert_eq!(hits.len(), 2);
    assert_ne!(hits[0].relative_path, hits[1].relative_path);
    for hit in hits {
        let text = pi_max::read_workspace_file(&root, Path::new(&hit.relative_path)).unwrap();
        assert_eq!(text, hit.line);
    }
}

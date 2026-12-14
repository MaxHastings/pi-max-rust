use std::fs;
use std::path::Path;

use pi_max::{
    apply_workspace_change, preview_workspace_change, read_workspace_file, search_workspace_text,
    SearchMatch,
};

#[test]
fn edits_unicode_line_without_final_newline_then_search_finds_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = Path::new("notes.txt");
    let original = "header\nunicode éè ê 漢字テスト line";
    let corrected = "header\nunicode éè ê 漢字テスト line — corrected";
    fs::write(root.join(path), original).unwrap();

    let unicode_line = |line: &str| SearchMatch {
        relative_path: "notes.txt".to_owned(),
        line_number: 2,
        line: line.to_owned(),
    };
    assert_eq!(
        search_workspace_text(root, "漢字テスト line").unwrap(),
        [unicode_line("unicode éè ê 漢字テスト line")]
    );

    let diff = preview_workspace_change(root, path, corrected).unwrap();
    assert!(
        diff.contains(concat!(
            "-unicode éè ê 漢字テスト line\n",
            "\\ No newline at end of file\n",
            "+unicode éè ê 漢字テスト line — corrected\n",
            "\\ No newline at end of file\n",
        )),
        "{diff}"
    );
    assert_eq!(read_workspace_file(root, path).unwrap(), original);

    apply_workspace_change(root, path, original, corrected).unwrap();
    assert_eq!(fs::read(root.join(path)).unwrap(), corrected.as_bytes());
    assert_eq!(
        search_workspace_text(root, "line — corrected").unwrap(),
        [unicode_line("unicode éè ê 漢字テスト line — corrected")]
    );
}

#[test]
fn stale_preview_cannot_overwrite_a_later_edit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = Path::new("draft.md");
    let original = "first\n";
    let newer = "third\n";
    fs::write(root.join(path), original).unwrap();

    let preview = preview_workspace_change(root, path, "stale\n").unwrap();
    assert!(preview.contains("+stale\n"));
    apply_workspace_change(root, path, original, newer).unwrap();
    let err = apply_workspace_change(root, path, original, "stale\n").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(read_workspace_file(root, path).unwrap(), newer);
    assert!(search_workspace_text(root, "stale").unwrap().is_empty());
    assert_eq!(search_workspace_text(root, "third").unwrap().len(), 1);
}

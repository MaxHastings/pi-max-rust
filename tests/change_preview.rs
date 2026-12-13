//! `preview_workspace_change`: renders the proposed edit of one workspace file
//! as a unified diff, and proves the preview itself writes nothing.

use std::fs;
use std::path::Path;

use pi_max::{preview_workspace_change, read_workspace_file};

#[test]
fn shows_the_proposed_change_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    let original = "keep this line\nchange this line\n";
    fs::write(&path, original).expect("write fixture");

    let proposed = "keep this line\nchanged this line\nadded a line\n";
    let diff = preview_workspace_change(dir.path(), Path::new("notes.txt"), proposed)
        .expect("preview a change");

    // The reviewer sees both sides of the edit.
    assert!(
        diff.contains("-change this line"),
        "diff removes the old line: {diff}"
    );
    assert!(
        diff.contains("+changed this line") && diff.contains("+added a line"),
        "diff shows the new lines: {diff}"
    );
    assert!(
        diff.contains(" keep this line"),
        "diff keeps the context: {diff}"
    );
    assert!(diff.starts_with("@@ "), "diff has a hunk header: {diff}");

    // Nothing was written: the reader still returns the original content, and
    // the bytes on disk are unchanged.
    assert_eq!(
        read_workspace_file(dir.path(), Path::new("notes.txt")).expect("read"),
        original
    );
    assert_eq!(
        fs::read(&path).expect("file still readable"),
        original.as_bytes()
    );
    // No stray files appeared in the workspace.
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("notes.txt")]);
}

#[test]
fn identical_text_yields_an_empty_diff() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("same.txt");
    fs::write(&path, "unchanged\n").expect("write fixture");

    let diff = preview_workspace_change(dir.path(), Path::new("same.txt"), "unchanged\n")
        .expect("preview an unchanged file");
    assert_eq!(diff, "");
    assert_eq!(
        read_workspace_file(dir.path(), Path::new("same.txt")).expect("read"),
        "unchanged\n"
    );
}

#[test]
fn refuses_a_path_outside_the_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("notes.txt"), "inside").expect("write fixture");

    // The escaping target is a real file in a directory this test owns, next to
    // the workspace. Pointing at `../notes.txt` instead made the result depend on
    // whatever the shared temp directory happened to hold: a missing file fails
    // to canonicalize (NotFound), while a leftover file canonicalizes and is
    // refused as an escape (PermissionDenied).
    let outside = tempfile::tempdir().expect("outside tempdir");
    let outside_path = outside.path().join("outside.txt");
    const OUTSIDE: &[u8] = b"real file outside the workspace\n";
    fs::write(&outside_path, OUTSIDE).expect("write outside fixture");

    let escaping = Path::new("..")
        .join(outside.path().file_name().expect("outside dir name"))
        .join("outside.txt");

    let result = preview_workspace_change(dir.path(), &escaping, "clobbered");
    match result {
        Ok(diff) => panic!("escaping path must be refused, got diff: {diff}"),
        // The target resolves, so the refusal is the escape check itself.
        Err(err) => assert_eq!(
            err.kind(),
            std::io::ErrorKind::PermissionDenied,
            "escaping path is refused as a permission error: {err}"
        ),
    }

    // The outside file is untouched: same bytes, nothing created beside it.
    assert_eq!(
        fs::read(&outside_path).expect("outside file still readable"),
        OUTSIDE
    );
    let outside_entries: Vec<_> = fs::read_dir(outside.path())
        .expect("read outside dir")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(
        outside_entries,
        vec![std::ffi::OsString::from("outside.txt")]
    );

    // The workspace file is untouched as well.
    assert_eq!(
        read_workspace_file(dir.path(), Path::new("notes.txt")).expect("read"),
        "inside"
    );
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("notes.txt")]);
}

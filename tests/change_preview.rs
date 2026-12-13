//! `preview_workspace_change`: renders the proposed edit of one workspace file
//! as a unified diff, and proves the preview itself writes nothing.

use std::fs;
use std::path::Path;

// `PermissionsExt::from_mode` exists only on Unix; the tests that assert on
// permission modes are gated below so the rest of the file builds elsewhere.
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use pi_max::{apply_workspace_change, preview_workspace_change, read_workspace_file};

#[test]
fn applies_the_approved_text_exactly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    let original = "keep this line\nchange this line\n";
    fs::write(&path, original).expect("write fixture");

    let proposed = "keep this line\nchanged this line\nadded a line\n";
    // Preview first, then apply the same text the reviewer approved.
    let diff = preview_workspace_change(dir.path(), Path::new("notes.txt"), proposed)
        .expect("preview a change");
    assert!(!diff.is_empty(), "preview shows a change: {diff}");

    apply_workspace_change(dir.path(), Path::new("notes.txt"), original, proposed)
        .expect("apply the approved change");

    // The file bytes equal the proposed text exactly.
    assert_eq!(
        fs::read(&path).expect("file readable after apply"),
        proposed.as_bytes()
    );
    // No other workspace files appeared.
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("notes.txt")]);
}

#[test]
fn refuses_to_apply_when_the_file_changed_since_preview() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    let original = "keep this line\nchange this line\n";
    fs::write(&path, original).expect("write fixture");

    // The reviewer previews against `original`...
    let proposed = "changed this line\n";
    assert!(
        !preview_workspace_change(dir.path(), Path::new("notes.txt"), proposed)
            .expect("preview a change")
            .is_empty()
    );
    // ...but someone else edits the file before approval.
    let newer = "someone else edited this\n";
    fs::write(&path, newer).expect("concurrent edit");

    let result = apply_workspace_change(dir.path(), Path::new("notes.txt"), original, proposed);
    match result {
        Ok(()) => panic!("changed file must not be overwritten"),
        Err(err) => assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists),
    }

    // Nothing was written: the newer content stands, and no stray files appeared.
    assert_eq!(fs::read(&path).expect("file readable"), newer.as_bytes());
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("notes.txt")]);
}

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
fn hard_links_keep_their_original_bytes_on_apply_and_on_failed_saves() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside_dir = tempfile::tempdir().expect("outside tempdir");
    let path = dir.path().join("notes.txt");
    let linked_outside = outside_dir.path().join("notes-hardlink.txt");
    let original = "shared bytes\n";
    fs::write(&path, original).expect("write fixture");
    fs::hard_link(&path, &linked_outside).expect("hard link");

    // A stale preview against edited bytes: the save must fail...
    let proposed = "applied bytes\n";
    fs::write(&path, "edited since preview\n").expect("concurrent edit");
    let err = apply_workspace_change(dir.path(), Path::new("notes.txt"), original, proposed)
        .expect_err("changed file must not be overwritten");
    assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
    // ...and neither the workspace file nor its hard link moved.
    assert_eq!(fs::read(&path).expect("read"), b"edited since preview\n");
    assert_eq!(
        fs::read(&linked_outside).expect("read"),
        b"edited since preview\n"
    );
    // The in-place write above kept the same inode, so the hard link is still
    // live; restore the original bytes through it.
    fs::write(&path, original).expect("restore fixture");

    // A successful apply replaces the workspace file but never touches the
    // hard-linked copy outside the workspace.
    apply_workspace_change(dir.path(), Path::new("notes.txt"), original, proposed)
        .expect("apply the approved change");
    assert_eq!(fs::read(&path).expect("read"), proposed.as_bytes());
    assert_eq!(
        fs::read(&linked_outside).expect("hard link untouched"),
        original.as_bytes()
    );
    // Nothing else appeared in either directory - no stray temp files.
    for (directory, expected) in [
        (dir.path(), "notes.txt"),
        (outside_dir.path(), "notes-hardlink.txt"),
    ] {
        let mut entries: Vec<_> = fs::read_dir(directory)
            .expect("read dir")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            vec![std::ffi::OsString::from(expected)],
            "no temp files left: {entries:?}"
        );
    }
}

#[test]
fn refuses_a_replacement_that_would_be_unreadable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    let original = "small file\n";
    fs::write(&path, original).expect("write fixture");

    // Exactly the preview ceiling (16_000 * 3 + 1 bytes): the reader refuses
    // files at or over that size, so the replacement must be rejected before
    // anything is written.
    let oversized = "x".repeat(16_000 * 3 + 1);
    let err = apply_workspace_change(dir.path(), Path::new("notes.txt"), original, &oversized)
        .expect_err("unreadable-size replacement must be refused");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);

    // The original bytes stand and no stray files appeared.
    assert_eq!(fs::read(&path).expect("read"), original.as_bytes());
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("notes.txt")]);
}

#[cfg(unix)]
#[test]
fn refuses_to_replace_a_read_only_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("locked.txt");
    let original = "locked bytes\n";
    fs::write(&path, original).expect("write fixture");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).expect("make read-only");

    let err = apply_workspace_change(dir.path(), Path::new("locked.txt"), original, "clobbered\n")
        .expect_err("read-only file must stay protected");
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

    assert_eq!(fs::read(&path).expect("read"), original.as_bytes());
    let entries: Vec<_> = fs::read_dir(dir.path())
        .expect("read workspace")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(entries, vec![std::ffi::OsString::from("locked.txt")]);
}

#[cfg(unix)]
#[test]
fn preserves_executable_permissions_across_the_replacement() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("run.sh");
    fs::write(&path, "#!/bin/sh\necho old\n").expect("write fixture");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("make executable");

    apply_workspace_change(
        dir.path(),
        Path::new("run.sh"),
        "#!/bin/sh\necho old\n",
        "#!/bin/sh\necho new\n",
    )
    .expect("apply the approved change");

    let mode = fs::metadata(&path).expect("metadata").permissions().mode();
    assert_eq!(
        mode & 0o777,
        0o755,
        "executable bits survive the replacement"
    );
    assert_eq!(
        fs::read(&path).expect("read"),
        "#!/bin/sh\necho new\n".as_bytes()
    );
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

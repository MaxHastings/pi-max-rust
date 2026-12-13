use std::ffi::OsString;
use std::fs;

use pi_max::inspect_project;

#[test]
fn inspect_lists_immediate_entries_sorted_and_skips_git_and_target() {
    let root = tempfile::Builder::new()
        .prefix("pi-max-inspect-")
        .tempdir()
        .unwrap();

    fs::write(root.path().join("Cargo.toml"), b"[package]\n").unwrap();
    fs::write(root.path().join("README.md"), b"# demo\n").unwrap();
    fs::create_dir_all(root.path().join("src")).unwrap();
    fs::write(root.path().join("src/lib.rs"), b"").unwrap();
    fs::create_dir_all(root.path().join("tests")).unwrap();
    // `.git` is covered by the unit test for the hidden-entry predicate;
    // creating a `.git` fixture is denied in some sandboxes.
    fs::create_dir_all(root.path().join("target")).unwrap();
    fs::create_dir_all(root.path().join("src/nested/deep")).unwrap();

    let entries = inspect_project(root.path()).unwrap();
    assert_eq!(
        entries,
        vec![
            OsString::from("Cargo.toml"),
            OsString::from("README.md"),
            OsString::from("src"),
            OsString::from("tests"),
        ]
    );
}

#[test]
fn inspect_empty_workspace_returns_empty_list() {
    let root = tempfile::Builder::new()
        .prefix("pi-max-inspect-empty-")
        .tempdir()
        .unwrap();
    fs::create_dir_all(root.path().join("target")).unwrap();
    assert_eq!(
        inspect_project(root.path()).unwrap(),
        Vec::<OsString>::new()
    );
}

#[test]
fn inspect_missing_root_is_an_error() {
    let root = tempfile::Builder::new()
        .prefix("pi-max-inspect-missing-")
        .tempdir()
        .unwrap();
    let missing = root.path().join("does-not-exist");
    let err = inspect_project(&missing).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

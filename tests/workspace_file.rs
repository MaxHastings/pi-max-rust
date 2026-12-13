//! `read_workspace_file`: reads one UTF-8 file inside the workspace root,
//! refuses escaping paths, refuses non-regular and oversized inputs,
//! and never touches the file's bytes.

use std::fs;
use std::path::Path;

use pi_max::{read_workspace_file, MAX_EXCERPT_LENGTH};

fn file_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).expect("file still readable")
}

#[test]
fn reads_file_contents_utf8() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    fs::write(&path, "hello from the workspace\n").expect("write fixture");

    let text = read_workspace_file(dir.path(), Path::new("notes.txt")).expect("read");
    assert_eq!(text, "hello from the workspace\n");
    // Nothing changed on disk.
    assert_eq!(file_bytes(&path), b"hello from the workspace\n");
}

#[test]
fn rejects_escaping_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    fs::write(&path, "inside").expect("write fixture");
    // A real file outside the root must be refused.
    let outside = tempfile::tempdir().expect("outside tempdir");
    fs::write(outside.path().join("outside.txt"), "outside").expect("write outside");

    match read_workspace_file(dir.path(), &outside.path().join("outside.txt")) {
        Ok(_) => panic!("escaping path must be refused"),
        Err(err) => assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied),
    }
    // The workspace is untouched by the refusal.
    assert_eq!(file_bytes(&path), b"inside");
    assert_eq!(file_bytes(&outside.path().join("outside.txt")), b"outside");
}

#[test]
#[cfg(unix)]
fn refuses_named_pipe_without_blocking() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fifo = dir.path().join("pipe.txt");
    // mkfifo creates the FIFO; no writer will ever open it, so a buggy
    // implementation that tried to open it for reading would hang forever.
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("run mkfifo");
    assert!(status.success(), "mkfifo failed");

    let result = read_workspace_file(dir.path(), Path::new("pipe.txt"));
    match result {
        Ok(_) => panic!("named pipe must be refused"),
        Err(err) => assert_eq!(err.kind(), std::io::ErrorKind::InvalidData),
    }
}

#[test]
fn refuses_oversized_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("big.txt");
    // 9 MiB, far past the reader's byte ceiling: the fixture that an unbounded
    // reader used to load in full.
    let oversized = "x".repeat(9 * 1024 * 1024);
    fs::write(&path, &oversized).expect("write fixture");

    match read_workspace_file(dir.path(), Path::new("big.txt")) {
        Ok(_) => panic!("oversized file must be refused"),
        Err(err) => assert_eq!(err.kind(), std::io::ErrorKind::InvalidData),
    }
    // Nothing was truncated or changed on disk.
    assert_eq!(
        fs::metadata(&path).expect("stat").len() as usize,
        oversized.len()
    );
}

#[test]
fn accepts_text_over_the_excerpt_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("source.rs");
    // Longer than the 16,000-unit excerpt limit but well under the reader's
    // byte ceiling, the shape of an ordinary source file. Reading it locally is
    // allowed; sending it as an excerpt is still refused by the excerpt limit.
    let text = "z".repeat(MAX_EXCERPT_LENGTH * 2);
    fs::write(&path, &text).expect("write fixture");

    assert_eq!(
        read_workspace_file(dir.path(), Path::new("source.rs")).expect("read"),
        text
    );
    assert_eq!(file_bytes(&path), text.as_bytes());
}

#[test]
fn accepts_file_exactly_at_the_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("exact.txt");
    let text = "y".repeat(MAX_EXCERPT_LENGTH);
    fs::write(&path, &text).expect("write fixture");

    assert_eq!(
        read_workspace_file(dir.path(), Path::new("exact.txt")).expect("read"),
        text
    );
    assert_eq!(file_bytes(&path), text.as_bytes());
}

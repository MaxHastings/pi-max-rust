//! On-demand local Git review. No shell, inherited configuration, child
//! processes, writes, network, model context or saved conversation.
use serde_json::{json, Value};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GIT: &str = "/Applications/Xcode.app/Contents/Developer/usr/bin/git";
const LIMIT: u64 = 512 * 1024;
const FAILED: &str = "Git could not read these changes in the local sandbox. Use a standard checkout with Xcode installed.";

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    if !root
        .join(".git")
        .symlink_metadata()
        .is_ok_and(|m| m.is_dir())
    {
        return Err("Open the root of a Git checkout with its own .git directory.".into());
    }
    let mut child = Command::new("/usr/bin/sandbox-exec")
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .arg("-D")
        .arg(format!("PROJECT={}", root.display()))
        .arg("-D")
        .arg(format!("GIT={GIT}"))
        .args([
            "-p",
            include_str!("changes.sb"),
            GIT,
            "--no-optional-locks",
            "--no-pager",
            "--literal-pathspecs",
            "--git-dir=.git",
            "--work-tree=.",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "core.quotePath=true",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| FAILED)?;
    let stdout = child.stdout.take().ok_or(FAILED)?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(6);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(
                    "Git took too long or could not finish. No partial result shown.".into(),
                );
            }
        }
    };
    let bytes = reader.join().map_err(|_| FAILED)?.map_err(|_| FAILED)?;
    if bytes.len() as u64 > LIMIT {
        return Err("This Git result exceeds 512 KiB. No partial result shown.".into());
    }
    // A successful exit can accompany warnings about skipped files.
    if !status.success()
        || child
            .stderr
            .take()
            .ok_or(FAILED)?
            .read(&mut [0])
            .map_err(|_| FAILED)?
            > 0
    {
        return Err(FAILED.into());
    }
    String::from_utf8(bytes).map_err(|_| "This Git result contains non-UTF-8 text.".into())
}

fn entries(raw: &str) -> Result<Vec<(&str, &str)>, String> {
    let invalid = "Cannot display this Git status safely.";
    let mut rows = Vec::new();
    for record in raw.split_terminator('\0') {
        let (code, name) = record.split_at_checked(3).ok_or(invalid)?;
        if !code.is_ascii()
            || !code.ends_with(' ')
            || name.is_empty()
            || name.contains(char::is_control)
        {
            return Err(invalid.into());
        }
        rows.push((&code[..2], name));
    }
    Ok(rows)
}

// Keep a literal file selection from becoming a directory comparison
// after the listing. Deleted files may have missing parent directories.
fn file_path(root: &Path, name: &str) -> bool {
    if name.is_empty() || name.contains(char::is_control) || name.ends_with('/') {
        return false;
    }
    let mut path = root.to_owned();
    let mut parts = Path::new(name).components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return false;
        };
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if meta.is_dir() == parts.peek().is_some() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => return false,
        }
    }
    true
}

pub(super) fn read(root: &Path, input: &Value) -> Result<Value, String> {
    let mut args = vec![
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--ignore-submodules=all",
        "--patch",
    ];
    match input["op"].as_str() {
        Some("git_status") => {
            let raw = git(
                root,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--no-renames",
                    "--ignore-submodules=all",
                    "--untracked-files=normal",
                ],
            )?;
            return Ok(json!({"entries": json!(entries(&raw)?).to_string()}));
        }
        Some("git_staged") => args.push("--cached"),
        Some("git_unstaged") => (),
        _ => return Err("Choose a Git comparison.".into()),
    }
    let name = input["path"].as_str().ok_or("Choose a file.")?;
    if !file_path(root, name) {
        return Err("Choose a tracked project file. Refresh changes if the path moved.".into());
    }
    args.extend(["--", name]);
    Ok(json!({"diff":git(root, &args)?}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_preserves_both_columns_and_literal_names() {
        let rows = entries("MM two words.rs\0 A  leading\0?? dir/\0 D :(glob)*\0").unwrap();
        assert_eq!(
            rows,
            [
                ("MM", "two words.rs"),
                (" A", " leading"),
                ("??", "dir/"),
                (" D", ":(glob)*")
            ]
        );
        for bad in ["", "M", "XX ", " M file\nnext", " M \t"] {
            assert!(entries(&format!("{bad}\0")).is_err());
        }
    }

    #[test]
    fn refuses_parent_repositories_redirects_and_non_file_paths() {
        let root = tempfile::tempdir().unwrap();
        let request = json!({"op":"git_status"});
        let err = read(root.path(), &request).unwrap_err();
        assert!(err.contains(".git directory"));
        std::os::unix::fs::symlink(root.path(), root.path().join(".git")).unwrap();
        assert_eq!(read(root.path(), &request).unwrap_err(), err);
        std::fs::create_dir(root.path().join("folder")).unwrap();
        assert!(file_path(root.path(), "folder/missing"));
        assert!(file_path(root.path(), "deleted/sub/file"));
        for path in [
            "/file",
            "../outside",
            "a/../b",
            "dir/",
            "",
            "folder",
            ".git/file",
        ] {
            let diff = json!({"op":"git_staged","path":path});
            assert!(read(root.path(), &diff)
                .unwrap_err()
                .contains("tracked project file"));
        }
    }
}

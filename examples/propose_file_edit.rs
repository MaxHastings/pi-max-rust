//! Propose one file edit, review its diff, and write it only after a typed approval.
//!
//! Behind the `chat` feature. The endpoint comes from the caller's environment:
//! `PI_MAX_CHAT_URL` (a full chat/completions URL), `PI_MAX_CHAT_MODEL` and
//! `PI_MAX_CHAT_TOKEN`. The token is sent only to that URL and is never printed or
//! written anywhere.
//!
//! ```text
//! cargo run --offline --example propose_file_edit --features chat -- \
//!     <project_root> <workspace_file> "<instruction>"
//! ```
//!
//! The chosen file is read through `read_workspace_file`, so the escaping-path,
//! regular-file, UTF-8 and size rules apply before anything is sent, and only that
//! one file is sent with the caller's instruction.
//!
//! One original throughout: that first read is the original for the whole run. The
//! file's resolved path and inode are pinned alongside it, the diff is rendered
//! against those same bytes (never against a fresh read), and the apply step is given
//! that exact text as its `previewed_text`. If the file's bytes differ afterwards, or
//! its path stops resolving to the same file - for instance because it was replaced
//! by a symlink to another file - the run stops with an error before anything is
//! shown or written, so the target cannot silently switch under the approval.
//!
//! Approval is bound to the proposal: the diff is followed by a token derived from
//! this file, these original bytes and this proposed text, and only that exact
//! `apply <token>` counts. Anything else - including a bare `apply`, or a line typed
//! before the reply arrived, which cannot contain a token that did not exist yet -
//! cancels and writes nothing. A proposal equal to the original writes nothing at
//! all: there is no diff to approve, so no apply call is made and the file keeps its
//! bytes, inode and timestamp.
//!
//! Printed text is display-escaped: control characters, ESC among them, are shown as
//! `\xNN` so a reply cannot reconfigure the terminal or hide what it changed. Only
//! what is printed is escaped; the approved bytes written to the file are verbatim.

use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use pi_max::chat::complete;
use pi_max::proposal::propose_file_edit;
use pi_max::{apply_workspace_change, read_workspace_file, unified_diff};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 3 {
        return Err(
            "usage: cargo run --offline --example propose_file_edit --features chat -- \
             <project_root> <workspace_file> \"<instruction>\""
                .to_string(),
        );
    }
    let project = PathBuf::from(&args[0]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory",
            project.display()
        ));
    }
    let relative = PathBuf::from(&args[1]);
    let instruction = &args[2];

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // Read the file once through the workspace reader and pin it: these bytes, and
    // the file the bytes came from, are the one original the rest of the run uses.
    let current = read_workspace_file(&project, &relative)
        .map_err(|err| format!("could not read workspace file {}: {err}", args[1]))?;
    let pinned = pin_of(&project, &relative)
        .map_err(|err| format!("could not pin workspace file {}: {err}", args[1]))?;
    println!(
        "Current contents of {} ({} characters).",
        args[1],
        current.chars().count()
    );

    // One edit proposal for this one file, carrying the caller's instruction. The turn
    // can take a while, so the original is rechecked once it returns: a file that
    // changed, or a path that now resolves to a different file, voids this original.
    let proposed = propose_file_edit(&project, &relative, instruction, |prompt| {
        complete(&url, &model, &token, prompt)
    })
    .map_err(|err| err.to_string())?;
    check_pinned(&project, &relative, &pinned, &current)?;

    // Read-only review: the diff is rendered against the pinned original - not against
    // a fresh read - so it always describes exactly the change the apply step
    // rechecks against, and the file's bytes stay untouched.
    let diff = unified_diff(&current, &proposed);
    if diff.is_empty() {
        // Nothing to approve, so nothing is written: the file keeps its own bytes.
        println!("Proposed text equals the current contents: no diff, nothing was written.");
        return Ok(());
    }
    println!("Proposed change to {}:", args[1]);
    print!("{}", display_safe(&diff));

    // The approval names the proposal it approves, so input entered before the reply
    // arrived cannot approve a change the caller had not seen.
    let approval = format!(
        "apply {}",
        approval_token(&project, &relative, &current, &proposed, &run_salt())
    );
    match read_confirmation(&approval)? {
        Some(typed) if typed == approval => {
            // Recheck at the approval moment: the same file, and the same bytes the
            // reviewer just saw, or nothing is written.
            check_pinned(&project, &relative, &pinned, &current)?;
            apply_workspace_change(&project, &relative, &current, &proposed)
                .map_err(|err| format!("could not apply workspace change: {err}"))?;
            let after = read_workspace_file(&project, &relative)
                .map_err(|err| format!("could not re-read workspace file: {err}"))?;
            println!("Applied. Re-read of {}:", args[1]);
            print!("{}", display_safe(&after));
            println!("Applied text matches the proposal: {}", after == proposed);
        }
        _ => {
            println!("Cancelled: nothing was written.");
            let after = read_workspace_file(&project, &relative)
                .map_err(|err| format!("could not re-read workspace file: {err}"))?;
            println!("Re-read of {} is unchanged: {}", args[1], after == current);
        }
    }
    Ok(())
}

/// Which file a chosen relative path resolves to: the canonical path inside the root
/// plus, on Unix, the device and inode it resolves to. Two paths with the same name
/// can name different files, so the identity is the inode, not the name.
struct Pinned {
    resolved: PathBuf,
    identity: Option<(u64, u64)>,
}

/// Resolve `relative` inside the canonical root and record which file it is.
fn pin_of(root: &Path, relative: &Path) -> Result<Pinned, String> {
    let root = fs::canonicalize(root).map_err(|err| format!("project root unreadable: {err}"))?;
    let resolved = fs::canonicalize(root.join(relative))
        .map_err(|err| format!("workspace file unreadable: {err}"))?;
    if !resolved.starts_with(&root) {
        return Err("the path resolves outside the project root".to_owned());
    }
    let meta = fs::metadata(&resolved).map_err(|err| format!("file metadata unreadable: {err}"))?;
    Ok(Pinned {
        resolved,
        identity: identity_of(&meta),
    })
}

#[cfg(unix)]
fn identity_of(meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity_of(_meta: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// Refuse to carry on when the chosen file is not the file that was reviewed: a
/// different resolved path, a different inode, or different bytes. A path swapped to a
/// symlink of another file is caught here, before any diff or write, so the rename
/// that apply performs cannot land on a file nobody reviewed.
fn check_pinned(
    root: &Path,
    relative: &Path,
    pinned: &Pinned,
    original: &str,
) -> Result<(), String> {
    let now = pin_of(root, relative)?;
    if now.resolved != pinned.resolved || now.identity != pinned.identity {
        return Err(format!(
            "{} no longer resolves to the file that was reviewed, so nothing was written",
            relative.display()
        ));
    }
    if read_workspace_file(root, relative).map_err(|err| err.to_string())? != original {
        return Err(format!(
            "{} changed since it was read, so nothing was written",
            relative.display()
        ));
    }
    Ok(())
}

/// A short token covering one exact proposal: this run, this project root, this file,
/// these original bytes and these proposed bytes. It is printed with the diff and only
/// that exact token approves that exact change, so approval cannot be carried over from
/// an earlier run, an earlier input, a different proposal, or an identical file in
/// another project.
fn approval_token(
    root: &Path,
    relative: &Path,
    original: &str,
    proposed: &str,
    salt: &str,
) -> String {
    // The canonical root is part of the covered material, so the same file contents
    // under a different project do not yield the same approval, and the run salt keeps
    // a token from an earlier run from matching this one.
    let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let digest = Sha256::digest(format!(
        "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
        salt,
        root.display(),
        relative.display(),
        original,
        proposed
    ));
    digest
        .iter()
        .take(4)
        .fold(String::new(), |token, byte| format!("{token}{byte:02x}"))
}

/// A per-run value mixed into the approval token. It is not a secret and hides
/// nothing: it only guarantees that a token printed by an earlier run - or typed
/// before this run's diff existed - cannot match the approval asked for here.
fn run_salt() -> String {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", nanos, std::process::id())
}

/// Render text for printing with every control character escaped as `\xNN`.
///
/// A proposal can carry ESC or another control character; printed raw it would
/// reconfigure the terminal and hide what the change actually did. This is display
/// only: the approved bytes written to the file are untouched.
fn display_safe(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\n' | '\t' => out.push(ch),
            _ if ch.is_control() => {
                let mut encoded = [0u8; 4];
                for byte in ch.encode_utf8(&mut encoded).as_bytes() {
                    out.push_str(&format!("\\x{byte:02x}"));
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

/// One line from stdin, or `None` when nothing was typed. Only the exact approval
/// line is an approval; every other answer cancels the change.
fn read_confirmation(approval: &str) -> Result<Option<String>, String> {
    println!("Type `{approval}` to write this change, or anything else to cancel:");
    let mut line = String::new();
    io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|err| format!("could not read the confirmation: {err}"))?;
    let trimmed = line.trim_end_matches(['\n', '\r']).to_owned();
    if trimmed.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(trimmed.trim().to_owned()))
}

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

//! Review a real file edit in the native macOS window and write it only on Approve.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint comes
//! from the caller's environment: `PI_MAX_CHAT_URL` (a full chat/completions URL),
//! `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The token is sent only to that URL
//! and is never printed or written anywhere.
//!
//! ```text
//! cargo run --offline --example review_file_edit --features chat,macos-review -- \
//!     <project_root> <workspace_file> "<instruction>"
//! ```
//!
//! One original throughout: the first read of the chosen file is the original for
//! the whole run. The file is pinned with `pin_workspace_file` - the same pinning
//! the terminal example uses - the diff shown in the window is rendered against
//! those same bytes and never against a fresh read, and the apply step is given
//! that exact text as its `previewed_text`. Nothing outside this one file is read
//! or written, so any other edit - including one made while the window is open -
//! stays untouched.
//!
//! The window itself says which file is being approved and what approving does:
//! its headline names the file and the resolved path it resolves to, and its body
//! says Approve writes the change immediately with no further confirmation. That
//! is what identifies the file when two project files hold identical text, and what
//! the reviewer sees when the terminal that launched the run is hidden.
//!
//! The apply step is the only writer, and only an explicit Approve click reaches
//! it. `apply_workspace_change` re-resolves the path and compares its current bytes
//! with the `previewed_text` it was given, so a file edited elsewhere while the
//! window was open is refused with a conflict error and nothing is written. Cancel,
//! Escape, closing the window and a proposed text equal to the original all write
//! nothing. After a write the file is read back and the run checks its bytes against
//! the approved proposal.
//!
//! Outcomes are clearly distinguishable and carried in the exit code: a saved
//! change reads back equal to the proposal and exits with success; a refused write
//! or a readback that does not match the approved proposal prints what happened and
//! exits with failure; a normal Cancel, Escape, window close or no-diff run exits
//! with success and says nothing was approved or written.
//!
//! Check the result by running the command twice:
//!
//! * Once and choose Cancel or Escape: the output ends with `file bytes unchanged`
//!   and `equals the proposal: false`, proving the reviewed change was not applied.
//! * Once and edit that same file in another editor while the window is open, then
//!   choose Approve: the output shows `Conflict:` naming the file as changed since
//!   the preview, then `nothing was written`, and the run exits with failure.
//!
//! Printed text is display-escaped: control characters, ESC among them, are shown
//! as `\xNN` so a reply cannot reconfigure the terminal or hide what it changed.
//! Only what is printed is escaped; the approved bytes written to the file are
//! verbatim.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::propose_file_edit;
use pi_max::{
    apply_workspace_change, pin_workspace_file, read_workspace_file, review_file_change,
    unified_diff, verify_workspace_pin, ChangeTarget,
};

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
        return Err("usage: cargo run --offline --example review_file_edit \
             --features chat,macos-review -- \
             <project_root> <workspace_file> \"<instruction>\""
            .to_string());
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
    let pinned = pin_workspace_file(&project, &relative)
        .map_err(|err| format!("could not pin workspace file {}: {err}", args[1]))?;
    println!(
        "Current contents of {} ({} characters).",
        args[1],
        current.chars().count()
    );
    // The same identification the window carries, kept in the output too: which
    // file this run reviews, so two files with identical text cannot be confused.
    println!("Reviewing {} as {}.", args[1], pinned.resolved().display());

    // One edit proposal for this one file, carrying the caller's instruction. The
    // turn can take a while, so the original is rechecked once it returns: a file
    // that changed, or a path that now resolves to a different file, voids this
    // original before anything is shown or written.
    let proposed = propose_file_edit(&project, &relative, instruction, |prompt| {
        complete(&url, &model, &token, prompt)
    })
    .map_err(|err| err.to_string())?;
    verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| err.to_string())?;

    // The diff is rendered against the pinned original, not a fresh read, so the
    // window shows exactly the change the apply step rechecks against.
    let diff = unified_diff(&current, &proposed);
    if diff.is_empty() {
        // Nothing to approve, so nothing is written: the file keeps its own bytes.
        println!("Proposed text equals the current contents: no diff, nothing was written.");
        println!(
            "Re-read of {} equals the proposal: {}",
            args[1],
            current == proposed
        );
        return Ok(());
    }
    println!("Proposed change to {}:", args[1]);
    print!("{}", display_safe(&diff));

    // The native window blocks this main thread and returns Some(()) only for an
    // explicit Approve click; Cancel, Escape and the window close return None. The
    // window reads and writes no file, so the decision is all it performs. It names
    // the file it is about and states that Approve writes immediately.
    let target = ChangeTarget {
        label: args[1].as_str(),
        resolved: pinned.resolved(),
    };
    match review_file_change(&target, &diff) {
        Some(()) => {
            // Recheck at the approval moment: the same file, and the same bytes the
            // reviewer just saw, or nothing is written. This is the second guard;
            // `apply_workspace_change` rechecks the previewed text again itself.
            verify_workspace_pin(&project, &relative, &pinned, &current)
                .map_err(|err| err.to_string())?;
            // `previewed_text` is the pinned original the diff was rendered from,
            // so the apply step can only write when nothing has changed since.
            match apply_workspace_change(&project, &relative, &current, &proposed) {
                Ok(()) => {
                    println!(
                        "Approve clicked: writing {} now.",
                        pinned.resolved().display()
                    );
                    // The write is only reported as applied once the readback
                    // proves it landed: a readback that differs from the approved
                    // proposal is a failed save, not a success.
                    let saved = report_after(&project, &relative, args[1].as_str(), &proposed)?;
                    if saved {
                        println!("The change was applied.");
                    } else {
                        return Err(format!(
                            "the write to {} did not match the approved proposal on readback, \
                             so it is not confirmed as saved",
                            args[1]
                        ));
                    }
                }
                Err(err) => {
                    // Conflict: the file changed after the review started (or its
                    // path now resolves elsewhere), so the write was refused and
                    // nothing was written by this run. A failed save is reported as
                    // such and exits with failure, distinct from both success and a
                    // normal cancel.
                    println!("Conflict: could not apply the change to {}: {err}", args[1]);
                    println!("nothing was written by this run.");
                    report_after(&project, &relative, args[1].as_str(), &proposed)?;
                    return Err(format!(
                        "the approved change to {} was refused: {err}",
                        args[1]
                    ));
                }
            }
        }
        None => {
            println!("Cancel or Escape: nothing approved and nothing was written.");
            report_after(&project, &relative, args[1].as_str(), &proposed)?;
        }
    }
    Ok(())
}

/// Read the file back after the decision and print whether its bytes equal the
/// proposal, so the reviewer can see what is on disk, including when nothing was
/// written or the write was refused. Returns whether the re-read equals the
/// proposal, so the caller can tell a saved change from a failed one.
fn report_after(
    project: &Path,
    relative: &Path,
    label: &str,
    proposed: &str,
) -> Result<bool, String> {
    let after = read_workspace_file(project, relative)
        .map_err(|err| format!("could not re-read workspace file: {err}"))?;
    println!("Re-read of {label} ({} characters):", after.chars().count());
    print!("{}", display_safe(&after));
    println!("Re-read equals the proposal: {}", after == proposed);
    Ok(after == proposed)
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

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

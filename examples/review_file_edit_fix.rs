//! Review a real file edit with a Request fix path, re-propose on Request fix and
//! re-show the revised diff in the same window.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint comes
//! from the caller's environment: `PI_MAX_CHAT_URL` (a full chat/completions URL),
//! `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The token is sent only to that URL
//! and is never printed or written anywhere.
//!
//! ```text
//! cargo run --offline --example review_file_edit_fix --features chat,macos-review -- \
//!     <project_root> <workspace_file> "<instruction>"
//! ```
//!
//! One original throughout: the first read of the chosen file is the original for
//! the whole run, pinned with `pin_workspace_file` and verified before every
//! proposal and every window. Nothing is written between rounds, so every revision
//! - including the one after a Request fix - is shown against those same bytes.
//!
//! A correction round never starts from nothing. The opening instruction stays the
//! caller's own for the whole run, and `revise_file_edit` is given the original
//! bytes, the proposal that was on screen and the note, so the model corrects the
//! proposal the reviewer is looking at instead of re-answering a bare note against
//! the untouched file. That is what keeps a change the reviewer wanted: the parts
//! the note does not ask about carry over. The proposal on screen is earlier model
//! output, sent as untrusted data and never as instructions, and nothing is read
//! from the file during a correction - so an edit that landed while a window was
//! open is never sent to the endpoint. The pin is rechecked before the proposal is
//! built, so a file that changed ends the run before any request is made.
//!
//! The loop: the window shows the proposed diff with Cancel, Approve and Request
//! fix. Approve is a fresh approval of the exact edit on screen and is the only way
//! to a write. Request fix opens the note box, which says what Send fix sends to
//! the model; Send fix with a non-blank note returns the note verbatim, and this
//! example re-proposes the edit as a correction of that proposal, then shows the new
//! diff in the same loop under the same headline and path. Cancel, Escape or the
//! window close - in the diff window or in the note box - ends the whole run with
//! nothing approved and nothing written.
//!
//! The apply step is the only writer, and only a fresh Approve click reaches it.
//! `apply_workspace_change` re-resolves the path and compares its current bytes
//! with the pinned original, so a file edited elsewhere while the window was open
//! is refused with a conflict error and nothing is written.
//!
//! Outcomes are clearly distinguishable and carried in the exit code: a saved
//! change reads back equal to the proposal and exits with success; a refused write
//! or a readback that does not match the approved proposal prints what happened and
//! exits with failure; a cancel ends the run with `file bytes unchanged` and exits
//! with success, proving the reviewed change was never applied.
//!
//! Check the result by running the command:
//!
//! * Choose Request fix, type a note, Send fix: the output echoes the note as
//!   recorded for the next round - not yet sent - then, in that next round, lists
//!   everything the correction sends and confirms the reply arrived, then shows a
//!   new proposed diff that still carries the changes the note did not ask about.
//!   Approve that round to write it, or cancel to end with `file bytes unchanged`.
//! * A round that ends before the request (a stale file, a limit) never prints that
//!   the note was sent: the echo stays "recorded", so the terminal cannot claim a
//!   request the endpoint never received.
//! * Edit the file while a window is open, then answer: the run ends before any
//!   request is made, so the newer bytes are never sent and the file is untouched.
//! * Choose Cancel or Escape in any window: the output ends with
//!   `file bytes unchanged`, proving nothing was written.
//!
//! Printed text is display-escaped: control characters, ESC among them, are shown
//! as `\xNN` so a reply cannot reconfigure the terminal or hide what it changed.
//! Only what is printed is escaped; the approved bytes written to the file are
//! verbatim.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{propose_file_edit, revise_file_edit};
use pi_max::{
    apply_workspace_change, pin_workspace_file, read_workspace_file, review_file_change_with_fix,
    unified_diff, verify_workspace_pin, ChangeTarget, FixReview,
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
        return Err("usage: cargo run --offline --example review_file_edit_fix \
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
    // The one request the whole run answers: the caller's own opening instruction,
    // never replaced by a fix note. A correction adds to it, it does not overwrite it.
    let request = args[2].clone();
    // What a later round is correcting: the proposal that was on screen and the note
    // the reviewer typed for it. `None` until a Request fix is answered.
    let mut correction: Option<(String, String)> = None;

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // Read the file once through the workspace reader and pin it: these bytes, and
    // the file the bytes came from, are the one original the whole loop uses. No
    // round ever writes before approval, so every revision diffs against these
    // same bytes and keeps whatever they already contain.
    let current = read_workspace_file(&project, &relative)
        .map_err(|err| format!("could not read workspace file {}: {err}", args[1]))?;
    let pinned = pin_workspace_file(&project, &relative)
        .map_err(|err| format!("could not pin workspace file {}: {err}", args[1]))?;
    println!(
        "Current contents of {} ({} characters).",
        args[1],
        current.chars().count()
    );
    println!("Reviewing {} as {}.", args[1], pinned.resolved().display());

    let target = ChangeTarget {
        label: args[1].as_str(),
        resolved: pinned.resolved(),
    };

    // One window per round. Request fix never returns to a window already on
    // screen: it ends this round, re-proposes as a correction, and the next round
    // opens its own window over the same original.
    let mut round = 1;
    loop {
        println!("\nRound {round}:");

        // Recheck the pin before anything is proposed or sent. The reviewer is
        // reviewing the pinned bytes; if the file holds something else now, the run
        // ends here with no request made, so the bytes that landed in the meantime
        // are never sent to the endpoint.
        verify_workspace_pin(&project, &relative, &pinned, &current)
            .map_err(|err| format!("stopping before proposing: {err}"))?;

        // The first round proposes from the caller's opening instruction. Every later
        // round is a correction of the proposal that was on screen, carrying that
        // same request, the pinned original bytes and the note, and reading no file.
        let proposed = match correction {
            Some((ref previous, ref note)) => {
                println!(
                    "Asking the model for a correction: sending the original request, the file as it \
                     was when reviewed ({} characters), the proposal on screen ({} characters) and \
                     your note ({} characters). Nothing else is sent.",
                    current.chars().count(),
                    previous.chars().count(),
                    note.chars().count()
                );
                let revised = revise_file_edit(&relative, &request, &current, previous, note, {
                    |prompt| complete(&url, &model, &token, prompt)
                })
                .map_err(|err| err.to_string())?;
                // Printed only once the reply is in hand, so the terminal never says
                // a correction was sent when the request failed or was never made.
                println!("Correction reply received. Nothing has been approved or written yet.");
                revised
            }
            None => propose_file_edit(&project, &relative, &request, |prompt| {
                complete(&url, &model, &token, prompt)
            })
            .map_err(|err| err.to_string())?,
        };
        verify_workspace_pin(&project, &relative, &pinned, &current)
            .map_err(|err| err.to_string())?;

        // The diff is rendered against the pinned original, not a fresh read, so
        // the window shows exactly the change the apply step rechecks against.
        let diff = unified_diff(&current, &proposed);
        if diff.is_empty() {
            // Nothing to approve, so nothing is written: the file keeps its bytes.
            println!("Proposed text equals the current contents: no diff, nothing was written.");
            report_unchanged(&project, &relative, args[1].as_str(), &current)?;
            return Ok(());
        }
        println!("Proposed change to {}:", args[1]);
        print!("{}", display_safe(&diff));

        // The native window blocks this main thread once per round: Cancel stays
        // the Escape target, Approve is the second button and Request fix the
        // third. `None` comes only off the main thread, where no window can be
        // shown, and is treated as a cancel of the whole run.
        match review_file_change_with_fix(&target, &diff) {
            Some(FixReview::Approved) => {
                // Recheck at the approval moment: the same file, and the same
                // bytes the reviewer just saw, or nothing is written. This is the
                // second guard; `apply_workspace_change` rechecks it again.
                verify_workspace_pin(&project, &relative, &pinned, &current)
                    .map_err(|err| err.to_string())?;
                match apply_workspace_change(&project, &relative, &current, &proposed) {
                    Ok(()) => {
                        println!(
                            "Approve clicked: writing {} now.",
                            pinned.resolved().display()
                        );
                        // The write is only reported as applied once the readback
                        // proves it landed: a readback that differs from the
                        // approved proposal is a failed save, not a success.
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
                        // Conflict: the file changed after the round started, so
                        // the write was refused and nothing was written by this run.
                        println!("Conflict: could not apply the change to {}: {err}", args[1]);
                        println!("nothing was written by this run.");
                        report_unchanged(&project, &relative, args[1].as_str(), &current)?;
                        return Err(format!(
                            "the approved change to {} was refused: {err}",
                            args[1]
                        ));
                    }
                }
                return Ok(());
            }
            Some(FixReview::Fix(note)) => {
                // The note comes back exactly as typed, and the proposal that was on
                // screen comes with it: the next round is a correction of that
                // proposal under the same original request, over the same pinned
                // bytes. Nothing was approved and nothing was written in this round.
                //
                // Nothing has reached the endpoint yet - the pin recheck at the top of
                // the next round can still end the run - so this line records the note
                // instead of claiming it was sent. The next round says what it sends and
                // whether the reply arrived.
                println!(
                    "Note recorded for the next round, not yet sent ({} characters):",
                    note.chars().count()
                );
                print!("{}", display_safe(&note));
                correction = Some((proposed, note));
                round += 1;
            }
            Some(FixReview::Cancelled) | None => {
                // Cancel, Escape or the window close in either window ends the
                // whole run: no approval, no fix, no write. The re-read proves the
                // file still holds its own bytes.
                println!("Cancel or Escape: nothing approved and nothing was written.");
                report_unchanged(&project, &relative, args[1].as_str(), &current)?;
                return Ok(());
            }
        }
    }
}

/// Read the file back after a round that wrote nothing and report that its bytes
/// are unchanged, or fail when they are not - a difference means the file was
/// changed outside this run, which the caller must hear about.
fn report_unchanged(
    project: &Path,
    relative: &Path,
    label: &str,
    original: &str,
) -> Result<(), String> {
    let after = read_workspace_file(project, relative)
        .map_err(|err| format!("could not re-read workspace file: {err}"))?;
    if after == original {
        println!("Re-read of {label}: file bytes unchanged.");
        Ok(())
    } else {
        Err(format!(
            "re-read of {label} no longer equals the reviewed original, \
             so it changed outside this run"
        ))
    }
}

/// Read the file back after the decision and print whether its bytes equal the
/// proposal, so the reviewer can see what is on disk after a write. Returns
/// whether the re-read equals the proposal, so the caller can tell a saved change
/// from a failed one.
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
/// A proposal or note can carry ESC or another control character; printed raw it
/// would reconfigure the terminal and hide what was sent or changed. This is
/// display only: the approved bytes written to the file are untouched.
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

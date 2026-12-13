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
//! A failed re-read is never allowed to end the run silently, and it is never
//! reported as either of the other two. When the file cannot be read back after an
//! approved write, the write may have happened, so the run says the change is
//! unverified - not refused, not saved - with the read error - and exits with
//! failure. The same holds when a refused write cannot be confirmed by re-reading:
//! the refusal stays the reason the run gives, and the failed re-read is added to
//! it instead of replacing it or being dropped.
//!
//! Each of those outcomes is also reported in one native window right after the
//! decision, so it is visible with the launching terminal hidden: `review_outcome`
//! says the change was Saved and verified, that the decision was Declined and
//! nothing was written, that no change was needed, that the write is Unverified
//! because the re-read could not be done, or that the run was Blocked - with the
//! reason - whether the block came from a conflict, a failed request, a pin recheck
//! that caught an outside edit, or a readback that does not verify.
//! Even a decline after the file changed outside the run gets an honest window:
//! nothing was written by this run, and the bytes no longer match. No approval or
//! pin check is changed: the windows only report what the branches already
//! decided.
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
//! * Make the re-read after a write fail (remove the file, or take away read
//!   permission): the run does not end silently and does not claim a refusal or a
//!   save. It prints the read error, shows the Unverified outcome, and exits with
//!   failure; a conflict on the way out prints the refusal reason and the failed
//!   re-read together.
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
    review_outcome, unified_diff, verify_workspace_pin, ChangeTarget, FixReview,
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
            .map_err(|err| {
                blocked(
                    &target,
                    &format!(
                        "The run was blocked before proposing because {err}. Nothing was sent and nothing was written."
                    ),
                )
            })?;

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
                .map_err(|err| {
                    blocked(
                        &target,
                        &format!(
                            "The correction request failed: {err}. Nothing was written by this run."
                        ),
                    )
                })?;
                // Printed only once the reply is in hand, so the terminal never says
                // a correction was sent when the request failed or was never made.
                println!("Correction reply received. Nothing has been approved or written yet.");
                revised
            }
            None => propose_file_edit(&project, &relative, &request, |prompt| {
                complete(&url, &model, &token, prompt)
            })
            .map_err(|err| {
                blocked(
                    &target,
                    &format!(
                        "The proposal request failed: {err}. Nothing was written by this run."
                    ),
                )
            })?,
        };
        verify_workspace_pin(&project, &relative, &pinned, &current)
            .map_err(|err| {
                blocked(
                    &target,
                    &format!(
                        "The run was blocked after the proposal arrived because {err}. Nothing was written by this run."
                    ),
                )
            })?;

        // The diff is rendered against the pinned original, not a fresh read, so
        // the window shows exactly the change the apply step rechecks against.
        let diff = unified_diff(&current, &proposed);
        if diff.is_empty() {
            // Nothing to approve, so nothing is written: the file keeps its bytes.
            println!("Proposed text equals the current contents: no diff, nothing was written.");
            match report_unchanged(&project, &relative, args[1].as_str(), &current) {
                Ok(()) => {
                    review_outcome(
                        &target,
                        "No change",
                        "The proposed text equals the current contents, so there was nothing to approve and nothing was written.",
                    );
                    return Ok(());
                }
                Err(err) => {
                    // No change was proposed, but the file changed outside this
                    // run anyway; the window must say both, honestly.
                    review_outcome(
                        &target,
                        "Blocked",
                        &format!("No change was proposed, but {err}"),
                    );
                    return Err(err);
                }
            }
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
                // second guard; `apply_workspace_change` rechecks it again. An
                // outside edit caught here gets a Blocked window with the reason,
                // so the click is never left without an answer.
                verify_workspace_pin(&project, &relative, &pinned, &current)
                    .map_err(|err| blocked(&target, &format!("Approve was not applied: {err}")))?;
                match apply_workspace_change(&project, &relative, &current, &proposed) {
                    Ok(()) => {
                        println!(
                            "Approve clicked: writing {} now.",
                            pinned.resolved().display()
                        );
                        // The write is only reported as applied once the readback
                        // proves it landed: a readback that differs from the
                        // approved proposal is a failed save, not a success, and a
                        // readback that cannot be done is neither a save nor a
                        // refusal. All three answers get a window and an exit code.
                        match report_after(&project, &relative, args[1].as_str(), &proposed) {
                            Readback::Verified => {
                                println!("The change was applied.");
                                // One outcome window, after the decision: the exact
                                // edit reviewed was saved and the readback proved it
                                // landed.
                                review_outcome(
                                    &target,
                                    "Saved and verified",
                                    &format!(
                                        "The change to {} was written, and the re-read equals the approved proposal.",
                                        pinned.resolved().display()
                                    ),
                                );
                            }
                            Readback::Mismatched => {
                                // The write did not verify: reported as blocked, with
                                // the reason, before the run exits with failure.
                                review_outcome(
                                    &target,
                                    "Blocked",
                                    &format!(
                                        "The write to {} did not match the approved proposal on readback, so it is not confirmed as saved.",
                                        pinned.resolved().display()
                                    ),
                                );
                                return Err(format!(
                                    "the write to {} did not match the approved proposal on readback, \
                                     so it is not confirmed as saved",
                                    args[1]
                                ));
                            }
                            Readback::Unreadable(err) => {
                                // The write may have happened, so this is not a
                                // refusal, and it is not proved, so it is not a save:
                                // it is reported as unverified with the read error,
                                // and the run exits with failure rather than ending
                                // silently.
                                println!(
                                    "The change could not be verified: {err}. It is neither \
                                     confirmed as saved nor known to have been refused."
                                );
                                review_outcome(
                                    &target,
                                    "Unverified",
                                    &format!(
                                        "The write to {} was approved but cannot be confirmed: {err}. Nothing else was written by this run.",
                                        pinned.resolved().display()
                                    ),
                                );
                                return Err(format!(
                                    "the write to {} could not be verified: {err}",
                                    args[1]
                                ));
                            }
                        }
                    }
                    Err(err) => {
                        // Conflict: the file changed after the round started, so
                        // the write was refused and nothing was written by this run.
                        println!("Conflict: could not apply the change to {}: {err}", args[1]);
                        println!("nothing was written by this run.");
                        // The refusal is the answer whatever the re-read says, since
                        // nothing landed; a re-read that now fails is added to the
                        // account instead of ending the run with no window.
                        let recheck =
                            report_unchanged(&project, &relative, args[1].as_str(), &current);
                        let (detail, failure) = match &recheck {
                            Ok(()) => (
                                format!(
                                    "The write to {} was refused: {err}. Nothing was written by this run.",
                                    pinned.resolved().display()
                                ),
                                format!("the approved change to {} was refused: {err}", args[1]),
                            ),
                            Err(again) => (
                                format!(
                                    "The write to {} was refused: {err}. Nothing was written by this run. However, {again}",
                                    pinned.resolved().display()
                                ),
                                format!(
                                    "the approved change to {} was refused: {err}; also, {again}",
                                    args[1]
                                ),
                            ),
                        };
                        // One outcome window, after the decision: the write was
                        // blocked by the conflict, and the reason is shown.
                        review_outcome(&target, "Blocked", &detail);
                        return Err(failure);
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
                // file still holds its own bytes, or reports that it changed
                // outside this run while a window was open - and both answers get
                // a window of their own.
                println!("Cancel or Escape: nothing approved and nothing was written.");
                match report_unchanged(&project, &relative, args[1].as_str(), &current) {
                    Ok(()) => {
                        // One outcome window, after the decision: the decision was
                        // declined and nothing was written, so the terminal-hidden
                        // reviewer sees it.
                        review_outcome(
                            &target,
                            "Declined",
                            "Cancel or Escape accepted nothing: nothing was written, and the file still holds its reviewed bytes.",
                        );
                        return Ok(());
                    }
                    Err(err) => {
                        // The decline is still true - this run wrote nothing - but
                        // the bytes no longer match, so the window says both.
                        review_outcome(
                            &target,
                            "Declined",
                            &format!(
                                "Cancel or Escape accepted nothing and this run wrote nothing. However, {err}"
                            ),
                        );
                        return Err(err);
                    }
                }
            }
        }
    }
}

/// Report a blocked outcome in the native window, then return the detail as the
/// run's error. Every failure after the review target exists comes through here,
/// so the reason is visible in a window even when the launching terminal is
/// hidden; nothing about the checks themselves is changed.
fn blocked(target: &ChangeTarget<'_>, detail: &str) -> String {
    review_outcome(target, "Blocked", detail);
    detail.to_string()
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

/// What the readback after an approved write proves, so a save, a failed save and
/// a readback that could not be done stay three different answers.
enum Readback {
    /// The re-read was done and equals the proposal: the write is confirmed.
    Verified,
    /// The re-read was done and differs: the write did not land as approved.
    Mismatched,
    /// The re-read could not be done: the write may have happened, so neither a
    /// save nor a refusal can be claimed, and the read error is why.
    Unreadable(String),
}

/// Read the file back after the decision and print whether its bytes equal the
/// proposal, so the reviewer can see what is on disk after a write. The read error
/// is returned in the result rather than dropped, so the caller can report a write
/// that happened but could not be verified instead of ending the run silently.
fn report_after(project: &Path, relative: &Path, label: &str, proposed: &str) -> Readback {
    let after = match read_workspace_file(project, relative) {
        Ok(after) => after,
        Err(err) => {
            let reason = format!("could not re-read workspace file: {err}");
            println!("Re-read of {label} failed: {reason}.");
            return Readback::Unreadable(reason);
        }
    };
    println!("Re-read of {label} ({} characters):", after.chars().count());
    print!("{}", display_safe(&after));
    println!("Re-read equals the proposal: {}", after == proposed);
    if after == proposed {
        Readback::Verified
    } else {
        Readback::Mismatched
    }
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

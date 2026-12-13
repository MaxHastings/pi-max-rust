//! Run one discovery turn from the saved direction, review its draft, and carry
//! the approved task straight into a live file-edit proposal with a Request fix
//! path - no retyped instruction between the approval and the diff.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint comes
//! from the caller's environment: `PI_MAX_CHAT_URL` (a full chat/completions URL),
//! `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The token is sent only to that URL
//! and is never printed or written anywhere.
//!
//! ```text
//! cargo run --offline --example review_approved_file_edit --features chat,macos-review -- \
//!     <data_dir> <project_root> <workspace_file>
//! ```
//!
//! The flow is one run from the saved direction to the diff: `discover` reads the
//! direction saved under `<data_dir>` and the project root's entry names, with the
//! chosen file's text as the excerpt, and proposes a task. The draft window is the
//! file-bound one, so its headline names the chosen file and its body says Start task
//! sends the edited task and that file's contents to the model, and that the reply
//! comes back as a proposal only a later Approve writes - so the reviewer knows which
//! file is involved and what the click does before making it. One Start task click is
//! exactly one approval, and that approved task text - the reviewed text itself,
//! possibly edited in the window - is then handed to `propose_file_edit` as the
//! instruction for `<workspace_file>`, so the diff window opens right after Start task
//! with no retyped instruction. Cancel or Escape in the draft window approves nothing,
//! sends no edit request and writes nothing, and the run ends; a reply proposing no
//! task opens no window and sends nothing either. Neither ending is silent: both show
//! an outcome window and re-read the file to prove it still holds its reviewed bytes.
//! Reopening the flow from a saved task is left for later.
//!
//! The edit loop is the same one as the fix example: the first read of the chosen
//! file is the original for the whole run, pinned with `pin_workspace_file` and
//! verified before every proposal and every window. The approved task text stays
//! the one request for the whole run, and `revise_file_edit` on Request fix is
//! given the original bytes, the proposal that was on screen and the note, so a
//! correction fixes the proposal the reviewer is looking at. Approve is a fresh
//! approval of the exact edit on screen and the only way to a write;
//! `apply_workspace_change` re-resolves the path and compares its current bytes
//! with the pinned original, so an outside edit is refused and nothing is written.
//!
//! Outcomes are carried in the exit code and reported in one native window after
//! the decision: a saved change reads back equal to the proposal and exits with
//! success; a refused write or a mismatched readback exits with failure; a cancel
//! ends with `file bytes unchanged` and exits with success, proving the reviewed
//! change was never applied. A run blocked before proposing says no edit request was
//! sent, not that nothing at all was sent: the discovery turn already done sent this
//! file's original contents as its reviewed excerpt. The two endings that never reach an
//! edit - a cancelled draft and a reply proposing no task - are reported the same way,
//! as Declined and No change, rather than ending with one line on a terminal the
//! reviewer may not be looking at. A failed re-read is never reported as either a save
//! or a refusal: it prints the read error, shows the Unverified outcome, and
//! exits with failure.
//!
//! Printed text is display-escaped: control characters, ESC among them, are shown
//! as `\xNN` so a reply cannot reconfigure the terminal or hide what it changed.
//! The discovery explanation, the proposed task and the approved task text are all
//! model output, so all three go through that escaping before they reach the
//! terminal. Only what is printed is escaped; the approved bytes written to the file
//! are verbatim.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{discover, propose_file_edit, revise_file_edit, Intent};
use pi_max::{
    apply_workspace_change, pin_workspace_file, read_workspace_file, review_draft_for_file,
    review_file_change_with_fix, review_outcome, unified_diff, verify_workspace_pin, ChangeTarget,
    FixReview,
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
        return Err(
            "usage: cargo run --offline --example review_approved_file_edit \
             --features chat,macos-review -- \
             <data_dir> <project_root> <workspace_file>"
                .to_string(),
        );
    }
    let data_dir = PathBuf::from(&args[0]);
    let project = PathBuf::from(&args[1]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory (the project key is its canonical path)",
            project.display()
        ));
    }
    let relative = PathBuf::from(&args[2]);

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // Read the file once through the workspace reader and pin it: these bytes are
    // the one original the whole run uses - as the discovery excerpt and as the
    // edit target - and no round writes before approval.
    let current = read_workspace_file(&project, &relative)
        .map_err(|err| format!("could not read workspace file {}: {err}", args[2]))?;
    let pinned = pin_workspace_file(&project, &relative)
        .map_err(|err| format!("could not pin workspace file {}: {err}", args[2]))?;
    println!(
        "Current contents of {} ({} characters).",
        args[2],
        current.chars().count()
    );
    println!("Reviewing {} as {}.", args[2], pinned.resolved().display());

    // Which file the whole run is about, so every window that follows can name it:
    // the draft window says which file Start task sends to the model, and each
    // round says which file Approve would write.
    let target = ChangeTarget {
        label: args[2].as_str(),
        resolved: pinned.resolved(),
    };

    // One read-only discovery turn from the saved direction: the prompt carries
    // the direction, the root's entry names and the chosen file's text.
    let proposal = discover(
        &data_dir,
        &project,
        Intent::Build,
        Some(&current),
        |prompt| complete(&url, &model, &token, prompt),
    )
    .map_err(|err| err.to_string())?;
    print_proposal(&proposal);

    // Without a proposed task there is nothing to review or approve, so nothing
    // further runs and nothing is written. Still no silent exit: the outcome is
    // shown in a window, and the re-read proves the file kept its bytes.
    let draft = match proposal.draft() {
        Some(draft) => draft,
        None => {
            println!("No task proposed: no window opened, no edit requested, nothing written.");
            return end_without_edit(
                &project,
                &relative,
                args[2].as_str(),
                &target,
                &current,
                "No change",
                "The model proposed no task, so no edit was requested and nothing was sent for an edit.",
            );
        }
    };

    // Say what the next click does before the window is opened, so the terminal and
    // the window agree: this one file and the task text go to the model, and the
    // reply comes back here as a proposal.
    println!(
        "Start task in the next window sends the task text you review there ({} characters) and the \
         current contents of {} to the model as a proposal, and opens its diff here. Nothing is \
         executed and nothing is written until you approve that diff.",
        draft.task().chars().count(),
        args[2]
    );

    // The file-bound draft window names this file and what Start task does with it,
    // and blocks this main thread: one Start task click is exactly one approval of
    // the reviewed text, and that approved text is the one instruction the edit
    // loop uses - never replaced by a fix note.
    let approved = match review_draft_for_file(&target, draft) {
        Some(approved) => approved,
        None => {
            println!("Cancelled in the draft window: no task approved, no edit requested, nothing written.");
            return end_without_edit(
                &project,
                &relative,
                args[2].as_str(),
                &target,
                &current,
                "Declined",
                "Cancel or Escape in the draft window approved no task: no edit was requested and nothing was sent for an edit.",
            );
        }
    };
    let request = approved.text().to_owned();
    // The approved text is model output the reviewer edited, so it is escaped here too.
    println!("Approved task: {}", display_safe(&request));

    // What a later round is correcting: the proposal that was on screen and the
    // note the reviewer typed for it. `None` until a Request fix is answered.
    let mut correction: Option<(String, String)> = None;

    // One window per round, under the same approved-task request and the same
    // pinned original bytes throughout.
    let mut round = 1;
    loop {
        println!("\nRound {round}:");

        // Recheck the pin before anything is proposed or sent: if the file holds
        // something else now, the run ends here with no request made. The discovery
        // turn already done did send this file's original contents to the model, so
        // the refusal says no edit request was sent rather than that nothing at all
        // left this process.
        verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| {
            blocked(
                &target,
                &format!(
                    "The run was blocked before proposing because {err}. No edit request was sent \
                     and nothing was written: the discovery turn already done sent this file's \
                     {} characters as its reviewed excerpt and asked for no edit.",
                    current.chars().count()
                ),
            )
        })?;

        // The first round proposes from the approved task text. Every later round
        // is a correction of the proposal that was on screen, carrying that same
        // approved request, the pinned original bytes and the note.
        let proposed = match correction {
            Some((ref previous, ref note)) => {
                println!(
                    "Asking the model for a correction: sending the approved task, the file as it \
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
        verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| {
            blocked(
                &target,
                &format!(
                    "The run was blocked after the proposal arrived because {err}. Nothing was written by this run."
                ),
            )
        })?;

        // The diff is rendered against the pinned original, so the window shows
        // exactly the change the apply step rechecks against.
        let diff = unified_diff(&current, &proposed);
        if diff.is_empty() {
            // Nothing to approve, so nothing is written: the file keeps its bytes.
            println!("Proposed text equals the current contents: no diff, nothing was written.");
            match report_unchanged(&project, &relative, args[2].as_str(), &current) {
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
        println!("Proposed change to {}:", args[2]);
        print!("{}", display_safe(&diff));

        // The diff window blocks this main thread once per round: Cancel stays
        // the Escape target, Approve is the second button and Request fix the
        // third. `None` comes only off the main thread, where no window can be
        // shown, and is treated as a cancel of the whole run.
        match review_file_change_with_fix(&target, &diff) {
            Some(FixReview::Approved) => {
                // Recheck at the approval moment: the same file, and the same
                // bytes the reviewer just saw, or nothing is written.
                verify_workspace_pin(&project, &relative, &pinned, &current)
                    .map_err(|err| blocked(&target, &format!("Approve was not applied: {err}")))?;
                match apply_workspace_change(&project, &relative, &current, &proposed) {
                    Ok(()) => {
                        println!(
                            "Approve clicked: writing {} now.",
                            pinned.resolved().display()
                        );
                        // The write is only reported as applied once the readback
                        // proves it landed. All three answers get a window and an
                        // exit code.
                        match report_after(&project, &relative, args[2].as_str(), &proposed) {
                            Readback::Verified => {
                                println!("The change was applied.");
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
                                    args[2]
                                ));
                            }
                            Readback::Unreadable(err) => {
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
                                    args[2]
                                ));
                            }
                        }
                    }
                    Err(err) => {
                        // Conflict: the file changed after the round started, so
                        // the write was refused and nothing was written by this run.
                        println!("Conflict: could not apply the change to {}: {err}", args[2]);
                        println!("nothing was written by this run.");
                        let recheck =
                            report_unchanged(&project, &relative, args[2].as_str(), &current);
                        let (detail, failure) = match &recheck {
                            Ok(()) => (
                                format!(
                                    "The write to {} was refused: {err}. Nothing was written by this run.",
                                    pinned.resolved().display()
                                ),
                                format!("the approved change to {} was refused: {err}", args[2]),
                            ),
                            Err(again) => (
                                format!(
                                    "The write to {} was refused: {err}. Nothing was written by this run. However, {again}",
                                    pinned.resolved().display()
                                ),
                                format!(
                                    "the approved change to {} was refused: {err}; also, {again}",
                                    args[2]
                                ),
                            ),
                        };
                        review_outcome(&target, "Blocked", &detail);
                        return Err(failure);
                    }
                }
                return Ok(());
            }
            Some(FixReview::Fix(note)) => {
                // Nothing has reached the endpoint yet - the pin recheck at the top
                // of the next round can still end the run - so this line records
                // the note instead of claiming it was sent.
                println!(
                    "Note recorded for the next round, not yet sent ({} characters):",
                    note.chars().count()
                );
                print!("{}", display_safe(&note));
                correction = Some((proposed, note));
                round += 1;
            }
            Some(FixReview::Cancelled) | None => {
                // Cancel, Escape or the window close ends the whole run: no
                // approval, no fix, no write. The re-read proves the file still
                // holds its own bytes, and both answers get a window.
                println!("Cancel or Escape: nothing approved and nothing was written.");
                match report_unchanged(&project, &relative, args[2].as_str(), &current) {
                    Ok(()) => {
                        review_outcome(
                            &target,
                            "Declined",
                            "Cancel or Escape accepted nothing: nothing was written, and the file still holds its reviewed bytes.",
                        );
                        return Ok(());
                    }
                    Err(err) => {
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

fn print_proposal(proposal: &pi_max::proposal::Proposal) {
    // Both strings are model output, so both are escaped: a reply must not be able
    // to reconfigure the terminal or hide what it said.
    println!(
        "Proposal explanation: {}",
        display_safe(proposal.explanation())
    );
    match proposal.task() {
        Some(task) => println!("Proposed task: {}", display_safe(task)),
        None => println!("Proposed task: none"),
    }
}

/// End the run before any edit was requested, without ending silently.
///
/// Both pre-edit endings - a cancelled draft and a reply proposing no task - report
/// an outcome window and carry the answer in the exit code, and re-read the file so
/// the claim that nothing was written is checked rather than assumed. The headline
/// is the caller's (`Declined` or `No change`) and `detail` says what this ending
/// did not do. The claim that the file kept its bytes is only made when the re-read
/// proves it; when the re-read fails or disagrees, that failure is added instead of
/// the claim being repeated.
fn end_without_edit(
    project: &Path,
    relative: &Path,
    label: &str,
    target: &ChangeTarget<'_>,
    original: &str,
    headline: &str,
    detail: &str,
) -> Result<(), String> {
    match report_unchanged(project, relative, label, original) {
        Ok(()) => {
            review_outcome(
                target,
                headline,
                &format!(
                    "{detail} Nothing was written, and the file still holds its reviewed bytes."
                ),
            );
            Ok(())
        }
        Err(err) => {
            review_outcome(
                target,
                headline,
                &format!(
                    "{detail} However, {err} Nothing was sent for an edit and nothing was written by this run."
                ),
            );
            Err(err)
        }
    }
}

/// Report a blocked outcome in the native window, then return the detail as the
/// run's error, so the reason is visible even when the launching terminal is
/// hidden; nothing about the checks themselves is changed.
fn blocked(target: &ChangeTarget<'_>, detail: &str) -> String {
    review_outcome(target, "Blocked", detail);
    detail.to_string()
}

/// Read the file back after a round that wrote nothing and report that its bytes
/// are unchanged, or fail when they are not.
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
/// proposal, so the reviewer can see what is on disk after a write.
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
/// Display only: the approved bytes written to the file are untouched.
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

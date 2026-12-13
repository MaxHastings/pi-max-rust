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
//! The run opens with the chosen file read and pinned, then the direction step:
//! `read_project_goal` seeds the native direction window so an existing direction
//! is there to revise rather than retype, and that window itself names this file
//! and says what Save leads to - discovery sends the saved direction, the project
//! root's entry names and this file's contents to the model, and only a proposal
//! comes back - before the decision is made. Save saves the typed text with
//! `save_project_goal` under the revision just read (the direction text itself is
//! never printed, only the revision), and the run then continues into the existing
//! discovery call with no second launch. Cancel or Escape in the direction window
//! returns before `discover`: nothing was saved, no discovery request was sent,
//! nothing was written, and the run ends with success. The window also carries a
//! third button, Ask for an edit: an explicit click saves no direction, runs no
//! discovery turn and carries no text of its own, and opens a second window whose
//! editor starts empty whatever the saved direction says. That window names this
//! file and states exactly what the send would carry - only the instruction typed
//! there and this file's contents, never a saved or unsaved direction - and needs
//! its own explicit Send before anything is sent. Only that send's instruction
//! reaches `propose_file_edit` for this file, so the reply comes back as a diff
//! proposal and nothing is written until that proposal is approved. Cancel or
//! Escape in that window sends nothing and ends the run, and the file is rechecked
//! against its pinned bytes before the request, so the proposal is built from the
//! contents the reviewer saw.
//!
//! While the direction window is open the reviewer can still be editing, so the
//! run does not trust what it read before the Save click: the file is rechecked
//! against its pinned bytes and the save carries the revision that was just read.
//! If either moved while the direction was being typed, the run stops before
//! `discover` - no request is sent, nothing is written, the outside edit is kept -
//! and the window says why. Cancel and an unchanged Save behave as before.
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
//! The verified outcome window offers a second button, Continue, and says which
//! button was clicked. OK - and Escape or the window close - ends the run; an
//! explicit Continue click sends nothing and writes nothing either, and only asks
//! the run to go on in this same process. Continue is offline until the reviewer
//! chooses again: the chosen file is read and pinned again, the terminal says
//! exactly what the next request would carry, and a follow-up window then opens
//! with an editable box, where nothing leaves this process until an explicit Send
//! next request click. Cancel or Escape there sends nothing and ends the run, and
//! the write this run already made still stands. Only an approved follow-up is
//! sent, as a new instruction for this file, and the reply comes back under its own
//! diff window and its own Approve, so a follow-up approval is a fresh task
//! approval and the write still needs its own fresh click.
//!
//! That fresh task also has its own result: the follow-up's verified outcome window
//! lists only the requests made for the follow-up, while the requested fixes the
//! previous task collected stay in that task's own report. A correction typed under
//! the earlier task - even one the new instruction contradicts - is therefore never
//! listed again as if it applied to the new task's change.
//!
//! Outcomes are carried in the exit code and reported in one native window after
//! the decision: a saved change reads back equal to the proposal and exits with
//! success, and its window headlines the scope - only the file write is saved
//! and verified, not the task - and shows the reviewer's own wording verbatim and
//! unclipped in a scrollable read-only view to read and copy, kept separate from
//! the status text and never executed. A run approved as proposed, with no request
//! for a fix, shows the exact approved task alone - no diff, no headings and no
//! mention of fixes - exactly as in the last commit. Once a fix has been requested,
//! the same view shows the final change approved in that round first, the approved
//! task second and the requested fixes last, the request list labelled as the
//! reviewer's own and in the order given. The status itself carries none of the
//! reviewer's wording and points only to what the view actually holds, so no long
//! note can crowd it or be mistaken for a check the app ran; a refused write or a
//! mismatched readback exits with failure; a cancel ends with `file bytes
//! unchanged` and exits with success, proving the reviewed change was never
//! applied. A run blocked before proposing says no edit request was
//! sent, not that nothing at all was sent - and what *was* sent is said only when it
//! happened: on the Save path the discovery turn already done sent this file's
//! original contents as its reviewed excerpt, while on the Ask for an edit path no
//! request went out and the account says nothing was sent. Once a write has landed and been
//! verified, no later ending may claim that nothing at all was written: each says it
//! wrote nothing *this round* and names the earlier saves as standing, so an earlier
//! save survives a cancel, a failed follow-up or a refused later write. The two
//! endings that never reach an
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
use pi_max::review::{
    review_direction_for_file, review_follow_up_for_file, review_instruction_for_file,
    review_verified_outcome, sent_before_note, stale_direction_texts, DirectionChoice, FollowUp,
    StaleWhileDeciding, VerifiedOutcome,
};
use pi_max::{
    apply_workspace_change, pin_workspace_file, read_project_goal, read_workspace_file,
    review_draft_for_file, review_file_change_with_fix, review_outcome, save_project_goal,
    unified_diff, verify_workspace_pin, ChangeTarget, FixReview,
};

// The reporting helpers are shared with the fix-path example so both flows carry
// the same blocked, re-read, readback and escaping behaviour; a change here
// reaches both runnable flows at once.
#[path = "shared/mod.rs"]
mod shared;
use shared::{
    blocked, display_safe, follow_up_round, report_after, report_unchanged, FollowUpRound, Readback,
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
    let mut current = read_workspace_file(&project, &relative)
        .map_err(|err| format!("could not read workspace file {}: {err}", args[2]))?;
    let mut pinned = pin_workspace_file(&project, &relative)
        .map_err(|err| format!("could not pin workspace file {}: {err}", args[2]))?;
    println!(
        "Current contents of {} ({} characters).",
        args[2],
        current.chars().count()
    );
    println!("Reviewing {} as {}.", args[2], pinned.resolved().display());

    // Which file the whole run is about, so every window that follows can name it:
    // the direction window says what Save sends to the model about this file, the
    // draft window says which file Start task sends, and each round says which file
    // Approve would write.
    let target = ChangeTarget {
        label: args[2].as_str(),
        resolved: pinned.resolved(),
    };

    // The direction step: seed the window from the saved direction so an existing
    // one is there to revise, and the window itself names this file and says what
    // Save leads to before the decision is made. Save keeps the typed text under
    // the revision just read, so a stale revision is rejected instead of
    // overwriting. The direction text stays private: only revisions are reported.
    let goal = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
    if goal.text.is_empty() {
        println!("No direction saved for this project yet; the window starts empty.");
    } else {
        println!(
            "Seeded with the saved direction (revision {}).",
            goal.revision
        );
    }
    // The native window blocks this main thread. `Saved(text)` comes only from an
    // explicit Save click with a non-blank direction and is exactly what was typed.
    // `AskForEdit` carries no text at all - it is only the choice of that path, so
    // the saved direction seeded in this window's editor is never handed on as an
    // instruction; the instruction is typed fresh in the window opened below.
    // Cancel, Escape and the close all return None, and the run ends here: no
    // request is sent and nothing is written.
    let typed_instruction = match review_direction_for_file(&target, &goal.text) {
        Some(DirectionChoice::Saved(text)) => {
            // The save carries the revision just read, so a direction saved by
            // something else while this window was open is refused rather than
            // overwritten, and the run stops there with a window instead of
            // proposing from a direction nobody reviewed.
            let saved = match save_project_goal(&data_dir, &project, &text, &goal.revision) {
                Ok(saved) => saved,
                Err(err) => {
                    // A refused save is reported as a refused save: the reason says
                    // why (revision conflict, read-only store), and the window adds
                    // no claim that the saved direction changed.
                    return stopped_while_deciding(
                        &target,
                        false,
                        false,
                        &format!("the direction could not be saved: {err}"),
                    );
                }
            };
            println!("Saved direction, revision: {}", saved.revision);

            // The file may have been edited while the direction was typed. Without
            // this recheck the next request would carry contents the reviewer never
            // saw, and every later round would be refused as stale anyway.
            if let Err(err) = verify_workspace_pin(&project, &relative, &pinned, &current) {
                return stopped_while_deciding(&target, true, true, &err.to_string());
            }
            // The Save path continues through discovery and the draft window.
            None
        }
        Some(DirectionChoice::AskForEdit) => {
            // This path saves no direction and runs no discovery turn. Nothing from
            // the direction window is carried into the request, so the instruction
            // is typed fresh in a window that starts empty and says exactly what its
            // send carries. The file is still rechecked against its pinned bytes so
            // the proposal is built from the contents the reviewer saw.
            if let Err(err) = verify_workspace_pin(&project, &relative, &pinned, &current) {
                return stopped_while_deciding(&target, true, false, &err.to_string());
            }
            println!(
                "Ask for an edit: no direction was saved and nothing has been sent. The next \n\
                 window starts empty; it names the file, says only the instruction you type there \n\
                 and the current contents of {} would be sent, and sends only when you click \n\
                 Send there. Nothing is written until you approve that diff.",
                args[2]
            );
            // Offline until the reviewer types and clicks Send: nothing reaches the
            // model on this window's opening, and cancelling it sends nothing.
            match review_instruction_for_file(&target) {
                Some(instruction) => Some(instruction),
                None => {
                    println!(
                        "Cancel or Escape in the instruction window: no instruction was sent, no \n\
                         edit request was made, and nothing was written."
                    );
                    return Ok(());
                }
            }
        }
        None => {
            println!(
                "Cancel or Escape in the direction window: no direction was entered or saved, \
                 no discovery request was sent, and nothing was written."
            );
            return Ok(());
        }
    };

    // What already left this process before the edit loop starts, so a blocked round
    // accounts for it honestly instead of assuming the round number: only the Save path
    // ran a discovery turn that sent this file's contents, while the Ask for an edit
    // path has sent nothing at all, and a block before proposing sends nothing more.
    let earlier_send = typed_instruction.is_none().then(|| {
        format!(
            "The discovery turn already done sent this file's {} characters as its reviewed \
             excerpt and asked for no edit.",
            current.chars().count()
        )
    });

    // What the edit loop's first request carries. On the Ask for an edit path it is
    // the instruction the reviewer typed and explicitly sent in the fresh window,
    // which stands in place of the discovery turn and the draft window; on the Save
    // path the approved task text arrives through discovery and the file-bound draft
    // review as before.
    let mut request = match typed_instruction {
        Some(instruction) => {
            println!(
                "Ask for an edit: sending your typed instruction ({} characters) and the \
                 current contents of {} to the model as one proposal. Nothing is written \
                 until you approve the diff.",
                instruction.chars().count(),
                args[2]
            );
            instruction
        }
        None => {
            // One read-only discovery turn from the saved direction: the prompt
            // carries the direction, the root's entry names and the chosen file's
            // text.
            let proposal = discover(
                &data_dir,
                &project,
                Intent::Build,
                Some(&current),
                |prompt| complete(&url, &model, &token, prompt),
            )
            .map_err(|err| err.to_string())?;
            print_proposal(&proposal);

            // Without a proposed task there is nothing to review or approve, so
            // nothing further runs and nothing is written. Still no silent exit:
            // the outcome is shown in a window, and the re-read proves the file
            // kept its bytes.
            let draft = match proposal.draft() {
                Some(draft) => draft,
                None => {
                    println!(
                        "No task proposed: no window opened, no edit requested, nothing written."
                    );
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

            // Say what the next click does before the window is opened, so the
            // terminal and the window agree: this one file and the task text go
            // to the model, and the reply comes back here as a proposal.
            println!(
                "Start task in the next window sends the task text you review there ({} characters) and the \
                 current contents of {} to the model as a proposal, and opens its diff here. Nothing is \
                 executed and nothing is written until you approve that diff.",
                draft.task().chars().count(),
                args[2]
            );

            // The file-bound draft window names this file and what Start task does
            // with it, and blocks this main thread: one Start task click is exactly
            // one approval of the reviewed text, and that approved text is the one
            // instruction the edit loop uses - never replaced by a fix note.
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
            approved.text().to_owned()
        }
    };
    // The instruction the next request carries. A Continue click replaces it with
    // the follow-up the reviewer approves in its own window, so no old approval
    // carries into a new request.
    // The approved text is model output the reviewer edited, so it is escaped here too.
    println!("Approved task: {}", display_safe(&request));
    // How many approved writes have landed and been verified in this run. Before
    // the first one it is zero, and "nothing was written by this run" is true;
    // after it, that claim would be false however the run ends, so every later
    // outcome scopes its write claim to this round with `write_account`.
    let mut saved_writes = 0usize;

    // What a later round is correcting: the proposal that was on screen and the
    // note the reviewer typed for it. `None` until a Request fix is answered.
    let mut correction: Option<(String, String)> = None;
    // Every requested fix note, in the order it was given and unchanged, so the
    // verified outcome can show the reviewer's own requests in full on the way to
    // this round without implying any of them was refused.
    //
    // These belong to the one task now in review. A follow-up is a new task, so the
    // list is emptied at that boundary and the new task starts with no requests of
    // its own: a task's result carries only its own requests.
    let mut declined_fix_notes: Vec<String> = Vec::new();

    // One window per round, under the same approved-task request and the same
    // pinned original bytes throughout.
    let mut round = 1;
    loop {
        // Rebuilt from the pin this round is about, so a Continue that refreshed
        // the pin is reported against the file it resolved to now.
        let target = ChangeTarget {
            label: args[2].as_str(),
            resolved: pinned.resolved(),
        };

        println!("\nRound {round}:");

        // Recheck the pin before anything is proposed or sent: if the file holds
        // something else now, the run ends here with no request made. The discovery
        // turn already done did send this file's original contents to the model, so
        // the refusal says no edit request was sent rather than that nothing at all
        // left this process.
        verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| {
            // What was sent before the block is the caller's own account, and only
            // on the first round: a later round's excerpt is the previous save, so
            // no extra claim is added there. On the Ask for an edit path the account
            // is `None` and the window says nothing was sent, never that a discovery
            // turn sent contents.
            let earlier = if round == 1 {
                sent_before_note(earlier_send.as_deref())
            } else {
                String::new()
            };
            blocked(
                &target,
                &format!(
                    "The run was blocked before proposing because {err}. No edit request was sent \
                     by this round. {}{earlier}",
                    write_account(saved_writes),
                    earlier = earlier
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
                            "The correction request failed: {err}. {}",
                            write_account(saved_writes)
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
                        "The proposal request failed: {err}. {}",
                        write_account(saved_writes)
                    ),
                )
            })?,
        };
        verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| {
            blocked(
                &target,
                &format!(
                    "The run was blocked after the proposal arrived because {err}. {}",
                    write_account(saved_writes)
                ),
            )
        })?;

        // The diff is rendered against the pinned original, so the window shows
        // exactly the change the apply step rechecks against.
        let diff = unified_diff(&current, &proposed);
        if diff.is_empty() {
            // Nothing to approve, so nothing is written: the file keeps its bytes.
            println!(
                "Proposed text equals the current contents: no diff, nothing was written by this round."
            );
            match report_unchanged(&project, &relative, args[2].as_str(), &current) {
                Ok(()) => {
                    review_outcome(
                        &target,
                        "No change",
                        &format!(
                            "The proposed text equals the current contents, so there was nothing to \
                             approve and nothing was written by this round. {}",
                            write_account(saved_writes)
                        ),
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
                verify_workspace_pin(&project, &relative, &pinned, &current).map_err(|err| {
                    blocked(
                        &target,
                        &format!(
                            "Approve was not applied: {err}. {}",
                            write_account(saved_writes)
                        ),
                    )
                })?;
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
                                // Counted here, at the moment the readback proves it, so every
                                // later outcome in this run knows a write has landed.
                                saved_writes += 1;
                                // The window headlines the scope - only the file write is
                                // verified, not the task - and shows the reviewer's own
                                // wording verbatim and unclipped in a read-only scrollable
                                // view to read and copy: the exact approved task alone when
                                // nothing was asked to change, or the final change, the task
                                // and the requested fixes each under its own line once a
                                // fix was requested. The status carries none of the
                                // reviewer's wording and promises only what the view holds,
                                // so the request list is labelled as their own and never
                                // presented as a refusal or an app check, and a long note
                                // scrolls in the view instead of taking over the window.
                                // Nothing here is executed and no step is suggested as
                                // safe, so the window never overstates the run.
                                match review_verified_outcome(
                                    &target,
                                    &diff,
                                    &request,
                                    round,
                                    &declined_fix_notes,
                                ) {
                                    // The click itself sent nothing and wrote nothing:
                                    // it only reads and pins the file again, says what
                                    // the next request would carry, and then asks for a
                                    // follow-up in its own window. Nothing reaches the
                                    // model until that box is approved, and the reply
                                    // still needs its own Approve to write anything.
                                    Some(VerifiedOutcome::Continue) => {
                                        println!(
                                            "Continue: that click sent nothing and wrote nothing. \
                                             Re-reading and re-pinning {} for the next round.",
                                            args[2]
                                        );
                                        let reread = read_workspace_file(&project, &relative)
                                            .map_err(|err| {
                                                format!(
                                                    "could not re-read workspace file {}: {err}",
                                                    args[2]
                                                )
                                            })?;
                                        let repinned = pin_workspace_file(&project, &relative)
                                            .map_err(|err| {
                                                format!(
                                                    "could not pin workspace file {}: {err}",
                                                    args[2]
                                                )
                                            })?;
                                        // The write just landed, so the bytes on disk are
                                        // what the next diff is shown against and what its
                                        // Approve would replace, and the pin records that
                                        // same file again.
                                        current = reread;
                                        pinned = repinned;
                                        // The window the rest of this branch names is built
                                        // from the pin this round resolved to, so it reports
                                        // the file as it stands now.
                                        let next_target = ChangeTarget {
                                            label: args[2].as_str(),
                                            resolved: pinned.resolved(),
                                        };
                                        // Nothing carries over from the round just
                                        // approved: no correction is queued, and the next
                                        // round needs its own Approve to write anything.
                                        correction = None;

                                        // What the next request would carry, stated before
                                        // the window opens so the reviewer can see it and
                                        // still choose. No request is made here.
                                        println!(
                                            "The next request would send, and nothing else: your \
                                             follow-up, which you type in the next window, plus the \
                                             current contents of {} ({} characters). Its reply \
                                             comes back as a new proposal needing its own Approve, \
                                             so that send writes nothing either.",
                                            args[2],
                                            current.chars().count()
                                        );

                                        // Offline until the reviewer chooses: Send next
                                        // request is the only way to a request, and Cancel,
                                        // Escape and the window close send nothing and end
                                        // the run with this run's earlier save intact. The
                                        // ask-then-send order and the new task's empty request
                                        // list live in `shared::follow_up_round`, which its own
                                        // tests cover, so the send here cannot run before consent.
                                        match follow_up_round(
                                            || match review_follow_up_for_file(&next_target) {
                                                Some(FollowUp::Sent(follow_up)) => Some(follow_up),
                                                Some(FollowUp::Cancelled) | None => None,
                                            },
                                            |follow_up| {
                                                // The follow-up is a new instruction, so it
                                                // gets a fresh request and its own diff window.
                                                println!(
                                                    "Follow-up approved: sending it now with the \
                                                     current contents of {} ({} characters). Nothing \
                                                     is written by this send.",
                                                    args[2],
                                                    current.chars().count()
                                                );
                                                request = follow_up;
                                            },
                                            &mut declined_fix_notes,
                                        ) {
                                            // The request list was emptied by the call: the
                                            // previous task's notes were already shown in that
                                            // task's own result window, so this task's result
                                            // lists only what it asked for. The write this run
                                            // saved is untouched.
                                            FollowUpRound::Approved => {
                                                println!(
                                                    "New task: its result will list only requests \
                                                     made for it. The previous task's requested \
                                                     fixes stay in that task's own report, and the \
                                                     writes this run already saved stand."
                                                );
                                                round += 1;
                                                continue;
                                            }
                                            FollowUpRound::Cancelled => {
                                                println!(
                                                    "Cancel or Escape in the follow-up box: no \
                                                     follow-up was sent, so no request was made by \
                                                     this round. {}",
                                                    write_account(saved_writes)
                                                );
                                                match report_unchanged(
                                                    &project,
                                                    &relative,
                                                    args[2].as_str(),
                                                    &current,
                                                ) {
                                                    Ok(()) => {
                                                        review_outcome(
                                                            &next_target,
                                                            "Ended",
                                                            &format!(
                                                                "Cancel or Escape in the follow-up \
                                                                 box sent nothing and no request was \
                                                                 made by this round. {} The file \
                                                                 keeps the bytes this round \
                                                                 re-read.",
                                                                write_account(saved_writes)
                                                            ),
                                                        );
                                                        return Ok(());
                                                    }
                                                    Err(err) => {
                                                        review_outcome(
                                                            &next_target,
                                                            "Ended",
                                                            &format!(
                                                                "Cancel or Escape in the follow-up box \
                                                                 sent nothing and no request was made \
                                                                 by this round. {}. However, {err}",
                                                                write_account(saved_writes)
                                                            ),
                                                        );
                                                        return Err(err);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // OK, Escape and the window close end the run.
                                    Some(VerifiedOutcome::Done) | None => {}
                                }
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
                        // Conflict: the file changed after the round started, so this
                        // write was refused - but an earlier approved save in the same run
                        // still stands, so the claim is scoped to this round.
                        println!("Conflict: could not apply the change to {}: {err}", args[2]);
                        println!("{}", write_account(saved_writes));
                        let recheck =
                            report_unchanged(&project, &relative, args[2].as_str(), &current);
                        let (detail, failure) = match &recheck {
                            Ok(()) => (
                                format!(
                                    "The write to {} was refused: {err}. {}",
                                    pinned.resolved().display(),
                                    write_account(saved_writes)
                                ),
                                format!("the approved change to {} was refused: {err}", args[2]),
                            ),
                            Err(again) => (
                                format!(
                                    "The write to {} was refused: {err}. {}. However, {again}",
                                    pinned.resolved().display(),
                                    write_account(saved_writes)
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
                // Kept for the outcome window, in the order given and whole, so
                // the request's ending is shown as typed: this note is the
                // correction the reviewer asked for after declining the previous
                // proposal, and it is theirs, not a check this app ran.
                declined_fix_notes.push(note.clone());
                correction = Some((proposed, note));
                round += 1;
            }
            Some(FixReview::Cancelled) | None => {
                // Cancel, Escape or the window close ends the whole run: no
                // approval, no fix, no write. The re-read proves the file still
                // holds its own bytes, and both answers get a window.
                println!(
                    "Cancel or Escape: nothing approved, and nothing was written by this round. {}",
                    write_account(saved_writes)
                );
                match report_unchanged(&project, &relative, args[2].as_str(), &current) {
                    Ok(()) => {
                        review_outcome(
                            &target,
                            "Declined",
                            &format!(
                                "Cancel or Escape accepted nothing, and nothing was written by this \
                                 round. The file still holds its reviewed bytes. {}",
                                write_account(saved_writes)
                            ),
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

/// Stop the run before anything is sent, because the reviewed file moved or the
/// typed direction was not saved while the direction window was open, and say what
/// happened and why in the window.
///
/// The outside edit is kept: the caller only reports what already happened. The
/// reason - a refused save's error or the pin mismatch - is added to the report so
/// a reviewer sees which check stopped the run, and the same text is the run's
/// error; the window itself never invents a cause beyond it.
fn stopped_while_deciding(
    target: &ChangeTarget<'_>,
    file_changed: bool,
    direction_saved: bool,
    reason: &str,
) -> Result<(), String> {
    let check = StaleWhileDeciding {
        target,
        file_changed,
        direction_saved,
    };
    let (headline, detail) = match stale_direction_texts(&check) {
        Some(texts) => texts,
        // Unreachable: one of the two flags is always true here.
        None => return Err(reason.to_string()),
    };
    println!("{detail}");
    review_outcome(target, &headline, &format!("{detail} {reason}"));
    Err(reason.to_string())
}

/// What a stopped round may honestly claim about writes.
///
/// Before the first approved write lands, `saved_writes` is zero and "nothing was
/// written by this run" is true. Once one has landed it is not: that save stands
/// whatever happens next, so a cancel, a failed follow-up or a refused later write
/// is reported as writing nothing *this round*, with the earlier saves named as
/// still in place rather than swept away by a blanket claim.
fn write_account(saved_writes: usize) -> String {
    match saved_writes {
        0 => "Nothing was written by this run.".to_string(),
        1 => "Nothing was written by this round; the write this run already saved stands."
            .to_string(),
        count => format!(
            "Nothing was written by this round; the {count} writes this run already saved stand."
        ),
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

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

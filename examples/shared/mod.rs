//! Reporting helpers shared by the review examples, so the two runnable flows
//! carry the same correction, approval and honest-outcome behaviour: the blocked
//! outcome always gets a window, the re-read after a no-write round proves the
//! bytes are unchanged, and the readback after a write stays three different
//! answers - verified, mismatched, or unreadable - rather than collapsing into
//! save or refusal. Display-escaped text keeps a model reply from reconfiguring
//! the terminal; only what is printed is escaped, and the approved bytes written
//! to the file are verbatim.

use std::path::Path;

use pi_max::read_workspace_file;
// The window-backed helper needs the native review module, which exists only with
// the `macos-review` feature on macOS. Everything else here - the follow-up round
// and the readback reporting - is plain code, so it is compiled and tested with or
// without that feature.
#[cfg(all(feature = "macos-review", target_os = "macos"))]
use pi_max::{review_outcome, ChangeTarget};

/// Report a blocked outcome in the native window, then return the detail as the
/// run's error. Every failure after the review target exists comes through here,
/// so the reason is visible in a window even when the launching terminal is
/// hidden; nothing about the checks themselves is changed.
#[cfg(all(feature = "macos-review", target_os = "macos"))]
pub fn blocked(target: &ChangeTarget<'_>, detail: &str) -> String {
    review_outcome(target, "Blocked", detail);
    detail.to_string()
}

/// Read the file back after a round that wrote nothing and report that its bytes
/// are unchanged, or fail when they are not - a difference means the file was
/// changed outside this run, which the caller must hear about.
pub fn report_unchanged(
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
pub enum Readback {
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
pub fn report_after(project: &Path, relative: &Path, label: &str, proposed: &str) -> Readback {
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

/// What a follow-up round settled on.
// Not every example that includes this module takes the Continue branch, so an
// example without it never references these two items; the tests below are what
// cover them.
#[allow(dead_code)]
pub enum FollowUpRound {
    /// The reviewer approved the follow-up box: `send` ran with that text and the
    /// request list was emptied for the new task.
    Approved,
    /// The reviewer cancelled or closed the box: `send` was never called and the
    /// request list is left exactly as it stood.
    Cancelled,
}

/// Ask once whether to send, and only send if that answer says so.
///
/// This is the whole consent-then-send step of the Continue branch, so the order
/// cannot be inverted here by mistake: `consent` is asked first and `send` runs
/// only on its `Some(text)` - the text is exactly what the box returned - and a
/// `None` (cancel, Escape or the window close) leaves `send` uncalled. The request
/// list is emptied only on approval, because the approved follow-up starts a new
/// task and the notes the previous task collected stay in that task's own report.
///
/// Nothing about the request itself is decided here: the caller passes what the
/// window said and what to do with the approved text, so the window code and the
/// request code stay separate. `tests/follow_up_round.rs` includes this module and
/// covers both directions of this step.
#[allow(dead_code)]
pub fn follow_up_round(
    mut consent: impl FnMut() -> Option<String>,
    send: impl FnOnce(String),
    notes: &mut Vec<String>,
) -> FollowUpRound {
    match consent() {
        Some(follow_up) => {
            // A new task starts here, so it starts with an empty request list.
            notes.clear();
            send(follow_up);
            FollowUpRound::Approved
        }
        None => FollowUpRound::Cancelled,
    }
}

/// Render text for printing with every control character escaped as `\xNN`.
///
/// A proposal or note can carry ESC or another control character; printed raw it
/// would reconfigure the terminal and hide what was sent or changed. This is
/// display only: the approved bytes written to the file are untouched.
pub fn display_safe(text: &str) -> String {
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

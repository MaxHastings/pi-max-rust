//! Native macOS review window for one editable [`Draft`].
//!
//! Behind the `macos-review` feature and macOS only, [`review_draft`] shows a
//! standard AppKit `NSAlert` whose accessory view is a scrollable plain
//! `NSTextView`. It blocks the calling main thread until the user chooses.
//!
//! [`review_change`] shows a second window for one proposed change: a
//! read-only diff with no default button, where Cancel is only the cancel
//! button and the Escape target, and approval needs an explicit Approve click.
//! It reads and writes no file.
//! [`review_file_change`] shows the same window for a change bound to one named
//! project file: the headline names that file, and the body says the resolved
//! path it will be written to and that Approve writes it right away, so the
//! reviewer can tell two files holding identical text apart and know what
//! approving does even when the launching terminal is not visible.
//!
//! [`review_draft_for_file`] shows that same editable window for a draft whose
//! approval leads straight to a proposed edit of one named project file. The
//! headline names that file, and the body says Start task sends the edited task
//! and this file's contents to the model, that the reply comes back here as a
//! proposed change, and that nothing is executed or written until that proposal
//! is approved - so the reviewer knows which file is involved and what happens
//! before clicking. [`review_draft`] keeps its own wording: in the standalone
//! flow the approval leads to the saved task and no file edit follows, so saying
//! a file is being sent to the model there would be wrong.
//!
//! The window only offers approval: the message text states that Start task
//! approves the task and that nothing is executed here. The proposal
//! explanation is shown separately from the editable text, and the approved text
//! is read back from the text view unchanged, so the user's spaces, tabs, blank
//! lines and trailing newlines survive. Smart substitutions, smart insert and
//! delete, text replacement and spelling correction are off, so AppKit never
//! rewrites what was typed.
//!
//! Cancel is the first button, so it is the default button and what Escape
//! resolves to; approval needs an explicit click on Start task. Invalid task
//! text keeps the window open with the edits intact plus an alert explaining why,
//! so the user can correct it. Before the window is shown the shared application
//! is made an ordinary foreground app and asked to bring its own windows forward,
//! and the alert window is ordered front regardless, so launching from a terminal
//! lands straight in the editor instead of leaving the dialog behind other windows
//! and the process inactive. Only this process's own windows are raised; no other
//! application is touched and no global setting is changed. Nothing here reads or writes files, opens a network
//! connection, spawns a process, installs a shortcut or has any effect beyond the
//! single window and [`Draft::start_task`]. The only thread check is the safe
//! `MainThreadMarker::new`, so this module contains no `unsafe` code.

use std::path::Path;

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertSecondButtonReturn, NSAlertStyle, NSAlertThirdButtonReturn, NSApplication,
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSAutoresizingMaskOptions,
    NSBorderType, NSButton, NSRunningApplication, NSScrollView, NSTextView, NSView, NSWindow,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUTF8StringEncoding};

// `FollowUp` is aliased: this module already has its own `FollowUp` for the file
// follow-up box, and the two are unrelated.
use crate::proposal::{ApprovedTask, Draft, FollowUp as TurnFollowUp, TaskLine};
use crate::{NamedQuote, QuotedLineStatus, SearchMatch};

/// What the window says about what approving does and does not do.
const APPROVAL_NOTE: &str =
    "Start task approves this task only. Nothing is executed here: no command runs and no file changes.";

const EDITOR_MIN: NSSize = NSSize::new(460.0, 140.0);
const EDITOR_MAX: NSSize = NSSize::new(460.0, 320.0);

/// How far the text document inside a scrollable panel may grow.
///
/// The panel's own frame stays `EDITOR_MIN`, and that frame is what sets the
/// alert's height, so the window stays on the screen whatever the text length is.
/// The document inside it has to grow to the whole text, because the scroll view
/// can only reach as far as its document view: with the document limited to
/// `EDITOR_MAX`'s 320 points it stopped growing there, so the 140-hit consent
/// listing - 2,002 points of text at the panel's width - showed only its first
/// 16% and the last line could not be scrolled to at all. This limit is only a
/// guard against a nonsensical figure; no listing built here comes close to it.
const PANEL_DOC_MAX: NSSize = NSSize::new(EDITOR_MIN.width, 1.0e9);

/// Review `draft` in a native macOS window, blocking the calling main thread.
///
/// Returns the [`ApprovedTask`] produced by an explicit Start task click, or
/// `None` when the user cancels with the Cancel button or Escape. `None` is also
/// returned off the main thread, where no window can be shown. Approval goes
/// through the existing [`Draft::start_task`], the only validation this path can
/// perform, and exactly one Start task click can produce at most one approved
/// task. Nothing is executed.
///
/// Invalid task text keeps the review open with the edits intact and the reason
/// reported, so the user can correct it.
pub fn review_draft(draft: Draft) -> Option<ApprovedTask> {
    // The explanation is shown separately from the editable text, so it is never
    // part of the text the approval reads back.
    let explanation = draft.explanation().to_owned();
    show_draft(APPROVAL_NOTE, &explanation, draft)
}

/// Review a draft whose approval leads to a proposed edit of one named file, in a
/// native macOS window, blocking the calling main thread.
///
/// The same window as [`review_draft`] - Cancel first as the Escape target,
/// Start task second, editor focused, and the user's edits kept after a refused
/// approval - with the wording from [`draft_file_texts`]: the headline names the
/// file, and the body says Start task sends the edited task and this file's
/// contents to the model, its reply comes back as a proposed change, and nothing
/// is executed or written until that proposal is approved. The standalone window's
/// own note is deliberately not reused, because here Start task does lead to a
/// model request about a named file, and the standalone window keeps the wording
/// that is accurate for it.
///
/// Answers are the same: `Some(approved)` only from an explicit Start task click,
/// `None` for Cancel, Escape and off the main thread. Nothing is executed and no
/// file is read or written here.
pub fn review_draft_for_file(target: &ChangeTarget<'_>, draft: Draft) -> Option<ApprovedTask> {
    let (message, note) = draft_file_texts(target);
    // Same shape as the change window: the proposal explanation first, then what
    // this approval does next. An empty explanation leaves just the note.
    let explanation = draft.explanation().to_owned();
    let informative = if explanation.trim().is_empty() {
        note
    } else {
        format!("{explanation}\n\n{note}")
    };
    show_draft(&message, &informative, draft)
}

/// What the task-search draft window says about what Start task does and does not
/// do.
///
/// The standalone [`APPROVAL_NOTE`] claims "no file changes", which is wrong once a
/// caller saves the approved task after this window: this note instead says the
/// approval itself writes nothing and points at the next window, where the exact
/// search term and the exact task file are named before anything is written.
const TASK_SEARCH_NOTE: &str =
    "Start task only approves this task: no command runs and nothing is written yet. The next \
     window shows the exact search term and the exact task file that would be saved, and only \
     that window's approval searches or writes. Cancel or Escape here approves nothing.";

/// Review a draft whose approval leads to a named search and a task save, in a
/// native macOS window, blocking the calling main thread.
///
/// Same window as [`review_draft`] - Cancel first as the Escape target, Start task
/// second, editor focused, edits kept after a refused approval - with the
/// task-search note below: the approval writes nothing by itself, and the
/// following consent window ([`review_task_search_consent`]) is where the reviewer
/// sees the exact search term and the exact task file before anything is searched
/// or saved. That is what keeps this window's wording honest where the caller does
/// save the task, which the standalone note's "no file changes" claim does not.
///
/// Answers are the same: `Some(approved)` only from an explicit Start task click,
/// `None` for Cancel, Escape and off the main thread. Nothing is executed, and no
/// file is read or written here.
pub fn review_draft_for_task_search(draft: Draft) -> Option<ApprovedTask> {
    let explanation = draft.explanation().to_owned();
    let informative = if explanation.trim().is_empty() {
        TASK_SEARCH_NOTE.to_owned()
    } else {
        format!("{explanation}\n\n{TASK_SEARCH_NOTE}")
    };
    show_draft("Start task proposes a search.", &informative, draft)
}

/// The editable draft window itself, with `message` as the headline and
/// `informative` as the body.
///
/// [`review_draft`] and [`review_draft_for_file`] both come through here, so the
/// two flows cannot drift apart in how the window is built, raised, answered or
/// how the edited text is read back; only their wording differs.
fn show_draft(message: &str, informative: &str, mut draft: Draft) -> Option<ApprovedTask> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    // The shared application owns the modal loop the alert runs in.
    let app = NSApplication::sharedApplication(mtm);
    // Without this the process stays a background agent: the alert appears but is
    // neither the key window nor visible to accessibility tools.
    prepare_application(&app);

    // `draft` holds the latest text the user typed, so each iteration starts
    // from the edits rather than the original proposal.
    loop {
        let (scroll_view, text_view) = editor(&mtm, draft.task());

        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(message));
        // The explanation is shown separately and is never part of the text.
        alert.setInformativeText(&NSString::from_str(informative));
        alert.setAccessoryView(Some(&scroll_view));

        // Cancel first, so it is the default button and the Escape target;
        // Start task needs an explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _start: Retained<NSButton> =
            alert.addButtonWithTitle(&NSString::from_str("Start task"));

        // Size the alert first, then make its window the key window with the
        // editor holding keyboard focus before the modal loop starts.
        alert.layout();
        focus_editor(&alert.window(), &text_view);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return None;
        }

        // The edited text becomes the new draft text before approval is
        // attempted, so a rejected attempt still carries the user's edits into
        // the next iteration instead of the original proposal.
        draft.edit_task(task_text(&text_view));
        match draft.clone().start_task() {
            Ok(approved) => return Some(approved),
            Err(err) => show_feedback(&mtm, &format!("{err}\n\nYour edits were kept.")),
        }
    }
}

/// What the change-review window says about what approving and cancelling do.
const CHANGE_NOTE: &str =
    "Approve accepts this change. Cancel or Escape accepts nothing and changes nothing.";

/// The project file a proposed change is about.
pub struct ChangeTarget<'a> {
    /// The path as the caller named it, e.g. `notes.txt`.
    pub label: &'a str,
    /// The file `label` resolves to: the canonical path the write would replace.
    pub resolved: &'a Path,
}

/// The words a file-change window uses: a short headline naming the file and the
/// write, and a body that names where the file is and what approving does next.
///
/// The resolved path appears exactly once, in the body, so a long project path is
/// not repeated across two paragraphs and pushes the buttons off screen. The
/// headline stays short enough to read at a glance, and the body keeps the two
/// facts that decide the answer: Approve writes right away, and a file that
/// changed since the diff was shown is refused.
pub fn file_change_texts(target: &ChangeTarget<'_>) -> (String, String) {
    let resolved = target.resolved.display().to_string();
    (
        format!("Approve writes this change to {} now.", target.label),
        format!(
            "Approve replaces {resolved} as soon as you click, with no further \
             confirmation. If that file changed since this diff was shown, the \
             write is refused and nothing is written.

\
             Cancel, Escape or closing this window accepts nothing and changes nothing.",
            resolved = resolved
        ),
    )
}

/// The words the file-bound draft window uses: a short headline naming the file
/// the approved task is about, and a body that says where the edited task and the
/// file go when Start task is clicked, and what still needs a second approval.
///
/// In the joined flow one Start task click is a model request about this one file,
/// so the reviewer is entitled to see that before clicking: which file, that their
/// edited task and the file's current contents are sent, and that the reply only
/// comes back as a proposal which a separate Approve click writes. The resolved
/// path appears once, in the body, so the headline stays short and a nested path
/// still tells two identically named files apart. The send is described once, by
/// Start task, and cancelling is described by what it accepts, so no second use of
/// "sends" can contradict the first.
pub fn draft_file_texts(target: &ChangeTarget<'_>) -> (String, String) {
    (
        format!("Start task proposes a change to {}.", target.label),
        format!(
            "Start task sends your edited task and this file's contents ({resolved}) to the \
             model, and its reply comes back here as a proposed change you approve \
             separately. Nothing is executed and nothing is written until you approve that \
             proposal. Cancel or Escape accepts nothing.",
            resolved = target.resolved.display()
        ),
    )
}

/// Review a proposed change shown as a read-only diff in a native macOS window,
/// blocking the calling main thread.
///
/// The `diff` text is displayed exactly as given in a non-editable text view, so
/// the reviewer sees the proposed change without anything here rewriting it.
/// This window has no default button: Cancel is only the cancel button and the
/// Escape target, and Return activates no button and leaves the window open.
/// Approval needs an explicit click on Approve; only that click returns
/// `Some(())`. Cancel, Escape, closing the window and running off the main
/// thread all return `None`. Nothing is executed and no file is read or written
/// here: the result is only a signal for the caller to act on.
pub fn review_change(diff: &str) -> Option<()> {
    show_change(CHANGE_NOTE, None, diff)
}

/// Review a proposed change to one named project file in a native macOS window,
/// blocking the calling main thread.
///
/// Same window as [`review_change`], but the headline names the file in `target`
/// and the body names the resolved path it would be written to and states that
/// Approve writes it immediately with no further confirmation. That is what lets a
/// reviewer pick out the file being changed when two files hold identical text,
/// and what happens next, without having to read the terminal that launched it.
///
/// As with [`review_change`], nothing here reads or writes a file: `Some(())` comes
/// only from an explicit Approve click, and it is a signal for the caller to act.
pub fn review_file_change(target: &ChangeTarget<'_>, diff: &str) -> Option<()> {
    let (message, informative) = file_change_texts(target);
    show_change(&message, Some(informative.as_str()), diff)
}

/// What the search window says, decided without a window: a headline reporting
/// how many matches the phrase had, and a body listing every match as
/// `<path relative to the project>:<line number>: <the source line>`, or saying
/// the phrase was not found. Both cases state that nothing was changed, so the
/// wording is testable and identical in the real window.
pub fn search_texts(needle: &str, matches: &[SearchMatch]) -> (String, String) {
    let headline = if matches.is_empty() {
        format!("No matches for \"{needle}\" in the project")
    } else if matches.len() == 1 {
        format!("1 match for \"{needle}\" in the project")
    } else {
        format!("{} matches for \"{needle}\" in the project", matches.len())
    };
    if matches.is_empty() {
        return (
            headline,
            "The phrase was not found in the files that were searched under the project. The \
             `.git`, `target` and other dot files and dot folders were not searched, and \
             symlinked, binary and oversized files were skipped, so this claim covers only \
             the files actually read. Nothing was changed."
                .to_string(),
        );
    }
    let mut body = String::from(
        "Each line is <path relative to the project>:<line number>: the source line.\n",
    );
    for m in matches {
        body.push_str(&format!(
            "{}:{}: {}\n",
            m.relative_path, m.line_number, m.line
        ));
    }
    if matches.len() >= crate::MAX_SEARCH_MATCHES {
        body.push_str(&format!(
            "Results are capped at {} matches.\n",
            crate::MAX_SEARCH_MATCHES
        ));
    }
    body.push_str("Done or Cancel closes this window; nothing was changed.");
    (headline, body)
}

/// Review the results of one project-wide phrase search in a native macOS
/// window, blocking the calling main thread.
///
/// The window is read-only: the matched source lines and their locations
/// (from [`search_texts`]) are shown in a scrollable text view, and the only
/// buttons are Cancel (first, the Escape target) and Done. `Some(())` comes
/// only from an explicit Done click; Cancel, Escape, closing the window and
/// running off the main thread return `None`. The no-matches case shows the
/// same window shape with the wording from [`search_texts`]. Nothing is read,
/// written or executed here: the search itself already happened, read-only,
/// in [`crate::search_workspace_text`].
pub fn review_search(needle: &str, matches: &[SearchMatch]) -> Option<()> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as the other windows, so the alert is visible and
    // takes keyboard focus even from a terminal launch.
    prepare_application(&app);

    let (message, informative) = search_texts(needle, matches);
    // The same read-only scrollable view the change windows use: plain text,
    // not editable, so what is shown is exactly the search results. The body
    // is shown only here, never as the informative text, so every match
    // appears exactly once in the window.
    let scroll_view = diff_view(&mtm, &informative);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setAccessoryView(Some(&scroll_view));

    // Cancel is the cancel button and the Escape target; Done is the only way
    // to acknowledge the results. As in the change windows, no key equivalent
    // is rebound, so Return activates nothing and the window stays open.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _done: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Done"));

    alert.layout();
    raise(&alert.window());

    // Only the explicit Done click acknowledges; everything else returns None.
    if alert.runModal() == NSAlertSecondButtonReturn {
        Some(())
    } else {
        None
    }
}

/// What the quoted-line re-check window says: a headline counting the pairs by
/// outcome and a body listing every pair once as
/// `<path relative to the project>:<line number>: <original> -> <replacement>`
/// above its outcome.
///
/// A location whose span holds no pair, several, or repeated conflicting
/// replacements is listed the same way with no change at all: the body says **no
/// complete, unambiguous change was given** for that location. An inline reply, a
/// duplicated citation and a partial suggestion therefore each read as "nothing
/// complete here" rather than as a change the reply never gave, and no incomplete
/// or ambiguous change is ever presented as ready.
///
/// Each `path:line` is listed **once**, and counted once in the headline. A reply
/// that fenced one pair and then named the same location again as a bare reminder -
/// a task note pointing back at that line - would otherwise show the line twice,
/// once with its change and once with nothing attributed. The entry that attributed
/// the pair is the one shown, so the reminder never hides the change and the line is
/// never double-counted.
///
/// The pairs are the quoted before-lines the reply itself named - the original
/// it fenced at that `path:line` - never the search hits. A reply that named no
/// quoted line is reported as naming none, with the search hits named as *not*
/// re-checked, so a window can never turn disclosed hits into quotes that match.
/// The outcomes stay apart and none claims more than it knows: a line that still
/// equals the quoted original, a line that differs from it (naming the current
/// text, without claiming the file changed - the quote may have been invented
/// from the start), a disclosed line that has come to differ from what the search
/// saw when it disclosed it (reported apart from the quote check: this proves
/// neither that the quote was invented nor that the change is safe), a cited
/// location the file does not reach, a file that could
/// not be read under the existing read caps, a location the disclosed search
/// results did not include, and a location the reply named without an attributable
/// original - fenced no text at all, a lone fence, or blocks with no before/after
/// distinction. The last three are reported as unverified, never as a wrong quote, and
/// an unrecognizable quote is never reported as a reply that named none. The body also
/// states that a still-matching line is not proof the proposed change works,
/// that nothing was sent, and that nothing was changed.
pub fn quoted_line_check_texts(checks: &[(NamedQuote, QuotedLineStatus)]) -> (String, String) {
    // One entry per `path:line`, so a reply that named the same line again as a bare
    // reminder is listed once and counted once.
    let checks = list_each_location_once(checks);
    let mut still = 0usize;
    let mut changed = 0usize;
    let mut differs = 0usize;
    let mut missing = 0usize;
    let mut unread = 0usize;
    let mut undisclosed = 0usize;
    let mut nothing_quoted = 0usize;
    for (_, status) in &checks {
        match status {
            QuotedLineStatus::StillMatches => still += 1,
            QuotedLineStatus::Mismatched { .. } => changed += 1,
            QuotedLineStatus::DisclosureDiffers { .. } => differs += 1,
            QuotedLineStatus::LineMissing => missing += 1,
            QuotedLineStatus::NotRead => unread += 1,
            QuotedLineStatus::Undisclosed => undisclosed += 1,
            QuotedLineStatus::NothingQuoted => nothing_quoted += 1,
        }
    }
    if checks.is_empty() {
        // The honest zero case: the reply named no quoted before-line, so there
        // was nothing to re-check and the search hits are not quotes.
        return (
            "The reply named no quoted before-line, so nothing was re-checked.".to_string(),
            "The search hits are locations the disclosure search returned, not quotes the reply \
             made, so none of them was re-checked as a quoted original and none is reported as \
             matching. Nothing was read for this window, nothing was changed and nothing was \
             sent."
                .to_string(),
        );
    }
    let unverified = unread + undisclosed + nothing_quoted;
    let headline = format!(
        "Re-checked {} quoted line(s) the reply named: {still} still equal the quote, {changed} \
         do not equal the quote, {differs} differ from what the search saw, {missing} not at \
         the cited line, {unverified} unverified.",
        checks.len()
    );
    let mut body = String::from(
        "Each line is a quoted before-line the reply itself named, shown as <path relative to \
         the project>:<line number>: <original> -> <replacement>, with what the current file \
         holds at that location beneath it. A location with no single fenced pair on it is \
         shown as having no complete change. The search hits are not re-checked as quotes. \
         Checked read-only under the existing read caps, and only where the disclosed search \
         results already named that location.\n",
    );
    for (quote, status) in checks {
        let outcome = match status {
            QuotedLineStatus::StillMatches => {
                "the quoted original still equals the current line".to_string()
            }
            QuotedLineStatus::Mismatched { current } => {
                format!(
                    "the quoted original does not equal the current line, which reads: {current} \
                     (this does not prove the file changed - the quote may have been invented)"
                )
            }
            QuotedLineStatus::DisclosureDiffers { current } => {
                format!(
                    "this line has, since it was disclosed, come to differ from what the earlier \
                     search saw here - the file now holds: {current} - this neither proves the \
                     quote was invented nor proves the change is safe"
                )
            }
            QuotedLineStatus::LineMissing => {
                "the current file holds no line at this number".to_string()
            }
            QuotedLineStatus::NotRead => {
                "the file could not be read under the read caps - it is missing, over the cap, \
                 not a regular file, or reached through a symlink - so this quote is unverified, \
                 not wrong"
                    .to_string()
            }
            QuotedLineStatus::Undisclosed => {
                "the disclosed search results do not include this location, so no file was read \
                 for it: this quote is unverified, not wrong"
                    .to_string()
            }
            QuotedLineStatus::NothingQuoted => {
                "the reply named this location but nothing can be attributed as the quoted \
                 original here: it fenced no text at all (the wording sat inline, so no quote \
                 could be recognized), or a lone fence is just as likely to be a replacement, or \
                 blocks that are all the same text have no before to tell from their after, so a \
                 reversed pair is never called a match - unverified, not wrong"
                    .to_string()
            }
        };
        // The pair itself: one fenced original and one fenced replacement, exactly as
        // the reply wrote them. Anything else - no fence, a lone fence, several
        // blocks, a reversed pair or a fence holding more than one line - is stated
        // as no complete change rather than folded into a change the reply did not
        // give.
        let change = match (&quote.original, &quote.replacement) {
            (Some(original), Some(replacement)) => format!("{original} -> {replacement}"),
            _ => "no complete, unambiguous change was given for this location: the reply fenced \
                  no single original-and-replacement pair here, so nothing is attributed and \
                  nothing is presented as ready"
                .to_string(),
        };
        body.push_str(&format!(
            "{}:{}: {}\n    {}\n",
            quote.relative_path, quote.line_number, change, outcome
        ));
    }
    body.push_str(
        "\nA line that still matches only says the quoted original equals the current line \
         right now: it is not proof the proposed change works. A location listed with no \
         complete change is not ready: an ambiguous or partial suggestion is never presented \
         as a change that can be applied. Nothing here was sent and nothing was changed.",
    );
    (headline, body)
}

/// Collapse repeats of the same `path:line` to one entry, keeping the one that
/// attributed a pair. A bare repeat - nothing fenced there at all - carries no
/// competing change, so it neither replaces the real entry nor adds a second line for
/// the same location; a repeat that did fence something keeps its own outcome.
/// Order is kept, and an entry is never dropped from the count it was already in.
fn list_each_location_once(
    checks: &[(NamedQuote, QuotedLineStatus)],
) -> Vec<&(NamedQuote, QuotedLineStatus)> {
    let bare = |pair: &(NamedQuote, QuotedLineStatus)| {
        pair.0.original.is_none() && pair.0.replacement.is_none()
    };
    let mut kept: Vec<&(NamedQuote, QuotedLineStatus)> = Vec::new();
    for entry in checks {
        match kept.iter().position(|previous| {
            previous.0.relative_path == entry.0.relative_path
                && previous.0.line_number == entry.0.line_number
        }) {
            None => kept.push(entry),
            // A bare reminder never displaces the entry the reply fenced a pair on.
            Some(_) if bare(entry) => {}
            // The kept entry is the bare one, so the fenced pair replaces it.
            Some(index) => kept[index] = entry,
        }
    }
    kept
}

/// Re-check the quoted before-lines a corrected proposal named against the
/// current files, and report the result per pair in a read-only window,
/// blocking the calling main thread.
///
/// The re-check is [`crate::verify_quoted_lines`]: only the locations the
/// disclosed search results named are read, once each under the existing search
/// read ceiling, and the quoted original is compared with the current line at
/// the cited number. The window shows the per-pair account from
/// [`quoted_line_check_texts`] in the same scrollable read-only view the search
/// window uses; `Some(())` comes only from an explicit Done click, so a caller
/// that treats Cancel as the end of the review sees `None` here. Nothing here is
/// executed, written or sent, a still-matching line is never presented as proof
/// the proposed change works, and a mismatch is never presented as proof the
/// file changed.
pub fn review_quoted_lines(checks: &[(NamedQuote, QuotedLineStatus)]) -> Option<()> {
    show_quoted_check_window(checks, String::new()).map(|_| ())
}

const QUOTED_REPORT_BUTTON: &str = "Report the failed check";
const QUOTED_REPORT_NOTE: &str = "Report the failed check opens a preview. The report adds only \
    failed locations and verdicts. New source stays on this machine. The original search excerpt \
    and proposal will be included again. This button sends nothing. Review the request before Send.";

/// Only the report action offers evidence for a separately consented follow-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotedCheckReview {
    Acknowledged,
    ReportFailedCheck { evidence: String },
}

// Build from verdicts directly. Never copy the local panel, which contains current source.
fn failed_quote_evidence(checks: &[(NamedQuote, QuotedLineStatus)]) -> String {
    let mut body = String::new();
    for (quote, status) in list_each_location_once(checks) {
        let verdict = match status {
            QuotedLineStatus::StillMatches
            | QuotedLineStatus::NotRead
            | QuotedLineStatus::Undisclosed
            | QuotedLineStatus::NothingQuoted => continue,
            QuotedLineStatus::Mismatched { .. } => {
                "the quoted original does not equal the current line"
            }
            QuotedLineStatus::DisclosureDiffers { .. } => "the file has changed since the search",
            QuotedLineStatus::LineMissing => "the current file holds no line at this number",
        };
        body.push_str(&format!(
            "{}:{}: {}\n",
            quote.relative_path, quote.line_number, verdict
        ));
    }
    body
}

/// Offer a report only for failed checks. The caller must obtain consent before sending it.
pub fn review_quoted_lines_with_report(
    checks: &[(NamedQuote, QuotedLineStatus)],
) -> Option<QuotedCheckReview> {
    show_quoted_check_window(checks, failed_quote_evidence(checks))
}

fn show_quoted_check_window(
    checks: &[(NamedQuote, QuotedLineStatus)],
    evidence: String,
) -> Option<QuotedCheckReview> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);

    let (message, mut informative) = quoted_line_check_texts(checks);
    if !evidence.is_empty() {
        informative.push_str("\n\n");
        informative.push_str(QUOTED_REPORT_NOTE);
    }
    let scroll_view = diff_view(&mtm, &informative);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setAccessoryView(Some(&scroll_view));

    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _done: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Done"));
    if !evidence.is_empty() {
        let _added: Retained<NSButton> =
            alert.addButtonWithTitle(&NSString::from_str(QUOTED_REPORT_BUTTON));
    }

    alert.layout();
    raise(&alert.window());

    let response = alert.runModal();
    if response == NSAlertSecondButtonReturn {
        Some(QuotedCheckReview::Acknowledged)
    } else if response == NSAlertThirdButtonReturn && !evidence.is_empty() {
        Some(QuotedCheckReview::ReportFailedCheck { evidence })
    } else {
        None
    }
}

/// The button the consent window acts on. The wording below names the action by
/// this exact title, and the window builds its button from the same constant, so
/// the text can never describe a button the window does not have.
const CONSENT_GO_BUTTON: &str = "Search and save";

/// What the save-and-search consent window says: the exact term that would be
/// searched and the exact file that would be written, before either happens.
///
/// `replacing` picks the honest verb - "replaces" when a task is already saved at
/// that path, "writes" when the file is new - so the reviewer knows whether the
/// earlier task is being overwritten. The action is named by
/// the constant `CONSENT_GO_BUTTON`, the window's own button title, so the wording cannot
/// describe a button the window does not have. The term appears verbatim and
/// quoted, and the body says it is searched as one literal phrase: every
/// character counts, punctuation included, so a term written `shortcut|hotkey` is
/// looked for as typed and not as alternatives, and the click is not claimed to
/// carry out anything else the task asks for. The body then says what Cancel
/// accepts: the task saved so far is kept, nothing is searched and nothing is
/// written. Split out from [`review_task_search_consent`] so the wording is
/// testable without a window.
pub fn task_search_consent_texts(
    task_file: &Path,
    needle: &str,
    replacing: bool,
) -> (String, String) {
    let resolved = task_file.display().to_string();
    let save_line = if replacing {
        format!("{CONSENT_GO_BUTTON} replaces the task already saved at {resolved}.")
    } else {
        format!("{CONSENT_GO_BUTTON} writes this task at {resolved}.")
    };
    (
        format!("{CONSENT_GO_BUTTON}: search \"{needle}\", save the task."),
        format!(
            "{CONSENT_GO_BUTTON} looks for \"{needle}\" as one literal phrase, exactly as typed - \
             punctuation included - so \"shortcut|hotkey\" is searched as written, not as \
             alternatives, case-sensitively and read-only. {save_line} Nothing is executed and \
             nothing leaves this machine.

\
             Cancel or Escape keeps the task saved so far and ends the run: nothing is searched \
             and nothing is written.",
            save_line = save_line
        ),
    )
}

/// Ask before the read-only search and the one approved-task write, blocking the
/// calling main thread.
///
/// The window names the exact term the search will use and the exact task file the
/// save will replace, and it names the action by this window's own button title
/// ([`task_search_consent_texts`]), named by the window's own button title, so nothing runs before
/// the reviewer has seen both. `Some(())` comes only from an explicit Search and
/// save click; Cancel, Escape, the window close and running off the main thread
/// return `None`, and the caller then keeps the previously saved task and ends the
/// run. Nothing is read, written or executed here: this is only the signal to act.
pub fn review_task_search_consent(task_file: &Path, needle: &str, replacing: bool) -> Option<()> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);

    let (message, informative) = task_search_consent_texts(task_file, needle, replacing);
    let alert = NSAlert::new(mtm);
    // Warning, not informational: this click overwrites a saved task.
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&informative));

    // Cancel first, so it is the default button and the Escape target; the search
    // and the save need their own explicit click.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _go: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str(CONSENT_GO_BUTTON));

    alert.layout();
    raise(&alert.window());

    if alert.runModal() == NSAlertSecondButtonReturn {
        Some(())
    } else {
        None
    }
}

/// The words the stop window uses when the approved task file changed while the
/// consent window was open: the approved task was not saved, the task saved
/// meanwhile is still on disk, and nothing was searched. Split out so it is
/// testable without a window.
pub fn consent_stale_texts(task_file: &Path) -> (String, String) {
    (
        "Stopped before saving and searching.".to_string(),
        format!(
            "The approved task file changed while you were deciding, so the task you approved was \
             not saved: {resolved} still holds the task saved meanwhile, and nothing was \
             searched. Nothing was executed and nothing else was written.

\
             Done or Cancel closes this window. Start the run again to save your task.",
            resolved = task_file.display()
        ),
    )
}

/// Report that the consent window could not be acted on because the approved task
/// file changed while the reviewer decided, blocking the calling main thread.
///
/// The consent window blocks the main thread, so another run or process can save a
/// task while the reviewer is reading it. Writing then would destroy that task, so
/// the caller stops instead: this window ([`consent_stale_texts`]) names the task
/// file, says the approved task was not saved, that the task saved meanwhile is
/// still there and that nothing was searched. Both buttons only close it, and
/// `None` comes back off the main thread. Nothing is read, written or executed
/// here: this is only the report.
pub fn review_consent_stale(task_file: &Path) -> Option<()> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);

    let (message, informative) = consent_stale_texts(task_file);
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&informative));

    // Both buttons only close the window: the run has already stopped.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _done: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Done"));

    alert.layout();
    raise(&alert.window());

    if alert.runModal() == NSAlertSecondButtonReturn {
        Some(())
    } else {
        None
    }
}

/// The button the send-consent window acts on. The wording below names the
/// action by this exact title, and the window builds its button from the same
/// constant, so the text can never describe a button the window does not have.
const SEND_CONSENT_GO_BUTTON: &str = "Send";

/// What the send-consent window resolved to, split out so it is checkable without
/// a window.
///
/// `Some(())` comes only from an explicit `Send` click. Cancel, Escape and the
/// window close (`send_clicked` false) all answer `None`, so the caller sends
/// nothing: no request is made and nothing is written.
pub fn send_consent_choice(send_clicked: bool) -> Option<()> {
    if send_clicked {
        Some(())
    } else {
        None
    }
}

/// What the send-consent window says: the exact URL and model the request goes
/// to, the direction text sent verbatim, the project root's entry names, and the
/// hits that would be sent as `<path relative to the project>:<line number>: the
/// source line`, all named before the send, so the reviewer sees exactly which
/// project information would leave the machine.
///
/// What the search found and what would be sent are counted apart: `matches` is
/// only the selected hits and `dropped` is how many hits did not fit under the
/// excerpt limit and will not be sent, so the hits found are
/// `matches.len() + dropped`. The wording reports both numbers and never equates
/// them: a search whose hits all failed to fit is not called a search that found
/// nothing, and a search with omissions does not claim that every hit is listed.
///
/// The action is named by the private constant `SEND_CONSENT_GO_BUTTON`, the
/// window's own button title, so the wording cannot describe a button the window
/// does not have. The direction text appears verbatim - every character the reviewer
/// saved, punctuation and trailing newline included - so nothing is paraphrased
/// into a different request. Cancelling is described by what it accepts: the
/// request is not made and nothing is written. Split out from
/// [`review_send_consent`] so the wording is testable without a window.
pub fn send_consent_texts(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
) -> (String, String) {
    send_consent_body(url, model, direction, entries, matches, dropped, None)
}

/// The same wording as [`send_consent_texts`], plus the follow-up conversation:
/// when the request continues the model's question or the proposal the reviewer is
/// correcting, the model's earlier text and the follow-up message - the answer,
/// correction or ask text on it, whichever parts the reviewer typed and whichever
/// parts the app adds - are named verbatim alongside the direction, the entry
/// names and the hit lines - the request carries both, so the reviewer sees every
/// piece of conversation text that would leave the machine before the send. The
/// heading names both origins without claiming the reviewer typed text the app
/// added, and without crediting the "Ask for the exact change" click for text a
/// correction brought. A follow-up carrying a preserved `clarification` names that
/// earlier question and the answer already given to it as well, verbatim, because
/// the request carries them too.
pub fn send_consent_texts_with_answer(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
    follow_up: TurnFollowUp<'_>,
) -> (String, String) {
    send_consent_body(
        url,
        model,
        direction,
        entries,
        matches,
        dropped,
        Some(follow_up),
    )
}

/// The shared send-consent wording builder: `follow_up` is `None` for a
/// first-turn request and `Some(follow_up)` for a follow-up that resends the
/// model's earlier text - its question, or the proposal being corrected - together
/// with the reviewer's answer, correction or ask text - some of it the reviewer's
/// own, some of it added by the app - and with the preserved earlier question and
/// answer when the follow-up carries one.
fn send_consent_body(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
    follow_up: Option<TurnFollowUp<'_>>,
) -> (String, String) {
    let mut body = String::new();
    body.push_str(&format!(
        "{SEND_CONSENT_GO_BUTTON} sends this request to the model at {url} using model {model}. \
         Its reply comes back as a proposal: nothing is executed and nothing is written until \
         you approve that proposal separately.\n\n\
         The direction sent, verbatim:\n{direction}\n\n",
        direction = direction
    ));
    if entries.is_empty() {
        body.push_str("Entry names sent: none - the project root listed no entries.\n\n");
    } else {
        body.push_str("Entry names sent:\n");
        for entry in entries {
            body.push_str(&format!("  {entry}\n"));
        }
        body.push('\n');
    }
    // Found and sent are different numbers: the listed lines are only the
    // selected hits, and `dropped` is the rest. Both are named, so a selection
    // of nothing is not reported as a search that found nothing.
    let found = matches.len() + dropped;
    if found == 0 {
        body.push_str("Hit lines sent: none - the search found no matches.\n\n");
    } else if matches.is_empty() {
        body.push_str(&format!(
            "Hit lines sent: none - the search found {found} hit line(s), but every one of \
             them is over the excerpt limit, so none is listed or sent.\n\n"
        ));
    } else {
        body.push_str(&format!(
            "Hit lines sent, {listed} of the {found} hit line(s) the search found, each as \
             <path relative to the project>:<line number>: the source line:\n",
            listed = matches.len(),
            found = found
        ));
        for m in matches {
            body.push_str(&format!(
                "  {}:{}: {}\n",
                m.relative_path, m.line_number, m.line
            ));
        }
        body.push('\n');
    }
    if dropped > 0 {
        body.push_str(&format!(
            "{dropped} hit line(s) did not fit under the excerpt limit and are neither \
             listed above nor sent, so {listed} of the {found} hit line(s) the search found \
             are sent.\n\n",
            listed = matches.len(),
            found = found
        ));
    }
    if let Some(follow_up) = follow_up {
        body.push_str(&format!(
            "The model's earlier text from the turn you are answering or correcting - its \n\
             question or proposal - sent verbatim again in this request:\n\
             {earlier}\n\n\
             Your message on this follow-up, sent verbatim, exactly as it will be sent - \
             the answer, correction or ask text on it, whichever parts are yours and \
             whichever the app added:\n\
             {typed}\n\n",
            earlier = follow_up.earlier,
            typed = follow_up.typed
        ));
        // A correction of a proposal that already answered a question carries that
        // exchange too, so it is named here as well: the reviewer reads the question
        // and the answer already given before the request that keeps them goes out.
        if let Some((question, answer)) = follow_up.clarification {
            body.push_str(&format!(
                "The clarification from the earlier exchange, kept and sent again verbatim in this \n\
                 request so it is not lost:\n\
                 The model's earlier question:\n{question}\n\n\
                 Your earlier answer to that question, sent verbatim:\n{answer}\n\n"
            ));
        }
    }
    body.push_str(
        "Cancel or Escape sends nothing: the request is not made and nothing is written.",
    );
    (
        format!("{SEND_CONSENT_GO_BUTTON} this request to {model}."),
        body,
    )
}

/// The one short paragraph the alert body carries, kept short on purpose.
///
/// An `NSAlert` body text is not scrollable: every line added to it makes the
/// window taller and pushes both buttons further down, and with 140 hits the
/// whole listing put there grew the window to 4,904 points on a 1,117-point
/// screen, so the last lines and both choices were out of reach. The listing
/// therefore goes to the scrollable panel below this text, and this text only
/// names the destination and says where the rest is.
const SEND_CONSENT_BODY_NOTE: &str = "{SEND_CONSENT_GO_BUTTON} sends this request to the model at \
      {url} using model {model}. The direction, the entry names and the hit lines that will be \
      sent are listed in full in the scrollable panel below: scroll it to the last line to see \
      them all. The reply comes back as a proposal, and nothing is executed and nothing is \
      written until you approve that proposal separately.";

/// How the send-consent window splits that wording across its own parts, so the
/// listing never lands in the alert's unscrollable body.
///
/// The first part is the headline, the second is the alert body: one short
/// paragraph naming the exact URL and model and pointing at the panel, so the
/// window keeps its own height whatever the hit count is. The third is the full
/// listing from [`send_consent_texts`], which [`review_send_consent`] shows in the
/// scrollable read-only panel, whose document grows to the whole listing so the
/// last line stays reachable while both buttons stay on screen. Split out so the layout is
/// checkable without a window: the same words, placed where they can be scrolled
/// to.
pub fn send_consent_window(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
) -> (String, String, String) {
    send_consent_window_with_answer(url, model, direction, entries, matches, dropped, None)
}

/// The same window placement as [`send_consent_window`], with the follow-up
/// model's earlier text and typed answer or correction named in the body note
/// when `follow_up` is `Some`, so the reviewer knows both are listed in the
/// scrollable panel too, and with the preserved earlier question and answer named
/// as well when the follow-up carries one.
pub fn send_consent_window_with_answer(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
    follow_up: Option<TurnFollowUp<'_>>,
) -> (String, String, String) {
    let (message, panel) = match follow_up {
        Some(follow_up) => send_consent_texts_with_answer(
            url, model, direction, entries, matches, dropped, follow_up,
        ),
        None => send_consent_texts(url, model, direction, entries, matches, dropped),
    };
    let mut informative = SEND_CONSENT_BODY_NOTE
        .replace("{SEND_CONSENT_GO_BUTTON}", SEND_CONSENT_GO_BUTTON)
        .replace("{url}", url)
        .replace("{model}", model);
    // The found-versus-sent account stays one line in the body, so the reviewer
    // cannot miss it by sending without scrolling: it is named before the panel
    // is read, and it never lets the body claim that every hit is listed.
    let found = matches.len() + dropped;
    if dropped > 0 {
        let sentence = if matches.is_empty() {
            format!(
                " {found} hit line(s) were found, but all of them are over the excerpt limit, \
                 so no hit line is listed or sent."
            )
        } else {
            format!(
                " {found} hit line(s) were found; {dropped} of them are over the excerpt limit \
                 and are neither listed nor sent, so only the {listed} listed are sent.",
                listed = matches.len()
            )
        };
        informative.push_str(&sentence);
    }
    if follow_up.is_some() {
        informative.push_str(
            " The model's earlier text and your message on this follow-up are listed \
             verbatim in the panel below as well.",
        );
    }
    // The preserved clarification is named in the body too, so the reviewer knows
    // the earlier question and the answer already given are in the request and can
    // be read in the panel before the send.
    if follow_up.is_some_and(|follow_up| follow_up.clarification.is_some()) {
        informative.push_str(
            " The earlier question and the answer you already gave are carried again in this \
             request and listed verbatim in the panel below.",
        );
    }
    (message, informative, panel)
}

/// Ask before the one request leaves the machine, blocking the calling main
/// thread.
///
/// The window names the exact URL and model the request goes to, the direction
/// text verbatim, the project root's entry names and every hit line, all from
/// [`send_consent_texts`], so nothing leaves the Mac before the reviewer has
/// seen it, and `dropped` names how many hits did not fit under the excerpt limit
/// and will not be sent. The listing is placed by [`send_consent_window`]: the short paragraph
/// naming the destination sits in the alert body, and the whole listing sits in
/// the scrollable panel, so the window fits the screen at any hit count and both
/// choices stay reachable. `Some(())` comes only from an explicit Send click, decided by
/// [`send_consent_choice`]; Cancel, Escape, the window close and running off the
/// main thread all return `None`, and the caller then sends nothing: no request
/// is made and nothing is written. Nothing is sent, read, written or executed
/// from this window: it is only the signal to act.
pub fn review_send_consent(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
) -> Option<()> {
    review_send_consent_with_answer(url, model, direction, entries, matches, dropped, None)
}

/// The same send-consent window for a follow-up turn: `follow_up` carries the
/// model's earlier text (its question, or the proposal the reviewer is correcting),
/// the follow-up message - the reviewer's answer, correction or ask text, and any
/// text the app adds around it - and the preserved earlier question and answer when
/// the run already answered one, and every piece is named verbatim in the listing,
/// so nothing leaves the machine before the reviewer has seen the URL, the model,
/// the direction, the hit lines, the earlier text, the follow-up message and the
/// preserved clarification together - every piece the follow-up request actually
/// carries.
pub fn review_send_consent_with_answer(
    url: &str,
    model: &str,
    direction: &str,
    entries: &[String],
    matches: &[SearchMatch],
    dropped: usize,
    follow_up: Option<TurnFollowUp<'_>>,
) -> Option<()> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);

    let (message, informative, panel) = send_consent_window_with_answer(
        url, model, direction, entries, matches, dropped, follow_up,
    );
    let alert = NSAlert::new(mtm);
    // Warning, not informational: this click is the one send that leaves the
    // machine.
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&informative));
    // The listing goes in the scrollable panel, not the alert body: the body text
    // cannot scroll, so anything long there pushes both buttons off the screen.
    alert.setAccessoryView(Some(&read_only_view(&mtm, &panel)));

    // Cancel first, so it is the default button and the Escape target; the send
    // needs its own explicit click.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _send: Retained<NSButton> =
        alert.addButtonWithTitle(&NSString::from_str(SEND_CONSENT_GO_BUTTON));

    alert.layout();
    raise(&alert.window());

    // Only the explicit Send click sends; everything else answers None.
    send_consent_choice(alert.runModal() == NSAlertSecondButtonReturn)
}

/// What the proposal window says about what it shows and what it does not do.
///
/// The discovery turn only proposed: the reply is read here in full, and the
/// proposal itself changed nothing and executed nothing. Done only acknowledges
/// that the reviewer has read the reply; it acts on nothing, so the window can
/// never read as the point where the task was approved or a command ran.
const PROPOSAL_NOTE: &str =
    "This window only shows the proposal above, so the proposal itself changed \
     nothing: no command ran, no file changed and nothing was executed. Done only \
     acknowledges that you have read it; Cancel or Escape acknowledges nothing \
     and ends the run. Correct the proposal opens a window to type your correction \
     of this proposal, and nothing is sent from either window until a fresh \
     send-consent window names the correction and an explicit Send there.";

/// What the task section of a proposal says about the `Task:` line.
///
/// An accepted line is shown verbatim, with the suggested-check wording after it.
/// Otherwise the two cases stay apart: [`TaskLine::Absent`] is a reply that carried
/// no `Task:` line, and [`TaskLine::Rejected`] is a reply that *did* carry a visible
/// one which the acceptance rules refused - the reported fenced reply, whose `Task:`
/// line the reviewer can see but which yielded no task. Neither case is ever
/// described as the other, and neither is a task: the reply stays explanation-only.
pub fn task_section(task: Option<&str>, task_line: TaskLine) -> String {
    let mut section = String::new();
    match task {
        Some(task) => {
            section.push_str(&format!("Task: {task}\n"));
            // The suggested check inside the task line is named apart from what
            // this app did, in its own lines, so it is never mistaken for a check
            // run here or for one that covers the change.
            section.push_str(&suggested_check_texts());
        }
        None => match task_line {
            TaskLine::Absent => {
                section.push_str("Task: none - the reply carried no Task: line.\n");
            }
            TaskLine::Rejected(reason) => {
                section.push_str(&format!(
                    "Task: none accepted - the reply did carry a visible Task: line, but it was \
                     not accepted as a task: {reason}. The rules are unchanged, so nothing was \
                     approved from it and the reply is shown here as explanation only.\n"
                ));
            }
            // A refused line always carries a reason; this keeps the two claims
            // from being swapped if one is ever missing.
            TaskLine::Accepted => {
                section.push_str("Task: none - no task was accepted from this reply.\n");
            }
        },
    }
    section
}

/// The words the proposal window uses: a short headline stating that nothing was
/// executed and nothing was changed, and a panel showing the explanation and the
/// `Task:` line each verbatim, followed by the proposal note above, whose own
/// wording states that the proposal changed nothing and executed nothing.
///
/// Both pieces of the reply are shown exactly as the model sent them - every
/// character, line breaks and trailing newlines included - so the full response
/// is readable in the Mac session itself without the launching terminal. `task_line`
/// says what happened to the `Task:` line: a reply with none is shown as
/// `Task: none`, and a reply whose visible `Task:` line was refused is shown as
/// `Task: none accepted` with the rule that refused it, so a refused task is never
/// reported as an absent one.
///
/// When a `Task:` line is shown, the panel then states separately, in its own
/// labelled lines ([`suggested_check_texts`]), what a suggested check inside that
/// line is and is not: it is the model's suggestion and not a check this app ran,
/// and whether it covers this change is unknown. Following the wording of
/// [`verified_outcome_texts`] and the requested-fixes wording of
/// `requested_fixes_section`, a suggested check is
/// never reported as a check that passed, and it is never presented as the check
/// this app made - so a recommendation whose own check passed while skipping the
/// behaviour the reviewer cared about cannot read here as covering that behaviour.
/// Split out from [`review_proposal`] so the wording is testable without a window.
pub fn proposal_texts(
    explanation: &str,
    task: Option<&str>,
    task_line: TaskLine,
) -> (String, String) {
    // One assembly of the before/after wording: the panel is the same verbatim text
    // the correction box shows and the correction turn resends, with the proposal
    // note under it.
    let mut panel = proposal_verbatim(explanation, task, task_line);
    panel.push_str(&format!("\n{PROPOSAL_NOTE}"));
    (
        "The proposal: nothing was executed and nothing was changed.".to_string(),
        panel,
    )
}

/// What the proposal panel says about a suggested check in the `Task:` line, as
/// its own two labelled lines, so both facts are stated separately and neither is
/// inferred from the other.
///
/// The first line says the suggested check is the model's suggestion and not a
/// check this app ran, labelled the model's wording the way `requested_fixes_section`
/// labels the reviewer's notes ("not a check this app ran"). The second line says
/// whether that suggested check covers the change is unknown: the proposal carried
/// no result about it, so the panel claims neither that it passed nor that it
/// covers anything, and a check the model reported passing elsewhere is not
/// restated as passing here.
///
/// Both lines stay short and each states its own fact once, so the uncertainty is
/// quick to spot on its own line even when the `Task:` line gives no check: what
/// ran and what did not is said once, by `PROPOSAL_NOTE` in the panel below, and
/// is never repeated here.
pub fn suggested_check_texts() -> String {
    "The suggested check in the Task: line is the model's suggestion, not a check \
     this app ran.\n\n\
     Whether that suggested check covers this change is unknown: it is not reported \
     as passing, not as failing, and not as covering the change."
        .to_string()
}

/// What the proposal window resolved to.
///
/// [`ProposalReview::Acknowledged`], [`ProposalReview::Ask`] and the `None`
/// answer of [`review_proposal`] carry no typed text; [`ProposalReview::Correction`]
/// and [`ProposalReview::Ask`] each carry the proposal verbatim the window
/// showed, so the caller resends and names that same text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposalReview {
    /// Done was clicked: the reviewer acknowledged the reply. Nothing was acted on.
    Acknowledged,
    /// "Correct the proposal" was clicked and a non-blank correction was typed.
    ///
    /// `typed` is exactly what was typed, and `proposal` is the proposal verbatim
    /// the correction box showed above the box - assembled once, by
    /// [`review_proposal`], and handed back so the caller resends and names that
    /// same text instead of assembling a second copy of it. The caller still owes
    /// the reviewer a fresh send-consent window before any request carries it.
    Correction {
        /// The typed correction, exactly as typed.
        typed: String,
        /// The proposal being corrected, verbatim, exactly as the box showed it.
        proposal: String,
    },
    /// "Ask for the exact change" was clicked: the continuation needs no typed
    /// text, so no correction box is opened and nothing is typed.
    ///
    /// `proposal` is the same proposal verbatim the window showed - assembled
    /// once, by [`review_proposal`], and handed back so the caller resends and
    /// names that same text instead of assembling a second copy of it. The
    /// caller still owes the reviewer a fresh send-consent window, which names
    /// the new [`PROPOSAL_ASK_REQUEST`] text the click adds, before any request
    /// carries the continuation.
    Ask {
        /// The proposal being continued, verbatim, exactly as the window showed it.
        proposal: String,
    },
}

/// The button the proposal window uses to ask for a correction. The wording names
/// the action by this exact title, and the window builds its button from the same
/// constant. The title carries no "send": the click only opens the correction
/// box, so it cannot read as the send itself.
const PROPOSAL_CORRECTION_BUTTON: &str = "Correct the proposal";

/// The button the proposal window uses to ask for the exact change with no
/// typing. The title carries no "send": the click opens no box and types
/// nothing, so it cannot read as the send itself.
const PROPOSAL_ASK_BUTTON: &str = "Ask for the exact change";

/// The one new text the "Ask for the exact change" click adds to the request.
///
/// Nothing was typed - the click only returns [`ProposalReview::Ask`] with the
/// proposal verbatim - so this is the reviewer's message to the model, asking it
/// to continue the same turn and state the exact change for the proposal it
/// already gave. The ask is plural and per location: a proposal can touch more
/// than one place, so the request asks for the change at **each** location the
/// proposal touches, not just one.
///
/// Its shape is the shape other continuations can ask for too, so a caller that
/// appends its own exact-change text keeps this wording and does not paraphrase a
/// second one.
///
/// It asks for the shape [`crate::quoted_lines_named_by`] reads, because the
/// check attributes nothing else: prose written inline - the before-line in one
/// code span and the replacement in another - fences no block, so the review
/// window reports that location as having no complete change and the reviewer
/// has to reconstruct the edit by hand. The request therefore names each location
/// once as `path:line` on its own line - a second mention between the blocks
/// would end the first citation's span - and asks for exactly two fenced blocks
/// there, the current line first and its replacement second, one line each, which
/// is the only shape the check reads as one original-and-replacement pair.
///
/// The request claims only that nothing has been executed: the run's "Search and
/// save" click already wrote the task file, so it does not say nothing was
/// written. The caller still owes the reviewer a fresh send-consent window, which
/// names this text verbatim alongside the proposal before any explicit Send, so
/// the new text is disclosed before it leaves the machine. Pure text: nothing is
/// read, written or sent from it.
pub const PROPOSAL_ASK_REQUEST: &str = "The reviewer asked for the exact change without \
     typing a correction. Continue the same turn and give the change for each location \
     the proposal touches, not just one. For each location, name it once as path:line on \
     its own line, then one fenced block holding that line exactly as it reads now, then \
     a second fenced block holding its replacement: one line per block, the current line \
     first, and no other location named between the two blocks. Nothing has been \
     executed, so state the change rather than carrying it out.";

/// The button the correction box acts on. Same account as the clarification
/// box's button: the click sends nothing and only opens the send-consent window.
const CORRECTION_CONTINUE_BUTTON: &str = "Review correction";

/// The reply text of a proposal, exactly as the proposal window shows it: the
/// explanation verbatim and the `Task:` line verbatim, or - when no task was
/// accepted - the stated none, told apart by `task_line`: `Task: none` for a reply
/// that carried no `Task:` line, and `Task: none accepted` for one whose visible
/// `Task:` line the rules refused. This is the "before" the correction turn resends
/// and the consent window names, so what leaves the machine is exactly what the
/// reviewer read here, and a refused task is never resent or named as an absent one.
///
/// Pure formatting: nothing is read, written or sent.
pub fn proposal_verbatim(explanation: &str, task: Option<&str>, task_line: TaskLine) -> String {
    let mut text = String::from("The explanation, verbatim:\n");
    text.push_str(explanation);
    text.push_str("\n\nThe proposed task, verbatim:\n");
    text.push_str(&task_section(task, task_line));
    text
}

/// The words the correction box uses: a short headline saying the proposal is
/// shown above the box, and a body that says the proposal being corrected is
/// shown verbatim in the read-only panel above, that the correction is typed in
/// the editable box below it, that nothing is sent from this box, and that the
/// send only happens in the send-consent window naming everything leaving the
/// machine - the proposal and the typed correction included.
pub fn proposal_correction_texts() -> (String, String) {
    (
        "Correct this proposal: it is shown above the correction box.".to_string(),
        format!(
            "The proposal you are correcting is shown verbatim in the read-only panel above: \
             every character the model sent, unchanged. Type your correction in the editable box \
             below it.\n\n\
             {CORRECTION_CONTINUE_BUTTON} sends nothing: no request is made here. It opens the \
             send-consent window naming the exact URL, the model, the direction, the hit lines, \
             the proposal being corrected and your typed correction, and only an explicit Send \
             there makes the follow-up request. Cancel or Escape ends the run: the follow-up \
             request is not made, your correction stays on this machine, and whatever this run \
             already saved is kept.",
        ),
    )
}

/// The correction box: the proposal verbatim in a read-only scrollable view on
/// top, the editable correction box below it, both inside one container view, so
/// a single window carries the before and the typed correction together. The
/// same panel the clarification window uses.
fn correction_panel(
    mtm: &MainThreadMarker,
    proposal: &str,
    typed: &str,
) -> (Retained<NSView>, Retained<NSTextView>) {
    clarification_panel(mtm, proposal, typed)
}

/// Type the correction of a shown proposal in a native macOS window, blocking
/// the calling main thread, and return the typed correction when it is
/// confirmed.
///
/// The proposal is shown verbatim above the editable box, so the reviewer reads
/// the exact before next to the typed after. `Some(correction)` comes only from
/// an explicit Review correction click with a non-blank correction, exactly as
/// typed. Cancel, Escape, the window close and a blank correction all keep the
/// box open with the edits, and Cancel or Escape in the box returns `None`, so
/// the caller ends the run without sending anything.
///
/// Nothing is sent from this box: the send itself happens only in the
/// send-consent window the caller opens next. Nothing is read or written here.
fn review_correction_box(mtm: &MainThreadMarker, proposal: &str) -> Option<String> {
    let (message, informative) = proposal_correction_texts();
    let mut typed = String::new();

    loop {
        let (panel, correction_text) = correction_panel(mtm, proposal, &typed);
        let alert = NSAlert::new(*mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(&message));
        alert.setInformativeText(&NSString::from_str(&informative));
        alert.setAccessoryView(Some(&panel));

        // Cancel first, so it is the default button and the Escape target; the
        // continue click needs its own explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _continue: Retained<NSButton> =
            alert.addButtonWithTitle(&NSString::from_str(CORRECTION_CONTINUE_BUTTON));

        alert.layout();
        focus_editor(&alert.window(), &correction_text);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return None;
        }

        // Read the correction back before deciding, so a blank attempt still
        // carries what was typed into the next iteration.
        typed = task_text(&correction_text);
        match fix_note_from_typed(&typed) {
            Some(correction) => return Some(correction),
            None => show_keep_editing(
                mtm,
                "No correction sent",
                &format!(
                    "Nothing was sent. An empty or blank correction keeps this box open.\n\n\
                     {CORRECTION_CONTINUE_BUTTON} only opens the send-consent window; nothing \
                     leaves this machine until you approve that send.\n\nYour edits were kept."
                ),
            ),
        }
    }
}

/// Read the discovery reply in full in a native macOS window, blocking the
/// calling main thread.
///
/// The proposal verbatim is assembled once here and used for both the correction
/// box and the [`ProposalReview::Correction`] answer, so the text the reviewer reads
/// in the box is exactly the text the caller resends and names in the next consent
/// window.
///
/// The window is read-only: the explanation and the `Task:` line (from
/// [`proposal_texts`]) are shown in a scrollable non-editable text view, so the
/// reviewer reads the full response here rather than only in the terminal that
/// launched the run. `task_line` says what happened to the `Task:` line, so a
/// reply whose visible `Task:` line was refused is not reported as one that carried
/// no such line: the panel says `Task: none accepted` and names the rule that
/// refused it, and the correction box resends that same account. The buttons are
/// Cancel (first, the Escape target), Done and "Correct the proposal". An explicit
/// Done click returns
/// [`ProposalReview::Acknowledged`]; "Correct the proposal" opens the correction
/// box with this proposal verbatim above the editable box, and a non-blank typed
/// correction returns [`ProposalReview::Correction`]; "Ask for the exact change"
/// types nothing and opens no box, and returns [`ProposalReview::Ask`] with this
/// same proposal verbatim - nothing is sent from
/// any of these windows, and the caller still owes the reviewer a fresh
/// send-consent window before any request carries the correction or the ask. The
/// send-consent window names the new [`PROPOSAL_ASK_REQUEST`] text the ask adds,
/// verbatim, before its explicit Send. Cancel, Escape, closing
/// either window and running off the main thread all return `None`, so the run
/// ends and a cancel is final. Nothing is read, written or executed here, and
/// the window's own wording states that the proposal itself changed nothing and
/// nothing was executed.
pub fn review_proposal(
    explanation: &str,
    task: Option<&str>,
    task_line: TaskLine,
) -> Option<ProposalReview> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here, so the reply is visible
    // even when the launching terminal is hidden.
    prepare_application(&app);

    let (message, panel) = proposal_texts(explanation, task, task_line);
    // The same read-only scrollable view the other windows use: plain text, not
    // editable, so the reply is shown exactly as the model sent it and long
    // replies scroll instead of growing the window off the screen.
    let scroll_view = read_only_view(&mtm, &panel);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setAccessoryView(Some(&scroll_view));

    // Cancel is the cancel button and the Escape target; Done acknowledges the
    // reply; "Correct the proposal" opens the correction box; "Ask for the exact
    // change" types nothing and opens nothing. No key equivalent
    // is rebound, so Return activates nothing and the window stays open.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _done: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Done"));
    let _correct: Retained<NSButton> =
        alert.addButtonWithTitle(&NSString::from_str(PROPOSAL_CORRECTION_BUTTON));
    let _ask: Retained<NSButton> =
        alert.addButtonWithTitle(&NSString::from_str(PROPOSAL_ASK_BUTTON));

    alert.layout();
    raise(&alert.window());

    // Only the explicit Done click acknowledges and only the explicit correction
    // click with a typed correction corrects; the ask click returns the
    // no-typed continuation with the proposal verbatim; everything else ends the
    // run and a cancel is final.
    let response = alert.runModal();
    if response == NSAlertSecondButtonReturn {
        Some(ProposalReview::Acknowledged)
    } else if response == NSAlertThirdButtonReturn {
        // Assembled once: the box shows it, and the answer carries the same text.
        let shown = proposal_verbatim(explanation, task, task_line);
        review_correction_box(&mtm, &shown).map(|typed| ProposalReview::Correction {
            typed,
            proposal: shown,
        })
    } else if response == NSAlertThirdButtonReturn + 1 {
        // AppKit identifies buttons past the third as
        // NSAlertThirdButtonReturn + n. No typing and no box: the answer carries
        // the same verbatim proposal the window showed.
        Some(ProposalReview::Ask {
            proposal: proposal_verbatim(explanation, task, task_line),
        })
    } else {
        None
    }
}

/// The button the clarification window acts on. The wording names the action by
/// this exact title, and the window builds its button from the same constant. The
/// title carries no "send": the click only opens the consent window, so it cannot
/// read as the send itself.
const CLARIFICATION_CONTINUE_BUTTON: &str = "Review answer";

/// The words the clarification window uses: a short headline stating that the
/// reply asked a question, and a body that says the reply is shown verbatim in
/// the read-only panel above, that the answer is typed in the editable box below
/// it, that nothing is sent from this window, and that the send only happens in
/// the send-consent window naming everything leaving the machine - the question
/// and the typed answer included.
pub fn clarification_texts() -> (String, String) {
    (
        "The reply asked a question instead of proposing a task.".to_string(),
        format!(
            "The model's reply is shown verbatim in the read-only panel above: every character it \
             sent, unchanged. Type your answer to its question in the editable box below it.\n\n\
             {CLARIFICATION_CONTINUE_BUTTON} sends nothing: no request is made here. It opens the \
             send-consent window naming the exact URL, the model, the direction, the hit lines, the \
             model's question and your typed answer, and only an explicit Send there makes the \
             follow-up request. Cancel or Escape ends the run: the follow-up request is not made, \
             your answer stays on this machine, and whatever this run already saved is kept.",
        ),
    )
}

/// The clarification panel: the reply verbatim in a read-only scrollable view on
/// top, the editable answer box below it, both inside one container view so a
/// single window carries the question and the answer. Returned as the accessory
/// and the answer text view, so the typed answer can be read back unchanged.
fn clarification_panel(
    mtm: &MainThreadMarker,
    reply: &str,
    typed: &str,
) -> (Retained<NSView>, Retained<NSTextView>) {
    const GAP: f64 = 8.0;
    let container = NSView::new(*mtm);
    container.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(EDITOR_MIN.width, EDITOR_MIN.height * 2.0 + GAP),
    ));

    // The reply, unchanged and read-only, above the answer box.
    let reply_view = read_only_view(mtm, reply);
    reply_view.setFrame(NSRect::new(
        NSPoint::new(0.0, EDITOR_MIN.height + GAP),
        EDITOR_MIN,
    ));

    // The editable answer box below it, starting from what was typed on an earlier
    // blank attempt so nothing typed is dropped.
    let (answer_view, answer_text) = editor(mtm, typed);

    container.addSubview(&reply_view);
    container.addSubview(&answer_view);
    (container, answer_text)
}

/// Show the model's question with an editable answer box, blocking the calling
/// main thread, and return the typed answer when it is confirmed.
///
/// The reply is shown verbatim in the read-only scrollable panel above the answer
/// box, so the reviewer reads the exact question before answering. `Some(answer)`
/// comes only from an explicit Review answer click with a non-blank answer, exactly
/// as typed; Cancel, Escape and the window close return `None`, so no follow-up
/// request is made. A blank answer is refused with a keep-editing alert and the
/// box stays open with the edits, so nothing is sent as a request by accident.
///
/// Nothing is sent from this window: the send itself happens only in the
/// send-consent window the caller opens next. Nothing is read or written here.
pub fn review_clarification(reply: &str) -> Option<String> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);

    let (message, informative) = clarification_texts();
    let mut typed = String::new();

    loop {
        let (panel, answer_text) = clarification_panel(&mtm, reply, &typed);
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(&message));
        alert.setInformativeText(&NSString::from_str(&informative));
        alert.setAccessoryView(Some(&panel));

        // Cancel first, so it is the default button and the Escape target; the
        // continue click needs its own explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _continue: Retained<NSButton> =
            alert.addButtonWithTitle(&NSString::from_str(CLARIFICATION_CONTINUE_BUTTON));

        alert.layout();
        focus_editor(&alert.window(), &answer_text);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return None;
        }

        // Read the answer back before deciding, so a blank attempt still carries
        // what was typed into the next iteration.
        typed = task_text(&answer_text);
        match fix_note_from_typed(&typed) {
            Some(answer) => return Some(answer),
            None => show_keep_editing(
                &mtm,
                "No answer sent",
                &format!(
                    "Nothing was sent. An empty or blank answer keeps this box open.\n\n\
                     {CLARIFICATION_CONTINUE_BUTTON} only opens the send-consent window; nothing \
                     leaves this machine until you approve that send.\n\nYour edits were kept."
                ),
            ),
        }
    }
}

/// What the search phrase box says about what Search does and how to decline.
///
/// One account of the search, by its button: the phrase typed here is looked for,
/// case-sensitively, in the UTF-8 files under the project, and the skips are named.
/// Offline and read-only are stated, so the reviewer knows nothing leaves this
/// machine and nothing is written before the phrase is confirmed.
const SEARCH_PHRASE_NOTE: &str = "Search looks for the phrase you type, case-sensitively, in \
     the UTF-8 files under the project, skipping `.git`, `target`, other dot files and dot \
     folders, and symlinked, binary and oversized files. Nothing is written and nothing leaves \
     this machine; the phrase and the matches are only shown in the results window.";

/// The words the search phrase box uses: a short headline naming the project being
/// searched, and a body that answers what Search does, what is skipped, how an
/// empty phrase is treated and how to end before anything is searched.
///
/// The project is named once, in the headline, and the search is described by its
/// button, so nothing here claims a search that has not run yet. Cancelling is
/// described as ending the run *before anything is searched*, which is exactly what
/// the cancel button does: the read-only search only runs after the phrase is
/// confirmed. Split out from [`review_search_phrase`] so the wording is testable
/// without a window.
pub fn search_phrase_texts(project: &str) -> (String, String) {
    (
        format!("Search for a phrase in {project}."),
        format!(
            "{SEARCH_PHRASE_NOTE}\n\nAn empty phrase keeps this box open. Cancel or Escape ends \
             the run before anything is searched, and nothing is changed."
        ),
    )
}

/// Type the phrase to search for in a native macOS window, blocking the calling
/// main thread, and return it when it is confirmed.
///
/// The same editable send box as the instruction and follow-up boxes, built by the
/// shared send box helper, starting empty, with Cancel first as the Escape target
/// and Search second. The
/// phrase is typed here because the search example launches with only the project
/// directory: nothing is searched until the Search click.
///
/// `Some(phrase)` comes only from an explicit Search click with a non-blank phrase,
/// exactly as typed. Cancel, Escape, the window close and running off the main
/// thread all return `None`, so the caller ends the run before searching. Nothing
/// is searched from this window and nothing here reads or writes a file: the phrase
/// is only returned to the caller, which runs the read-only search.
pub fn review_search_phrase(project: &str) -> Option<String> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);
    let (message, informative) = search_phrase_texts(project);
    send_box(
        &mtm,
        &message,
        &informative,
        "Search",
        "No search run",
        "Nothing was searched.",
        SEARCH_PHRASE_NOTE,
    )
}

/// Show one read-only diff window with `message` as the headline and `informative`
/// as the body when there is one, returning `Some(())` only for an explicit
/// Approve click. Both review windows come through here, so they cannot drift apart
/// in how they are built, raised or answered.
fn show_change(message: &str, informative: Option<&str>, diff: &str) -> Option<()> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    // The shared application owns the modal loop the alert runs in.
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as [`review_draft`], so the window is visible and
    // takes keyboard focus even from a terminal launch.
    prepare_application(&app);

    let scroll_view = diff_view(&mtm, diff);

    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(message));
    // The body text carries the file identity and what approving does next; it is
    // only set when the caller has something specific to say.
    if let Some(informative) = informative {
        alert.setInformativeText(&NSString::from_str(informative));
    }
    alert.setAccessoryView(Some(&scroll_view));

    // Cancel is the cancel button and the Escape target; this window has no
    // default button, so Return activates nothing and the window stays open.
    // Approve needs an explicit click. The key equivalents AppKit assigns during
    // `layout` are left alone: an earlier attempt to give Cancel the Return
    // equivalent replaced the Escape one it already had and broke Escape without
    // making Return work, so no button is rebound here.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _approve: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Approve"));

    // Size the alert, then bring its window front as the key window before the
    // modal loop starts, exactly as [`review_draft`] does.
    alert.layout();
    raise(&alert.window());

    // Only the explicit Approve click approves; everything else - Cancel, Return,
    // the window close and Escape - returns None and changes nothing.
    if alert.runModal() == NSAlertSecondButtonReturn {
        Some(())
    } else {
        None
    }
}

/// What a fix-review window resolved to.
///
/// [`FixReview::Approved`] and [`FixReview::Cancelled`] carry nothing; the note is
/// only on [`FixReview::Fix`], and it is exactly what was typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixReview {
    /// Approve was clicked: the caller may act on the diff.
    Approved,
    /// Cancel, Escape or the window close: nothing is accepted.
    Cancelled,
    /// Request fix was clicked and a non-blank note was sent back verbatim.
    Fix(String),
}

/// What the diff window adds when it also offers a fix path: what Request fix
/// sends to the model, and that the reply still needs approval. Kept short so the
/// body under the diff does not repeat the note box's own account.
const FIX_DIFF_NOTE: &str =
    "Request fix asks for a note. Send fix sends it, your original request, this file's reviewed contents and this proposal, to the model; the reply comes back as a new proposal. Nothing is written until you approve it.";

/// What the fix box says when nothing was sent, so a blank attempt is explained.
///
/// One account of the send, stated once and listing everything it carries - the
/// note, the original request, the reviewed file contents and the proposal on
/// screen - because a reviewer is entitled to see all of it before pressing the
/// button. Saying the window "sends nothing" next to "sends your note" would
/// contradict itself, so the send is described by its button and nothing else is
/// claimed.
const FIX_BOX_NOTE: &str = "Send fix sends this note, your original request, this \
     file's reviewed contents and the proposal on screen to the model, and its \
     reply comes back as a new proposal. Nothing is written until you approve \
     that proposal.";

/// The words the fix box uses: a headline naming the file and a short body that
/// answers the three questions a reviewer has before pressing the button.
///
/// What goes to the model and when (Send fix sends the note, the original request,
/// the file's reviewed contents and the proposal on screen, and only then - the
/// full list, so nothing hides behind the word "note"); what still needs approval
/// (the reply is only a new proposal, and nothing is written until it is approved);
/// and how to cancel (Cancel or Escape ends this review). Details the reviewer does
/// not act on - verbatim echo, spaces and trailing newlines - are left out so the
/// body stays short enough to read at a glance.
pub fn fix_box_texts(target: &ChangeTarget<'_>) -> (String, String) {
    (
        format!("What should be fixed in {}?", target.label),
        "Send fix sends this note, your original request, this file's reviewed \
         contents and the proposal on screen to the model, and its reply comes \
         back here as a new proposal. Nothing is written until you approve that \
         proposal. An empty note keeps this box open. Cancel or Escape ends this \
         review."
            .to_string(),
    )
}

/// How the fix box was answered.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FixBox {
    /// Send fix was clicked with a real note, carried back verbatim.
    Sent(String),
    /// Cancel, Escape or the window close: the whole review is over.
    Ended,
}

/// The typed note, unchanged, or `None` when it is empty or whitespace only.
///
/// This is the decision the fix box makes about what was typed, split out so it
/// can be checked without a window: a blank note is refused and the caller keeps
/// the box open with the edits, so nothing is silently accepted as a request.
pub fn fix_note_from_typed(typed: &str) -> Option<String> {
    if typed.trim().is_empty() {
        None
    } else {
        Some(typed.to_string())
    }
}

/// Review a proposed change with a third button, "Request fix", blocking the
/// calling main thread.
///
/// Same window as [`review_file_change`] - the same headline, body and read-only
/// diff - with one more button, and it is shown once per call. Approve still returns [`FixReview::Approved`] and
/// only that click reaches it; Cancel, Escape and closing the window return
/// [`FixReview::Cancelled`]. Request fix opens an editable text box over the same
/// file, and Send fix with a non-blank note returns [`FixReview::Fix`] with exactly
/// the typed text, spaces and trailing newline included. An empty or blank note
/// keeps the box open with the edits intact. Cancel or Escape in the box ends the
/// whole review as [`FixReview::Cancelled`] - no approval and no fix - so the
/// reviewer never lands back on an Approve button they did not choose.
///
/// `None` is returned off the main thread, where no window can be shown. Nothing
/// here reads or writes a file: the note and the choice are only returned to the
/// caller.
pub fn review_file_change_with_fix(target: &ChangeTarget<'_>, diff: &str) -> Option<FixReview> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    prepare_application(&app);

    let (message, informative) = file_change_texts(target);
    let informative = format!("{informative}\n\n{FIX_DIFF_NOTE}");

    // One diff window per call: every answer here is final, so there is nothing
    // to come back to. Only [`fix_box`] loops, and it loops to keep the user's
    // edits after a blank note.
    let scroll_view = diff_view(&mtm, diff);
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&informative));
    alert.setAccessoryView(Some(&scroll_view));

    // Same order as [`review_file_change`], with Request fix added last so
    // Cancel stays the Escape target and Approve stays the second button.
    let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _approve: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Approve"));
    let _fix: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Request fix"));

    alert.layout();
    raise(&alert.window());

    let response = alert.runModal();
    if response == NSAlertSecondButtonReturn {
        return Some(FixReview::Approved);
    }
    if response == NSAlertThirdButtonReturn {
        // The note box is the last word: cancelling it ends the whole review
        // rather than putting the diff window, and its Approve button, back.
        return match fix_box(&mtm, target) {
            FixBox::Sent(note) => Some(FixReview::Fix(note)),
            FixBox::Ended => Some(FixReview::Cancelled),
        };
    }
    Some(FixReview::Cancelled)
}

/// The editable fix box for `target`, blocking the calling main thread.
///
/// Send fix with a non-blank note returns [`FixBox::Sent`] with the typed text
/// unchanged; Cancel, Escape or the window close returns [`FixBox::Ended`], which
/// ends the whole review. An empty or blank note keeps this box open with the text
/// the user typed, so nothing is accepted as a request by accident.
fn fix_box(mtm: &MainThreadMarker, target: &ChangeTarget<'_>) -> FixBox {
    let (message, informative) = fix_box_texts(target);
    // The note from an earlier refused attempt, so blank input keeps the edits.
    let mut typed = String::new();

    loop {
        let (scroll_view, text_view) = editor(mtm, &typed);
        let alert = NSAlert::new(*mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(&message));
        alert.setInformativeText(&NSString::from_str(&informative));
        alert.setAccessoryView(Some(&scroll_view));

        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _send: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Send fix"));

        alert.layout();
        focus_editor(&alert.window(), &text_view);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return FixBox::Ended;
        }

        // Read the text back before deciding, so a blank attempt still carries
        // what was typed into the next iteration instead of dropping it.
        typed = task_text(&text_view);
        match fix_note_from_typed(&typed) {
            Some(note) => return FixBox::Sent(note),
            // Reported as a note-box problem, not as a rejected task: nothing
            // here approves anything, so "Task not approved" would be wrong.
            None => show_note_feedback(
                mtm,
                &format!("Nothing was sent.\n\n{FIX_BOX_NOTE}\n\nYour edits were kept."),
            ),
        }
    }
}

/// What the direction editor says about what Save and Cancel do.
///
/// One account of what Save keeps and when it happens - only on the Save click -
/// plus how a blank direction is treated, because a reviewer who clears the text
/// and clicks Save must not have an empty direction accepted by accident.
const DIRECTION_NOTE: &str = "Save keeps the text you typed as this project's direction. \
     Nothing is written until you click Save. An empty direction keeps this box open.";

/// The words the direction window uses: a short headline naming what is being
/// set, and a body that answers what Save keeps, when it happens, and how to
/// decline. Split out from [`review_direction`] so the wording can be checked
/// without a window.
pub fn direction_texts() -> (String, String) {
    (
        "Set this project's direction.".to_string(),
        format!("{DIRECTION_NOTE}\n\nCancel or Escape accepts nothing."),
    )
}

/// The answer the direction window gives, split out so it can be checked without
/// a window.
///
/// `Some(text)` only from a Save click with a real direction, and the text is
/// returned exactly as typed - spaces, tabs, blank lines and the trailing newline
/// included. Everything else is `None`: Cancel, Escape and the window close
/// (`save_clicked` false), and a Save click on an empty or whitespace-only
/// direction, which is refused so the box can stay open with the edits.
pub fn direction_outcome(save_clicked: bool, typed: &str) -> Option<String> {
    if !save_clicked {
        return None;
    }
    if typed.trim().is_empty() {
        None
    } else {
        Some(typed.to_string())
    }
}

/// The buttons the file-bound direction window offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectionButton {
    /// Cancel: the Escape target; nothing is accepted.
    Cancel,
    /// Save: the typed direction becomes the project's direction.
    Save,
    /// Ask for an edit: no direction is saved and no discovery turn runs, and the
    /// instruction is typed and sent in the box [`review_instruction_for_file`]
    /// opens next.
    AskForEdit,
}

/// What a real click on the file-bound direction window resolved to.
///
/// [`DirectionChoice::Saved`] carries exactly what was typed, spaces, tabs, blank
/// lines and the trailing newline included. [`DirectionChoice::AskForEdit`] carries
/// no text at all: it is only the choice of that path. The direction window seeds
/// its editor with the saved direction, which is right for revising a direction and
/// wrong for an instruction, so its own text is never handed on as a request - the
/// instruction is typed fresh in the box [`review_instruction_for_file`] opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectionChoice {
    /// Save with a non-blank direction, exactly as typed.
    Saved(String),
    /// Ask for an edit: no direction is saved, and the instruction is typed fresh.
    AskForEdit,
}

/// The answer the file-bound direction window gives, split out so it can be
/// checked without a window.
///
/// `Some(Saved)` only from a Save click with a non-blank direction, and
/// `Some(AskForEdit)` from an Ask for an edit click, carrying nothing: that path
/// takes no text from this window, because the instruction is typed and sent in
/// its own box. `None` covers Cancel and a blank Save, so a blank Save is refused
/// and the box stays open with the edits rather than being accepted as a direction.
pub fn direction_choice(button: DirectionButton, typed: &str) -> Option<DirectionChoice> {
    match button {
        DirectionButton::Cancel => None,
        DirectionButton::Save if typed.trim().is_empty() => None,
        DirectionButton::Save => Some(DirectionChoice::Saved(typed.to_string())),
        // The Ask for an edit click only chooses the path. The window it opens
        // starts empty, so the text in this editor - the saved direction, or an
        // unsaved edit of it - never reaches the model and needs no review here.
        DirectionButton::AskForEdit => Some(DirectionChoice::AskForEdit),
    }
}

/// Review this project's direction in a native macOS window, blocking the calling
/// main thread.
///
/// `current` is the text the editor starts from, so an existing direction is
/// there to edit rather than to retype; it is only ever seeded into the editor.
/// The same window shape as [`review_draft`] and the fix box - Cancel first as the
/// default button and the Escape target, Save second, the editor focused, and the
/// typed text carried into the next iteration after a refused Save - with no
/// smart substitutions, smart insert/delete, text replacement or spelling
/// correction, so what was typed is read back unchanged.
///
/// `Some(direction)` comes only from an explicit Save click with a non-blank
/// direction, and it is exactly what was typed. Cancel, Escape, closing the window
/// and running off the main thread all return `None`, as does a blank attempt,
/// which keeps this box open with the edits intact.
///
/// This function reads and writes no file: the direction is only returned to the
/// caller, which decides what to do with it.
///
/// The file-bound variant [`review_direction_for_file`] carries the wording from
/// [`direction_file_texts`] instead, so the window names the file and what Save
/// leads to before the decision is made.
pub fn review_direction(current: &str) -> Option<String> {
    let (message, informative) = direction_texts();
    show_direction(&message, &informative, current)
}

/// What happened to the reviewed file and the typed direction before the run
/// stopped, decided without a window.
///
/// The reviewer types a direction while the file they chose stays on disk, so
/// either can move under them: another program can edit the file, and the save can
/// be refused (a revision conflict, a read-only store). Sending on then would carry
/// contents nobody reviewed, so the caller reports what happened and stops before
/// the model is called. Only these two facts are reported here: whether the file
/// moved and whether the typed direction landed. *Why* the save was refused is the
/// caller's `reason`, added to the window alongside this text - the window must not
/// invent a cause such as "the saved direction changed" for a refusal like
/// Permission denied.
pub struct StaleWhileDeciding<'a> {
    /// The file the window named, so the report can say which one moved.
    pub target: &'a ChangeTarget<'a>,
    /// The chosen file no longer holds the bytes that were read.
    pub file_changed: bool,
    /// Whether the typed direction was saved before the run stopped.
    pub direction_saved: bool,
}

/// The headline and body of the window shown when the run stopped before sending
/// because the reviewed file moved or the typed direction was not saved.
///
/// `None` only when the file did not move and the direction was saved - nothing
/// stopped, so there is nothing to report and no window may claim otherwise.
/// Otherwise the body says exactly three things: whether the typed direction was
/// saved, that nothing was sent to the model, and what happened to the file. The
/// "nothing was written" claim is only made when nothing at all was written, so a
/// saved direction is never paired with "nothing was written"; when the file moved
/// the write claim is scoped to that file. The caller's `reason` states why the run
/// stopped. The resolved path is named once, in the body, and nothing here reads or
/// writes a file.
pub fn stale_direction_texts(check: &StaleWhileDeciding<'_>) -> Option<(String, String)> {
    if !check.file_changed && check.direction_saved {
        return None;
    }
    let direction = if check.direction_saved {
        "Your typed direction was saved."
    } else {
        "Your typed direction was not saved."
    };
    let detail = if check.file_changed {
        format!(
            "{resolved} changed while you were deciding, so nothing was sent to the model: no task \
             was proposed and nothing was written to it. The file keeps the bytes it holds now. \
             {direction}",
            resolved = check.target.resolved.display(),
            direction = direction
        )
    } else {
        format!(
            "{direction} Nothing was sent to the model and nothing was written: the file was not \
             read again and the project file keeps its bytes.",
            direction = direction
        )
    };
    Some(("Stopped before sending".to_string(), detail))
}

/// What a run stopped before sending may add about what already left this
/// process, decided without a window.
///
/// A blocked round says no edit request was sent by this round, and then it may add
/// what was sent before the block - but only what actually happened. `sent` is the
/// caller's own account (`Some`) or the statement that nothing was sent at all
/// (`None`): a run that ran no discovery turn must never be told a discovery turn
/// sent this file's contents, which is false and alarming on the path where the
/// reviewer's instruction is still unsent. The caller's account is carried
/// verbatim, so this never rewording or contradicting it, and the empty case says
/// nothing was sent without naming any request.
pub fn sent_before_note(sent: Option<&str>) -> String {
    match sent {
        Some(what) => format!(" {what}"),
        None => " Nothing has been sent to the model by this run.".to_string(),
    }
}

/// The direction window itself, with `message` as the headline and `informative`
/// as the body.
///
/// [`review_direction`] and [`review_direction_for_file`] both come through here,
/// so the two flows cannot drift apart in how the window is built, raised,
/// answered or how the typed text is read back; only their wording differs.
fn show_direction(message: &str, informative: &str, current: &str) -> Option<String> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here, so the editor takes
    // keyboard focus even from a terminal launch.
    prepare_application(&app);

    // The typed text from an earlier refused attempt, so a blank Save keeps the
    // edits instead of dropping back to `current`.
    let mut typed = current.to_string();

    loop {
        let (scroll_view, text_view) = editor(&mtm, &typed);
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(message));
        alert.setInformativeText(&NSString::from_str(informative));
        alert.setAccessoryView(Some(&scroll_view));

        // Cancel first, so it is the default button and the Escape target; Save
        // needs an explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _save: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Save"));

        alert.layout();
        focus_editor(&alert.window(), &text_view);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return None;
        }

        // Read the text back before deciding, so a blank attempt still carries
        // what was typed into the next iteration.
        typed = task_text(&text_view);
        match direction_outcome(true, &typed) {
            Some(direction) => return Some(direction),
            None => show_direction_feedback(
                &mtm,
                "No direction saved",
                &format!("Nothing was saved.\n\n{DIRECTION_NOTE}\n\nYour edits were kept."),
            ),
        }
    }
}

/// What the fresh instruction box says about what its send carries.
///
/// One account of the send, by the button that makes it: the instruction the
/// reviewer types in this box and this file's current contents, and nothing else -
/// not the saved direction and not an unsaved edit of it. The reply is a proposal
/// needing its own Approve, so this box cannot write anything, and a blank
/// instruction is refused rather than sent as a request.
const INSTRUCTION_BOX_NOTE: &str = "Send sends the instruction you type here and this \
     file's current contents to the model as one proposal, and its reply comes back as a \
     diff needing its own Approve. Nothing is written until you approve that diff. An \
     empty instruction keeps this box open.";

/// The words the fresh instruction box uses: a short headline naming the file being
/// edited, and a body that answers what the send carries, what is *not* sent, how a
/// blank instruction is treated and how to end without sending.
///
/// The body states that the box starts empty and that no project direction - saved
/// or unsaved - is part of the send, because the direction window seeds its editor
/// from the saved direction and a reviewer who chose Ask for an edit must not read
/// that prefill as their instruction. The resolved path appears exactly once, in
/// the body, so two identically named files stay apart, and the send is described
/// once, by its own button.
pub fn instruction_box_texts(target: &ChangeTarget<'_>) -> (String, String) {
    (
        format!("Ask for an edit of {}.", target.label),
        format!(
            "{INSTRUCTION_BOX_NOTE}\n\nThis box starts empty, so neither a saved nor an \
             unsaved project direction is sent - only what you type here and this file's \
             contents, as one request about {resolved}. Cancel or Escape accepts nothing and \
             ends the run.",
            resolved = target.resolved.display()
        ),
    )
}

/// The words the file-bound direction window uses: a short headline naming the
/// file the direction is about, and a body that says what each button leads to -
/// Save keeps the typed direction and discovery then sends it, the root's entry
/// names and this file's contents to the model, while Ask for an edit saves no
/// direction and opens a fresh box where the instruction is typed and sent - before
/// the decision is made.
///
/// Same rules as [`draft_file_texts`]: the resolved path appears exactly once, in
/// the body, so the headline stays short and a nested path still tells two
/// identically named files apart. The send is described once, by Save, and
/// cancelling is described by what it accepts, so no second use of "sends" can
/// contradict the first.
pub fn direction_file_texts(target: &ChangeTarget<'_>) -> (String, String) {
    (
        format!("Set this project's direction for {}.", target.label),
        format!(
            "Save keeps the text you typed as this project's direction, and discovery then \
             sends that direction, the project root's entry names and this file's contents \
             ({resolved}) to the model. Ask for an edit saves no direction and opens a fresh \
             box: there you type the instruction, see exactly what will be sent, and send it \
             explicitly. Both replies come back as a proposal only: nothing is \
             executed and nothing is written until you approve the proposal separately. An \
             empty direction keeps this box open. Cancel or Escape accepts nothing.",
            resolved = target.resolved.display()
        ),
    )
}

/// Review this project's direction in a native macOS window bound to one named
/// file, blocking the calling main thread.
///
/// Same window shape as [`review_direction`] - Cancel first as the default button
/// and the Escape target, the editor focused, and the typed text kept after a
/// refused click - with one more button, Ask for an edit third, and the wording
/// from [`direction_file_texts`]: the headline names the file, and the body says
/// what Save and Ask for an edit each lead to before the click, so the reviewer
/// sees which file is involved and what will go to the model before deciding.
/// [`DirectionChoice::Saved`] carries exactly what was typed; [`DirectionChoice::AskForEdit`]
/// carries no text, because the instruction is typed fresh in the box
/// [`review_instruction_for_file`] opens next rather than read off this window's
/// seeded prefill. Cancel, Escape, the window close and running off the main thread
/// all return `None`, and a blank Save keeps the box open with the edits. Nothing
/// is sent from this window, and nothing here reads or writes a file: the choice is
/// only returned to the caller.
pub fn review_direction_for_file(
    target: &ChangeTarget<'_>,
    current: &str,
) -> Option<DirectionChoice> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);
    let (message, informative) = direction_file_texts(target);
    show_direction_for_file(&mtm, &message, &informative, current)
}

/// The three-button direction window itself, with `message` as the headline and
/// `informative` as the body.
///
/// Cancel first as the Escape target, Save second, Ask for an edit third. The
/// decision is made by [`direction_choice`], the same window-free function the
/// tests check: a blank Save keeps the box open with the edits, only Cancel ends
/// the window without an answer, and the Ask for an edit click returns no text at
/// all so nothing seeded here can be mistaken for an instruction.
fn show_direction_for_file(
    mtm: &MainThreadMarker,
    message: &str,
    informative: &str,
    current: &str,
) -> Option<DirectionChoice> {
    // The typed text from an earlier refused attempt, so a blank click keeps the
    // edits instead of dropping back to `current`.
    let mut typed = current.to_string();

    loop {
        let (scroll_view, text_view) = editor(mtm, &typed);
        let alert = NSAlert::new(*mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(message));
        alert.setInformativeText(&NSString::from_str(informative));
        alert.setAccessoryView(Some(&scroll_view));

        // Cancel first, so it is the default button and the Escape target; Save
        // and Ask for an edit each need an explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _save: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Save"));
        let _ask: Retained<NSButton> =
            alert.addButtonWithTitle(&NSString::from_str("Ask for an edit"));

        alert.layout();
        focus_editor(&alert.window(), &text_view);

        let response = alert.runModal();
        let button = if response == NSAlertSecondButtonReturn {
            DirectionButton::Save
        } else if response == NSAlertThirdButtonReturn {
            DirectionButton::AskForEdit
        } else {
            // Cancel, Escape and the window close: nothing is accepted.
            return None;
        };

        // Read the text back before deciding, so a blank attempt still carries
        // what was typed into the next iteration.
        typed = task_text(&text_view);
        match direction_choice(button, &typed) {
            Some(choice) => return Some(choice),
            // Only a blank Save reaches here: Ask for an edit carries no text, so
            // there is nothing to refuse on that path and the fresh box explains
            // its own blank attempts.
            None => show_direction_feedback(
                mtm,
                "No direction saved",
                &format!("Nothing was saved.\n\n{DIRECTION_NOTE}\n\nYour edits were kept."),
            ),
        }
    }
}

/// Ask for a fresh instruction for one named project file, blocking the calling
/// main thread, and return it when it is sent.
///
/// The window is the same shape as the follow-up box: Cancel first as the Escape
/// target, an editable box, and the send second. Its editor starts empty whatever
/// the saved direction says, so the instruction is typed fresh instead of being
/// read off the direction window's seeded prefill, and the body from
/// [`instruction_box_texts`] names exactly what the send carries - that instruction
/// and this file's contents - and that no project direction is sent, before the
/// click.
///
/// `Some(instruction)` comes only from an explicit Send click with a non-blank
/// instruction, exactly as typed. Cancel, Escape, the window close and running off
/// the main thread all return `None`: nothing is sent and the run ends with
/// whatever it already saved intact. Nothing is sent from this window and nothing
/// here reads or writes a file: the instruction is only returned to the caller.
pub fn review_instruction_for_file(target: &ChangeTarget<'_>) -> Option<String> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);
    instruction_box(&mtm, target)
}

/// The fresh instruction box for `target`, blocking the calling main thread.
///
/// The same editable send box as the follow-up form - Cancel first as the Escape
/// target, Send instruction second, the box starting empty on every iteration - so
/// the saved direction is never seeded here, which is the whole point of this
/// window: the instruction is the reviewer's own. A refused blank Send keeps what
/// was typed rather than clearing it, so nothing is sent as a request by accident
/// and nothing typed is dropped.
fn instruction_box(mtm: &MainThreadMarker, target: &ChangeTarget<'_>) -> Option<String> {
    let (message, informative) = instruction_box_texts(target);
    send_box(
        mtm,
        &message,
        &informative,
        "Send instruction",
        "No instruction sent",
        "Nothing was sent.",
        INSTRUCTION_BOX_NOTE,
    )
}

/// Report that nothing was accepted from a box, then let the user keep editing.
///
/// One keep-editing alert for every box that carries the reviewer's own text:
/// `heading` names what was not accepted and `message` says so, then a single
/// Keep editing button lets the edits stay. Nothing was approved or refused as a
/// task in any of these boxes, so the task wording never applies here.
fn show_keep_editing(mtm: &MainThreadMarker, heading: &str, message: &str) {
    let alert = NSAlert::new(*mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str(heading));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str("Keep editing"));
    alert.layout();
    raise(&alert.window());
    alert.runModal();
}

/// Report that nothing was accepted from the direction window, then let the user
/// keep editing.
///
/// The same keep-editing alert as [`show_feedback`], headed for whichever button
/// was clicked: nothing was refused as a task here, so the task wording does not
/// apply.
fn show_direction_feedback(mtm: &MainThreadMarker, heading: &str, message: &str) {
    show_keep_editing(mtm, heading, message);
}

/// One editable send box, shared by every form where the send carries only the
/// reviewer's own typed text: the fresh instruction box, the follow-up box and the
/// search phrase box.
///
/// One loop, so the accounts cannot drift. Cancel is added first, so it is the
/// default button and the Escape target, and `send_label` is added second and needs
/// its own explicit click; the editor holds the keyboard focus. `Some(text)` comes
/// only from that send click with a non-blank text, exactly as typed. Cancel, Escape
/// and the window close all return `None`, so nothing is sent. A blank send is
/// refused with a window headed `not_sent_heading` saying `nothing_line` over
/// `note`, and the typed edits are kept for the next attempt instead of being
/// dropped.
///
/// Nothing here sends anything or reads or writes a file: the text is only returned.
fn send_box(
    mtm: &MainThreadMarker,
    message: &str,
    informative: &str,
    send_label: &str,
    not_sent_heading: &str,
    nothing_line: &str,
    note: &str,
) -> Option<String> {
    // Every form starting here opens empty: nothing pre-seeded - no saved direction,
    // no earlier request - can be read as part of what the send carries.
    let mut typed = String::new();

    loop {
        let (scroll_view, text_view) = editor(mtm, &typed);
        let alert = NSAlert::new(*mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str(message));
        alert.setInformativeText(&NSString::from_str(informative));
        alert.setAccessoryView(Some(&scroll_view));

        // Cancel first, so it is the default button and the Escape target; the send
        // needs its own explicit click.
        let _cancel: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Cancel"));
        let _send: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str(send_label));

        alert.layout();
        focus_editor(&alert.window(), &text_view);

        if alert.runModal() != NSAlertSecondButtonReturn {
            return None;
        }

        // Read the text back before deciding, so a blank attempt still carries
        // what was typed into the next iteration.
        typed = task_text(&text_view);
        match fix_note_from_typed(&typed) {
            Some(text) => return Some(text),
            // Nothing was approved or refused as a task here, so the task wording
            // does not apply: nothing was sent and the edits were kept.
            None => show_keep_editing(
                mtm,
                not_sent_heading,
                &format!("{nothing_line}\n\n{note}\n\nYour edits were kept."),
            ),
        }
    }
}

/// The outcome window's headline and body: the headline is the decision with the
/// file it is about, and the body is the caller's `detail` verbatim. Split out
/// from [`review_outcome`] so all three outcomes can be checked without a window.
fn outcome_texts(target: &ChangeTarget<'_>, message: &str, detail: &str) -> (String, String) {
    (format!("{message}: {}", target.label), detail.to_string())
}

/// The headline and body of the window shown when the write landed and its
/// readback was checked, split out from the caller so the wording can be checked
/// without a window.
///
/// The headline states the scope at a glance: only the file write is saved and
/// verified, not the task as a whole. The body is one short account of the two
/// facts the outcome actually knows: what matched - the re-read of the file
/// equals the approved proposal - and whether anything else ran, which is no
/// test and no command. It assumes nothing about the approved task's own steps:
/// a task may have none, so no leftover work is asserted either way. The body
/// also points once to the approved task text shown below the status in the
/// read-only view (see [`review_verified_outcome`]), so the reviewer can read and
/// copy the exact approved check from the window itself.
///
/// No completion of the task is claimed: the wording never says the task is done
/// or finished, never claims a step this outcome did not check, and never
/// suggests which commands are safe. The status text carries none of the task
/// itself, so it stays distinct from the view below it.
///
/// The verification message is app wording only and carries none of the
/// reviewer's text: not the task, not the diff and not a requested fix. A long
/// note therefore cannot crowd the status, and a note claiming "tests passed"
/// cannot look like a check this app ran, because the status takes no reviewer
/// input at all. The reviewer's own words are shown verbatim in the read-only
/// view below the status, which is scrollable, so a long note scrolls there
/// instead of taking over the window (see [`review_verified_outcome`]).
///
/// The pointer at the end matches what the view actually holds, so the status
/// never promises something the reviewer will not find there. Approving the
/// first proposal with no correction asked for promises only the approved task,
/// exactly as before: no final change, no section headings and no mention of
/// fixes that were never requested. Once a request has been made, the pointer
/// names the final change, the approved task and the requested fixes, each of
/// which the view then shows in full.
pub fn verified_outcome_texts(
    target: &ChangeTarget<'_>,
    round: usize,
    declined_fix_notes: &[String],
) -> (String, String) {
    let pointer = if declined_fix_notes.is_empty() {
        "The approved task, including your edits, is shown below unchanged to read and copy."
    } else {
        "Below, unchanged to read and copy: the final change you approved, the approved task and \
         your requested fixes."
    };
    (
        format!("Saved and verified: only the file write (round {round})"),
        format!(
            "The re-read of {resolved} matched the approved proposal, so this write is saved in \
             round {round}. No test or command was run. {pointer}",
            resolved = target.resolved.display()
        ),
    )
}

/// The reviewer's requested fixes as shown in the read-only view, unclipped and
/// in the order they were given.
///
/// Each note is the reviewer's own wording, verbatim: every character they typed,
/// line breaks, blank lines and trailing newlines included. Nothing is cut, so a
/// request whose crucial instruction sits at the end - "keep the owl GREEN 🦉"
/// after a long paragraph - is read in full rather than stopped at an excerpt
/// mark. The section is labelled as the reviewer's own requests, so a note saying
/// "tests passed" stays the reviewer's text and never looks like a verification
/// this app ran, and it is rendered inside the scrollable view, so one long note
/// scrolls there instead of growing the window or crowding the status.
///
/// Empty when no request was made, so a run approved without any correction has
/// no request section at all and no hint that one was ever asked for.
fn requested_fixes_section(declined_fix_notes: &[String]) -> String {
    if declined_fix_notes.is_empty() {
        return String::new();
    }
    let listed: Vec<String> = declined_fix_notes
        .iter()
        .enumerate()
        .map(|(index, note)| format!("{}. {}", index + 1, note))
        .collect();
    format!(
        "\n\nYour requested fixes, in the order you gave them (your wording, not a check \
         this app ran):\n{}",
        listed.join("\n")
    )
}

/// The read-only view text below the outcome status.
///
/// With no requested fix this is the approved task alone, verbatim and with no
/// heading, no diff and no labels in front of it: a run approved as proposed has
/// nothing else to report, so the reviewer can select exactly the task text and
/// copy it, as before this section existed. Nothing here hints that a fix was
/// asked for, and no empty heading is left where a list would have been.
///
/// Once a request has been made the view holds the final change the reviewer
/// approved in this round first, then the approved task text, then the
/// reviewer's requested fixes, each under its own line so the change is distinct
/// from the task and from the requests. All three are shown verbatim; nothing
/// here runs, and no section claims a check the app did not make.
fn outcome_view_texts(
    approved_change: &str,
    approved_task: &str,
    round: usize,
    declined_fix_notes: &[String],
) -> String {
    if declined_fix_notes.is_empty() {
        // Verbatim and alone: no diff, no heading, no trailing request section.
        return approved_task.to_string();
    }
    let requests = requested_fixes_section(declined_fix_notes);
    format!(
        "The final change you approved in round {round}, written verbatim:\n{change}\n\n\
         The approved task you reviewed and edited:\n{task}{requests}",
        round = round,
        change = approved_change,
        task = approved_task,
        requests = requests
    )
}

/// What the verified outcome window's buttons said.
///
/// `Done` is the final acknowledgement that ends the run, and `Continue` is the
/// reviewer asking to go on in this same process. The window itself does nothing
/// either way: it sends no request and writes no file, and what the caller does
/// next - re-read and re-pin, propose again, or end the run - is the caller's
/// choice, made from its own approvals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifiedOutcome {
    /// OK was clicked, or the window was answered without Continue: the run ends.
    Done,
    /// Continue was clicked: the caller may go on, sending and writing nothing.
    Continue,
}

/// The answer the outcome window gives, split out so it can be checked without a
/// window.
///
/// Only an explicit Continue click continues. Everything else - OK, Escape and the
/// window close - ends the run, so a reviewer cannot be put back into the loop by
/// accident.
pub fn verified_outcome_choice(continue_clicked: bool) -> VerifiedOutcome {
    if continue_clicked {
        VerifiedOutcome::Continue
    } else {
        VerifiedOutcome::Done
    }
}

/// What the outcome window says about the second button, so the reviewer knows
/// what Continue does before clicking it.
///
/// One account of the click and what it does not do: it goes back to the caller's
/// loop, which reads and pins the file again, and the click itself sends nothing
/// and writes nothing. OK is named as the way to end the run, so the two buttons
/// cannot be read as one.
const CONTINUE_NOTE: &str =
    "Continue goes back to the edit loop, which reads and pins the file again and then opens a \
     follow-up box that sends nothing and writes nothing until you choose there. OK ends the \
     run.";

/// What the follow-up box sends and what still needs its own approval, stated
/// once and in full: the follow-up the reviewer types and this file's current
/// contents go to the model as one request. The reply is only a new proposal, so
/// a follow-up can never write on its own, and an empty follow-up is refused
/// rather than sent as a blank request.
pub const FOLLOW_UP_NOTE: &str = "Send next request sends the follow-up you type and this \
     file's current contents to the model; the reply comes back as a new proposal needing its \
     own Approve, and nothing is written until you approve it. An empty follow-up keeps this \
     box open.";

/// How the follow-up box was answered, split out so the decision is checkable
/// without a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUp {
    /// Send next request was clicked with a real follow-up, carried back verbatim.
    Sent(String),
    /// Cancel, Escape or the window close: no follow-up, so nothing is sent.
    Cancelled,
}

/// The words the follow-up box uses: a short headline naming the file whose next
/// change is being asked for, and a body that answers what Send next request
/// carries, what still needs approval, how a blank follow-up is treated, and how
/// to end the run without sending.
///
/// Ending is described as ending the run *and keeping what it already saved*, so
/// cancelling a follow-up is never read as undoing an earlier approved write - the
/// earlier save stands whatever the reviewer chooses here. The resolved path
/// appears once, in the body, so a nested path still tells two identically named
/// files apart, and the send is described once, by its button.
pub fn follow_up_texts(target: &ChangeTarget<'_>) -> (String, String) {
    (
        format!("Ask for the next change to {}.", target.label),
        format!(
            "{FOLLOW_UP_NOTE}\n\nBoth go to the model as one request about {resolved}. Cancel \
             or Escape ends the run and keeps whatever this run already saved.",
            resolved = target.resolved.display()
        ),
    )
}

/// Show the verified outcome window with the approved task text, blocking the
/// calling main thread.
///
/// The status and the view below it stay distinct: the headline and body from
/// [`verified_outcome_texts`] are app wording only - the alert's own message and
/// what was verified, carrying none of the reviewer's text - while the scrollable
/// read-only text view below shows the reviewer's own wording verbatim, with no
/// substitutions and no clipping, so a long request keeps its ending instead of
/// stopping at an excerpt mark. The view scrolls, so a long note, the diff or the
/// task stays readable and copyable without taking over the window or being mixed
/// into the status. The view is read-only and selectable; nothing in the window
/// runs a command, reads or writes a file, or suggests which of the remaining
/// steps are safe: the window only reports what the caller already verified, and
/// the labelled request list is the reviewer's own wording, never a check this
/// app ran.
///
/// Exactly one window is shown per call, with OK first as the final acknowledgement
/// and Continue second, and the answer says which of the two was clicked: OK,
/// Escape and the window close are [`VerifiedOutcome::Done`], and only an explicit
/// Continue click is [`VerifiedOutcome::Continue`]. Nothing is shown, and the run
/// is reported as done, off the main thread.
///
/// This function sends nothing and writes nothing for either answer: the Continue
/// click only returns a signal for the caller to act on, and what the caller does
/// next - re-read and re-pin, ask for a follow-up in [`review_follow_up_for_file`],
/// and send only once that box is approved - is decided outside this window.
///
/// `declined_fix_notes` is the request list of the one task this window reports, and
/// nothing else: a caller that goes on to a later task in the same run passes that
/// later task's requests only, so a correction typed under an earlier task is never
/// listed here as if it applied to this task's change.
pub fn review_verified_outcome(
    target: &ChangeTarget<'_>,
    approved_change: &str,
    approved_task: &str,
    round: usize,
    declined_fix_notes: &[String],
) -> Option<VerifiedOutcome> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here, so the outcome is
    // visible even when the launching terminal is hidden.
    prepare_application(&app);

    let (message, detail) = verified_outcome_texts(target, round, declined_fix_notes);
    // What the second button does is stated in the body, below the verification,
    // so the status text still carries only the app's own check.
    let informative = format!("{detail}\n\n{CONTINUE_NOTE}");
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&informative));
    // Below the status, in the same read-only scrollable view used for diffs: the
    // approved task alone when nothing was asked to change, or the final change,
    // the task and the requested fixes each under its own line once a request was
    // made. All verbatim, unchanged and unclipped, so long text stays readable and
    // copyable without being mixed into the status text.
    let scroll_view = diff_view(
        &mtm,
        &outcome_view_texts(approved_change, approved_task, round, declined_fix_notes),
    );
    alert.setAccessoryView(Some(&scroll_view));

    // OK stays first, so it is the default button and the Escape target and the
    // decision behind this window is only acknowledged; Continue is added second
    // and needs an explicit click.
    let _ok: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("OK"));
    let _continue: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("Continue"));

    alert.layout();
    raise(&alert.window());

    // Only the explicit Continue click continues; OK, Return, Escape and the
    // window close all end the run.
    Some(verified_outcome_choice(
        alert.runModal() == NSAlertSecondButtonReturn,
    ))
}

/// The follow-up box for `target`, blocking the calling main thread.
///
/// The same editable send box as the instruction box - [`send_box`] - with its own
/// headline, send label and note, so the two accounts stay distinct while the
/// window's shape and its consent checks stay one piece of code.
///
/// Send next request with a non-blank follow-up returns [`FollowUp::Sent`] with
/// the typed text unchanged; Cancel, Escape or the window close returns
/// [`FollowUp::Cancelled`], so nothing is sent and the run ends with the earlier
/// saves intact. An empty or blank follow-up keeps this box open with the edits,
/// so no blank request goes out by accident.
fn follow_up_box(mtm: &MainThreadMarker, target: &ChangeTarget<'_>) -> FollowUp {
    let (message, informative) = follow_up_texts(target);
    match send_box(
        mtm,
        &message,
        &informative,
        "Send next request",
        "No follow-up sent",
        "Nothing was sent.",
        FOLLOW_UP_NOTE,
    ) {
        Some(follow_up) => FollowUp::Sent(follow_up),
        None => FollowUp::Cancelled,
    }
}

/// Ask for the next change to one named project file, blocking the calling main
/// thread, and return the reviewer's choice.
///
/// The window is the same shape as the fix box: Cancel first as the Escape
/// target, an editable box for the follow-up, and the send second. The body
/// says what Send next request carries - the typed follow-up and this file's
/// current contents - that the reply comes back as a new proposal needing its own
/// Approve, and that nothing is written until that proposal is approved, so the
/// reviewer sees what would be sent before choosing.
///
/// [`FollowUp::Sent`] comes only from an explicit send click with a non-blank
/// follow-up and is exactly what was typed. Cancel, Escape, the window close and
/// running off the main thread all return `None`, and cancelling the box is
/// [`FollowUp::Cancelled`]: the run ends with whatever it already saved intact.
///
/// Nothing is sent from this window: no request is made, no file is read or
/// written, and the returned follow-up is only a signal for the caller to send.
pub fn review_follow_up_for_file(target: &ChangeTarget<'_>) -> Option<FollowUp> {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here.
    prepare_application(&app);
    Some(follow_up_box(&mtm, target))
}

/// Show one native outcome window after a decision, blocking the calling main
/// thread.
///
/// Exactly one alert is shown per call: a headline stating the decision and the
/// file it is about, and a body stating what happened to the reviewed edit and,
/// when it did not land, why. There is no diff, no editor and no further choice
/// - the decision is final - and the single OK button only dismisses the window.
///
/// Off the main thread nothing is shown. Nothing here reads or writes a file; it
/// only reports what the caller already decided.
pub fn review_outcome(target: &ChangeTarget<'_>, message: &str, detail: &str) {
    // AppKit windows have to be built on the main thread; off it, show nothing.
    let mtm = match MainThreadMarker::new() {
        Some(mtm) => mtm,
        None => return,
    };
    let app = NSApplication::sharedApplication(mtm);
    // Same foreground setup as every other window here, so the outcome is
    // visible even when the launching terminal is hidden.
    prepare_application(&app);

    let (message, detail) = outcome_texts(target, message, detail);
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&message));
    alert.setInformativeText(&NSString::from_str(&detail));

    // One final acknowledgement: the decision behind this window is already made.
    let _ok: Retained<NSButton> = alert.addButtonWithTitle(&NSString::from_str("OK"));

    alert.layout();
    raise(&alert.window());
    alert.runModal();
}

/// A scrollable read-only text view showing `diff` unchanged, returned as the
/// scroll view for the alert's accessory. The view is not editable and no
/// substitution settings apply, so what is shown is exactly the diff text.
fn diff_view(mtm: &MainThreadMarker, diff: &str) -> Retained<NSScrollView> {
    read_only_view(mtm, diff)
}

/// A scrollable read-only text view showing `body` unchanged, returned as the
/// scroll view for an alert's accessory. The view is not editable and no
/// substitution settings apply, so what is shown is exactly the text.
///
/// The panel's frame stays `EDITOR_MIN`, which is what keeps the alert on the
/// screen, while the text document inside it grows to the whole of `body` up to
/// `PANEL_DOC_MAX`: the scroll view reaches only as far as its document view, so
/// a limit at the editor's own 320 points left every line below that height out
/// of reach however far the scrollbar was dragged. The extra lines are reached by
/// scrolling, and all of them are scrollable to.
fn read_only_view(mtm: &MainThreadMarker, body: &str) -> Retained<NSScrollView> {
    let text_view = NSTextView::new(*mtm);
    // Plain text only, and read-only: nothing typed or substituted here.
    text_view.setRichText(false);
    text_view.setEditable(false);
    text_view.setString(&NSString::from_str(body));
    text_view.setMinSize(EDITOR_MIN);
    // Not `EDITOR_MAX`: the document has to grow past the panel's own height or
    // the lines below it cannot be scrolled to.
    text_view.setMaxSize(PANEL_DOC_MAX);
    text_view.setVerticallyResizable(true);
    text_view.setHorizontallyResizable(false);
    text_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    text_view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), EDITOR_MIN));

    let scroll_view = NSScrollView::new(*mtm);
    scroll_view.setBorderType(NSBorderType::NoBorder);
    scroll_view.setHasVerticalScroller(true);
    scroll_view.setDocumentView(Some(&text_view));
    scroll_view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), EDITOR_MIN));
    scroll_view
}

/// Make the shared application an ordinary foreground app so its windows are
/// shown, activated and reachable by keyboard and accessibility.
fn prepare_application(app: &NSApplication) {
    // A Regular policy is what makes this process a real app rather than a
    // background agent whose windows stay unactivated.
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    // Finish the launch handshake so AppKit dispatches events normally.
    app.finishLaunching();
    // Ask this process to activate and bring its own windows forward. Only this
    // application is affected; the deprecated ignoring-other-apps option is not
    // used, so nothing about other apps changes.
    let _ = NSRunningApplication::currentApplication()
        .activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    // Plain activation as well, in case the request above is refused.
    app.activate();
}

/// Bring a window to the front as the key window, even if the activation request
/// for the process is still pending, so it is not left behind other windows.
fn raise(window: &NSWindow) {
    window.makeKeyAndOrderFront(None);
    // Orders the window front regardless of the app's active state, which is what
    // makes a direct terminal launch surface the dialog immediately.
    window.orderFrontRegardless();
}

/// Bring the alert's window to the front as the key window, and put keyboard
/// focus in the editor so typing lands where the user expects.
fn focus_editor(window: &NSWindow, text_view: &NSTextView) {
    raise(window);
    window.makeFirstResponder(Some(text_view));
}

/// A scrollable plain, editable multiline text view holding `task`, plus the
/// text view itself so the edited text can be read back.
fn editor(mtm: &MainThreadMarker, task: &str) -> (Retained<NSScrollView>, Retained<NSTextView>) {
    let text_view = NSTextView::new(*mtm);
    // Plain text only, and no automatic rewriting of what is typed.
    text_view.setRichText(false);
    text_view.setEditable(true);
    text_view.setAutomaticQuoteSubstitutionEnabled(false);
    text_view.setAutomaticDashSubstitutionEnabled(false);
    text_view.setAutomaticTextReplacementEnabled(false);
    text_view.setAutomaticSpellingCorrectionEnabled(false);
    text_view.setSmartInsertDeleteEnabled(false);
    text_view.setMinSize(EDITOR_MIN);
    text_view.setMaxSize(EDITOR_MAX);
    text_view.setVerticallyResizable(true);
    text_view.setHorizontallyResizable(false);
    text_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    text_view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), EDITOR_MIN));
    text_view.setString(&NSString::from_str(task));

    let scroll_view = NSScrollView::new(*mtm);
    scroll_view.setBorderType(NSBorderType::NoBorder);
    scroll_view.setHasVerticalScroller(true);
    scroll_view.setDocumentView(Some(&text_view));
    scroll_view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), EDITOR_MIN));
    (scroll_view, text_view)
}

/// The text view's current content, unchanged: every character the user typed.
fn task_text(text_view: &NSTextView) -> String {
    let string = text_view.string();
    // UTF-8 data rather than the C string view, so an embedded NUL is not lost.
    match string.dataUsingEncoding(NSUTF8StringEncoding) {
        Some(data) => String::from_utf8_lossy(&data.to_vec()).into_owned(),
        None => string.to_string(),
    }
}

/// Report that no fix note was sent, then let the user keep editing.
///
/// Same keep-editing alert as [`show_feedback`], but headed for the note box:
/// nothing was approved or refused here, so the task wording does not apply.
fn show_note_feedback(mtm: &MainThreadMarker, message: &str) {
    let alert = NSAlert::new(*mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str("No fix note sent"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str("Keep editing"));
    alert.layout();
    raise(&alert.window());
    alert.runModal();
}

/// Report why the task was not approved, then let the user keep editing.
fn show_feedback(mtm: &MainThreadMarker, message: &str) {
    let alert = NSAlert::new(*mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str("Task not approved"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str("Keep editing"));
    alert.layout();
    raise(&alert.window());
    alert.runModal();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_quoted_line_check_reports_every_pair_and_never_overclaims() {
        let checks = vec![
            (
                NamedQuote {
                    relative_path: "src/a.rs".to_string(),
                    line_number: 3,
                    original: Some("kept line".to_string()),
                    replacement: Some("kept line, fixed".to_string()),
                },
                QuotedLineStatus::StillMatches,
            ),
            (
                NamedQuote {
                    relative_path: "src/a.rs".to_string(),
                    line_number: 4,
                    original: Some("old text".to_string()),
                    replacement: None,
                },
                QuotedLineStatus::Mismatched {
                    current: "new text".to_string(),
                },
            ),
            (
                NamedQuote {
                    relative_path: "src/b.rs".to_string(),
                    line_number: 9,
                    original: Some("was here".to_string()),
                    replacement: None,
                },
                QuotedLineStatus::LineMissing,
            ),
            (
                NamedQuote {
                    relative_path: "big.rs".to_string(),
                    line_number: 1,
                    original: Some("over the cap".to_string()),
                    replacement: None,
                },
                QuotedLineStatus::NotRead,
            ),
            (
                NamedQuote {
                    relative_path: "src/c.rs".to_string(),
                    line_number: 2,
                    original: Some("never disclosed".to_string()),
                    replacement: None,
                },
                QuotedLineStatus::Undisclosed,
            ),
            (
                NamedQuote {
                    relative_path: "src/c.rs".to_string(),
                    line_number: 5,
                    original: None,
                    replacement: None,
                },
                QuotedLineStatus::NothingQuoted,
            ),
        ];
        let (headline, body) = quoted_line_check_texts(&checks);
        // The headline counts every pair by outcome.
        assert!(headline.contains("1 still equal the quote"), "{headline}");
        assert!(headline.contains("1 do not equal the quote"), "{headline}");
        assert!(headline.contains("1 not at the cited line"), "{headline}");
        // Undisclosed and nothing-quoted are unverified, never wrong quotes.
        assert!(headline.contains("3 unverified"), "{headline}");
        // The complete pair is listed as the change itself, original -> replacement.
        assert!(
            body.contains("src/a.rs:3: kept line -> kept line, fixed"),
            "{body}"
        );
        // A pair with no single replacement - a repeated citation, a partial
        // suggestion, or an inline reply - is stated as no complete change, never
        // shown as an arrow the reply never gave.
        assert!(
            body.contains("no complete, unambiguous change was given"),
            "{body}"
        );
        assert!(!body.contains("src/a.rs:4: old text ->"), "{body}");
        // Every pair is listed once with its location.
        assert!(body.contains("src/a.rs:3:"), "{body}");
        assert!(body.contains("src/a.rs:4:"), "{body}");
        assert!(body.contains("src/b.rs:9:"), "{body}");
        assert!(body.contains("big.rs:1:"), "{body}");
        assert!(body.contains("src/c.rs:2:"), "{body}");
        assert!(body.contains("src/c.rs:5:"), "{body}");
        // A mismatch names the current text but never claims the file changed:
        // an invented or wrong quote would read the same way.
        assert!(body.contains("does not equal the current line"), "{body}");
        assert!(body.contains("does not prove the file changed"), "{body}");
        assert!(!body.contains("changed since it was quoted"), "{body}");
        // An unreadable file is unverified, never a wrong quote.
        assert!(body.contains("unverified"), "{body}");
        // The window names the symlink case, so a refused link reads as unverified.
        assert!(body.contains("reached through a symlink"), "{body}");
        // A still-matching line is not proof the fix works, and nothing changed.
        assert!(
            body.contains("not proof the proposed change works"),
            "{body}"
        );
        assert!(body.contains("Nothing here was sent"), "{body}");
        assert!(body.contains("nothing was changed"), "{body}");
    }

    #[test]
    fn a_reminder_for_the_same_location_does_not_double_the_line() {
        // The reported failure: one exact fenced pair, then a bare task reminder naming
        // the same `path:line`. The reminder fenced nothing, so the window must show the
        // pair once with its change and count that line once - not list the location
        // twice, once matching and once with nothing attributed.
        let checks = vec![
            (
                NamedQuote {
                    relative_path: "docs/guide.md".to_string(),
                    line_number: 1,
                    original: Some("Shortcut one".to_string()),
                    replacement: Some("Shortcut one, expanded".to_string()),
                },
                QuotedLineStatus::StillMatches,
            ),
            (
                NamedQuote {
                    relative_path: "docs/guide.md".to_string(),
                    line_number: 1,
                    original: None,
                    replacement: None,
                },
                QuotedLineStatus::NothingQuoted,
            ),
        ];
        let (headline, body) = quoted_line_check_texts(&checks);
        // One line re-checked, one still matching: the reminder is not counted.
        assert!(
            headline.contains("Re-checked 1 quoted line(s)"),
            "{headline}"
        );
        assert!(headline.contains("1 still equal the quote"), "{headline}");
        assert!(headline.contains("0 unverified"), "{headline}");
        assert!(
            body.contains("docs/guide.md:1: Shortcut one -> Shortcut one, expanded"),
            "{body}"
        );
        assert_eq!(body.matches("docs/guide.md:1:").count(), 1, "{body}");
        // The reminder entry is not shown as a second, unverified pair either.
        assert!(
            !body.contains("no complete, unambiguous change was given"),
            "{body}"
        );

        // A nearby case: two entries for the same location that both fenced a pair stay
        // two lines of their own, because nothing here merges distinct citations of
        // different paths or lines.
        let distinct = vec![(
            NamedQuote {
                relative_path: "docs/guide.md".to_string(),
                line_number: 2,
                original: None,
                replacement: None,
            },
            QuotedLineStatus::NothingQuoted,
        )];
        let (headline_distinct, body_distinct) = quoted_line_check_texts(&distinct);
        assert!(
            headline_distinct.contains("Re-checked 1 quoted line(s)"),
            "{headline_distinct}"
        );
        assert!(
            body_distinct.contains("no complete, unambiguous change was given"),
            "{body_distinct}"
        );
    }

    #[test]
    fn the_failed_check_evidence_carries_locations_and_verdicts_and_no_current_text() {
        let pair = |line_number, status| {
            (
                NamedQuote {
                    relative_path: "src/a.rs".into(),
                    line_number,
                    original: Some("original".into()),
                    replacement: Some("replacement".into()),
                },
                status,
            )
        };
        let mut checks = vec![
            pair(1, QuotedLineStatus::StillMatches),
            pair(2, QuotedLineStatus::NotRead),
            pair(3, QuotedLineStatus::Undisclosed),
            pair(4, QuotedLineStatus::NothingQuoted),
        ];
        assert!(failed_quote_evidence(&checks).is_empty());
        checks.extend([
            pair(
                5,
                QuotedLineStatus::Mismatched {
                    current: "PRIVATE".into(),
                },
            ),
            pair(
                6,
                QuotedLineStatus::DisclosureDiffers {
                    current: "NEW PRIVATE".into(),
                },
            ),
            pair(7, QuotedLineStatus::LineMissing),
        ]);
        let evidence = failed_quote_evidence(&checks);
        assert_eq!(evidence.lines().count(), 3);
        assert!(
            evidence.contains("src/a.rs:5: the quoted original does not equal the current line")
        );
        assert!(evidence.contains("src/a.rs:6: the file has changed"));
        assert!(evidence.contains("src/a.rs:7: the current file holds no line"));
        assert!(!evidence.contains("PRIVATE"));
        assert!(QUOTED_REPORT_NOTE.contains(QUOTED_REPORT_BUTTON));
    }

    #[test]
    fn a_reply_that_named_no_quoted_line_is_not_reported_as_matching_hits() {
        // The reported failure: the search hits were passed in as if they were
        // quotes, so every hit "matched" even though the proposal quoted none.
        let (headline, body) = quoted_line_check_texts(&[]);
        assert!(
            headline.contains("named no quoted before-line"),
            "{headline}"
        );
        assert!(headline.contains("nothing was re-checked"), "{headline}");
        // The headline never counts a pair at all.
        assert!(!headline.contains("still equal"), "{headline}");
        // The body says the hits are not quotes and none is reported as matching.
        assert!(body.contains("not quotes the reply made"), "{body}");
        assert!(body.contains("none is reported as matching"), "{body}");
        assert!(body.contains("Nothing was read for this window"), "{body}");
        assert!(body.contains("nothing was changed"), "{body}");
    }

    #[test]
    fn search_texts_list_every_location_and_report_the_no_hits_case() {
        // The no-hits case: the headline and body say the phrase was not
        // found, and nothing was changed.
        let (headline, body) = search_texts("needle", &[]);
        assert_eq!(headline, "No matches for \"needle\" in the project");
        assert!(body.contains("not found"), "{body}");
        // The no-hits claim is scoped to the files actually searched: the
        // skipped directories and file classes must be named.
        assert!(body.contains("not searched"), "{body}");
        assert!(body.contains("skipped"), "{body}");
        assert!(body.contains("Nothing was changed"), "{body}");

        // The hit case: every match appears with its path and 1-based line,
        // and the body says what the lines are.
        let matches = vec![
            SearchMatch {
                relative_path: "src/lib.rs".to_string(),
                line_number: 2,
                line: "    let needle = HERE;".to_string(),
            },
            SearchMatch {
                relative_path: "README.md".to_string(),
                line_number: 1,
                line: "needle doc".to_string(),
            },
        ];
        let (headline, body) = search_texts("needle", &matches);
        assert_eq!(headline, "2 matches for \"needle\" in the project");
        assert!(
            body.contains("src/lib.rs:2:     let needle = HERE;"),
            "{body}"
        );
        assert!(body.contains("README.md:1: needle doc"), "{body}");
        assert!(body.contains("nothing was changed"), "{body}");
    }

    #[test]
    fn search_phrase_box_names_the_project_and_ends_before_searching_when_cancelled() {
        // The headline names the project once; the body describes the search by
        // its button, states it is offline and read-only, and says cancelling
        // ends the run before anything is searched.
        let (headline, body) = search_phrase_texts("some/project");
        assert_eq!(headline, "Search for a phrase in some/project.");
        assert!(body.contains("case-sensitive"), "{body}");
        assert!(body.contains("Nothing is written"), "{body}");
        assert!(body.contains("nothing leaves this machine"), "{body}");
        assert!(body.contains("before anything is searched"), "{body}");
        assert!(body.contains("nothing is changed"), "{body}");
    }

    #[test]
    fn file_change_note_names_the_file_and_says_approving_writes_now() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = file_change_texts(&target);
        assert_eq!(message, "Approve writes this change to notes.txt now.");
        assert!(
            informative.contains("as soon as you click"),
            "{informative}"
        );
        assert!(
            informative.contains("no further confirmation"),
            "{informative}"
        );
        assert!(informative.contains("refused"), "{informative}");
        assert!(informative.contains("Cancel"), "{informative}");
    }

    #[test]
    fn the_long_path_is_shown_once_across_the_window() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = file_change_texts(&target);
        // The path is not repeated in the headline, so the buttons stay near the
        // top of the window even for a deeply nested project.
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{informative}"
        );
    }

    #[test]
    fn the_typed_fix_note_is_returned_unchanged_and_a_blank_one_is_refused() {
        // Spaces, a tab, a blank line and the trailing newline all survive.
        let typed = "  keep the loop  \t\n\nsecond line\n";
        assert_eq!(
            fix_note_from_typed(typed),
            Some(typed.to_string()),
            "{typed:?}"
        );
        // Empty and whitespace-only notes are refused, so the box stays open.
        assert_eq!(fix_note_from_typed(""), None);
        assert_eq!(fix_note_from_typed("   \n\t "), None);
    }

    #[test]
    fn the_fix_path_reads_and_writes_no_file() {
        let dir = tempfile::tempdir().expect("temp dir");
        // A path that does not exist: if the fix path touched it, this would fail.
        let resolved = dir.path().join("notes.txt");
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: &resolved,
        };

        let (message, informative) = fix_box_texts(&target);
        let note = fix_note_from_typed("tighten the retry note\n").expect("a real note");

        assert!(message.contains("notes.txt"), "{message}");
        assert_eq!(note, "tighten the retry note\n", "{note:?}");
        assert!(informative.contains("Send fix"), "{informative}");
        // Nothing was created, and the named file is still absent.
        assert!(!resolved.exists(), "{} appeared", resolved.display());
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read temp dir")
            .collect();
        assert!(entries.is_empty(), "{} entries", entries.len());
    }

    #[test]
    fn the_fix_box_instructions_match_the_buttons_and_the_cancelling() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = fix_box_texts(&target);
        // The button the user sees is "Send fix", so the body names that.
        assert!(message.contains("notes.txt"), "{message}");
        assert!(informative.contains("Send fix"), "{informative}");
        assert!(informative.contains("keeps this box open"), "{informative}");
        // Cancelling the box ends the review, it does not return to the diff.
        assert!(informative.contains("ends this review"), "{informative}");
        assert!(
            !informative.contains("returns to the diff"),
            "{informative}"
        );
        // No write is promised from the note box itself.
        assert!(!informative.contains("writes this change"), "{informative}");
    }

    #[test]
    fn a_blank_note_only_ends_editing_and_keeps_the_edits() {
        // The refusal path is decided without a window, and keeps the typed text
        // so the reviewer can go on editing the same note.
        let typed = "   \n";
        assert_eq!(fix_note_from_typed(typed), None);
        assert_eq!(typed.to_string(), "   \n", "{typed:?}");
        // The task wording belongs to [`review_draft`], not to the note box, which
        // approves nothing, so the note refusal message must not claim a task.
        let refusal = format!("Nothing was sent.\n\n{FIX_BOX_NOTE}\n\nYour edits were kept.");
        assert!(refusal.contains("Nothing was sent"), "{refusal}");
        assert!(!refusal.contains("Task not approved"), "{refusal}");
    }

    #[test]
    fn the_fix_box_says_what_send_fix_sends_to_the_model() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = fix_box_texts(&target);
        // The reviewer has to know where the note goes before pressing the button.
        assert!(message.contains("notes.txt"), "{message}");
        assert!(
            informative.contains("sends this note, your original request, this file's reviewed contents and the proposal on screen"),
            "{informative}"
        );
        // When it goes: only on Send fix, and only as a proposal back in the box.
        assert!(informative.contains("new proposal"), "{informative}");
        // What still needs approval: the file is written only after approving.
        assert!(informative.contains("until you approve"), "{informative}");
        // How to cancel.
        assert!(informative.contains("Cancel or Escape"), "{informative}");
    }

    #[test]
    fn the_fix_texts_stay_short_and_never_contradict_the_send() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = fix_box_texts(&target);
        // The headline still names the file being fixed.
        assert!(message.contains("notes.txt"), "{message}");
        let diff_informative = format!("{}\n\n{}", file_change_texts(&target).1, FIX_DIFF_NOTE);

        // Both windows stay readable: a body of a few sentences, not a paragraph
        // that repeats itself and pushes the buttons off screen.
        assert!(informative.chars().count() <= 300, "{informative}");
        assert!(FIX_BOX_NOTE.chars().count() <= 220, "{FIX_BOX_NOTE}");
        assert!(FIX_DIFF_NOTE.chars().count() <= 220, "{FIX_DIFF_NOTE}");
        assert!(
            diff_informative.chars().count() <= 500,
            "{diff_informative}"
        );
        // The reviewed contents are named in all three accounts, so what is sent
        // is visible in the diff window, the note box and a refused send alike.
        assert!(informative.contains("reviewed contents"), "{informative}");
        assert!(FIX_BOX_NOTE.contains("reviewed contents"), "{FIX_BOX_NOTE}");
        assert!(
            FIX_DIFF_NOTE.contains("reviewed contents"),
            "{FIX_DIFF_NOTE}"
        );

        // "This window sends nothing" beside "Send fix sends your note" is what
        // made the old text unreadable, so no window claims both.
        assert!(
            !FIX_BOX_NOTE.contains("sends nothing")
                && !informative.contains("sends nothing")
                && !FIX_DIFF_NOTE.contains("sends nothing"),
            "{FIX_BOX_NOTE}"
        );
        // Each window states the send once, in one sentence, and never twice.
        for text in [&informative, FIX_BOX_NOTE, FIX_DIFF_NOTE] {
            assert_eq!(text.matches("sends").count(), 1, "{text}");
        }
        // The diff window and the note box give the same account of the send.
        assert!(
            FIX_DIFF_NOTE.contains("Nothing is written until you approve"),
            "{FIX_DIFF_NOTE}"
        );
        assert!(
            FIX_BOX_NOTE.contains("Nothing is written until you approve"),
            "{FIX_BOX_NOTE}"
        );
        assert!(
            informative.contains("Nothing is written until you approve"),
            "{informative}"
        );
        // The note box body names no resolved path, so it stays short even for a
        // deeply nested project.
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{informative}"
        );
    }

    #[test]
    fn a_blank_direction_and_the_cancel_path_both_answer_none_without_touching_disk() {
        let dir = tempfile::tempdir().expect("temp dir");
        // Nothing in this path is allowed to create a file, so a path that stays
        // absent proves the disk was not touched.
        let direction_file = dir.path().join("direction.json");

        // Cancel, Escape and the window close: not the Save button, so nothing is
        // accepted no matter what is in the editor.
        assert_eq!(
            direction_outcome(false, "port all of Pi-Max to Rust"),
            None,
            "cancel accepted a direction"
        );

        // A blank attempt is refused, and the typed text survives it so the user
        // goes on editing the same direction rather than losing it.
        let typed = "   \n";
        assert_eq!(
            direction_outcome(true, typed),
            None,
            "a blank save was accepted"
        );
        assert_eq!(typed, "   \n", "{typed:?}");

        // A real direction comes back verbatim: spaces, tabs, blank lines and the
        // trailing newline all survive the read-back.
        let real = "  port all of Pi-Max to Rust\t\n\ndone when the tests pass\n";
        assert_eq!(
            direction_outcome(true, real),
            Some(real.to_string()),
            "{real:?}"
        );

        // Neither answer created anything, and the named file is still absent.
        assert!(
            !direction_file.exists(),
            "{} appeared",
            direction_file.display()
        );
        let entries: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read temp dir")
            .collect();
        assert!(entries.is_empty(), "{} entries", entries.len());
    }

    #[test]
    fn the_direction_window_wording_matches_its_buttons_and_claims_no_write() {
        let (message, informative) = direction_texts();
        // The headline names what is being set and stays short enough to read.
        assert_eq!(message, "Set this project's direction.");
        assert!(message.chars().count() <= 60, "{message}");
        // The buttons the user sees are "Save" and "Cancel", so the body names them.
        assert!(informative.contains("Save"), "{informative}");
        assert!(informative.contains("Cancel or Escape"), "{informative}");
        // A blank direction is refused rather than accepted silently.
        assert!(informative.contains("keeps this box open"), "{informative}");
        // What happens is only described by Save, and nothing is claimed to have
        // landed from this window alone.
        assert!(
            informative.contains("Nothing is written until you click Save"),
            "{informative}"
        );
        assert!(informative.contains("accepts nothing"), "{informative}");
        // No resolved path and no task wording: this box edits no file.
        assert!(!informative.contains("notes.txt"), "{informative}");
        assert!(!informative.contains("Task not approved"), "{informative}");
        // The body stays short enough to read under the editor.
        assert!(informative.chars().count() <= 300, "{informative}");
        assert!(DIRECTION_NOTE.chars().count() <= 220, "{DIRECTION_NOTE}");
    }

    #[test]
    fn the_file_bound_direction_window_offers_save_ask_for_an_edit_and_cancel() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = direction_file_texts(&target);
        // The headline still names the file and stays short enough to read.
        assert_eq!(message, "Set this project's direction for notes.txt.");
        assert!(message.chars().count() <= 60, "{message}");
        // The resolved path is named once, in the body, so a nested path still
        // tells two identically named files apart.
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{informative}"
        );
        // Both buttons are named and what each leads to is stated before the click.
        assert!(
            informative.contains("Save keeps the text you typed as this project's direction"),
            "{informative}"
        );
        assert!(
            informative.contains("Ask for an edit saves no direction"),
            "{informative}"
        );
        // The Ask path opens a fresh box where the instruction is typed and sent,
        // so the body says so instead of claiming this window's text is the request.
        assert!(informative.contains("opens a fresh box"), "{informative}");
        assert!(informative.contains("send it explicitly"), "{informative}");
        // One account of the send: only Save is described with "sends", so the
        // two buttons cannot contradict each other.
        assert_eq!(informative.matches("sends").count(), 1, "{informative}");
        // Both replies are proposals only, and nothing is written until approved.
        assert!(
            informative.contains("Both replies come back as a proposal only"),
            "{informative}"
        );
        assert!(
            informative.contains("nothing is written until you approve"),
            "{informative}"
        );
        // A blank attempt keeps the box open, and cancelling accepts nothing.
        assert!(informative.contains("keeps this box open"), "{informative}");
        assert!(
            informative.contains("Cancel or Escape accepts nothing"),
            "{informative}"
        );
        // No write is promised from the window itself.
        assert!(!informative.contains("writes this change"), "{informative}");
        // The fresh box says what is actually sent, and that no direction is.
        let (box_message, box_informative) = instruction_box_texts(&target);
        assert!(box_message.contains("notes.txt"), "{box_message}");
        assert!(
            box_informative.contains("neither a saved nor an unsaved project direction is sent"),
            "{box_informative}"
        );
        assert!(
            box_informative.contains("Nothing is written until you approve"),
            "{box_informative}"
        );

        // The decision is checkable without a window: Cancel accepts nothing,
        // and a blank Save is refused.
        assert_eq!(direction_choice(DirectionButton::Cancel, "anything"), None);
        assert_eq!(direction_choice(DirectionButton::Save, ""), None);
        assert_eq!(direction_choice(DirectionButton::Save, "   \n\t "), None);

        // A real direction comes back verbatim under its own button.
        let typed = "  rewrite the loop with an early return\t\n\nkeep the tests passing\n";
        assert_eq!(
            direction_choice(DirectionButton::Save, typed),
            Some(DirectionChoice::Saved(typed.to_string())),
            "{typed:?}"
        );

        // The Ask for an edit click carries no text at all, whatever is in the
        // editor, so the seeded direction cannot travel on as an instruction.
        assert_eq!(
            direction_choice(DirectionButton::AskForEdit, typed),
            Some(DirectionChoice::AskForEdit)
        );
        assert_eq!(
            direction_choice(DirectionButton::AskForEdit, ""),
            Some(DirectionChoice::AskForEdit)
        );
        assert_ne!(
            direction_choice(DirectionButton::Save, typed),
            direction_choice(DirectionButton::AskForEdit, typed)
        );
    }

    #[test]
    fn the_ask_for_an_edit_box_carries_no_direction_text_and_names_its_send() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // The direction window's seeded text is never the request: the Ask choice
        // carries nothing, so a saved direction cannot reach the model from there.
        let saved = "  port all of Pi-Max to Rust\n";
        assert_eq!(
            direction_choice(DirectionButton::AskForEdit, saved),
            Some(DirectionChoice::AskForEdit)
        );
        assert!(!matches!(
            direction_choice(DirectionButton::AskForEdit, saved),
            Some(DirectionChoice::Saved(_))
        ));

        let (message, informative) = instruction_box_texts(&target);
        // The file is named, and the headline stays short enough to read.
        assert_eq!(message, "Ask for an edit of notes.txt.");
        assert!(message.chars().count() <= 60, "{message}");
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        // Exactly what goes to the model, stated once, by the button that sends it.
        assert!(
            informative.contains(
                "Send sends the instruction you type here and this file's current contents"
            ),
            "{informative}"
        );
        assert_eq!(informative.matches("sends").count(), 1, "{informative}");
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{informative}"
        );
        // What is *not* sent: the box starts empty, so neither a saved nor an
        // unsaved project direction is part of the request.
        assert!(informative.contains("starts empty"), "{informative}");
        assert!(
            informative.contains("neither a saved nor an unsaved project direction is sent"),
            "{informative}"
        );
        // The send is explicit and still needs its own approval: a proposal only.
        assert!(
            informative.contains("needing its own Approve"),
            "{informative}"
        );
        assert!(
            informative.contains("Nothing is written until you approve"),
            "{informative}"
        );
        assert!(!informative.contains("writes this change"), "{informative}");
        // A blank instruction is refused rather than sent as a request.
        assert!(informative.contains("keeps this box open"), "{informative}");
        assert_eq!(fix_note_from_typed(""), None);
        assert_eq!(fix_note_from_typed("   \n\t "), None);
        // Cancelling sends nothing and ends the run.
        assert!(
            informative.contains("Cancel or Escape accepts nothing"),
            "{informative}"
        );
        // Brief enough to read under the editor, as the other boxes are.
        assert!(
            INSTRUCTION_BOX_NOTE.chars().count() <= 320,
            "{INSTRUCTION_BOX_NOTE}"
        );
        // Longer than the follow-up box's cap because this one has to say what is
        // *not* sent as well: still two short paragraphs, not a wall of text.
        assert!(informative.chars().count() <= 500, "{informative}");
        // The fresh instruction box is not the direction window: the two accounts
        // stay distinct, so a direction prefill cannot be read as an instruction.
        assert_ne!(
            instruction_box_texts(&target),
            direction_file_texts(&target)
        );

        // The fresh instruction is not the saved direction: only what the box is
        // given is sent, verbatim.
        let typed = "  make the fox blue\t\n\nsecond line\n";
        assert_eq!(fix_note_from_typed(typed), Some(typed.to_string()));
        assert_ne!(typed, saved, "{typed:?}");
    }

    #[test]
    fn a_changed_file_while_deciding_stops_before_sending() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // The file moved while the direction was being typed, after the direction
        // was saved: the run must say so, keep the outside edit, and never pair a
        // saved direction with an unqualified "nothing was written".
        let check = StaleWhileDeciding {
            target: &target,
            file_changed: true,
            direction_saved: true,
        };
        let (headline, detail) = stale_direction_texts(&check).expect("a changed file is reported");
        assert_eq!(headline, "Stopped before sending");
        assert!(
            detail.contains("/tmp/demo/project/notes.txt changed"),
            "{detail}"
        );
        assert!(detail.contains("nothing was sent to the model"), "{detail}");
        // The outside edit is kept, not rolled back, and the typed direction did land.
        assert!(detail.contains("keeps the bytes it holds now"), "{detail}");
        assert!(
            detail.contains("Your typed direction was saved."),
            "{detail}"
        );
        // "Nothing was written" beside "your typed direction was saved" is the
        // contradiction to avoid: the write claim must be scoped to the file.
        assert!(detail.contains("nothing was written to it"), "{detail}");
        assert!(!detail.contains("nothing was written."), "{detail}");
        // Nothing about the saved direction moving is claimed when it did not move.
        assert!(!detail.contains("direction changed"), "{detail}");
        assert_eq!(detail.matches("notes.txt").count(), 1, "{detail}");
        assert!(detail.chars().count() <= 260, "{detail}");
    }

    #[test]
    fn a_refused_save_is_not_reported_as_a_changed_direction() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // The save was refused (a read-only store, Permission denied) and nothing
        // was saved: the window must say the direction was not saved, not invent a
        // "saved direction changed" claim - the caller's reason states the cause.
        let check = StaleWhileDeciding {
            target: &target,
            file_changed: false,
            direction_saved: false,
        };
        let (headline, detail) = stale_direction_texts(&check).expect("a refused save is reported");
        assert_eq!(headline, "Stopped before sending");
        assert!(
            detail.contains("Your typed direction was not saved."),
            "{detail}"
        );
        assert!(detail.contains("Nothing was sent to the model"), "{detail}");
        // Nothing was written either - no direction, no file - so the unqualified
        // claim is accurate here.
        assert!(detail.contains("nothing was written"), "{detail}");
        // The file is not accused of changing, and no change of the saved direction
        // is claimed when the window never observed one.
        assert!(!detail.contains("notes.txt changed"), "{detail}");
        assert!(!detail.contains("direction changed"), "{detail}");
        assert!(detail.chars().count() <= 260, "{detail}");
    }

    #[test]
    fn a_moved_file_and_a_refused_save_are_reported_once_and_an_unchanged_run_is_not_reported() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let moved = StaleWhileDeciding {
            target: &target,
            file_changed: true,
            direction_saved: false,
        };
        let (headline, detail) = stale_direction_texts(&moved).expect("a moved file is reported");
        assert_eq!(headline, "Stopped before sending");
        // One account of what happened, and the save outcome stated plainly.
        assert!(
            detail.contains("/tmp/demo/project/notes.txt changed"),
            "{detail}"
        );
        assert!(
            detail.contains("Your typed direction was not saved."),
            "{detail}"
        );
        // One sentence carries the change, so there is no second "changed" clause.
        assert_eq!(detail.matches("changed").count(), 1, "{detail}");
        assert!(detail.chars().count() <= 300, "{detail}");

        // Nothing stopped - the file held its bytes and the direction was saved:
        // no window, and no claim of a change that did not happen.
        let steady = StaleWhileDeciding {
            target: &target,
            file_changed: false,
            direction_saved: true,
        };
        assert_eq!(stale_direction_texts(&steady), None);
    }

    #[test]
    fn a_run_that_sent_nothing_is_not_credited_with_a_discovery_turn() {
        // The Ask for an edit path ran no discovery turn, so nothing was sent: the
        // account must not name a request that never went out.
        let none = sent_before_note(None);
        assert!(
            none.contains("Nothing has been sent to the model by this run"),
            "{none}"
        );
        assert!(!none.contains("discovery"), "{none}");
        assert!(!none.contains("characters"), "{none}");
        assert!(none.chars().count() <= 80, "{none}");

        // The nearby case, the Save path: the caller's own account is carried as it
        // stands, with one separating space and no second claim added.
        let sent = sent_before_note(Some(
            "The discovery turn already done sent this file's 42 characters as its reviewed excerpt.",
        ));
        assert_eq!(
            sent,
            " The discovery turn already done sent this file's 42 characters as its \
             reviewed excerpt."
        );
        // One account of the send, not a second claim beside it.
        assert_eq!(sent.matches("sent").count(), 1, "{sent}");
    }

    #[test]
    fn the_three_outcomes_tell_saved_declined_and_blocked_apart() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // The exact message and detail each branch of the fix example passes.
        let saved = outcome_texts(
            &target,
            "Saved and verified",
            "The change to /tmp/demo/project/notes.txt was written, and the re-read equals the approved proposal.",
        );
        let declined = outcome_texts(
            &target,
            "Declined",
            "Cancel or Escape accepted nothing: nothing was written, and the file still holds its reviewed bytes.",
        );
        let blocked = outcome_texts(
            &target,
            "Blocked",
            "The write to /tmp/demo/project/notes.txt was refused: workspace file changed since the preview. Nothing was written by this run.",
        );

        // Saved and verified: the decision and the file in the headline, the
        // write and the matching readback in the body.
        assert_eq!(saved.0, "Saved and verified: notes.txt");
        assert!(saved.1.contains("was written"), "{saved:?}");
        assert!(
            saved.1.contains("re-read equals the approved proposal"),
            "{saved:?}"
        );
        // Declined: nothing accepted, nothing written, no save claimed.
        assert_eq!(declined.0, "Declined: notes.txt");
        assert!(declined.1.contains("nothing was written"), "{declined:?}");
        assert!(!declined.1.contains("verified"), "{declined:?}");
        // Blocked: the reason is stated, and no write is claimed.
        assert_eq!(blocked.0, "Blocked: notes.txt");
        assert!(blocked.1.contains("refused"), "{blocked:?}");
        assert!(blocked.1.contains("Nothing was written"), "{blocked:?}");

        // The three headlines never mix outcomes, so the window cannot say a
        // change was both saved and declined or blocked.
        assert_ne!(saved.0, declined.0);
        assert_ne!(saved.0, blocked.0);
        assert_ne!(declined.0, blocked.0);
        // Each outcome is one sentence of decision plus one body, kept short
        // enough to read at a glance.
        for text in [&saved, &declined, &blocked] {
            assert!(text.0.chars().count() <= 60, "{text:?}");
            assert!(text.1.chars().count() <= 220, "{text:?}");
        }
    }

    #[test]
    fn an_unverified_write_is_told_apart_from_a_refused_one() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // The re-read after an approved write could not be done: the write may have
        // happened, so neither a save nor a refusal may be claimed.
        let unverified = outcome_texts(
            &target,
            "Unverified",
            "The write to /tmp/demo/project/notes.txt was approved but cannot be confirmed: could not re-read workspace file: no such file. Nothing else was written by this run.",
        );
        // A refused write: the reason is known and nothing landed.
        let refused = outcome_texts(
            &target,
            "Blocked",
            "The write to /tmp/demo/project/notes.txt was refused: workspace file changed since the preview. Nothing was written by this run.",
        );
        // A refused write whose confirming re-read then failed keeps both accounts.
        let refused_unread = outcome_texts(
            &target,
            "Blocked",
            "The write to /tmp/demo/project/notes.txt was refused: workspace file changed since the preview. Nothing was written by this run. However, could not re-read workspace file: permission denied",
        );

        // Unverified states the read error and claims no write and no refusal.
        assert_eq!(unverified.0, "Unverified: notes.txt");
        assert!(
            unverified.1.contains("cannot be confirmed"),
            "{unverified:?}"
        );
        assert!(unverified.1.contains("no such file"), "{unverified:?}");
        assert!(!unverified.1.contains("refused"), "{unverified:?}");
        assert!(!unverified.1.contains("was written, and"), "{unverified:?}");
        // Refusal and unverified never mix: the same window cannot say both.
        assert_ne!(unverified.0, refused.0);
        assert_ne!(unverified.0, refused_unread.0);
        // The refused account stays about the refusal, with nothing written.
        assert!(refused.1.contains("refused"), "{refused:?}");
        assert!(refused.1.contains("Nothing was written"), "{refused:?}");
        assert!(!refused.1.contains("cannot be confirmed"), "{refused:?}");
        // The failed re-read on the way out is added to the refusal, not dropped.
        assert_eq!(refused_unread.0, "Blocked: notes.txt");
        assert!(refused_unread.1.contains("refused"), "{refused_unread:?}");
        assert!(
            refused_unread.1.contains("permission denied"),
            "{refused_unread:?}"
        );
        // Headlines stay a decision plus the file, short enough to read at a glance.
        for text in [&unverified, &refused, &refused_unread] {
            assert!(text.0.chars().count() <= 60, "{text:?}");
        }
    }

    #[test]
    fn the_verified_outcome_is_brief_and_claims_only_what_matched() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // Round 1 approved as proposed, with no request for a fix: the status
        // points only to the approved task shown below, as before.
        let (message, detail) = verified_outcome_texts(&target, 1, &[]);
        // The scope is stated in the headline itself, so it is clear at a glance
        // that only the file write is verified and the task as a whole is not.
        assert_eq!(message, "Saved and verified: only the file write (round 1)");
        assert!(message.chars().count() <= 60, "{message}");
        // The resolved path stays in the body only, so the headline stays short.
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        // What matched: the re-read equals the approved proposal, and the
        // resolved path says which file matched, named exactly once.
        assert!(
            detail.contains("re-read of /tmp/demo/project/notes.txt matched the approved proposal"),
            "{detail}"
        );
        assert_eq!(
            detail.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{detail}"
        );
        // Whether tests or commands ran: none did, stated once and plainly.
        assert!(detail.contains("No test or command was run"), "{detail}");
        assert_eq!(
            detail.matches("No test or command was run").count(),
            1,
            "{detail}"
        );
        // The reviewer can recover the exact approved task from the window: the
        // body points once to the view shown below the status, and names nothing
        // else - no final change and no requested fixes that were never asked for.
        assert!(
            detail.contains("The approved task, including your edits, is shown below unchanged"),
            "{detail}"
        );
        assert!(!detail.contains("your requested fixes"), "{detail}");
        assert!(!detail.contains("final change"), "{detail}");
        // The approved task's own steps are not assumed either way: a task may
        // have none, so neither leftover work nor a finished task is claimed,
        // and nothing suggests which commands are safe.
        assert!(!detail.contains("other steps"), "{detail}");
        assert!(!detail.contains("remain to be done"), "{detail}");
        assert!(
            !detail.contains("task is complete")
                && !detail.contains("task is done")
                && !detail.contains("task completed")
                && !detail.contains("all steps")
                && !detail.contains("safe"),
            "{detail}"
        );
        // The status text carries none of the task itself: the approved task is
        // shown verbatim in its own read-only view, so status and task text
        // cannot be read as one another.
        let task = "  fix the loop\t\n\nthen re-run the suite\n";
        assert!(!detail.contains(task.trim_end()), "{detail}");
        // Brief: the previous body spent over 400 characters to say what one
        // sentence says here, and the match and the save are each stated once.
        // The cap grew by one sentence because the body now also points to the
        // final change shown below, not only to the task text.
        assert!(detail.chars().count() <= 250, "{detail}");
        assert_eq!(detail.matches("saved").count(), 1, "{detail}");
        assert_eq!(detail.matches("approved proposal").count(), 1, "{detail}");

        // A deeply nested path lengthens the body but not the account: the same
        // three sentences, still in the range the other outcome bodies keep to.
        let nested = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/2024/notes/approved/notes.txt"),
        };
        let (_, nested_detail) = verified_outcome_texts(&nested, 1, &[]);
        assert!(nested_detail.chars().count() <= 280, "{nested_detail}");
        assert!(
            nested_detail.contains("matched the approved proposal"),
            "{nested_detail}"
        );
    }

    #[test]
    fn the_verified_outcome_status_names_the_round_and_carries_no_reviewer_text() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // Round 3 after two Request fix rounds: the headline names which round
        // was approved, so a round number alone cannot be mistaken for another.
        let notes = ["tighten the retry note".to_string()];
        let (message, detail) = verified_outcome_texts(&target, 3, &notes);
        assert!(message.contains("round 3"), "{message}");
        assert!(detail.contains("round 3"), "{detail}");
        // Refusal wording never appears in this outcome: the requests were made
        // by the reviewer and kept, not refused by the app.
        assert!(!detail.contains("declined"), "{detail}");
        assert!(!detail.contains("Declined"), "{detail}");
        // The verification message is app wording only. It takes no reviewer
        // input, so nothing a reviewer typed can appear in it - not a task, not a
        // diff, and not a requested fix - however long it was.
        assert!(!detail.contains("tests passed"), "{detail}");
        assert!(!detail.contains("the owl"), "{detail}");
        assert!(!message.contains("the owl"), "{message}");
        // Whether tests or commands ran: none did, stated once and plainly, and
        // never qualified by a reviewer's note that claims otherwise.
        assert!(detail.contains("No test or command was run"), "{detail}");
        assert_eq!(
            detail.matches("No test or command was run").count(),
            1,
            "{detail}"
        );
        // The reviewer's requests are still accounted for once, below the status,
        // as their own wording rather than as a check this app ran.
        assert!(detail.contains("your requested fixes"), "{detail}");
        // The status is one short account of the app's own check: whatever the
        // reviewer typed, the verification text it shows is the same length.
        assert!(detail.chars().count() <= 250, "{detail}");
    }

    #[test]
    fn the_first_round_outcome_shows_only_the_approved_task_verbatim() {
        // Approving the first proposal without asking for any fix: the view is the
        // exact approved task alone, as in the last commit, so the reviewer can
        // select and copy just that text. No diff, no headings in front of it and
        // no hint that a fix was ever requested.
        let change = "--- a/notes.txt\n+++ b/notes.txt\n@@ -1 +1 @@\n-owl\n+green owl\n";
        let task = "  make the owl green\n\nkeep the owl GREEN \u{1F989}\n";
        let text = outcome_view_texts(change, task, 1, &[]);
        // Verbatim and nothing else: the task is the whole view, leading whitespace
        // and the ending included, with no added character around it.
        assert_eq!(text, task, "{text}");
        assert_eq!(text.chars().count(), task.chars().count(), "{text}");
        assert!(!text.contains(change), "{text}");
        assert!(!text.contains("final change"), "{text}");
        assert!(!text.contains("The approved task"), "{text}");
        assert!(!text.contains("requested fixes"), "{text}");
        assert!(!text.contains('1'), "{text}");

        // The status for that same run points to only the task, never to fixes.
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, detail) = verified_outcome_texts(&target, 1, &[]);
        assert!(
            detail.contains("The approved task, including your edits, is shown below"),
            "{detail}"
        );
        assert!(!detail.contains("requested fixes"), "{detail}");
        assert!(!detail.contains("final change"), "{detail}");
        // The scope and the no-test wording are unchanged for this case.
        assert_eq!(
            message, "Saved and verified: only the file write (round 1)",
            "{message}"
        );
        assert!(detail.contains("No test or command was run"), "{detail}");
        assert!(!detail.contains(task.trim_end()), "{detail}");
    }

    #[test]
    fn the_outcome_view_shows_the_final_change_before_the_task_verbatim() {
        // The final change approved in the round is the reviewer's record of
        // what was actually approved after corrections, shown first and distinct
        // from the original task text below it, both verbatim.
        let change = "--- a/notes.txt\n+++ b/notes.txt\n@@ -1 +1 @@\n-owl\n+green owl\n";
        let task = "make the owl green";
        let notes = ["tighten the retry note".to_string()];
        let text = outcome_view_texts(change, task, 3, &notes);
        assert!(
            text.contains(&format!(
                "The final change you approved in round 3, written verbatim:\n{change}"
            )),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "The approved task you reviewed and edited:\n{task}"
            )),
            "{text}"
        );
        let change_at = text.find(change).expect("change");
        let task_at = text.find(task).expect("task");
        assert!(change_at < task_at, "{text}");
        assert_eq!(text.matches(change).count(), 1, "{text}");
        assert_eq!(text.matches(task).count(), 1, "{text}");
        // The requested fix is listed after both, numbered from the first request.
        assert!(text.contains("1. tighten the retry note"), "{text}");
    }

    #[test]
    fn every_requested_fix_is_shown_in_full_in_order_with_its_line_breaks() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        // A multi-line request and a long second one whose crucial instruction
        // sits at the very end, after a long paragraph.
        let first = "tighten the retry note\n\nthe fox should be blue\n";
        let last = "Please rewrite the loop so it stops after three tries, keep every \
                    existing comment, and keep the owl GREEN 🦉";
        let notes = [first.to_string(), last.to_string()];
        let change = "--- a/notes.txt\n+++ b/notes.txt\n@@ -1 +1 @@\n-owl\n+green owl\n";
        let task = "make the owl green";
        let text = outcome_view_texts(change, task, 3, &notes);

        // Each note is complete and unchanged: the numbering, the blank line,
        // the trailing newline and the ending all survive verbatim.
        assert!(text.contains(&format!("1. {first}")), "{text}");
        assert!(text.contains(&format!("2. {last}")), "{text}");
        assert!(text.contains("keep the owl GREEN 🦉"), "{text}");
        assert!(text.contains("\n\nthe fox should be blue\n"), "{text}");
        // Nothing is cut, so no excerpt mark stands in for the rest of a note.
        assert!(!text.contains('…'), "{text}");
        // Order is checkable, not just presence: the first request appears
        // before the second.
        let first_at = text.find(first).expect("first request");
        let last_at = text.find(last).expect("second request");
        assert!(first_at < last_at, "{text}");
        // The requests come after the change and the task, so the final change
        // stays distinct from the original task and from the requests.
        assert!(
            text.starts_with("The final change you approved in round 3"),
            "{text}"
        );
        assert!(first_at > text.find(task).expect("task"), "{text}");
        // The list is the reviewer's own wording, never a check this app ran, so
        // a note claiming "tests passed" cannot read as the app's verification.
        assert!(
            text.contains(
                "Your requested fixes, in the order you gave them (your wording, not a check \
                 this app ran):"
            ),
            "{text}"
        );
        let passing = ["tests passed".to_string()];
        let noted = outcome_view_texts(change, task, 3, &passing);
        assert!(noted.contains("1. tests passed"), "{noted}");
        assert!(noted.contains("not a check this app ran"), "{noted}");

        // A very long note is shown whole, not clipped, and the verification
        // message still carries none of it.
        let long = format!("{}keep the owl GREEN 🦉", "long paragraph. ".repeat(30));
        let whole = outcome_view_texts(change, task, 3, std::slice::from_ref(&long));
        assert!(whole.contains(&long), "{whole}");
        assert!(!whole.contains('…'), "{whole}");
        let (message, detail) = verified_outcome_texts(&target, 3, &notes);
        assert!(!detail.contains("keep the owl"), "{detail}");
        assert!(!message.contains("keep the owl"), "{message}");
        assert!(detail.contains("No test or command was run"), "{detail}");
    }

    #[test]
    fn only_an_explicit_continue_click_continues_and_the_run_ends_otherwise() {
        // The second button is the only way back into the loop: OK, Escape and
        // the window close are all Done, and nothing is sent or written by either.
        assert_eq!(verified_outcome_choice(true), VerifiedOutcome::Continue);
        assert_eq!(verified_outcome_choice(false), VerifiedOutcome::Done);
        // The two answers are distinct, so a caller cannot mistake one for the other.
        assert_ne!(verified_outcome_choice(true), VerifiedOutcome::Done);

        // The status text never mentions the buttons, so continuing cannot read as
        // something the window sent or wrote.
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (_, detail) = verified_outcome_texts(&target, 1, &[]);
        assert!(!detail.contains("Continue"), "{detail}");
        assert!(detail.contains("No test or command was run"), "{detail}");

        // The note under the status says what Continue does, that the click itself
        // sends and writes nothing, and that OK ends the run - one account each.
        assert!(
            CONTINUE_NOTE.contains("reads and pins the file again"),
            "{CONTINUE_NOTE}"
        );
        assert!(CONTINUE_NOTE.contains("sends nothing"), "{CONTINUE_NOTE}");
        assert!(CONTINUE_NOTE.contains("writes nothing"), "{CONTINUE_NOTE}");
        assert!(CONTINUE_NOTE.contains("OK ends the run"), "{CONTINUE_NOTE}");
        assert!(CONTINUE_NOTE.chars().count() <= 220, "{CONTINUE_NOTE}");
        // No write is promised from this window either way.
        assert!(
            !CONTINUE_NOTE.contains("writes this change"),
            "{CONTINUE_NOTE}"
        );
    }

    #[test]
    fn the_follow_up_box_shows_what_would_be_sent_and_needs_a_fresh_approval() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = follow_up_texts(&target);
        // Which file the next change is about, and short enough to read.
        assert_eq!(message, "Ask for the next change to notes.txt.");
        assert!(message.chars().count() <= 60, "{message}");
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        // What the send carries, in one account: the typed follow-up and this
        // file's current contents.
        assert!(
            informative.contains("sends the follow-up you type and this file's current contents"),
            "{informative}"
        );
        assert_eq!(informative.matches("sends").count(), 1, "{informative}");
        // Where it goes: named once, so two identically named files stay apart.
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{informative}"
        );
        // A follow-up cannot write on its own: the reply is a new proposal and
        // only its Approve writes.
        assert!(informative.contains("new proposal"), "{informative}");
        assert!(informative.contains("own Approve"), "{informative}");
        assert!(
            informative.contains("nothing is written until you approve"),
            "{informative}"
        );
        // A blank follow-up is refused and keeps the edits.
        assert!(informative.contains("keeps this box open"), "{informative}");
        // Cancelling ends the run without sending, and does not undo a save:
        // the earlier writes stand whatever the reviewer chooses here.
        assert!(
            informative.contains("Cancel or Escape ends the run"),
            "{informative}"
        );
        assert!(
            informative.contains("keeps whatever this run already saved"),
            "{informative}"
        );
        // No write is promised from the box itself.
        assert!(!informative.contains("writes this change"), "{informative}");
        // Brief enough to read under the editor without pushing buttons off screen.
        assert!(FOLLOW_UP_NOTE.chars().count() <= 300, "{FOLLOW_UP_NOTE}");
        assert!(informative.chars().count() <= 420, "{informative}");

        // The decision is checkable without a window: only a real follow-up is
        // sent, and it comes back exactly as typed.
        let typed = "  now make the fox blue\t\n\nsecond line\n";
        assert_eq!(fix_note_from_typed(typed), Some(typed.to_string()));
        assert_eq!(fix_note_from_typed("   \n\t "), None);
    }

    #[test]
    fn continuing_only_signals_and_the_follow_up_choices_stay_distinct() {
        // What this test proves, and no more: the outcome window's account of
        // Continue names the follow-up box and promises no send or write of its
        // own, and the follow-up box's two answers are distinct values. Actual
        // sending happens outside these checks, so nothing here is claimed to
        // have observed a request being sent or withheld. Nothing in this test
        // touches the disk: the demo path below is only text in the wording.
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        assert!(
            CONTINUE_NOTE.contains("opens a follow-up box"),
            "{CONTINUE_NOTE}"
        );
        assert!(CONTINUE_NOTE.contains("sends nothing"), "{CONTINUE_NOTE}");
        assert!(CONTINUE_NOTE.contains("writes nothing"), "{CONTINUE_NOTE}");
        assert!(CONTINUE_NOTE.chars().count() <= 220, "{CONTINUE_NOTE}");

        // The two answers stay distinct: cancelling the box is a different value
        // from an approved send, and the run keeps what it already saved.
        assert_ne!(FollowUp::Cancelled, FollowUp::Sent("more".to_string()));
        let (message, informative) = follow_up_texts(&target);
        assert!(message.contains("notes.txt"), "{message}");
        assert!(
            informative.contains("keeps whatever this run already saved"),
            "{informative}"
        );
        // The one no-send guarantee that is checkable without a window: a blank
        // follow-up never reaches the send branch, so no blank request can go out.
        assert_eq!(fix_note_from_typed(""), None);
        assert_eq!(fix_note_from_typed("   \n\t "), None);
    }

    #[test]
    fn two_files_with_identical_text_get_distinct_change_notes() {
        let first = ChangeTarget {
            label: "a/notes.txt",
            resolved: Path::new("/tmp/demo/project/a/notes.txt"),
        };
        let second = ChangeTarget {
            label: "b/notes.txt",
            resolved: Path::new("/tmp/demo/project/b/notes.txt"),
        };
        // The diff text is identical for both files, so it cannot tell them apart;
        // the notes must, or the reviewer is guessing which one gets written.
        assert_ne!(file_change_texts(&first), file_change_texts(&second));
    }

    #[test]
    fn the_file_bound_draft_window_names_the_file_and_what_start_task_sends() {
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = draft_file_texts(&target);
        // Which file: the headline names it and stays short enough to read.
        assert_eq!(message, "Start task proposes a change to notes.txt.");
        assert!(message.chars().count() <= 60, "{message}");
        assert_eq!(
            message.matches("/tmp/demo/project/notes.txt").count(),
            0,
            "{message}"
        );
        // What happens before the click: the edited task and this file's contents
        // go to the model, and the resolved path is where they are named once.
        assert!(
            informative.contains("sends your edited task and this file's contents"),
            "{informative}"
        );
        assert_eq!(
            informative.matches("/tmp/demo/project/notes.txt").count(),
            1,
            "{informative}"
        );
        // What comes back, and that it still needs its own approval.
        assert!(informative.contains("proposed change"), "{informative}");
        assert!(informative.contains("approve separately"), "{informative}");
        assert!(
            informative.contains("nothing is written until you approve"),
            "{informative}"
        );
        // Nothing is claimed to have run or landed from this click alone.
        assert!(informative.contains("Nothing is executed"), "{informative}");
        // How to decline without sending anything.
        assert!(informative.contains("Cancel or Escape"), "{informative}");
        // One account of the send, stated once, so it cannot contradict itself.
        assert_eq!(informative.matches("sends").count(), 1, "{informative}");
        // Still short enough to read under the editor without pushing the buttons
        // off screen.
        assert!(informative.chars().count() <= 300, "{informative}");
    }

    /// The consent wording is what makes the save visible: the exact term, the
    /// exact file, whether that file is being replaced, and what Cancel keeps.
    #[test]
    fn the_consent_window_names_the_term_and_the_file_before_either_happens() {
        let file = Path::new("/tmp/demo/data/project-directions/ab12.approved-task.json");
        let (headline, body) = task_search_consent_texts(file, "search_workspace_text", true);
        // The term is shown verbatim, and so is the file that will be written.
        assert!(headline.contains("search_workspace_text"), "{headline}");
        assert!(body.contains("search_workspace_text"), "{body}");
        assert!(
            body.contains("/tmp/demo/data/project-directions/ab12.approved-task.json"),
            "{body}"
        );
        // An existing task is overwritten, and that is said plainly.
        assert!(body.contains("replaces the task already saved"), "{body}");
        // Nothing runs and nothing leaves the machine before the click.
        assert!(body.contains("Nothing is executed"), "{body}");
        assert!(body.contains("nothing leaves this machine"), "{body}");
        // Cancelling keeps the task saved so far and writes nothing.
        assert!(
            body.contains("Cancel or Escape keeps the task saved so far"),
            "{body}"
        );
        assert!(body.contains("nothing is searched"), "{body}");
        assert!(body.contains("nothing is written"), "{body}");
        // The window stays readable under the buttons.
        assert!(body.chars().count() <= 500, "{body}");
    }

    /// The reported problem: the body described an "Approve" click while the only
    /// acting button is "Search and save". The wording names that button, and it
    /// says the term is one literal phrase - punctuation included, not alternatives.
    #[test]
    fn the_consent_body_names_its_own_button_and_one_literal_phrase() {
        let file = Path::new("/tmp/demo/data/project-directions/ab12.approved-task.json");
        let (headline, body) = task_search_consent_texts(file, "shortcut|hotkey", true);
        // The action is named by the button that exists.
        assert_eq!(CONSENT_GO_BUTTON, "Search and save");
        assert!(body.contains(CONSENT_GO_BUTTON), "{body}");
        assert!(
            headline.contains("Search and save: search \"shortcut|hotkey\", save the task."),
            "{headline}"
        );
        // No other button is claimed.
        assert!(!body.contains("Approve"), "{body}");
        // One literal phrase, punctuation included, and no claim of alternation.
        assert!(body.contains("one literal phrase"), "{body}");
        assert!(body.contains("punctuation included"), "{body}");
        assert!(body.contains("not as alternatives"), "{body}");
        assert!(body.contains("shortcut|hotkey"), "{body}");
        // The click is the search and this one save, nothing more.
        assert!(body.contains("Nothing is executed"), "{body}");
        // The literal-phrase sentence is what makes this body longer than the
        // other windows', so its cap sits just above the current length.
        assert!(body.chars().count() <= 500, "{body}");
    }

    /// The window shown when the task file moved while the consent window was open:
    /// the approved task was not saved, the task saved meanwhile is still there, and
    /// nothing was searched.
    #[test]
    fn the_stop_window_keeps_the_newer_task_and_claims_no_search() {
        let file = Path::new("/tmp/demo/data/project-directions/ab12.approved-task.json");
        let (headline, body) = consent_stale_texts(file);
        assert_eq!(headline, "Stopped before saving and searching.");
        // The file is named once, and the newer task is what it holds.
        assert!(body.contains("ab12.approved-task.json"), "{body}");
        assert!(
            body.contains("still holds the task saved meanwhile"),
            "{body}"
        );
        // The approved task was not saved, and nothing was searched.
        assert!(body.contains("was not saved"), "{body}");
        assert!(body.contains("nothing was searched"), "{body}");
        assert!(body.contains("Nothing was executed"), "{body}");
        assert!(body.chars().count() <= 400, "{body}");
    }

    #[test]
    fn a_first_save_is_not_described_as_an_overwrite() {
        let file = Path::new("/tmp/demo/data/project-directions/ab12.approved-task.json");
        let (_, body) = task_search_consent_texts(file, "needle", false);
        assert!(
            body.contains("Search and save writes this task at"),
            "{body}"
        );
        assert!(!body.contains("replaces"), "{body}");
    }

    /// The send consent names everything that leaves the machine before the send,
    /// and Cancel answers `None`, so no request is made without the explicit click.
    #[test]
    fn the_send_consent_names_the_url_model_direction_entries_and_hits_and_cancel_sends_nothing() {
        let direction = "Keep the owl GREEN\n";
        let entries = vec!["Cargo.toml".to_string(), "src".to_string()];
        let matches = vec![
            SearchMatch {
                relative_path: "src/review.rs".to_string(),
                line_number: 12,
                line: "const NOTE: &str = \"needle\";".to_string(),
            },
            SearchMatch {
                relative_path: "README.md".to_string(),
                line_number: 3,
                line: "needle documentation".to_string(),
            },
        ];
        let (headline, body) = send_consent_texts(
            "https://chat.example.com/v1/chat/completions",
            "qwen-coder",
            direction,
            &entries,
            &matches,
            0,
        );
        // The exact URL and model are named before the send.
        assert!(
            body.contains("https://chat.example.com/v1/chat/completions"),
            "{body}"
        );
        assert!(body.contains("qwen-coder"), "{body}");
        assert!(headline.contains("qwen-coder"), "{headline}");
        // The direction is shown verbatim, not paraphrased.
        assert!(body.contains(direction), "{body}");
        // The entry names are listed, so the reviewer sees them all.
        assert!(body.contains("Cargo.toml"), "{body}");
        assert!(body.contains("  src\n"), "{body}");
        // Every hit appears as path:line with its source line, exactly once.
        assert!(
            body.contains("src/review.rs:12: const NOTE: &str = \"needle\";"),
            "{body}"
        );
        assert!(body.contains("README.md:3: needle documentation"), "{body}");
        // The action is named by the button that exists, and the reply is only a
        // proposal needing its own approval.
        assert_eq!(SEND_CONSENT_GO_BUTTON, "Send");
        assert!(body.contains(SEND_CONSENT_GO_BUTTON), "{body}");
        assert!(
            body.contains("nothing is written until you approve"),
            "{body}"
        );
        // Cancelling is described by what it accepts.
        assert!(body.contains("Cancel or Escape sends nothing"), "{body}");

        // The decision the window makes: only the explicit Send click answers
        // Some(()); Cancel, Escape and the window close answer None, so nothing
        // is sent.
        assert_eq!(send_consent_choice(true), Some(()));
        assert_eq!(send_consent_choice(false), None);

        // A positive dropped count is named in the wording, so hits that did not
        // fit are never dropped silently; at zero it is not mentioned.
        let (_, body) = send_consent_texts(
            "https://chat.example.com/v1/chat/completions",
            "qwen-coder",
            direction,
            &entries,
            &matches,
            3,
        );
        assert!(body.contains("3 hit line(s) did not fit"), "{body}");
        assert!(body.contains("are neither listed above nor sent"), "{body}");
    }

    /// With many hits the window must still fit the screen and keep both choices:
    /// the listing goes to the scrollable panel and the alert body stays one
    /// paragraph, which is what grew the window to 4,904 points on a 1,117-point
    /// screen when the whole listing sat in the body.
    #[test]
    fn the_send_consent_listing_goes_to_the_scrollable_panel_and_the_body_stays_short() {
        let direction = "Keep the owl GREEN\n";
        let entries = vec!["Cargo.toml".to_string(), "src".to_string()];
        // 140 hits: the count that made the window taller than the screen.
        let matches: Vec<SearchMatch> = (0..140)
            .map(|i| SearchMatch {
                relative_path: format!("src/file_{i}.rs"),
                line_number: i + 1,
                line: format!("let value_{i} = NEEDLE;"),
            })
            .collect();
        let (message, informative, panel) = send_consent_window(
            "https://chat.example.com/v1/chat/completions",
            "qwen-coder",
            direction,
            &entries,
            &matches,
            0,
        );
        // The headline is the window's own, unchanged.
        assert_eq!(
            message,
            format!("{SEND_CONSENT_GO_BUTTON} this request to qwen-coder.")
        );
        // The body is one line naming the destination and pointing at the panel,
        // so it cannot grow the window past the screen.
        assert_eq!(informative.lines().count(), 1, "{informative}");
        assert!(
            informative.contains("https://chat.example.com/v1/chat/completions"),
            "{informative}"
        );
        assert!(informative.contains("qwen-coder"), "{informative}");
        assert!(informative.contains("scrollable panel"), "{informative}");
        // Nothing that could scale with the hit count is in the body.
        assert!(!informative.contains("src/file_"), "{informative}");
        assert!(!informative.contains("Cargo.toml"), "{informative}");
        assert!(!informative.contains(direction), "{informative}");

        // Every hit is still named, exactly once, in the panel that scrolls.
        assert_eq!(panel.matches("NEEDLE").count(), 140, "{panel}");
        for i in 0..140 {
            let hit = format!("  src/file_{i}.rs:{}: let value_{i} = NEEDLE;", i + 1);
            assert!(panel.contains(&hit), "missing {hit}");
            assert_eq!(panel.matches(&hit).count(), 1, "{hit}");
        }
        // The direction and the entry names are in the panel, verbatim.
        assert!(panel.contains(direction), "{panel}");
        assert!(panel.contains("  src\n"), "{panel}");
        assert!(panel.contains("Cancel or Escape sends nothing"), "{panel}");
    }

    /// The listing above must be reachable, not only present: a scroll view reaches
    /// only as far as its document view, so the panel's document may grow past the
    /// panel's own height. Limited to the editor's 320 points it stopped there and
    /// the 140-hit listing - 2,002 points of text at the panel's width, measured -
    /// showed only its first 16% however far the scrollbar was dragged.
    #[test]
    fn the_scrollable_panel_document_grows_past_the_panel_height() {
        // The panel frame stays small, and that frame is what sets the alert's
        // height, so the window keeps its own size at any hit count.
        let panel_height = EDITOR_MIN.height;
        let panel_width = EDITOR_MIN.width;
        // The document is limited to the panel's own width, not its height: the
        // editor's 320-point cap is what stopped the growth.
        assert_eq!(PANEL_DOC_MAX.width, panel_width);
        assert!(PANEL_DOC_MAX.height > panel_height);
        let editor_cap_height = EDITOR_MAX.height;
        assert!(PANEL_DOC_MAX.height > editor_cap_height);
        // It clears the measured height of the listings that could not be read to
        // their last line, so every line is inside the scroll range.
        let consent_points = 2_002.0;
        let results_points = 42_014.0;
        assert!(PANEL_DOC_MAX.height > consent_points);
        assert!(PANEL_DOC_MAX.height > results_points);
    }

    /// The empty-input cases: no entries and no hits are still named as such,
    /// so the wording never leaves a section silently blank.
    #[test]
    fn the_send_consent_names_empty_entries_and_hits_as_none() {
        let (headline, body) = send_consent_texts(
            "https://chat.example.com/v1/chat/completions",
            "qwen-coder",
            "",
            &[],
            &[],
            0,
        );
        assert!(headline.contains("qwen-coder"), "{headline}");
        assert!(
            body.contains("the project root listed no entries"),
            "{body}"
        );
        assert!(body.contains("the search found no matches"), "{body}");
        assert!(body.contains("Cancel or Escape sends nothing"), "{body}");
    }

    /// Found and sent must be told apart. The reported problem was the window
    /// saying "the search found no matches" and "1 hit line(s) did not fit" in
    /// the same paragraph when one oversized hit was found and selected to
    /// nothing, and the body claiming every hit line is listed in full even
    /// though some did not fit.
    #[test]
    fn the_send_consent_separates_hits_found_from_hits_sent() {
        let url = "https://chat.example.com/v1/chat/completions";
        let direction = "Keep the owl GREEN\n";
        let entries = vec!["src".to_string()];
        // The reported case: one hit over the limit, so nothing is selected.
        let oversized = vec![SearchMatch {
            relative_path: "src/lib.rs".to_string(),
            line_number: 42,
            line: "x".repeat(crate::proposal::MAX_EXCERPT_LENGTH + 1),
        }];
        let (selected, dropped) = crate::proposal::select_matches_for_excerpt(&oversized);
        assert!(selected.is_empty(), "an oversized hit cannot be selected");
        assert_eq!(dropped, 1);

        let (_, body) =
            send_consent_texts(url, "qwen-coder", direction, &entries, &selected, dropped);
        // The search did find a hit, so it is not called a search that found
        // nothing, and the omission is named with the count that was found.
        assert!(!body.contains("the search found no matches"), "{body}");
        assert!(body.contains("the search found 1 hit line(s)"), "{body}");
        assert!(body.contains("1 hit line(s) did not fit"), "{body}");
        assert!(
            body.contains("0 of the 1 hit line(s) the search found are sent"),
            "{body}"
        );
        // The body never claims every hit is listed in full when none is.
        let (_, informative, panel) =
            send_consent_window(url, "qwen-coder", direction, &entries, &selected, dropped);
        assert!(!informative.contains("every hit line"), "{informative}");
        assert_eq!(informative.lines().count(), 1, "{informative}");
        assert!(
            informative.contains(
                "1 hit line(s) were found, but all of them are over the excerpt limit, so no \
                 hit line is listed or sent"
            ),
            "{informative}"
        );
        assert!(!panel.contains("the search found no matches"), "{panel}");

        // A mixed search names how many of the hits found are sent.
        let mixed = vec![
            SearchMatch {
                relative_path: "README.md".to_string(),
                line_number: 3,
                line: "needle docs".to_string(),
            },
            oversized[0].clone(),
        ];
        let (selected, dropped) = crate::proposal::select_matches_for_excerpt(&mixed);
        assert_eq!(selected.len(), 1);
        assert_eq!(dropped, 1);
        let (_, body) =
            send_consent_texts(url, "qwen-coder", direction, &entries, &selected, dropped);
        assert!(
            body.contains("Hit lines sent, 1 of the 2 hit line(s) the search found"),
            "{body}"
        );
        assert!(body.contains("README.md:3: needle docs"), "{body}");
        assert!(
            body.contains("1 of the 2 hit line(s) the search found are sent"),
            "{body}"
        );
        let (_, informative, _) =
            send_consent_window(url, "qwen-coder", direction, &entries, &selected, dropped);
        assert!(!informative.contains("every hit line"), "{informative}");
        assert_eq!(informative.lines().count(), 1, "{informative}");
        assert!(
            informative.contains("2 hit line(s) were found"),
            "{informative}"
        );
        assert!(
            informative.contains("only the 1 listed are sent"),
            "{informative}"
        );
    }

    /// The task-search draft window must not claim "no file changes": the caller
    /// saves the task after this window, and the note points at the window that
    /// names the term and the file instead.
    #[test]
    fn the_task_search_draft_window_does_not_claim_no_file_changes() {
        assert!(
            !TASK_SEARCH_NOTE.contains("no file changes"),
            "{TASK_SEARCH_NOTE}"
        );
        // It says what the approval does not do, and where the write is confirmed.
        assert!(
            TASK_SEARCH_NOTE.contains("nothing is written yet"),
            "{TASK_SEARCH_NOTE}"
        );
        assert!(
            TASK_SEARCH_NOTE.contains("search term"),
            "{TASK_SEARCH_NOTE}"
        );
        assert!(TASK_SEARCH_NOTE.contains("task file"), "{TASK_SEARCH_NOTE}");
        assert!(
            TASK_SEARCH_NOTE.contains("Cancel or Escape"),
            "{TASK_SEARCH_NOTE}"
        );
        // It is not the standalone wording, so the two flows do not drift together.
        assert_ne!(TASK_SEARCH_NOTE, APPROVAL_NOTE);
    }

    #[test]
    fn the_standalone_draft_window_keeps_its_own_accurate_wording() {
        // The standalone flow approves the task and edits no project file, so its
        // window must not borrow the file-bound wording that names a file and says
        // its contents are sent for an edit.
        assert_eq!(
            APPROVAL_NOTE,
            "Start task approves this task only. Nothing is executed here: no command runs \
             and no file changes."
        );
        let target = ChangeTarget {
            label: "notes.txt",
            resolved: Path::new("/tmp/demo/project/notes.txt"),
        };
        let (message, informative) = draft_file_texts(&target);
        // The two wordings never mix, so the joined flow is told what it does and
        // the standalone flow is not told about a file edit that does not follow.
        assert_ne!(APPROVAL_NOTE, message);
        assert_ne!(APPROVAL_NOTE, informative);
        assert!(!APPROVAL_NOTE.contains("notes.txt"), "{APPROVAL_NOTE}");
        // The file-bound window is not the change window either: approving the task
        // is not approving a write.
        assert_ne!(file_change_texts(&target), draft_file_texts(&target));
        assert!(!informative.contains("writes this change"), "{informative}");
    }

    /// The ask button's title and the text it adds: the click types nothing, so
    /// the added text is the app's own, it asks for the exact change in the shape
    /// the review reads, and the consent wording can name it verbatim before the
    /// send.
    #[test]
    fn the_ask_button_carries_no_typed_text_and_asks_for_the_exact_change() {
        assert_eq!(PROPOSAL_ASK_BUTTON, "Ask for the exact change");
        // The title carries no "send": it cannot read as the send itself.
        assert!(
            !PROPOSAL_ASK_BUTTON.contains("Send"),
            "{PROPOSAL_ASK_BUTTON}"
        );
        // Nothing was typed, and the ask covers every location, not one.
        assert!(
            PROPOSAL_ASK_REQUEST.contains("exact change"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        assert!(
            PROPOSAL_ASK_REQUEST.contains("without typing a correction"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        assert!(
            PROPOSAL_ASK_REQUEST.contains("each location the proposal touches"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        // It names the cited location and the two fenced blocks the check reads
        // as one pair, so the reply comes back reviewable instead of inline.
        assert!(
            PROPOSAL_ASK_REQUEST.contains("path:line"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        assert!(
            PROPOSAL_ASK_REQUEST.contains("fenced block"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        // It claims only that nothing was executed: the run already saved the task,
        // so a "nothing was written" claim would be false here.
        assert!(
            PROPOSAL_ASK_REQUEST.contains("Nothing has been executed"),
            "{PROPOSAL_ASK_REQUEST}"
        );
        assert!(
            !PROPOSAL_ASK_REQUEST.contains("nothing was written"),
            "{PROPOSAL_ASK_REQUEST}"
        );
    }

    /// The shape the ask text asks for is the shape the review reads, over one
    /// reply that names two different locations: each is read as its own pair, and
    /// the inline reply it replaces - both edits written beside their own
    /// citation - reads as nothing complete at either. Checked through
    /// [`crate::quoted_lines_named_by`] rather than through the request's wording,
    /// so the check cannot pass on phrasing alone.
    #[test]
    fn the_asked_for_shape_is_the_shape_the_review_reads_at_each_location() {
        // Two locations in one reply, each cited once on its own line and then
        // followed by the current line and its replacement as two fenced blocks:
        // one pair per location, each attributed to its own `path:line`.
        let shaped = "src/main.rs:12\n```\nlet shortcut = \"one\";\n```\n```\nlet \
                      shortcut = \"one, expanded\";\n```\nsrc/util.rs:30\n```\nconst \
                      MAX = 4;\n```\n```\nconst MAX = 8;\n```\n";
        let named = crate::quoted_lines_named_by(shaped);
        assert_eq!(named.len(), 2, "{named:?}");
        assert_eq!(named[0].relative_path, "src/main.rs");
        assert_eq!(named[0].line_number, 12);
        assert_eq!(
            named[0].original.as_deref(),
            Some("let shortcut = \"one\";")
        );
        assert_eq!(
            named[0].replacement.as_deref(),
            Some("let shortcut = \"one, expanded\";")
        );
        assert_eq!(named[1].relative_path, "src/util.rs");
        assert_eq!(named[1].line_number, 30);
        assert_eq!(named[1].original.as_deref(), Some("const MAX = 4;"));
        assert_eq!(named[1].replacement.as_deref(), Some("const MAX = 8;"));

        // The reported failure at both locations at once: each edit inline beside
        // its citation. No block is fenced at either, so both locations are named
        // with nothing attributed and the window has nothing to compare with either
        // file.
        let inline = "src/main.rs:12 reads `let shortcut = \"one\";` and should become \
                      `let shortcut = \"one, expanded\";`.\nsrc/util.rs:30 reads \
                      `const MAX = 4;` and should become `const MAX = 8;`.\n";
        let inline_named = crate::quoted_lines_named_by(inline);
        let locations: Vec<(&str, usize)> = inline_named
            .iter()
            .map(|quote| (quote.relative_path.as_str(), quote.line_number))
            .collect();
        assert_eq!(locations, vec![("src/main.rs", 12), ("src/util.rs", 30)]);
        for quote in &inline_named {
            assert!(
                quote.original.is_none() && quote.replacement.is_none(),
                "{inline_named:?}"
            );
        }
    }

    /// The consent window names every piece of the ask request before the send:
    /// the proposal verbatim, the added ask text verbatim, and the preserved
    /// clarification when the run already answered a question. Nothing is sent
    /// or read here; the check is only the wording the window would show.
    #[test]
    fn the_consent_window_names_the_whole_ask_request_before_the_send() {
        let (headline, body) = send_consent_texts_with_answer(
            "https://example.invalid",
            "demo-model",
            "the saved direction",
            &["src".to_string()],
            &[],
            0,
            TurnFollowUp {
                earlier: "the proposal verbatim",
                typed: PROPOSAL_ASK_REQUEST,
                clarification: Some(("the earlier question", "the earlier answer")),
            },
        );
        // The destination is named, and the button is the explicit Send.
        assert!(headline.contains("Send"), "{headline}");
        assert!(body.contains("https://example.invalid"), "{body}");
        // The actual proposal and the new ask text are both verbatim, so the
        // full request is disclosed before the explicit Send.
        assert!(body.contains("the proposal verbatim"), "{body}");
        assert!(body.contains(PROPOSAL_ASK_REQUEST), "{body}");
        // The preserved clarification rides along and is named too.
        assert!(body.contains("the earlier question"), "{body}");
        assert!(body.contains("the earlier answer"), "{body}");
        // Cancel is final: it sends nothing and nothing is written.
        assert!(body.contains("Cancel or Escape sends nothing"), "{body}");
    }
}

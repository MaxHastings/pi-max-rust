//! Native macOS review window for one editable [`Draft`].
//!
//! Behind the `macos-review` feature and macOS only, [`review_draft`] shows a
//! standard AppKit `NSAlert` whose accessory view is a scrollable plain
//! `NSTextView`. It blocks the calling main thread until the user chooses.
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

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAlert, NSAlertSecondButtonReturn, NSAlertStyle, NSApplication,
    NSApplicationActivationOptions, NSApplicationActivationPolicy, NSAutoresizingMaskOptions,
    NSBorderType, NSButton, NSRunningApplication, NSScrollView, NSTextView, NSWindow,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSUTF8StringEncoding};

use crate::proposal::{ApprovedTask, Draft};

/// What the window says about what approving does and does not do.
const APPROVAL_NOTE: &str =
    "Start task approves this task only. Nothing is executed here: no command runs and no file changes.";

const EDITOR_MIN: NSSize = NSSize::new(460.0, 140.0);
const EDITOR_MAX: NSSize = NSSize::new(460.0, 320.0);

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
pub fn review_draft(mut draft: Draft) -> Option<ApprovedTask> {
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
        alert.setMessageText(&NSString::from_str(APPROVAL_NOTE));
        // The explanation is shown separately and is never part of the text.
        alert.setInformativeText(&NSString::from_str(draft.explanation()));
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

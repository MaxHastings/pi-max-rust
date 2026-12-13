//! Covers the extracted Continue branch of the approved-file-edit example: the
//! ask-then-send step and the new task's empty request list.
//!
//! The test target includes `examples/shared/mod.rs` itself rather than a copy of
//! the logic, so the check exercises the code the example calls. The window
//! code cannot run here without a display, but the consent, the send and the
//! request-list reset that decide *whether* a request is made are this module, and
//! the example's Continue branch hands them `review_follow_up_for_file` as its
//! consent and its approved follow-up to its send.
//!
//! Only this target runs these tests: `cargo test` builds the examples but does
//! not execute them, so the checks live in a test target that includes the shared
//! module instead.

// The shared module is included whole, so items this file does not use - the
// window-backed reporting helpers - would warn as dead code here.
#![allow(dead_code)]

#[path = "../examples/shared/mod.rs"]
mod shared;

use shared::{follow_up_round, FollowUpRound};

/// A cancelling consent leaves the send closure uncalled and the notes list empty:
/// nothing is sent, and no note from an earlier task is left to be inherited by a
/// task that never started.
#[test]
fn cancelling_consent_never_sends_and_leaves_the_list_empty() {
    let sent = std::cell::RefCell::new(Vec::new());
    let mut notes: Vec<String> = Vec::new();
    let outcome = follow_up_round(|| None, |text| sent.borrow_mut().push(text), &mut notes);
    assert!(matches!(outcome, FollowUpRound::Cancelled));
    assert!(
        sent.borrow().is_empty(),
        "a cancelled consent must not send anything"
    );
    assert!(notes.is_empty());
}

/// The nearby case, the same step taken the other way: an approved consent sends
/// its own text exactly once, and the previous task's notes are dropped rather
/// than carried into the new task's result.
#[test]
fn approved_consent_sends_its_own_text_and_drops_earlier_notes() {
    let sent = std::cell::RefCell::new(Vec::new());
    let mut notes = vec!["earlier task's fix note".to_string()];
    let outcome = follow_up_round(
        || Some("new instruction".to_string()),
        |text| sent.borrow_mut().push(text),
        &mut notes,
    );
    assert!(matches!(outcome, FollowUpRound::Approved));
    assert_eq!(*sent.borrow(), vec!["new instruction".to_string()]);
    assert!(notes.is_empty());
}

/// The consent is asked exactly once, and the send happens only after the answer:
/// a consent that is polled again, or a send made before the answer, would show up
/// here as a second call or as an empty record.
#[test]
fn the_consent_is_asked_once_before_the_send() {
    let asked = std::cell::Cell::new(0usize);
    let order = std::cell::RefCell::new(Vec::new());
    follow_up_round(
        || {
            asked.set(asked.get() + 1);
            order.borrow_mut().push("asked".to_string());
            Some("follow-up".to_string())
        },
        |text| order.borrow_mut().push(format!("sent {text}")),
        &mut Vec::new(),
    );
    assert_eq!(asked.get(), 1);
    assert_eq!(
        *order.borrow(),
        vec!["asked".to_string(), "sent follow-up".to_string()]
    );
}

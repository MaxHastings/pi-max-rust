//! Offline check that a send carries exactly the snapshot the consent window
//! named, and nothing the reviewer never saw.
//!
//! The reported problem: the consent window is built from the direction and the
//! entry names read *before* it opened, but the turn that follows used to read
//! both again from disk, so a direction saved or a file added while the window
//! was open left the machine unconsented. `discover_from_snapshot` reads nothing
//! from disk, so these checks pin that down: the prompt carries the consented
//! direction and the consented entry names only. No window is opened and no
//! network is touched.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use pi_max::proposal::{discover_from_snapshot, FollowUp, Intent, ProposalError};
use pi_max::{inspect_project, read_project_goal, save_project_goal};

struct Fixture {
    data_dir: PathBuf,
    project: PathBuf,
    _root: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let root = tempfile::Builder::new()
        .prefix("pi-max-consent-snapshot-")
        .tempdir()
        .unwrap();
    let data_dir = root.path().join("data");
    let project = root.path().join("project");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("README.md"), b"# demo\n").unwrap();
    fs::create_dir_all(project.join("src")).unwrap();
    Fixture {
        data_dir,
        project,
        _root: root,
    }
}

/// Run one snapshot turn with a completion that records the prompt it received.
fn send(
    snapshot_goal: &pi_max::ProjectGoal,
    entries: &[std::ffi::OsString],
    excerpt: Option<&str>,
    follow_up: Option<FollowUp<'_>>,
) -> String {
    let prompts = RefCell::new(Vec::new());
    let _proposal = discover_from_snapshot(
        snapshot_goal,
        entries,
        Intent::Build,
        excerpt,
        follow_up,
        |given| {
            prompts.borrow_mut().push(given.to_owned());
            Ok("Explanation.\nTask: do the small step.".to_owned())
        },
    )
    .unwrap();
    prompts.into_inner().remove(0)
}

/// A direction saved and a root file added while the consent window is open must
/// not reach the request: the turn sends the snapshot, not what disk holds now.
#[test]
fn send_carries_only_the_consent_snapshot_after_the_disk_moved() {
    let f = fixture();
    // What the consent window named: read and listed once, before the send.
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    save_project_goal(
        &f.data_dir,
        &f.project,
        "the consented direction",
        &goal.revision,
    )
    .unwrap();
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    let entries = inspect_project(&f.project).unwrap();

    // The window stays open while the direction is saved again and a file is added.
    let stale = read_project_goal(&f.data_dir, &f.project).unwrap();
    save_project_goal(
        &f.data_dir,
        &f.project,
        "a direction saved while the window was open",
        &stale.revision,
    )
    .unwrap();
    fs::write(f.project.join("unseen.rs"), b"fn unseen() {}\n").unwrap();

    let prompt = send(&goal, &entries, Some("README.md:1: # demo"), None);

    assert!(
        prompt.contains(&goal.text),
        "the prompt must carry the consented direction the window named"
    );
    assert!(
        !prompt.contains("saved while the window was open"),
        "a direction saved while the window was open must not be sent unconsented"
    );
    assert!(
        !prompt.contains("unseen.rs"),
        "a root file added while the window was open must not be sent unconsented"
    );
    // The consented entry names are still there, and the excerpt is the one shown.
    assert!(prompt.contains("README.md"));
    assert!(prompt.contains("src"));
    assert!(prompt.contains("README.md:1: # demo"));
}

/// An empty snapshot sends nothing extra: no entry names, no excerpt section.
#[test]
fn send_carries_an_empty_snapshot_without_adding_anything() {
    let f = fixture();
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    let prompt = send(&goal, &[], None, None);

    assert!(
        !prompt.contains("README.md"),
        "an entry that was never listed must not appear in the prompt"
    );
    assert!(
        !prompt.contains("project_excerpt"),
        "no excerpt was consented, so none is sent"
    );
}

/// The length ceiling still applies to a snapshot turn before the completion runs.
#[test]
fn send_refuses_an_over_long_excerpt_before_calling_the_completion() {
    let f = fixture();
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    let entries = inspect_project(&f.project).unwrap();
    let called = RefCell::new(false);
    let excerpt = "x".repeat(pi_max::MAX_EXCERPT_LENGTH + 1);
    let err = discover_from_snapshot(&goal, &entries, Intent::Build, Some(&excerpt), None, |_| {
        *called.borrow_mut() = true;
        Ok("Explanation.".to_owned())
    })
    .expect_err("an over-long excerpt must be refused");

    assert!(matches!(err, ProposalError::ExcerptTooLong { .. }));
    assert!(
        !*called.borrow(),
        "the completion must not run for a refused excerpt"
    );
}

/// The follow-up continuation carries both the question and the answer blocks,
/// still over the consented snapshot: a direction saved or a file added after
/// the snapshot must not reach the request, and with the project directory
/// deleted the turn must still succeed, so no read from disk happens.
#[test]
fn follow_up_carries_the_question_and_answer_over_the_snapshot_only() {
    let f = fixture();
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    let entries = inspect_project(&f.project).unwrap();

    // The window stays open while the direction is saved again and a file is added.
    let stale = read_project_goal(&f.data_dir, &f.project).unwrap();
    save_project_goal(
        &f.data_dir,
        &f.project,
        "a direction saved while the window was open",
        &stale.revision,
    )
    .unwrap();
    fs::write(f.project.join("unseen.rs"), b"fn unseen() {}\n").unwrap();
    // Nothing on disk is read: remove the whole project directory before the send.
    fs::remove_dir_all(&f.project).unwrap();

    let prompt = send(
        &goal,
        &entries,
        Some("README.md:1: # demo"),
        Some(FollowUp::answer(
            "which window did you mean?",
            "the Terminal window",
        )),
    );

    assert!(
        prompt.contains("<follow_up_question>\nwhich window did you mean?\n</follow_up_question>"),
        "the second prompt must carry the model's question block"
    );
    assert!(
        prompt.contains("<caller_answer>\nthe Terminal window\n</caller_answer>"),
        "the second prompt must carry the caller's answer block"
    );
    assert!(
        prompt.contains(&goal.text),
        "the consented direction must still be the direction sent"
    );
    assert!(
        !prompt.contains("saved while the window was open") && !prompt.contains("unseen.rs"),
        "nothing the disk picked up after the snapshot may be sent"
    );
    assert!(
        prompt.contains("README.md:1: # demo"),
        "the consented excerpt must still be the excerpt sent"
    );
}

/// The length ceiling still applies to the follow-up answer before the completion
/// runs: an over-long answer is refused with the same error and is never sent.
#[test]
fn follow_up_refuses_an_over_long_answer_before_calling_the_completion() {
    let f = fixture();
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    let entries = inspect_project(&f.project).unwrap();
    let called = RefCell::new(false);
    let answer = "x".repeat(pi_max::MAX_EXCERPT_LENGTH + 1);
    let err = discover_from_snapshot(
        &goal,
        &entries,
        Intent::Build,
        None,
        Some(FollowUp::answer("which window did you mean?", &answer)),
        |_| {
            *called.borrow_mut() = true;
            Ok("Explanation.".to_owned())
        },
    )
    .expect_err("an over-long answer must be refused");

    assert!(matches!(err, ProposalError::ExcerptTooLong { .. }));
    assert!(
        !*called.borrow(),
        "the completion must not run for a refused answer"
    );
}

/// Cancel answers `None`, so a caller that sends nothing on `None` sends nothing.
#[cfg(all(feature = "macos-review", target_os = "macos"))]
#[test]
fn cancel_resolves_to_no_send() {
    use pi_max::review::send_consent_choice;

    assert!(send_consent_choice(false).is_none());
    assert!(send_consent_choice(true).is_some());
}

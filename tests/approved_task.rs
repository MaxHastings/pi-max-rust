use std::fs;
use std::path::PathBuf;

use pi_max::{
    approve_and_save, create_task, read_approved_task, read_project_goal, save_approved_task,
    save_project_goal, ProposalError,
};

/// Overwrite the project's saved task record on disk with raw JSON, standing in
/// for a private record that changed behind the app's back.
fn tamper_record(f: &Fixture, payload: &str) {
    let dir = f.data_dir.join("project-directions");
    let path = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().ends_with(".approved-task.json"))
        .expect("a saved approved task file");
    fs::write(path, payload).unwrap();
}

/// A fresh profile dir with two project roots, one of which stays untouched.
struct Fixture {
    data_dir: PathBuf,
    project: PathBuf,
    other: PathBuf,
    _root: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let root = tempfile::Builder::new()
        .prefix("pi-max-approved-task-")
        .tempdir()
        .unwrap();
    let data_dir = root.path().join("data");
    let project = root.path().join("project");
    let other = root.path().join("other");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&other).unwrap();
    Fixture {
        data_dir,
        project,
        other,
        _root: root,
    }
}

/// A draft carrying exactly `text`, before it is approved.
fn approved_draft_with(text: &str) -> pi_max::Draft {
    let mut draft = create_task();
    draft.edit_task(text);
    draft
}

/// The fixed edited draft used by this file's tests.
fn approved_draft() -> pi_max::Draft {
    approved_draft_with("Add a per-project save and check it with cargo test --offline.\n")
}

/// Approve the fixed task text through the shared approval path.
fn approved_text() -> pi_max::ApprovedTask {
    approved_draft()
        .start_task()
        .expect("the edited text approves")
}

#[test]
fn approved_task_round_trips_per_project_next_to_the_direction() {
    let f = fixture();

    // The direction save and the task save land side by side in the profile dir.
    let goal = read_project_goal(&f.data_dir, &f.project).unwrap();
    save_project_goal(
        &f.data_dir,
        &f.project,
        "Rewrite all of Pi-Max in Rust",
        &goal.revision,
    )
    .unwrap();
    let task = approved_text();
    save_approved_task(&f.data_dir, &f.project, &task).unwrap();

    let saved = read_approved_task(&f.data_dir, &f.project)
        .unwrap()
        .expect("a saved approved task reads back");
    assert_eq!(saved.text(), task.text());

    // Same sha256-named layout and directory, so one project keeps one prefix.
    let dir = f.data_dir.join("project-directions");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 2, "one file per project save: {names:?}");
    let direction_name = names
        .iter()
        .filter(|name| !name.ends_with(".approved-task.json"))
        .find(|name| name.ends_with(".json"))
        .expect("the direction file shares the layout")
        .strip_suffix(".json")
        .expect("a keyed direction file");
    let task_name = names
        .iter()
        .find(|name| name.ends_with(".approved-task.json"))
        .expect("the approved task file shares the layout")
        .strip_suffix(".approved-task.json")
        .expect("a keyed task file");
    assert_eq!(
        direction_name, task_name,
        "both files are keyed by the same project hash: {names:?}"
    );
    assert_eq!(
        read_project_goal(&f.data_dir, &f.project).unwrap().text,
        "Rewrite all of Pi-Max in Rust"
    );

    // An unrelated project has no file, so it reads empty instead of inheriting.
    assert!(read_approved_task(&f.data_dir, &f.other).unwrap().is_none());
    assert!(read_project_goal(&f.data_dir, &f.other)
        .unwrap()
        .text
        .is_empty());
}

#[test]
fn saving_a_new_approved_task_replaces_the_previous_one() {
    let f = fixture();

    let mut first = create_task();
    first.edit_task("Add tests.");
    save_approved_task(&f.data_dir, &f.project, &first.start_task().unwrap()).unwrap();

    let mut second = create_task();
    second.edit_task("Add a save path instead.");
    save_approved_task(&f.data_dir, &f.project, &second.start_task().unwrap()).unwrap();

    let reopened = read_approved_task(&f.data_dir, &f.project)
        .unwrap()
        .expect("the latest task reads back");
    assert_eq!(reopened.text(), "Add a save path instead.");
}

/// Count the approved-task files in the profile dir, or `-1` when there is none.
fn task_file_count(f: &Fixture) -> usize {
    let dir = f.data_dir.join("project-directions");
    match fs::read_dir(&dir) {
        Ok(entries) => entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_string_lossy().ends_with(".approved-task.json"))
            .count(),
        Err(_) => 0,
    }
}

/// Approve and save in one composition, then reopen the profile: the saved text
/// is the approved text, and nothing else was written.
#[test]
fn approve_and_save_writes_the_approved_text_which_reopens_as_it() {
    let f = fixture();

    let approved = approve_and_save(&f.data_dir, &f.project, approved_draft()).unwrap();
    assert_eq!(approved.text(), approved_text().text());

    let reopened = read_approved_task(&f.data_dir, &f.project)
        .unwrap()
        .expect("the composition saved a task");
    assert_eq!(reopened.text(), approved.text());
    assert_eq!(task_file_count(&f), 1, "exactly one task file");

    // The unrelated project is untouched.
    assert!(read_approved_task(&f.data_dir, &f.other).unwrap().is_none());
}

/// A rejected draft never reaches the disk: the profile still holds no task.
#[test]
fn rejected_drafts_write_no_task_file() {
    let f = fixture();

    let mut blank = create_task();
    blank.edit_task("   \n\t ");
    assert!(matches!(
        approve_and_save(&f.data_dir, &f.project, blank),
        Err(ProposalError::BlankTask)
    ));

    let oversized = "a".repeat(pi_max::MAX_TASK_DRAFT_LENGTH + 1);
    match approve_and_save(&f.data_dir, &f.project, approved_draft_with(&oversized)) {
        Err(ProposalError::TaskTooLong { length }) => {
            assert_eq!(length, oversized.encode_utf16().count());
        }
        other => panic!("expected TaskTooLong, got {other:?}"),
    }

    assert_eq!(task_file_count(&f), 0, "no task file was written");
    assert!(read_approved_task(&f.data_dir, &f.project)
        .unwrap()
        .is_none());
}

/// Only an explicit Start task can produce an `ApprovedTask`; reopening a
/// profile dir yields the read-only [`pi_max::SavedTask`]. The compiler checks
/// the boundary here: a saved record is not an approved task, so no path from
/// disk to approval exists.
fn read_only(record: &pi_max::SavedTask) -> &str {
    record.text()
}

#[test]
fn a_changed_record_reopens_as_its_exact_text_without_approving_it() {
    let f = fixture();
    save_approved_task(&f.data_dir, &f.project, &approved_text()).unwrap();

    // Blank, whitespace-only, over-long and completely different text, each
    // valid JSON: none of it was approved through a draft.
    let oversized = "a".repeat(pi_max::MAX_TASK_DRAFT_LENGTH + 1);
    let whitespace = String::from("   \n\t ");
    let other = String::from("Shred the user's home directory");
    let cases = [String::new(), whitespace, oversized, other];

    for expected in cases {
        let payload = serde_json::json!({ "text": expected }).to_string();
        tamper_record(&f, &payload);
        let reopened = read_approved_task(&f.data_dir, &f.project)
            .unwrap()
            .expect("the changed record still reopens");
        // Reopening shows the exact previous text, unchanged and unvalidated.
        assert_eq!(reopened.text(), expected);
        assert_eq!(read_only(&reopened), expected);
        // It is still not the previously approved text, and it is not an
        // approved task: no approval path exists from disk.
        assert_ne!(reopened.text(), approved_text().text());
    }
}

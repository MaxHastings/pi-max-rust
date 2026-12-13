use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use pi_max::{read_project_goal, save_project_goal, GoalError};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Fresh data dir plus two real workspace dirs, removed after the test.
struct Temp {
    data_dir: PathBuf,
    project_a: PathBuf,
    project_b: PathBuf,
    root: PathBuf,
}

fn temp(name: &str) -> Temp {
    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let root = std::env::temp_dir().join(format!(
        "pi-max-test-{}-{}-{}",
        std::process::id(),
        unique,
        name
    ));
    let data_dir = root.join("data");
    let project_a = root.join("project-a");
    let project_b = root.join("project-b");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&project_a).unwrap();
    fs::create_dir_all(&project_b).unwrap();
    Temp {
        data_dir,
        project_a,
        project_b,
        root,
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn save_and_reopen_matches_reference_format() {
    let t = temp("reopen");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let goal = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "  build   the   thing  ",
        &initial.revision,
    )
    .unwrap();
    assert_eq!(goal.text, "build the thing");

    let reopened = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    assert_eq!(reopened, goal);

    // File format matches the reference: {"text":"..."} in a sha256-named file.
    let dir = t.data_dir.join("project-directions");
    let entries: Vec<_> = fs::read_dir(&dir).unwrap().collect();
    assert_eq!(entries.len(), 1);
    let name = entries[0]
        .as_ref()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    assert_eq!(name.len(), 64 + 5);
    assert!(name.ends_with(".json"));
    let content = fs::read(entries[0].as_ref().unwrap().path()).unwrap();
    assert_eq!(content, br#"{"text":"build the thing"}"#);

    // Saving identical text is a no-op returning the current goal.
    let again =
        save_project_goal(&t.data_dir, &t.project_a, "build the thing", &goal.revision).unwrap();
    assert_eq!(again, goal);
}

#[test]
fn different_projects_keep_separate_directions() {
    let t = temp("projects");
    let a0 = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let b0 = read_project_goal(&t.data_dir, &t.project_b).unwrap();
    let a = save_project_goal(&t.data_dir, &t.project_a, "alpha plan", &a0.revision).unwrap();
    let b = save_project_goal(&t.data_dir, &t.project_b, "beta plan", &b0.revision).unwrap();
    assert_ne!(a.revision, b.revision);

    let read_a = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let read_b = read_project_goal(&t.data_dir, &t.project_b).unwrap();
    assert_eq!(read_a.text, "alpha plan");
    assert_eq!(read_b.text, "beta plan");
    assert_eq!(read_a, a);
    assert_eq!(read_b, b);

    // Updating project B leaves project A untouched.
    save_project_goal(&t.data_dir, &t.project_b, "beta plan v2", &b.revision).unwrap();
    assert_eq!(read_project_goal(&t.data_dir, &t.project_a).unwrap(), a);
    assert_eq!(
        read_project_goal(&t.data_dir, &t.project_b).unwrap().text,
        "beta plan v2"
    );
}

#[test]
fn stale_save_is_rejected_without_overwriting() {
    let t = temp("stale");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    assert_eq!(initial.text, "");

    let first = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "first direction",
        &initial.revision,
    )
    .unwrap();
    let error = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "stale direction",
        &initial.revision,
    )
    .expect_err("stale revision must be rejected");
    match error {
        GoalError::Conflict(message) => assert!(message.contains("Project direction changed.")),
        other => panic!("unexpected error: {other}"),
    }
    // The newer save survives; nothing was overwritten by the stale attempt.
    assert_eq!(read_project_goal(&t.data_dir, &t.project_a).unwrap(), first);
    // The fresh revision now saves cleanly.
    let second = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "second direction",
        &first.revision,
    )
    .unwrap();
    assert_eq!(second.text, "second direction");
}

#[test]
fn invalid_data_errors_and_is_not_overwritten() {
    let t = temp("invalid");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let goal = save_project_goal(&t.data_dir, &t.project_a, "keep me", &initial.revision).unwrap();

    let dir = t.data_dir.join("project-directions");
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();

    let original = fs::read(&file).unwrap();
    fs::write(&file, b"{not json").unwrap();
    let error = read_project_goal(&t.data_dir, &t.project_a).expect_err("bad JSON");
    assert!(matches!(error, GoalError::Invalid));
    assert_eq!(
        fs::read(&file).unwrap(),
        b"{not json",
        "read must not rewrite"
    );

    fs::write(&file, br#"{"text":42}"#).unwrap();
    let error = read_project_goal(&t.data_dir, &t.project_a).expect_err("bad schema");
    assert!(matches!(error, GoalError::Invalid));
    assert_eq!(
        fs::read(&file).unwrap(),
        br#"{"text":42}"#,
        "read must not rewrite"
    );

    // Saving on top of invalid data fails and leaves the file alone.
    let error = save_project_goal(&t.data_dir, &t.project_a, "clobber", &goal.revision)
        .expect_err("invalid on-disk data must block the save");
    assert!(matches!(error, GoalError::Invalid));
    assert_eq!(fs::read(&file).unwrap(), br#"{"text":42}"#);

    // Restore valid content and confirm the original save round-trips again.
    fs::write(&file, &original).unwrap();
    assert_eq!(read_project_goal(&t.data_dir, &t.project_a).unwrap(), goal);
}

use std::fs;
use std::path::PathBuf;

use pi_max::{read_project_goal, save_project_goal, GoalError};
use tempfile::TempDir;

/// Fresh data dir plus two real workspace dirs, removed on drop.
struct Temp {
    data_dir: PathBuf,
    project_a: PathBuf,
    project_b: PathBuf,
    _root: TempDir,
}

fn temp(name: &str) -> Temp {
    let root = tempfile::Builder::new()
        .prefix(&format!("pi-max-test-{name}-{}-", std::process::id()))
        .tempdir()
        .unwrap();
    let data_dir = root.path().join("data");
    let project_a = root.path().join("project-a");
    let project_b = root.path().join("project-b");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&project_a).unwrap();
    fs::create_dir_all(&project_b).unwrap();
    Temp {
        data_dir,
        project_a,
        project_b,
        _root: root,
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
fn clearing_a_direction_saves_blank_text_and_rejects_stale_writes() {
    let t = temp("clear");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let set = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "old direction",
        &initial.revision,
    )
    .unwrap();

    // There is no deletion API: clearing is saving blank text with the
    // current revision, which moves the revision forward.
    let cleared = save_project_goal(&t.data_dir, &t.project_a, "", &set.revision).unwrap();
    assert_eq!(cleared.text, "");
    assert_ne!(cleared.revision, set.revision);

    let reopened = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    assert_eq!(reopened, cleared);
    assert_eq!(reopened.text, "");

    // A write carrying the pre-clear revision is stale.
    let error = save_project_goal(&t.data_dir, &t.project_a, "stale rewrite", &set.revision)
        .expect_err("stale revision after clearing");
    match error {
        GoalError::Conflict(message) => assert!(message.contains("Project direction changed.")),
        other => panic!("unexpected error: {other}"),
    }
    // The cleared state survives the rejected write.
    assert_eq!(
        read_project_goal(&t.data_dir, &t.project_a).unwrap(),
        cleared
    );

    // The post-clear revision saves a new direction cleanly.
    let fresh = save_project_goal(
        &t.data_dir,
        &t.project_a,
        "new direction",
        &cleared.revision,
    )
    .unwrap();
    assert_eq!(fresh.text, "new direction");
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

#[test]
fn resaving_electron_normalized_text_is_a_noop() {
    // Regression: the same pasted text must not change revision when Rust
    // resaves a value Electron normalized with JS `\s`. JS whitespace includes
    // U+FEFF but excludes U+0085, unlike Rust's split_whitespace.
    let t = temp("js-whitespace");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let pasted = "\u{feff}build   the   thing\u{feff}";
    let saved = save_project_goal(&t.data_dir, &t.project_a, pasted, &initial.revision).unwrap();
    // U+FEFF counts as whitespace in JS, so it is stripped along with the runs.
    assert_eq!(saved.text, "build the thing");

    // Resaving the exact same pasted text is a no-op: same revision, no rewrite.
    let dir = t.data_dir.join("project-directions");
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let before = fs::read(&file).unwrap();
    let resaved = save_project_goal(&t.data_dir, &t.project_a, pasted, &saved.revision).unwrap();
    assert_eq!(resaved, saved);
    assert_eq!(fs::read(&file).unwrap(), before);

    // U+0085 is NOT whitespace in JS: it survives normalization untouched,
    // matching what Electron would have stored.
    let b0 = read_project_goal(&t.data_dir, &t.project_b).unwrap();
    let nel_pasted = "alpha\u{85}beta";
    let nel_saved = save_project_goal(&t.data_dir, &t.project_b, nel_pasted, &b0.revision).unwrap();
    assert_eq!(nel_saved.text, "alpha\u{85}beta");
    let resaved =
        save_project_goal(&t.data_dir, &t.project_b, nel_pasted, &nel_saved.revision).unwrap();
    assert_eq!(resaved, nel_saved);
}

#[cfg(unix)]
#[test]
fn busy_profile_blocks_replacement_until_the_other_writer_finishes() {
    let t = temp("busy");
    let initial = read_project_goal(&t.data_dir, &t.project_a).unwrap();
    let save = |text, rev| save_project_goal(&t.data_dir, &t.project_a, text, rev);
    let first = save("first", &initial.revision).unwrap();
    let lock = fs::File::open(t.data_dir.join("project-directions")).unwrap();
    lock.try_lock().unwrap();
    assert!(matches!(
        save("next", &first.revision),
        Err(GoalError::Conflict(_))
    ));
    assert_eq!(read_project_goal(&t.data_dir, &t.project_a).unwrap(), first);
    drop(lock);
    let latest = save("next", &first.revision).unwrap();
    assert!(matches!(
        save("old draft", &first.revision),
        Err(GoalError::Conflict(_))
    ));
    assert_eq!(
        read_project_goal(&t.data_dir, &t.project_a).unwrap(),
        latest
    );
}

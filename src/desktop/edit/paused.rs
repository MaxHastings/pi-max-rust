//! A user-requested handoff of an unapproved review. No prompt, task scope,
//! tool grant, command, or live review ID is serialized.
use super::{displayable, Candidate, Edit, Review, EDIT_CAP};
use crate::desktop::{check::CheckedInputs, evidence};
use crate::{project_file, read_record, save_record};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, os::unix::fs::MetadataExt, path::Path};

const INVALID: &str = "Cannot read this paused review. The saved copy was left unchanged.";
const CHANGED: &str = "The project or a reviewed file changed. No proposal was restored.";
const LIMIT: usize = 12 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDraft {
    file: String,
    identity: Option<(u64, u64)>,
    original_hash: String,
    instruction: String,
    feedback: Vec<String>,
    explanation: Option<String>,
    proposed: String,
    editable: Vec<bool>,
}

impl FileDraft {
    fn capture(review: &Review) -> Self {
        let target = &review.target;
        Self {
            file: target.file.clone(),
            identity: target.pin.identity(),
            original_hash: crate::sha256_hex(target.original.as_bytes()),
            instruction: target.instruction.clone(),
            feedback: target.feedback.clone(),
            explanation: review.explanation.clone(),
            proposed: review.proposed.text.clone(),
            editable: review.proposed.editable.clone(),
        }
    }

    fn restore(self, root: &Path) -> Result<Review, String> {
        // Open under the normal cap and pin rules, including large focused files.
        let changed = || {
            format!(
                "{} changed or could not be verified. The paused review is still saved.",
                self.file
            )
        };
        let mut target =
            Edit::open(root, &self.file, &self.instruction, "", "1").map_err(|_| changed())?;
        if target.pin.identity() != self.identity
            || crate::sha256_hex(target.original.as_bytes()) != self.original_hash
        {
            return Err(changed());
        }
        if self.proposed.len() >= EDIT_CAP
            || !displayable(&self.proposed)
            || self.proposed.trim().is_empty()
            || self.proposed.ends_with('\n') != target.original.ends_with('\n')
            || self.proposed.lines().count() != self.editable.len()
        {
            return Err(INVALID.into());
        }
        // Never infer an original-source disclosure window from the line
        // used to reopen. Corrections start with the reviewed candidate only.
        target.window = 0..=0;
        target.feedback = self.feedback;
        target.finish_review(
            Candidate {
                text: self.proposed,
                editable: self.editable,
            },
            self.explanation,
        )
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Paused {
    project: (u64, u64),
    files: Vec<FileDraft>,
    transcript: String,
    history: String,
    unresolved: Vec<String>,
}

fn project(root: &Path) -> Result<(u64, u64), String> {
    let meta = root.metadata().map_err(|_| CHANGED)?;
    if !meta.is_dir() || root.canonicalize().as_deref().ok() != Some(root) {
        return Err(CHANGED.into());
    }
    Ok((meta.dev(), meta.ino()))
}

fn label(value: &str) -> Result<&'static str, String> {
    [CheckedInputs::PROJECT, "Library only", "Swift type check"]
        .into_iter()
        .find(|s| *s == value)
        .ok_or_else(|| INVALID.into())
}

pub(in crate::desktop) fn handle(
    profile: &Path,
    root: &Path,
    active: &mut Option<Review>,
    input: &Value,
) -> Result<Value, String> {
    let path = project_file(profile, root, ".paused-v1.json").map_err(|_| CHANGED)?;
    let op = input["op"].as_str().ok_or(INVALID)?;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.nlink() == 1 && meta.len() <= LIMIT as u64 => (),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
        _ => return Err(INVALID.into()),
    }
    let (record, _) = read_record(&path).map_err(|_| INVALID)?;
    let occupied = !record.text.is_empty();
    if op == "paused_status" {
        return Ok(
            json!({"revision":record.revision,"occupied":if occupied {"yes"} else {"no"},"location":path}),
        );
    }
    let save = |text: &str| {
        if input["revision"] != record.revision {
            return Err("The paused review changed. Reopen it first.".to_string());
        }
        let saved = save_record(path.clone(), profile, text, &record.revision, None)
            .map_err(|e| e.to_string())?;
        if saved.text != text {
            return Err("Could not verify the saved review.".into());
        }
        Ok(())
    };
    if op == "pause_review" {
        let review = active.as_ref().ok_or("No review to pause.")?;
        if review.retired
            || input["review"].as_str() != Some(review.id.to_string().as_str())
            || root != review.target.root
            || (occupied && input["replace"] != "yes")
        {
            return Err("Review this proposal and the save location again.".into());
        }
        review.check_originals()?;
        let transcript = input["transcript"].as_str().ok_or(INVALID)?;
        let history = input["history"].as_str().ok_or(INVALID)?;
        if transcript.len() > 2 * 1024 * 1024 || history.len() > 64 * 1024 {
            return Err(
                "This conversation is too large to pause. Try just the current turn.".into(),
            );
        }
        let paused = Paused {
            project: project(root)?,
            files: std::iter::once(review)
                .chain(review.related.as_deref())
                .map(FileDraft::capture)
                .collect(),
            transcript: transcript.to_owned(),
            history: history.to_owned(),
            unresolved: review
                .unresolved_checks()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let encoded = serde_json::to_string(&paused).map_err(|_| INVALID)?;
        if json!({"text":encoded}).to_string().len() > LIMIT {
            return Err("This review is too large to pause.".into());
        }
        save(&encoded)?;
        *active = None;
        return Ok(json!({}));
    }
    if active.is_some() || !occupied {
        return Err("No paused review available to open.".into());
    }
    if op == "forget_paused" {
        save("")?;
        return Ok(json!({}));
    }
    let mut paused: Paused = serde_json::from_str(&record.text).map_err(|_| INVALID)?;
    if !(1..=2).contains(&paused.files.len()) {
        return Err(INVALID.into());
    }
    for draft in &paused.files {
        evidence::check_path(&draft.file)?;
        if !displayable(&draft.file) {
            return Err(INVALID.into());
        }
    }
    let names = paused
        .files
        .iter()
        .map(|d| d.file.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if op == "inspect_paused" {
        return Ok(
            json!({"revision":record.revision,"files":names,"transcript":paused.transcript,"history":paused.history,"location":path}),
        );
    }
    if op != "resume_paused"
        || input["files"] != names
        || input["revision"] != record.revision
        || project(root)? != paused.project
    {
        return Err(CHANGED.into());
    }
    let mut review = paused.files.remove(0).restore(root)?;
    if let Some(second) = paused.files.pop() {
        review = review.with_related(second.restore(root)?)?;
    }
    review.prior_failures = paused
        .unresolved
        .iter()
        .map(|s| label(s))
        .collect::<Result<BTreeSet<_>, _>>()?;
    let mut fields = review.fields();
    fields["transcript"] = json!(paused.transcript);
    fields["history"] = json!(paused.history);
    // Moving back to memory consumes the slot once, after both files
    // validate. Another window cannot revive the same review after discard.
    save("")?;
    *active = Some(review);
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn draft(root: &Path, file: &str) -> Review {
        fs::write(root.join(file), "before\nunchanged\n").unwrap();
        Edit::open(root, file, "update title", "unsent output", "")
            .unwrap()
            .review(r#"{"first":1,"last":1,"lines":["after"]}"#)
            .unwrap()
    }
    #[test]
    fn move_pair_once_with_history_without_permissions_or_results() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let mut pair = draft(&root, "a").with_related(draft(&root, "b")).unwrap();
        pair.target.task_files = Some("old task grant".into());
        pair.record_check(
            &pair.id.to_string(),
            CheckedInputs {
                digest: "e".repeat(64),
                success: false,
                swift: false,
                library_only: false,
            },
        );
        let fields = pair.fields();
        let mut active = Some(pair);
        let call =
            |active: &mut Option<Review>, input: Value| handle(&profile, &root, active, &input);
        let status = call(&mut active, json!({"op":"paused_status"})).unwrap();
        assert!(!profile.exists());
        let save = json!({"op":"pause_review","review":fields["review"],"revision":status["revision"],"transcript":"my task","history":"2 failed"});
        call(&mut active, save).unwrap();
        assert!(active.is_none());
        let stored = fs::read_to_string(status["location"].as_str().unwrap()).unwrap();
        assert!(!stored.contains("unsent output") && !stored.contains("old task grant"));
        let mut open = call(&mut active, json!({"op":"inspect_paused"})).unwrap();
        assert_eq!(open["files"], "a\nb");
        assert_eq!(open["history"], "2 failed");
        open["op"] = json!("resume_paused");
        let mut wrong = open.clone();
        wrong["files"] = json!("a");
        assert!(call(&mut active, wrong).is_err());
        fs::write(root.join("b"), "other work").unwrap();
        assert!(call(&mut active, open.clone()).is_err());
        assert!(active.is_none());
        assert_eq!(
            fs::read_to_string(root.join("a")).unwrap(),
            "before\nunchanged\n"
        );
        fs::write(root.join("b"), "before\nunchanged\n").unwrap();
        let mut restored = call(&mut active, open.clone()).unwrap();
        assert_ne!(restored["review"], fields["review"]);
        assert_eq!(restored["diff"], fields["diff"]);
        assert_eq!(restored["transcript"], "my task");
        assert!(restored.get("taskFiles").is_none());
        assert!(restored["checkWarning"]
            .as_str()
            .unwrap()
            .contains("Not rechecked"));
        let pair = active.take().unwrap();
        assert!(pair.checked.is_none());
        assert!(call(&mut active, open).is_err());
        assert_eq!(
            fs::read_to_string(root.join("b")).unwrap(),
            "before\nunchanged\n"
        );
        restored["approveBoth"] = json!("yes");
        pair.apply(&restored).unwrap();
        for name in ["a", "b"] {
            assert_eq!(
                fs::read_to_string(root.join(name)).unwrap(),
                "after\nunchanged\n"
            );
        }
    }

    #[test]
    fn restored_corrections_do_not_expand_a_focus_or_send_history() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let file = root.join("source");
        fs::write(
            &file,
            format!(
                "private start\n{}old\n{}private end\n",
                "left\n".repeat(50),
                "right\n".repeat(50)
            ),
        )
        .unwrap();
        let mut active = Some(
            Edit::open(&root, "source", "update", "", "52")
                .unwrap()
                .review(r#"{"first":52,"last":52,"lines":["new"]}"#)
                .unwrap(),
        );
        let status = handle(&profile, &root, &mut active, &json!({"op":"paused_status"})).unwrap();
        let save = json!({"op":"pause_review","review":active.as_ref().unwrap().fields()["review"],"revision":status["revision"],"transcript":"local discussion","history":"private result"});
        handle(&profile, &root, &mut active, &save).unwrap();
        let mut open = handle(
            &profile,
            &root,
            &mut active,
            &json!({"op":"inspect_paused"}),
        )
        .unwrap();
        open["op"] = json!("resume_paused");
        let fields = handle(&profile, &root, &mut active, &open).unwrap();
        let restored = active.unwrap();
        let prompt = restored
            .revision(fields["review"].as_str().unwrap(), "improve", "")
            .unwrap();
        assert!(prompt.contains("new"));
        assert!(!prompt.contains("private") && !prompt.contains("local discussion"));
        fs::write(&file, "later work").unwrap();
        assert!(restored.apply(&fields).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "later work");
    }

    #[test]
    fn replaced_inode_and_stale_save_or_forget_leave_checkpoint_intact() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let review = draft(&root, "a");
        let mut active = Some(review);
        let status = handle(&profile, &root, &mut active, &json!({"op":"paused_status"})).unwrap();
        let save = json!({"op":"pause_review","review":active.as_ref().unwrap().fields()["review"],"revision":status["revision"],"transcript":"task","history":""});
        handle(&profile, &root, &mut active, &save).unwrap();
        let mut open = handle(
            &profile,
            &root,
            &mut active,
            &json!({"op":"inspect_paused"}),
        )
        .unwrap();
        fs::rename(root.join("a"), root.join("saved-a")).unwrap();
        fs::copy(root.join("saved-a"), root.join("a")).unwrap();
        open["op"] = json!("resume_paused");
        assert!(handle(&profile, &root, &mut active, &open).is_err());
        assert!(handle(
            &profile,
            &root,
            &mut active,
            &json!({"op":"forget_paused","revision":status["revision"]})
        )
        .is_err());
        active = Some(draft(&root, "b"));
        let mut another = save;
        another["review"] = active.as_ref().unwrap().fields()["review"].clone();
        another["replace"] = json!("yes");
        assert!(handle(&profile, &root, &mut active, &another).is_err());
        assert!(active.is_some());
        active = None;
        assert_eq!(
            handle(
                &profile,
                &root,
                &mut active,
                &json!({"op":"inspect_paused"})
            )
            .unwrap()["files"],
            "a"
        );
    }
}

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
    #[serde(default)]
    creating: bool,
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
            creating: target.creating(),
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
        let mut target = if self.creating {
            Edit::new_source(root, &self.file, &self.instruction)
        } else {
            Edit::open(root, &self.file, &self.instruction, "", "1")
        }
        .map_err(|_| changed())?;
        if target.pin.identity() != self.identity
            || crate::sha256_hex(target.original.as_bytes()) != self.original_hash
        {
            return Err(changed());
        }
        if self.proposed.len() >= EDIT_CAP
            || !displayable(&self.proposed)
            || self.proposed.trim().is_empty()
            || self.proposed.ends_with('\n') != (self.creating || target.original.ends_with('\n'))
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sources: Option<crate::desktop::history::SavedTask>,
    transcript: String,
    history: String,
    unresolved: Vec<String>,
    #[serde(default)]
    interrupted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unchanged: bool,
    #[serde(default)]
    local: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    correction: Option<Correction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    repair: Option<Repair>,
}

// Historical evidence for a new preview. Never restore a check result,
// a command to execute, or permission to disclose the excerpt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Repair {
    suite: String,
    excerpt: String,
}

impl Repair {
    fn validate(&self, unresolved: &[String]) -> Result<(), String> {
        let check = match self.suite.as_str() {
            "cargo" => CheckedInputs::PROJECT,
            "swift" => CheckedInputs::SWIFT,
            _ => return Err(INVALID.into()),
        };
        if !unresolved.iter().any(|name| name == check)
            || self.excerpt.trim().is_empty()
            || self.excerpt.len() > 2400
            || !displayable(&self.excerpt)
        {
            return Err("Review the failed check and its excerpt again before saving.".into());
        }
        Ok(())
    }
}

// A saved correction is input for the editor only. Neither the attachment
// nor the note is part of an edit prompt until a fresh preview is requested.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Correction {
    // Older saved reviews used a Boolean to select the second file.
    #[serde(alias = "second", deserialize_with = "decode_member")]
    member: usize,
    diff_only: bool,
    note: String,
    excerpt: String,
    state: CorrectionState,
}

// Require an explicit state on disk. A missing failure field must never
// turn a rejected draft back into a current proposal.
#[derive(Serialize, Deserialize)]
enum CorrectionState {
    Unsent,
    Retired(String),
}

fn decode_member<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<usize, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Index {
        Legacy(bool),
        Current(usize),
    }
    Ok(match Index::deserialize(reader)? {
        Index::Legacy(second) => usize::from(second),
        Index::Current(index) => index,
    })
}

impl Correction {
    fn capture(review: &Review, input: &Value) -> Result<Option<Self>, String> {
        let Some(member) = input["correctionMember"].as_str() else {
            return if review.retired {
                Err("Save the correction with this retired draft.".into())
            } else {
                Ok(None)
            };
        };
        let member = review
            .members()
            .position(|r| r.id.to_string() == member)
            .ok_or("Review the correction target again.")?;
        let state = match (review.retired, input.get("correctionFailure")) {
            (false, None) => CorrectionState::Unsent,
            (true, Some(Value::String(reason))) => CorrectionState::Retired(reason.clone()),
            _ => return Err("Review the correction status again.".into()),
        };
        let correction = Self {
            member,
            diff_only: input["diffOnly"] == "yes",
            note: input["correctionNote"].as_str().ok_or(INVALID)?.into(),
            excerpt: if input["keepExcerpt"] == "yes" {
                input["checkExcerpt"].as_str().ok_or(INVALID)?.into()
            } else {
                String::new()
            },
            state,
        };
        if !correction.valid() {
            return Err(
                "Check the correction and output for unsupported characters or excessive length."
                    .into(),
            );
        }
        Ok(Some(correction))
    }

    fn valid(&self) -> bool {
        let valid = |s: &str| s.len() <= 64 * 1024 && displayable(s);
        valid(&self.note)
            && valid(&self.excerpt)
            && match &self.state {
                CorrectionState::Unsent => true,
                CorrectionState::Retired(reason) => valid(reason) && !reason.trim().is_empty(),
            }
    }

    fn show(&self, fields: &mut Value, file: &str) {
        fields["correctionFile"] = json!(file);
        fields["correctionIndex"] = json!(self.member.to_string());
        fields["diffOnly"] = json!(if self.diff_only { "yes" } else { "no" });
        fields["correctionNote"] = json!(self.note);
        fields["checkExcerpt"] = json!(self.excerpt);
        if let CorrectionState::Retired(reason) = &self.state {
            fields["correctionFailure"] = json!(reason);
        }
    }
}

fn project(root: &Path) -> Result<(u64, u64), String> {
    let meta = root.metadata().map_err(|_| CHANGED)?;
    if !meta.is_dir() || root.canonicalize().as_deref().ok() != Some(root) {
        return Err(CHANGED.into());
    }
    Ok((meta.dev(), meta.ino()))
}

fn label(value: &str) -> Result<String, String> {
    if let Some(file) = value.strip_prefix(CheckedInputs::TEST) {
        if file.ends_with(".swift") && displayable(file) && evidence::check_path(file).is_ok() {
            return Ok(value.to_owned());
        }
        return Err(INVALID.into());
    }
    if value == "Swift type check" {
        return Ok(CheckedInputs::SWIFT.into());
    }
    [CheckedInputs::PROJECT, "Library only", CheckedInputs::SWIFT]
        .into_iter()
        .find(|s| *s == value)
        .map(str::to_owned)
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
        if input["review"].as_str() != Some(review.id.to_string().as_str())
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
        let unresolved: Vec<_> = review.unresolved_checks().into_iter().collect();
        let correction = Correction::capture(review, input)?;
        let repair = if input["keepExcerpt"] == "yes" && input.get("repairSuite").is_some() {
            if correction.is_some() || review.local {
                return Err(INVALID.into());
            }
            let repair = Repair {
                suite: input["repairSuite"].as_str().ok_or(INVALID)?.into(),
                excerpt: input["repairExcerpt"].as_str().ok_or(INVALID)?.into(),
            };
            repair.validate(&unresolved)?;
            Some(repair)
        } else {
            None
        };
        let paused = Paused {
            sources: if let Some(list) = input.get("keepSources") {
                let sources = review.resume_sources.as_ref().ok_or(INVALID)?;
                if list.as_str() != Some(&json!(sources).to_string()) {
                    return Err("Review the source list again before saving.".into());
                }
                Some(sources.clone())
            } else {
                None
            },
            correction,
            repair,
            project: project(root)?,
            files: review.members().map(FileDraft::capture).collect(),
            transcript: transcript.to_owned(),
            history: history.to_owned(),
            interrupted: review.interrupted,
            unchanged: review.unchanged,
            local: review.local,
            unresolved,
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
    let paused: Paused = serde_json::from_str(&record.text).map_err(|_| INVALID)?;
    if !(1..=super::MAX_DRAFTS).contains(&paused.files.len()) {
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
    let mut context = json!({"transcript":paused.transcript, "history":paused.history});
    if let Some(repair) = &paused.repair {
        if paused.correction.is_some() || paused.local {
            return Err(INVALID.into());
        }
        repair.validate(&paused.unresolved)?;
        context["repairSuite"] = json!(repair.suite);
        context["repairExcerpt"] = json!(repair.excerpt);
    }
    if let Some(correction) = &paused.correction {
        let file = paused
            .files
            .get(correction.member)
            .filter(|_| correction.valid())
            .ok_or(INVALID)?;
        correction.show(&mut context, &file.file);
    }
    if op == "inspect_paused" {
        if input["summary"] == "yes" {
            // The landing view needs the exact names and revision to
            // offer resume. Leave saved text private until opened.
            if project(root)? != paused.project {
                return Err(CHANGED.into());
            }
            let status = if context["correctionFailure"].is_string() {
                "Correction interrupted · Earlier draft retired"
            } else if !paused.unresolved.is_empty() {
                "Check unresolved"
            } else if paused.interrupted {
                "Task interrupted"
            } else if paused.correction.is_some() {
                "Correction pending"
            } else {
                "Awaiting review"
            };
            return Ok(json!({"revision":record.revision,"files":names,"status":status}));
        }
        context["revision"] = json!(record.revision);
        context["files"] = json!(names);
        context["location"] = json!(path);
        return Ok(context);
    }
    if op != "resume_paused"
        || input["files"] != names
        || input["revision"] != record.revision
        || project(root)? != paused.project
    {
        return Err(CHANGED.into());
    }
    let mut drafts = paused.files.into_iter();
    let mut review = drafts.next().ok_or(INVALID)?.restore(root)?;
    for file in drafts {
        let next = file.restore(root)?;
        if next.target.creating() {
            return Err(INVALID.into());
        }
        review = review.with_related(next)?;
    }
    review.interrupted = paused.interrupted;
    review.resume_sources = paused.sources.filter(|s| s.valid() && !s.suggested);
    review.unchanged = paused.unchanged;
    review.local = paused.local;
    review.prior_failures = paused
        .unresolved
        .iter()
        .map(|s| label(s))
        .collect::<Result<BTreeSet<_>, _>>()?;
    // Pair first, then retire the joint review. A fresh review ID alone
    // must not revive the rejected proposal or clear its check reminder.
    review.retired = paused
        .correction
        .is_some_and(|draft| matches!(draft.state, CorrectionState::Retired(_)));
    let mut fields = review.fields();
    if let Value::Object(context) = context {
        fields.as_object_mut().ok_or(INVALID)?.extend(context);
    }
    // Moving back to memory consumes the slot once, after all files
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
    fn a_saved_list_previews_fresh_files_with_the_original_exclusions_only_after_a_new_request() {
        use crate::desktop::{
            dispatch, history::SavedTask, tests::DISPATCH_TEST, Session, SESSION,
        };
        let _guard = DISPATCH_TEST.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("local");
        for include in [false, true] {
            let mut review = draft(&root, "a.rs");
            review.target.task_files = Some("expired grant".into());
            review.interrupted = true;
            review.resume_sources = Some(SavedTask {
                goal: "update title".into(),
                suggested: false,
                paths: vec!["a.rs".into(), "context.rs".into(), "caller.rs".into()],
                targets: Some(vec![1, 3]),
            });
            fs::write(root.join("context.rs"), "old context").unwrap();
            fs::write(root.join("secret.rs"), "never selected").unwrap();
            fs::write(root.join("caller.rs"), "caller").unwrap();
            let fields = review.fields();
            let mut active = Some(review);
            let call = |a: &mut Option<Review>, v: Value| handle(&profile, &root, a, &v);
            let status = call(&mut active, json!({"op":"paused_status"})).unwrap();
            let mut save = json!({"op":"pause_review", "review":fields["review"],
                "revision":status["revision"], "transcript":"update title", "history":""});
            if include {
                save["keepSources"] = json!("changed");
                assert!(call(&mut active, save.clone()).is_err());
                save["keepSources"] = fields["resumeSources"].clone();
            }
            call(&mut active, save).unwrap();
            let stored = fs::read_to_string(status["location"].as_str().unwrap()).unwrap();
            assert_eq!(stored.contains("context.rs"), include);
            for absent in [
                "expired grant",
                "old context",
                "never selected",
                "secret.rs",
            ] {
                assert!(!stored.contains(absent));
            }
            let mut summary =
                call(&mut active, json!({"op":"inspect_paused","summary":"yes"})).unwrap();
            assert_eq!(summary["status"], "Task interrupted");
            assert_eq!(summary["files"], "a.rs");
            summary["op"] = json!("resume_paused");
            // Opening the review does not read any extra file.
            fs::rename(root.join("context.rs"), root.join("away")).unwrap();
            let restored = call(&mut active, summary).unwrap();
            assert_eq!(restored["resumeSources"].is_string(), include);
            assert!(restored["taskFiles"].is_null());
            if !include {
                continue;
            }
            let mut session = Session::default();
            session.open_threads(&root).unwrap();
            session.review = active;
            *SESSION.lock().unwrap() = session;
            let mut input = json!({"op":"snapshot","root":root,"scope":"","purpose":"task",
                "continueDraft":"saved","refresh":"","carry":"","iterative":"yes","related":"yes",
                "draftSet":"yes","newSource":"","answer":"update title","output":"",
                "replaceReview":restored["review"],"retryPaths":r#"["a.rs","context.rs","caller.rs"]"#});
            assert!(dispatch(&input).is_err());
            fs::write(root.join("context.rs"), "current text").unwrap();
            let mut wrong = input.clone();
            wrong["retryPaths"] = json!(r#"["a.rs","secret.rs","caller.rs"]"#);
            assert!(dispatch(&wrong).is_err());
            let preview = dispatch(&input).unwrap();
            assert!(preview["files"].as_str().unwrap().contains("current text"));
            assert!(!preview.to_string().contains("never selected"));
            assert_eq!(preview["targetNames"], "a.rs\ncaller.rs");
            assert_eq!(preview["resuming"], "yes");
            assert!(preview["testGrant"].is_null());
            input["op"] = json!("back");
            dispatch(&input).unwrap();
            let mut state = SESSION.lock().unwrap();
            assert!(state.review.is_some() && state.preview.is_none() && state.running.is_none());
            *state = Session::default();
        }
    }

    #[test]
    fn reopened_new_file_can_continue_without_disclosing_other_source() {
        use crate::desktop::{dispatch, tests::DISPATCH_TEST, Session, SESSION};
        let _guard = DISPATCH_TEST.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/private.rs"), "private text").unwrap();
        let draft = Edit::new_source(&root, "src/fresh.rs", "add module")
            .unwrap()
            .create("pub fn example() {}".into(), "", "task")
            .unwrap();
        let restored = FileDraft::capture(&draft).restore(&root).unwrap();
        let request = json!({"op":"snapshot","root":root,"scope":"","purpose":"task",
            "continueDraft":"originals","refresh":"","carry":"","iterative":"yes",
            "newSource":"src/fresh.rs","answer":"finish the new module","output":"",
            "replaceReview":restored.fields()["review"]});
        let mut session = Session::default();
        session.open_threads(&root).unwrap();
        session.review = Some(restored);
        *SESSION.lock().unwrap() = session;
        let mut wrong = request.clone();
        wrong["newSource"] = json!("src/other.rs");
        assert!(dispatch(&wrong).is_err());
        let preview = dispatch(&request).unwrap();
        assert_eq!(preview["targetNames"], "src/fresh.rs");
        assert!(preview["prompt"]
            .as_str()
            .unwrap()
            .contains("pub fn example"));
        assert!(!preview.to_string().contains("private"));
        assert!(!root.join("src/fresh.rs").exists());
        let mut state = SESSION.lock().unwrap();
        assert!(state.investigation.as_ref().unwrap().retry_task().is_none());
        *state = Session::default();
    }

    #[test]
    fn restored_creation_rechecks_absence_and_needs_new_approval() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let pending = Edit::new_source(&root, "src/fresh.rs", "add module")
            .unwrap()
            .create("pub fn example() {}".into(), "", "task")
            .unwrap();
        let restored = FileDraft::capture(&pending).restore(&root).unwrap();
        assert_eq!(restored.fields()["newSource"], "src/fresh.rs");
        assert_ne!(pending.fields()["review"], restored.fields()["review"]);
        assert!(restored.fields()["taskFiles"].is_null());
        fs::write(root.join("src/fresh.rs"), "unrelated").unwrap();
        assert!(FileDraft::capture(&pending).restore(&root).is_err());
    }

    #[test]
    fn incomplete_correction_state_is_never_an_unsent_draft() {
        let data = json!({"second":false,"diff_only":true,"note":"fix","excerpt":""});
        assert!(serde_json::from_value::<Correction>(data).is_err());
    }

    #[test]
    fn paused_retry_keeps_both_drafts_retired_until_a_new_correction() {
        for retry in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let profile = root.join("private");
            let mut pair = draft(&root, "a").with_related(draft(&root, "b")).unwrap();
            pair.target.task_files = Some("expired grant".into());
            pair.failed_checks.insert(CheckedInputs::PROJECT.into());
            let second = pair.related[0].id.to_string();
            pair.select_correction(Some(&second)).unwrap();
            let _ = pair.retire("earlier attempt".into());
            let mut active = Some(pair);
            let call = |a: &mut Option<Review>, v: Value| handle(&profile, &root, a, &v);
            let status = call(&mut active, json!({"op":"paused_status"})).unwrap();
            let mut save = json!({"op":"pause_review","revision":status["revision"],
                "review":active.as_ref().unwrap().fields()["review"], "transcript":"task", "history":"one failure"});
            // Dropping correction state cannot make a retired draft current again.
            assert!(call(&mut active, save.clone()).is_err());
            save["correctionMember"] = json!("other");
            save["correctionNote"] = json!("fix this");
            save["correctionFailure"] = json!("stream stopped");
            save["diffOnly"] = json!("yes");
            save["checkExcerpt"] = json!("selected error");
            save["keepExcerpt"] = json!("yes");
            assert!(call(&mut active, save.clone()).is_err());
            save["correctionMember"] = json!(second);
            call(&mut active, save).unwrap();
            let path = status["location"].as_str().unwrap();
            let record = fs::read_to_string(path).unwrap();
            for secret in ["expired grant", "earlier attempt", "unsent output"] {
                assert!(!record.contains(secret));
            }
            let mut open =
                call(&mut active, json!({"op":"inspect_paused","summary":"yes"})).unwrap();
            assert_eq!(open.as_object().unwrap().len(), 3);
            assert_eq!(open["files"], "a\nb");
            assert_eq!(
                open["status"],
                "Correction interrupted · Earlier draft retired"
            );
            let details = call(&mut active, json!({"op":"inspect_paused"})).unwrap();
            assert_eq!(details["revision"], open["revision"]);
            assert_eq!(details["correctionFile"], "b");
            assert_eq!(details["checkExcerpt"], "selected error");
            open["op"] = json!("resume_paused");
            fs::write(root.join("a"), "local work").unwrap();
            assert!(call(&mut active, open.clone()).is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), record);
            fs::write(root.join("a"), "before\nunchanged\n").unwrap();
            let mut restored = call(&mut active, open).unwrap();
            assert_eq!(restored["correctionFailure"], "stream stopped");
            assert_eq!(restored["correctionNote"], "fix this");
            assert_eq!(restored["correctionIndex"], "1");
            assert_eq!(restored["diffOnly"], "yes");
            assert!(restored.get("taskFiles").is_none());
            let mut pair = active.take().unwrap();
            let id = pair.id.to_string();
            assert!(pair.test_copy(&id, &root, "project").is_err());
            restored["approveAll"] = json!("yes");
            if !retry {
                assert!(pair.apply(&restored).is_err());
                assert_eq!(
                    fs::read_to_string(root.join("b")).unwrap(),
                    "before\nunchanged\n"
                );
                continue;
            }
            let new_second = pair.related[0].id.to_string();
            assert_ne!(second, new_second);
            assert!(pair.select_correction(Some(&second)).is_err());
            pair.select_correction(Some(&new_second)).unwrap();
            let prompt = pair.revision(&id, "new request", "").unwrap();
            for private in [
                "selected error",
                "fix this",
                "stream stopped",
                "one failure",
            ] {
                assert!(!prompt.contains(private));
            }
            let next = pair
                .retire("new request".into())
                .review_correction("<<<<<<< SEARCH\nafter\n=======\ncorrected\n>>>>>>> REPLACE")
                .unwrap();
            pair.accept_correction(next).unwrap();
            assert_ne!(pair.id.to_string(), id);
            assert!(pair.check_warning().is_some());
            let mut fresh = pair.fields();
            fresh["approveAll"] = json!("yes");
            pair.apply(&fresh).unwrap();
            assert_eq!(
                fs::read_to_string(root.join("a")).unwrap(),
                "after\nunchanged\n"
            );
            assert_eq!(
                fs::read_to_string(root.join("b")).unwrap(),
                "corrected\nunchanged\n"
            );
        }
    }

    #[test]
    fn unsent_correction_omits_check_output_without_a_separate_choice() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let mut active = Some(draft(&root, "a"));
        let status = handle(&profile, &root, &mut active, &json!({"op":"paused_status"})).unwrap();
        let id = active.as_ref().unwrap().id.to_string();
        let save = json!({"op":"pause_review","revision":status["revision"],"review":id,
            "transcript":"task", "history":"","correctionMember":id,"correctionNote":"new note",
            "checkExcerpt":"not selected"});
        handle(&profile, &root, &mut active, &save).unwrap();
        let record = fs::read_to_string(status["location"].as_str().unwrap()).unwrap();
        assert!(!record.contains("not selected"));
        let mut open = handle(
            &profile,
            &root,
            &mut active,
            &json!({"op":"inspect_paused"}),
        )
        .unwrap();
        assert_eq!(open["correctionNote"], "new note");
        assert!(open.get("correctionFailure").is_none());
        open["op"] = json!("resume_paused");
        let result = handle(&profile, &root, &mut active, &open).unwrap();
        assert_eq!(result["correctionNote"], "new note");
        assert!(!active.unwrap().retired);
    }

    #[test]
    fn third_file_correction_and_stale_middle_file_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let group = draft(&root, "a")
            .with_related(draft(&root, "b"))
            .unwrap()
            .with_related(draft(&root, "c"))
            .unwrap();
        let id = group.id.to_string();
        let member = group.related[1].id.to_string();
        let mut active = Some(group);
        let mut call = |input: Value| handle(&profile, &root, &mut active, &input);
        let status = call(json!({"op":"paused_status"})).unwrap();
        call(json!({"op":"pause_review","revision":status["revision"],"review":id,"transcript":"task","history":"","correctionMember":member,"correctionNote":"adjust last file"})).unwrap();
        let mut open = call(json!({"op":"inspect_paused"})).unwrap();
        assert_eq!(open["files"], "a\nb\nc");
        open["op"] = json!("resume_paused");
        fs::write(root.join("b"), "other work").unwrap();
        assert!(call(open.clone()).is_err());
        fs::write(root.join("b"), "before\nunchanged\n").unwrap();
        let fields = call(open).unwrap();
        assert_eq!(fields["correctionIndex"], "2");
        assert_ne!(fields["review"], id);
        let mut review = active.unwrap();
        assert!(!review.has_task_files());
        assert!(review.select_correction(Some(&member)).is_err());
        let middle = review.related[0].id.to_string();
        let mut changed = review
            .revise_locally(
                &json!({"review":fields["review"],"member":middle,"text":"revised\nunchanged\n"}),
            )
            .unwrap();
        assert_ne!(fields["review"], changed["review"]);
        changed["approveAll"] = json!("yes");
        review.apply_in(&changed, &profile).unwrap();
        for name in ["a", "c"] {
            assert_eq!(
                fs::read_to_string(root.join(name)).unwrap(),
                "after\nunchanged\n"
            );
        }
        assert_eq!(
            fs::read_to_string(root.join("b")).unwrap(),
            "revised\nunchanged\n"
        );
    }

    #[test]
    fn repair_excerpt_is_optional_and_never_a_live_result() {
        for (suite, swift) in [("cargo", false), ("swift", true)] {
            for keep in ["yes", "no"] {
                let dir = tempfile::tempdir().unwrap();
                let root = dir.path().canonicalize().unwrap();
                let profile = root.join("private");
                let mut review = draft(&root, "a").with_related(draft(&root, "b")).unwrap();
                review.record_task_check(CheckedInputs {
                    digest: "a".repeat(64),
                    success: false,
                    swift,
                    standalone: None,
                    parent_module: false,
                    library_only: false,
                });
                let id = review.id.to_string();
                let mut active = Some(review);
                let mut call = |input: Value| handle(&profile, &root, &mut active, &input);
                let status = call(json!({"op":"paused_status"})).unwrap();
                let save = json!({"op":"pause_review","review":id,"revision":status["revision"],
                    "transcript":"task","history":"failed","keepExcerpt":keep,
                    "repairSuite":suite,"repairExcerpt":"specific diagnostic"});
                if keep == "yes" {
                    for (key, value) in [
                        (
                            "repairSuite",
                            if swift { "cargo" } else { "swift" }.to_owned(),
                        ),
                        ("repairSuite", "other".to_owned()),
                        ("repairExcerpt", "x".repeat(2401)),
                        ("repairExcerpt", "line\0break".to_owned()),
                    ] {
                        let mut bad = save.clone();
                        bad[key] = json!(value);
                        assert!(call(bad).is_err());
                    }
                }
                call(save).unwrap();
                let stored = fs::read_to_string(status["location"].as_str().unwrap()).unwrap();
                assert_eq!(stored.contains("specific diagnostic"), keep == "yes");
                let mut open = call(json!({"op":"inspect_paused","summary":"yes"})).unwrap();
                assert_eq!(open["status"], "Check unresolved");
                assert!(open.get("repairExcerpt").is_none());
                open["op"] = json!("resume_paused");
                let restored = call(open).unwrap();
                if keep == "yes" {
                    assert_eq!(restored["repairSuite"], suite);
                    assert_eq!(restored["repairExcerpt"], "specific diagnostic");
                } else {
                    assert!(restored.get("repairSuite").is_none());
                    assert!(restored.get("repairExcerpt").is_none());
                }
                for field in ["taskFiles", "taskTested", "taskChecks", "checkExcerpt"] {
                    assert!(restored.get(field).is_none(), "{field}");
                }
                let review = active.unwrap();
                assert!(review.check_warning().unwrap().contains("Not rechecked"));
                assert!(review.checked.is_empty());
                assert_eq!(review.members().count(), 2);
            }
        }
    }

    #[test]
    fn move_pair_once_with_history_without_permissions_or_results() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("private");
        let mut pair = draft(&root, "a").with_related(draft(&root, "b")).unwrap();
        pair.interrupted = true;
        pair.unchanged = true;
        pair.target.task_files = Some("old task grant".into());
        pair.record_check(
            &pair.id.to_string(),
            CheckedInputs {
                digest: "e".repeat(64),
                success: false,
                swift: false,
                standalone: None,
                parent_module: false,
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
        assert_eq!(restored["interrupted"], "yes");
        assert_eq!(restored["unchanged"], "yes");
        assert!(restored["checkWarning"]
            .as_str()
            .unwrap()
            .contains("Unfinished"));
        assert!(restored.get("taskFiles").is_none());
        assert!(restored["checkWarning"]
            .as_str()
            .unwrap()
            .contains("Not rechecked"));
        let pair = active.take().unwrap();
        assert!(pair.checked.is_empty());
        assert!(call(&mut active, open).is_err());
        assert_eq!(
            fs::read_to_string(root.join("b")).unwrap(),
            "before\nunchanged\n"
        );
        restored["approveAll"] = json!("yes");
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

    #[test]
    fn earlier_swift_failures_keep_their_reminder_until_a_new_check() {
        assert_eq!(label("Swift type check").unwrap(), CheckedInputs::SWIFT);
        assert_eq!(label(CheckedInputs::SWIFT).unwrap(), CheckedInputs::SWIFT);
        assert!(label("Unknown check").is_err());
    }

    #[test]
    fn compilation_or_another_program_cannot_clear_a_test_failure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut review = draft(&root, "A.swift");
        let check = |program: Option<&str>, success| CheckedInputs {
            digest: "d".repeat(64),
            swift: true,
            library_only: false,
            parent_module: false,
            standalone: program.map(str::to_owned),
            success,
        };
        let file = "ui/tests/First.swift";
        review.record_task_check(check(None, false));
        review.record_task_check(check(Some(file), false));
        assert!(review.unresolved_checks().contains(CheckedInputs::SWIFT));
        let saved = review.unresolved_checks();
        review = draft(&root, "B.swift");
        review.prior_failures = saved.iter().map(|value| label(value).unwrap()).collect();
        review.record_task_check(check(None, true));
        review.record_task_check(check(Some("ui/tests/Other.swift"), true));
        assert!(review.check_warning().unwrap().contains(file));
        review.record_task_check(check(Some(file), true));
        assert!(review.check_warning().is_none());
        assert!(label("Swift test · ../Escape.swift").is_err());
    }

    #[test]
    fn local_revision_replaces_joint_approval_and_keeps_failure_reminders_across_pause() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("profile");
        let mut pair = draft(&root, "a").with_related(draft(&root, "b")).unwrap();
        pair.interrupted = true;
        pair.explain("earlier summary");
        let id = pair.id.to_string();
        pair.record_check(
            &id,
            CheckedInputs {
                digest: "c".repeat(64),
                success: false,
                swift: false,
                standalone: None,
                parent_module: false,
                library_only: true,
            },
        );
        let previous = pair.fields();
        let member = pair.related[0].id.to_string();
        let change = json!({"review":id,"member":member,"text":"my draft\n"});
        let fields = pair.revise_locally(&change).unwrap();
        assert_ne!(fields["review"], previous["review"]);
        assert_eq!(fields["local"], "yes");
        assert!(fields["explanation"].is_null());
        assert!(fields["checkWarning"]
            .as_str()
            .unwrap()
            .contains("Not rechecked"));
        assert!(pair.checked.is_empty());
        assert_eq!(pair.related[0].proposed.text, "my draft\n");
        assert_eq!(fields["proposed"], previous["proposed"]);
        assert!(pair.revise_locally(&change).is_err());
        assert!(pair
            .revision(fields["review"].as_str().unwrap(), "send", "")
            .is_err());
        let mut active = Some(pair);
        let status = handle(&profile, &root, &mut active, &json!({"op":"paused_status"})).unwrap();
        let save = json!({"op":"pause_review","review":fields["review"],"revision":status["revision"],"transcript":"edited here","history":""});
        handle(&profile, &root, &mut active, &save).unwrap();
        let mut open = handle(
            &profile,
            &root,
            &mut active,
            &json!({"op":"inspect_paused"}),
        )
        .unwrap();
        open["op"] = json!("resume_paused");
        let mut restored = handle(&profile, &root, &mut active, &open).unwrap();
        assert_eq!(restored["local"], "yes");
        assert_eq!(restored["interrupted"], "yes");
        restored["approveAll"] = json!("yes");
        active.unwrap().apply(&restored).unwrap();
        assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "my draft\n");
    }

    #[test]
    fn invalid_local_changes_do_not_retire_a_review_or_revive_an_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut review = draft(&root, "file.rs");
        let id = review.id.to_string();
        let fields = review.fields();
        for text in [
            "",
            "after\nunchanged\n",
            "bad\r\n",
            "no newline",
            "before\nunchanged\n",
        ] {
            assert!(review
                .revise_locally(&json!({"review":id,"member":id,"text":text}))
                .is_err());
            assert_eq!(review.fields(), fields);
        }
        let change = json!({"review":id,"member":id,"text":"fn locally() {}\n"});
        let revised = review.revise_locally(&change).unwrap();
        assert_eq!(revised["proposed"], "fn locally() {}\n");
        assert!(review.apply(&fields).is_err());
        assert_eq!(
            fs::read_to_string(root.join("file.rs")).unwrap(),
            "before\nunchanged\n"
        );
        let mut retired = draft(&root, "retired");
        let id = retired.id.to_string();
        retired.retire("try again".into());
        assert!(retired
            .revise_locally(&json!({"review":id,"member":id,"text":"manual\n"}))
            .is_err());
    }
}

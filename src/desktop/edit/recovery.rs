//! A two-file save has no atomic rename spanning both paths. Persist only
//! enough to recognize the outcome, plus an optional remaining draft.
//! The record is never authority to read project files or continue a write.
use super::{displayable, file_snapshot, Review, EDIT_CAP};
use crate::desktop::evidence;
use crate::{project_file, read_record, save_record, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const STALE: &str = "The unfinished save or the files changed. Compare both again.";
const INVALID: &str = "Could not verify the local recovery record. It was left in place.";
type Identity = (u64, u64);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    file: String,
    original: String,
    approved: String,
    identity: Identity,
}

impl Member {
    fn capture(item: &Review) -> Result<Self, String> {
        Ok(Self {
            file: item.target.file.clone(),
            original: sha256_hex(item.target.original.as_bytes()),
            approved: sha256_hex(item.proposed.text.as_bytes()),
            identity: item.target.pin.identity().ok_or(INVALID)?,
        })
    }

    fn observe(&self, root: &Path, project: Identity) -> Seen {
        let Ok((identity, bytes)) = file_snapshot(root, project, &self.file) else {
            return Seen::Unavailable;
        };
        let digest = sha256_hex(&bytes);
        if digest == self.approved {
            Seen::Approved(identity)
        } else if digest == self.original && identity == self.identity {
            String::from_utf8(bytes)
                .map(Seen::Original)
                .unwrap_or(Seen::Unavailable)
        } else {
            Seen::Changed
        }
    }
}

enum Seen {
    Approved(Identity),
    Original(String),
    Changed,
    Unavailable,
}

impl Seen {
    fn label(&self) -> &'static str {
        match self {
            Self::Original(_) => "Still the original",
            Self::Approved(_) => "Matches approved contents",
            Self::Changed => "Different contents or replaced file",
            Self::Unavailable => "Could not verify",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    project: Identity,
    first: Member,
    staged_first: Identity,
    second: Member,
    draft: Option<String>,
    warning: Option<String>,
}

impl Pair {
    fn names(&self) -> String {
        format!("{}\n{}", self.first.file, self.second.file)
    }

    fn compare(&self, root: &Path) -> (Value, Option<String>) {
        let first = self.first.observe(root, self.project);
        let second = self.second.observe(root, self.project);
        let first_status = match first {
            Seen::Approved(id) if id != self.staged_first => {
                "Contents match, but the file was replaced. Recovery cannot verify the original save. Review both files and start a fresh edit if needed."
            }
            _ => first.label(),
        };
        let mut report = json!({"summary":format!("{} · {}\n{} · {}", self.first.file,first_status,self.second.file,second.label())});
        if let Some(warning) = &self.warning {
            report["warning"] = json!(warning);
        }
        if let (Seen::Approved(id), Seen::Original(original), Some(proposed)) =
            (first, second, &self.draft)
        {
            if id == self.staged_first
                && proposed.len() < EDIT_CAP
                && !proposed.trim().is_empty()
                && displayable(proposed)
                && displayable(&original)
                && sha256_hex(proposed.as_bytes()) == self.second.approved
                && proposed.ends_with('\n') == original.ends_with('\n')
            {
                if let Some((diff, _)) = crate::diff::bounded_diff(&original, proposed, 16_000_000)
                {
                    report["diff"] = json!(diff);
                    report["proposed"] = json!(proposed);
                    report["remaining"] = json!(self.second.file);
                    return (report, Some(original));
                }
            }
        }
        (report, None)
    }
}

pub(super) struct Record {
    path: PathBuf,
    revision: String,
    text: String,
}

impl Record {
    fn open(profile: &Path, root: &Path) -> Result<Self, String> {
        let path = project_file(profile, root, ".paired-save-v1.json").map_err(|_| INVALID)?;
        match path.symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.nlink() == 1 && meta.len() < 4 * 1024 * 1024 => (),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(INVALID.into()),
        }
        let (record, _) = read_record(&path).map_err(|_| INVALID)?;
        Ok(Self {
            path,
            revision: record.revision,
            text: record.text,
        })
    }

    fn update(&mut self, profile: &Path, text: &str) -> Result<(), String> {
        let saved = save_record(self.path.clone(), profile, text, &self.revision, None)
            .map_err(|e| e.to_string())?;
        if saved.text != text {
            return Err(INVALID.into());
        }
        self.revision = saved.revision;
        self.text = saved.text;
        Ok(())
    }

    pub(super) fn begin(
        profile: &Path,
        first: &Review,
        second: &Review,
        staged: &std::fs::File,
        keep: bool,
    ) -> Result<Self, String> {
        let root = &first.target.root;
        let mut record = Self::open(profile, root)?;
        if !record.text.is_empty() {
            return Err("Resolve the previous two-file save before applying another pair.".into());
        }
        let project = root.metadata().map_err(|_| INVALID)?;
        let meta = staged.metadata().map_err(|_| INVALID)?;
        let pair = Pair {
            project: (project.dev(), project.ino()),
            first: Member::capture(first)?,
            staged_first: (meta.dev(), meta.ino()),
            second: Member::capture(second)?,
            draft: keep.then(|| second.proposed.text.clone()),
            warning: first.check_warning(),
        };
        let text = serde_json::to_string(&pair).map_err(|_| INVALID)?;
        record.update(profile, &text)?;
        Ok(record)
    }

    pub(super) fn check_first(&self, root: &Path) -> Result<(), String> {
        let pair: Pair = serde_json::from_str(&self.text).map_err(|_| INVALID)?;
        if matches!(pair.first.observe(root, pair.project),Seen::Approved(id) if id==pair.staged_first)
        {
            Ok(())
        } else {
            Err("The first file could not be verified. The second was left untouched. Inspect the unfinished save.".into())
        }
    }

    pub(super) fn finish(mut self, profile: &Path) -> Result<(), String> {
        self.update(profile, "")
    }
}

pub(in crate::desktop) fn handle(
    profile: &Path,
    root: &Path,
    input: &Value,
) -> Result<Value, String> {
    let op = input["op"].as_str().ok_or(INVALID)?;
    // Exclude an in-flight pair, even when neither file is at the root.
    let mut locks = super::DirectoryLocks::default();
    if matches!(op, "finish_save" | "clear_save") {
        locks.add(root)?;
    }
    let record = Record::open(profile, root)?;
    if op == "save_status" {
        return Ok(json!({"unfinished":if record.text.is_empty(){"no"}else{"yes"}}));
    }
    if record.text.is_empty() {
        return Err("No unfinished save in this project.".into());
    }
    let pair: Pair = serde_json::from_str(&record.text).map_err(|_| INVALID)?;
    for member in [&pair.first, &pair.second] {
        evidence::check_path(&member.file)?;
        if !displayable(&member.file) {
            return Err(INVALID.into());
        }
    }
    if pair.first.file == pair.second.file {
        return Err(INVALID.into());
    }
    if op == "inspect_save" {
        return Ok(
            json!({"revision":record.revision,"files":pair.names(),"draft":if pair.draft.is_some(){"yes"}else{"no"}}),
        );
    }
    if input["revision"] != record.revision || input["files"] != pair.names() {
        return Err(STALE.into());
    }
    if op == "clear_save" {
        record.finish(profile)?;
        return Ok(json!({"status":"Recovery record cleared. No project files were changed."}));
    }
    if op == "compare_save" {
        return Ok(pair.compare(root).0);
    }
    if op != "finish_save" || input["approveRemaining"] != "yes" {
        return Err(STALE.into());
    }
    for name in [&pair.first.file, &pair.second.file] {
        locks.add(root.join(name).parent().ok_or(INVALID)?)?;
    }
    let (report, original) = pair.compare(root);
    let original = original.ok_or(STALE)?;
    for key in ["summary", "warning", "diff", "remaining", "proposed"] {
        if report[key] != input[key] {
            return Err(STALE.into());
        }
    }
    let proposal = pair.draft.as_deref().ok_or(STALE)?;
    let change = crate::stage_with_cap(
        root,
        pair.second.file.as_ref(),
        &original,
        proposal,
        EDIT_CAP,
    )
    .map_err(|e| e.to_string())?;
    if !matches!(pair.first.observe(root,pair.project),Seen::Approved(id) if id==pair.staged_first)
        || !matches!(pair.second.observe(root, pair.project), Seen::Original(_))
    {
        return Err(STALE.into());
    }
    change.commit().map_err(|e| e.to_string())?;
    if !matches!(pair.first.observe(root, pair.project), Seen::Approved(_))
        || !matches!(pair.second.observe(root, pair.project), Seen::Approved(_))
    {
        return Err("Saved the remaining file but could not verify both. Compare again.".into());
    }
    record.finish(profile).map_err(|_| {
        "Both files matched after saving. The recovery record could not be cleared."
    })?;
    Ok(
        json!({"status":format!("Saved {}. Both files matched their approved contents at readback. No tests ran.",pair.second.file)}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::edit::Edit;
    use std::fs;

    fn prepared(root: &Path) -> Review {
        let make = |file: &str, proposed: &str| {
            fs::write(root.join(file), "initial body").unwrap();
            Edit::open(root, file, "private instruction", "", "")
                .unwrap()
                .review(&json!({"first":1,"last":1,"lines":[proposed]}).to_string())
                .unwrap()
        };
        fs::create_dir(root.join("sub")).unwrap();
        make("one", "replacement A")
            .with_related(make("sub/two", "replacement B"))
            .unwrap()
    }

    // Stop the same staging protocol at each boundary. Let all in-memory
    // state go out of scope before using the recovery commands.
    fn interrupted(root: &Path, profile: &Path, count: usize, keep: bool) {
        let first = prepared(root);
        let second = first.related.as_deref().unwrap();
        let stage = |item: &Review| {
            crate::stage_with_cap(
                root,
                item.target.file.as_ref(),
                "initial body",
                &item.proposed.text,
                EDIT_CAP,
            )
            .unwrap()
        };
        let a = stage(&first);
        let b = stage(second);
        Record::begin(profile, &first, second, a.temp_file.as_file(), keep).unwrap();
        if count > 0 {
            a.commit().unwrap();
        }
        if count > 1 {
            b.commit().unwrap();
        }
    }

    fn preview(root: &Path, profile: &Path) -> Value {
        let mut input = handle(profile, root, &json!({"op":"inspect_save"})).unwrap();
        assert_eq!(input["files"], "one\nsub/two");
        assert!(input.get("proposed").is_none());
        input["op"] = json!("compare_save");
        let report = handle(profile, root, &input).unwrap();
        input
            .as_object_mut()
            .unwrap()
            .extend(report.as_object().unwrap().clone());
        input
    }

    #[test]
    fn interruption_evidence_alone_never_writes_or_resumes() {
        for n in 0..=2 {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let profile = root.join("profile");
            interrupted(&root, &profile, n, false);
            let stored = Record::open(&profile, &root).unwrap();
            for private in ["initial body", "replacement", "private instruction"] {
                assert!(!stored.text.contains(private));
            }
            let mut input = preview(&root, &profile);
            let summary = input["summary"].as_str().unwrap();
            assert_eq!(summary.matches("Matches approved").count(), n);
            assert_eq!(summary.matches("Still the original").count(), 2 - n);
            assert!(input.get("diff").is_none());
            input["op"] = json!("finish_save");
            input["approveRemaining"] = json!("yes");
            assert!(handle(&profile, &root, &input).is_err());
            input["op"] = json!("clear_save");
            let mut stale = input.clone();
            stale["revision"] = json!("stale");
            assert!(handle(&profile, &root, &stale).is_err());
            handle(&profile, &root, &input).unwrap();
            assert!(Record::open(&profile, &root).unwrap().text.is_empty());
            assert_eq!(
                fs::read_to_string(root.join("one")).unwrap(),
                if n > 0 {
                    "replacement A"
                } else {
                    "initial body"
                }
            );
            assert_eq!(
                fs::read_to_string(root.join("sub/two")).unwrap(),
                if n > 1 {
                    "replacement B"
                } else {
                    "initial body"
                }
            );
        }
    }

    #[test]
    fn remaining_draft_needs_exact_approval_and_both_file_identities() {
        for case in [
            "one",
            "sub/two",
            "first replaced",
            "second replaced",
            "approve",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let profile = root.join("profile");
            interrupted(&root, &profile, 1, true);
            let mut input = preview(&root, &profile);
            assert_eq!(input["proposed"], "replacement B");
            input["op"] = json!("finish_save");
            assert!(handle(&profile, &root, &input).is_err());
            input["approveRemaining"] = json!("yes");
            for field in [
                "files",
                "revision",
                "diff",
                "remaining",
                "proposed",
                "summary",
                "warning",
            ] {
                let mut wrong = input.clone();
                wrong[field] = json!("different");
                assert!(handle(&profile, &root, &wrong).is_err(), "{field}");
            }
            assert_eq!(
                fs::read_to_string(root.join("sub/two")).unwrap(),
                "initial body"
            );
            match case {
                "approve" => {
                    handle(&profile, &root, &input).unwrap();
                    assert!(handle(&profile, &root, &input).is_err());
                    assert_eq!(
                        fs::read_to_string(root.join("sub/two")).unwrap(),
                        "replacement B"
                    );
                    assert!(Record::open(&profile, &root).unwrap().text.is_empty());
                    continue;
                }
                "one" | "sub/two" => fs::write(root.join(case), "intervening work").unwrap(),
                _ => {
                    let file = root.join(if case == "first replaced" {
                        "one"
                    } else {
                        "sub/two"
                    });
                    fs::rename(&file, root.join("previous")).unwrap();
                    fs::copy(root.join("previous"), file).unwrap();
                }
            }
            let before = [root.join("one"), root.join("sub/two")].map(|p| fs::read(p).unwrap());
            assert!(handle(&profile, &root, &input).is_err(), "{case}");
            let current = preview(&root, &profile);
            assert!(current.get("proposed").is_none());
            if case == "first replaced" {
                assert!(current["summary"]
                    .as_str()
                    .unwrap()
                    .contains("Contents match, but the file was replaced"));
                assert!(current.get("remaining").is_none());
            }
            assert_eq!(
                before,
                [root.join("one"), root.join("sub/two")].map(|p| fs::read(p).unwrap())
            );
        }
    }

    #[test]
    fn ordinary_save_clears_after_readback_and_preserves_an_unresolved_record() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("profile");
        let pair = prepared(&root);
        let mut input = pair.fields();
        input["approveBoth"] = json!("yes");
        input["keepRemaining"] = json!("yes");
        pair.apply_in(&input, &profile).unwrap();
        assert!(Record::open(&profile, &root).unwrap().text.is_empty());

        let other = tempfile::tempdir().unwrap();
        let root = other.path().canonicalize().unwrap();
        interrupted(&root, &profile, 0, true);
        let old = Record::open(&profile, &root).unwrap().revision;
        let make = |file| {
            Edit::open(&root, file, "new task", "", "")
                .unwrap()
                .review(r#"{"first":1,"last":1,"lines":["another"]}"#)
                .unwrap()
        };
        let pair = make("one").with_related(make("sub/two")).unwrap();
        let mut input = pair.fields();
        input["approveBoth"] = json!("yes");
        assert!(pair.apply_in(&input, &profile).is_err());
        assert_eq!(
            fs::read_to_string(root.join("one")).unwrap(),
            "initial body"
        );
        assert_eq!(Record::open(&profile, &root).unwrap().revision, old);
    }
}

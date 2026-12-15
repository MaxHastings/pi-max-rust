//! No atomic rename spans multiple paths. Persist only
//! enough to recognize the outcome, plus optional remaining drafts.
//! The record is never authority to read project files or continue a write.
use super::{displayable, file_snapshot, Review, EDIT_CAP};
use crate::desktop::evidence;
use crate::{project_file, read_record, save_record, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const STALE: &str = "The unfinished save or the files changed. Compare the files again.";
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
struct Entry {
    member: Member,
    staged: Option<Identity>,
    draft: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    project: Identity,
    entries: Vec<Entry>,
    warning: Option<String>,
}

fn identity(file: &std::fs::File) -> Result<Identity, String> {
    let meta = file.metadata().map_err(|_| INVALID)?;
    Ok((meta.dev(), meta.ino()))
}

impl Save {
    fn read(text: &str) -> Result<Self, String> {
        // Version one only recorded the staged identity of the first file.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Pair {
            project: Identity,
            first: Member,
            staged_first: Identity,
            second: Member,
            draft: Option<String>,
            warning: Option<String>,
        }
        let saved: Self = match serde_json::from_str(text) {
            Ok(save) => save,
            Err(_) => {
                let pair: Pair = serde_json::from_str(text).map_err(|_| INVALID)?;
                Self {
                    project: pair.project,
                    entries: vec![
                        Entry {
                            member: pair.first,
                            staged: Some(pair.staged_first),
                            draft: None,
                        },
                        Entry {
                            member: pair.second,
                            staged: None,
                            draft: pair.draft,
                        },
                    ],
                    warning: pair.warning,
                }
            }
        };
        if !(2..=super::MAX_DRAFTS).contains(&saved.entries.len()) {
            return Err(INVALID.into());
        }
        let mut names = std::collections::BTreeSet::new();
        for item in &saved.entries {
            let path = &item.member.file;
            evidence::check_path(path)?;
            if !displayable(path) || !names.insert(path) {
                return Err(INVALID.into());
            }
        }
        Ok(saved)
    }

    fn names(&self) -> String {
        self.entries
            .iter()
            .map(|item| item.member.file.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn check_prefix(&self, root: &Path, count: usize) -> Result<(), String> {
        for item in self.entries.get(..count).ok_or(INVALID)? {
            if !matches!(item.member.observe(root,self.project),Seen::Approved(id) if Some(id)==item.staged)
            {
                return Err(format!("Could not verify the save of {}. Inspect the unfinished save before continuing.",item.member.file));
            }
        }
        Ok(())
    }

    // Only a verified prefix followed exclusively by unchanged originals is
    // resumable. Any gap, replacement or missing draft disables the whole action.
    fn compare(&self, root: &Path) -> (Value, Vec<String>) {
        let mut statuses = Vec::new();
        let mut originals = Vec::new();
        let mut prefix = 0;
        for entry in &self.entries {
            let seen = entry.member.observe(root, self.project);
            let mut label = seen.label();
            match seen {
                Seen::Approved(id) if Some(id) != entry.staged => {
                    label =
                        "Contents match, but the file was replaced or its save identity is unknown."
                }
                Seen::Approved(_) if originals.is_empty() => prefix += 1,
                Seen::Original(text) => originals.push(text),
                _ => (),
            }
            statuses.push(format!("{} · {label}", entry.member.file));
        }
        let mut report = json!({"summary":statuses.join("\n")});
        if let Some(warning) = &self.warning {
            report["warning"] = json!(warning);
        }
        if prefix == 0 || originals.is_empty() || prefix + originals.len() != self.entries.len() {
            return (report, vec![]);
        }
        let mut paths = Vec::new();
        let mut diffs = Vec::new();
        let mut proposals = Vec::new();
        for (entry, original) in self.entries[prefix..].iter().zip(&originals) {
            let Some(proposed) = &entry.draft else {
                return (report, vec![]);
            };
            if proposed.len() >= EDIT_CAP
                || proposed.trim().is_empty()
                || !displayable(proposed)
                || !displayable(original)
                || sha256_hex(proposed.as_bytes()) != entry.member.approved
                || proposed.ends_with('\n') != original.ends_with('\n')
            {
                return (report, vec![]);
            }
            let Some((diff, _)) = crate::diff::bounded_diff(original, proposed, 16_000_000) else {
                return (report, vec![]);
            };
            let path = &entry.member.file;
            let heading = if originals.len() > 1 {
                format!("── {path} ──\n")
            } else {
                String::new()
            };
            paths.push(path.as_str());
            diffs.push(format!("{heading}{diff}"));
            proposals.push(format!("{heading}{proposed}"));
        }
        report["diff"] = json!(diffs.join("\n\n"));
        report["proposed"] = json!(proposals.join("\n\n"));
        report["remaining"] = json!(paths.join("\n"));
        (report, originals)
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

    fn store(&mut self, profile: &Path, save: &Save) -> Result<(), String> {
        let text = serde_json::to_string(save).map_err(|_| INVALID)?;
        if json!({"text":text}).to_string().len() >= 4 * 1024 * 1024 {
            return Err("The drafts exceed local recovery storage. Turn off keeping draft copies or reduce their size.".into());
        }
        self.update(profile, &text)
    }

    pub(super) fn begin<'a>(
        profile: &Path,
        first: &Review,
        staged: impl IntoIterator<Item = &'a std::fs::File>,
        keep: bool,
    ) -> Result<Self, String> {
        let root = &first.target.root;
        let mut record = Self::open(profile, root)?;
        if !record.text.is_empty() {
            return Err("Resolve the previous unfinished save before applying more files.".into());
        }
        let project = root.metadata().map_err(|_| INVALID)?;
        let mut entries = Vec::new();
        let mut staged = staged.into_iter();
        for review in first.members() {
            entries.push(Entry {
                member: Member::capture(review)?,
                staged: Some(identity(staged.next().ok_or(INVALID)?)?),
                draft: (keep && !entries.is_empty()).then(|| review.proposed.text.clone()),
            });
        }
        if staged.next().is_some() {
            return Err(INVALID.into());
        }
        let save = Save {
            project: (project.dev(), project.ino()),
            entries,
            warning: first.check_warning(),
        };
        record.store(profile, &save)?;
        Ok(record)
    }

    pub(super) fn check_prefix(&self, root: &Path, count: usize) -> Result<(), String> {
        Save::read(&self.text)?.check_prefix(root, count)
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
    // Exclude an in-flight save, even when every file is nested.
    let mut locks = super::DirectoryLocks::default();
    if matches!(op, "finish_save" | "clear_save") {
        locks.add(root)?;
    }
    let mut record = Record::open(profile, root)?;
    if op == "save_status" {
        return Ok(json!({"unfinished":if record.text.is_empty(){"no"}else{"yes"}}));
    }
    if record.text.is_empty() {
        return Err("No unfinished save in this project.".into());
    }
    let mut save = Save::read(&record.text)?;
    if op == "inspect_save" {
        return Ok(
            json!({"revision":record.revision,"files":save.names(),"draft":if save.entries.iter().skip(1).all(|m|m.draft.is_some()){"yes"}else{"no"}}),
        );
    }
    if input["revision"] != record.revision || input["files"] != save.names() {
        return Err(STALE.into());
    }
    if op == "clear_save" {
        record.finish(profile)?;
        return Ok(json!({"status":"Recovery record cleared. No project files were changed."}));
    }
    if op == "compare_save" {
        return Ok(save.compare(root).0);
    }
    if op != "finish_save" || input["approveRemaining"] != "yes" {
        return Err(STALE.into());
    }
    for entry in &save.entries {
        locks.add(root.join(&entry.member.file).parent().ok_or(INVALID)?)?;
    }
    let (report, originals) = save.compare(root);
    if originals.is_empty() {
        return Err(STALE.into());
    }
    for key in ["summary", "warning", "diff", "remaining", "proposed"] {
        if report[key] != input[key] {
            return Err(STALE.into());
        }
    }
    let prefix = save.entries.len() - originals.len();
    let mut staged = Vec::new();
    for (entry, original) in save.entries[prefix..].iter_mut().zip(&originals) {
        let change = crate::stage_with_cap(
            root,
            entry.member.file.as_ref(),
            original,
            entry.draft.as_deref().ok_or(STALE)?,
            EDIT_CAP,
        )
        .map_err(|e| e.to_string())?;
        entry.staged = Some(identity(change.temp_file.as_file())?);
        staged.push(change);
    }
    // Persist the fresh staging identities before any rename so a second
    // interruption can be recognized without restoring write authority.
    record.store(profile, &save)?;
    for (i, change) in staged.into_iter().enumerate() {
        save.check_prefix(root, prefix + i)?;
        if !matches!(
            save.entries[prefix + i].member.observe(root, save.project),
            Seen::Original(_)
        ) {
            return Err(STALE.into());
        }
        change.commit().map_err(|e| e.to_string())?;
    }
    save.check_prefix(root, save.entries.len())?;
    record
        .finish(profile)
        .map_err(|_| "The files matched after saving. The recovery record could not be cleared.")?;
    Ok(json!({"status":"All files matched their approved contents at readback. No tests ran."}))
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

    fn group(root: &Path) -> Review {
        let first = prepared(root);
        fs::write(root.join("three"), "initial body").unwrap();
        first
            .with_related(
                Edit::open(root, "three", "change the third", "", "")
                    .unwrap()
                    .review(r#"{"first":1,"last":1,"lines":["replacement C"]}"#)
                    .unwrap(),
            )
            .unwrap()
    }

    #[test]
    fn changed_last_original_or_missing_member_stops_the_entire_apply() {
        for stale in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let review = group(&root);
            let mut input = review.fields();
            input["approveAll"] = json!("yes");
            if stale {
                fs::write(root.join("three"), "user work").unwrap();
            } else {
                let mut members: Vec<Value> =
                    serde_json::from_str(input["companions"].as_str().unwrap()).unwrap();
                members.pop();
                input["companions"] = json!(json!(members).to_string());
            }
            assert!(review.apply_in(&input, &root.join("profile")).is_err());
            for file in ["one", "sub/two"] {
                assert_eq!(fs::read_to_string(root.join(file)).unwrap(), "initial body");
            }
            assert_eq!(
                fs::read_to_string(root.join("three")).unwrap(),
                if stale { "user work" } else { "initial body" }
            );
        }
    }

    #[test]
    fn interrupted_group_rechecks_every_path_and_only_resumes_the_remaining_files() {
        for (count, replace) in [(0, false), (1, false), (2, false), (2, true), (3, false)] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let profile = root.join("profile");
            {
                let first = group(&root);
                let staged: Vec<_> = first
                    .members()
                    .map(|r| r.target.stage(&r.proposed.text).unwrap())
                    .collect();
                let record =
                    Record::begin(&profile, &first, staged.iter().map(|c| c.file()), true).unwrap();
                for change in staged.into_iter().take(count) {
                    change.commit().unwrap();
                }
                record.check_prefix(&root, count).unwrap();
            }
            let mut input = handle(&profile, &root, &json!({"op":"inspect_save"})).unwrap();
            assert_eq!(input["files"], "one\nsub/two\nthree");
            input["op"] = json!("compare_save");
            let report = handle(&profile, &root, &input).unwrap();
            if count == 0 || count == 3 {
                assert!(report["remaining"].is_null());
                continue;
            }
            assert_eq!(
                report["remaining"],
                if count == 1 {
                    "sub/two\nthree"
                } else {
                    "three"
                }
            );
            input
                .as_object_mut()
                .unwrap()
                .extend(report.as_object().unwrap().clone());
            input["op"] = json!("finish_save");
            input["approveRemaining"] = json!("yes");
            let mut changed = input.clone();
            changed["diff"] = json!("different");
            assert!(handle(&profile, &root, &changed).is_err());
            if replace {
                fs::write(root.join("other"), "replacement B").unwrap();
                fs::rename(root.join("other"), root.join("sub/two")).unwrap();
                assert!(handle(&profile, &root, &input).is_err());
                assert_eq!(
                    fs::read_to_string(root.join("three")).unwrap(),
                    "initial body"
                );
                continue;
            }
            handle(&profile, &root, &input).unwrap();
            assert!(Record::open(&profile, &root).unwrap().text.is_empty());
            for (name, suffix) in [("one", "A"), ("sub/two", "B"), ("three", "C")] {
                assert_eq!(
                    fs::read_to_string(root.join(name)).unwrap(),
                    format!("replacement {suffix}")
                );
            }
        }
    }

    #[test]
    fn reads_a_previous_two_file_save_without_losing_its_identity_checks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let profile = root.join("profile");
        interrupted(&root, &profile, 1, true);
        let mut record = Record::open(&profile, &root).unwrap();
        let save = Save::read(&record.text).unwrap();
        let legacy = json!({"project":save.project,"first":save.entries[0].member,"second":save.entries[1].member,"staged_first":save.entries[0].staged,"draft":save.entries[1].draft,"warning":null});
        record.update(&profile, &legacy.to_string()).unwrap();
        let mut input = preview(&root, &profile);
        input["op"] = json!("finish_save");
        input["approveRemaining"] = json!("yes");
        handle(&profile, &root, &input).unwrap();
        assert_eq!(
            fs::read_to_string(root.join("sub/two")).unwrap(),
            "replacement B"
        );
    }

    // Stop the same staging protocol at each boundary. Let all in-memory
    // state go out of scope before using the recovery commands.
    fn interrupted(root: &Path, profile: &Path, count: usize, keep: bool) {
        let first = prepared(root);
        let second = &first.related[0];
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
        Record::begin(
            profile,
            &first,
            [a.temp_file.as_file(), b.temp_file.as_file()],
            keep,
        )
        .unwrap();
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
        input["approveAll"] = json!("yes");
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
        input["approveAll"] = json!("yes");
        assert!(pair.apply_in(&input, &profile).is_err());
        assert_eq!(
            fs::read_to_string(root.join("one")).unwrap(),
            "initial body"
        );
        assert_eq!(Record::open(&profile, &root).unwrap().revision, old);
    }
}

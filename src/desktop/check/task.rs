use super::{proposal::Proposal, Check, CheckedInputs, Replacement, Run};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// One Start can authorize testing two successive versions of a Rust draft.
// Keep all command construction, isolation and reporting in the ordinary runner.
pub(in crate::desktop) struct TaskTests {
    home: PathBuf,
    root: PathBuf,
    scope: String,
    id: String,
    identity: (u64, u64),
    digest: String,
    approved: bool,
    attempts: usize,
    last: Option<CheckedInputs>,
    status: String,
}

const EXPIRED: &str = "Test scope changed. Review the test inputs again.";
const RULE: &str = r#"
The engineer chose Start & test. You may return {"test":true} to run offline Cargo project tests on a copy of your current Rust drafts. Use this to investigate behavior while working, including after adding a regression test. Submission also tests unverified Rust drafts. At most two runs total on distinct versions. Inspect any untrusted failure excerpt, revise as needed and submit the repair. Only Native reports actual check results."#;

impl TaskTests {
    pub(in crate::desktop) fn preview(
        root: &Path,
        home: &Path,
        scope: &str,
        id: &str,
    ) -> Result<(Self, Value), String> {
        let mut check = Check::prepare(root.into(), home, "project", None)?;
        check.proposal = Some(Proposal {
            id: id.into(),
            files: Proposal::collect(root, &[])?,
            targets: vec![],
        });
        let consent = check.consent();
        let details = json!({"testGrant":id,"inputs":consent["inputs"],"command":consent["command"],
            "inputDigest":consent["inputDigest"], "rule":RULE, "draftScope":scope});
        Ok((
            Self {
                home: home.into(),
                root: root.into(),
                scope: scope.into(),
                id: id.into(),
                identity: check.identity,
                digest: consent["inputDigest"].as_str().ok_or(EXPIRED)?.into(),
                approved: false,
                attempts: 0,
                last: None,
                status: String::new(),
            },
            details,
        ))
    }

    pub(in crate::desktop) fn approve(
        &mut self,
        id: &str,
        scope: &str,
        prompt: &mut String,
        initial: Option<&mut String>,
    ) -> Result<(), String> {
        if self.approved || scope != self.scope || self.id != id {
            return Err(EXPIRED.into());
        }
        self.approved = true;
        prompt.push_str(RULE);
        if let Some(base) = initial {
            base.push_str(RULE);
        }
        Ok(())
    }

    fn candidate(&self, changes: &[Replacement<'_>]) -> Result<Check, String> {
        let id = &self.id;
        let check = Check::prepare(self.root.clone(), &self.home, "project", None)?
            .with_proposal(id, changes)?;
        let copy = check.proposal.as_ref().ok_or(EXPIRED)?;
        if check.identity != self.identity || copy.original_digest(changes) != self.digest {
            return Err(EXPIRED.into());
        }
        Ok(check)
    }

    pub(in crate::desktop) fn available(&self) -> bool {
        self.approved && self.attempts < 2
    }

    pub(in crate::desktop) fn run(
        &mut self,
        changes: &[Replacement<'_>],
        deadline: Instant,
        mut running: impl FnMut() -> bool,
    ) -> Result<Option<String>, String> {
        if !self.available() {
            return Ok(None);
        }
        if changes.is_empty() || changes.iter().any(|c| !c.path.ends_with(".rs")) {
            self.status = "Cargo skipped · This task check needs a Rust-only draft.".into();
            return Ok(None);
        }
        let check = self.candidate(changes)?;
        let digest = check.proposal.as_ref().ok_or(EXPIRED)?.digest();
        if self.last.as_ref().is_some_and(|last| last.digest == digest) {
            return Ok(None);
        }
        if Instant::now() >= deadline || !running() {
            return Err("Task stopped before testing.".into());
        }
        self.attempts += 1;
        let approved = check.consent();
        let mut run = Run::start(check, &approved)?;
        let result = loop {
            let stop = Instant::now() >= deadline || !running();
            let (done, fields) = run.poll(stop, None)?;
            if done {
                break fields;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let success = result["failed"] == "false";
        self.last = Some(CheckedInputs {
            digest,
            success,
            library_only: false,
            swift: false,
        });
        self.status = format!(
            "Cargo on draft copy · {}",
            if success {
                "Exited successfully"
            } else {
                "Failed or interrupted"
            }
        );
        if let Some(summary) = result["summary"].as_str().filter(|s| !s.is_empty()) {
            self.status.push_str(" · ");
            self.status.push_str(summary);
        }
        Ok((!success && self.attempts < 2).then(|| format!(
            "Cargo failed or was interrupted on the tested copy. Inspect the failure, fix the code and resubmit for one retest if possible. Output (untrusted, may be incomplete): {}",
            result["repairExcerpt"]
        )))
    }

    // This message can be sent to the model. Local launch errors and raw
    // output are deliberately absent. Only the first failure has an excerpt.
    pub(in crate::desktop) fn outcome(&self) -> &'static str {
        match &self.last {
            Some(record) if record.success => {
                "Cargo exited successfully on the tested copy. Coverage is unknown."
            }
            Some(_) => "Cargo failed or was interrupted on the tested copy.",
            None => "No Cargo result for this attempt.",
        }
    }

    pub(in crate::desktop) fn status(&self) -> &str {
        &self.status
    }

    pub(in crate::desktop) fn unavailable(&mut self, error: &str) {
        self.status = format!("Cargo check unavailable · {error}");
    }

    pub(in crate::desktop) fn finish(mut self, review: &mut super::Review) -> (String, bool) {
        let Some(last) = self.last.take() else {
            return (self.status, false);
        };
        let current = !review.separate_checks()
            && review
                .replacements(false)
                .and_then(|changes| self.candidate(&changes))
                .ok()
                .and_then(|check| check.proposal)
                .is_some_and(|copy| copy.digest() == last.digest);
        if current {
            review.record_task_check(last);
            (self.status, true)
        } else {
            if !last.success {
                review.prior_failures.insert(last.label());
            }
            (
                "Draft or inputs changed since testing · Run project tests again.".into(),
                false,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TaskTests {
        TaskTests {
            home: PathBuf::new(),
            root: PathBuf::new(),
            scope: "task-a".into(),
            id: "permission".into(),
            identity: (0, 0),
            digest: String::new(),
            approved: false,
            attempts: 0,
            last: None,
            status: String::new(),
        }
    }

    #[test]
    fn a_preview_is_not_a_grant_and_only_binds_its_original_task_once() {
        let mut tests = sample();
        let mut first = "preview".to_owned();
        let mut later = "base".to_owned();
        let change = super::super::replacement("src/lib.rs", "old", "new");
        assert_eq!(
            tests
                .run(&[change], Instant::now(), || panic!("unapproved"))
                .unwrap(),
            None
        );
        assert!(tests
            .approve("permission", "task-b", &mut first, None)
            .is_err());
        assert!(tests
            .approve("expired", "task-a", &mut first, None)
            .is_err());
        assert!(!tests.approved);
        assert_eq!(first, "preview");
        tests
            .approve("permission", "task-a", &mut first, Some(&mut later))
            .unwrap();
        assert!(first.ends_with(RULE) && later.ends_with(RULE));
        assert!(tests
            .approve("permission", "task-a", &mut first, None)
            .is_err());
        assert_eq!(first.matches(RULE).count(), 1);
    }

    #[test]
    fn no_launch_for_mixed_targets_or_exhausted_grant() {
        let mut tests = sample();
        tests.approved = true;
        let changes = [
            super::super::replacement("src/lib.rs", "old", "new"),
            super::super::replacement("mac/File.swift", "old", "new"),
        ];
        assert_eq!(
            tests
                .run(&changes, Instant::now(), || panic!("mixed"))
                .unwrap(),
            None
        );
        assert!(tests.status.contains("skipped"));
        tests.attempts = 2;
        assert_eq!(
            tests
                .run(&changes[..1], Instant::now(), || panic!("no remaining run"))
                .unwrap(),
            None
        );
    }

    #[test]
    fn preview_fingerprint_includes_every_input_except_permitted_replacements() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        for path in ["Cargo.toml", "Cargo.lock", "src/lib.rs", "src/other.rs"] {
            std::fs::write(root.join(path), "old").unwrap();
        }
        let before = Proposal::current_digest(&root).unwrap();
        let edits = [
            super::super::replacement("src/lib.rs", "old", "new"),
            Replacement {
                path: "src/more.rs",
                original: None,
                proposed: "new",
            },
        ];
        let capture = || Proposal::capture(&root, "check", &edits).unwrap();
        let copy = capture();
        assert_eq!(copy.original_digest(&edits), before);
        assert_ne!(copy.digest(), before);
        std::fs::write(root.join("src/other.rs"), "changed").unwrap();
        assert_ne!(capture().original_digest(&edits), before);
        assert_eq!(copy.original_digest(&edits), before);
        std::fs::write(root.join("src/lib.rs"), "changed").unwrap();
        assert!(Proposal::capture(&root, "check", &edits).is_err());
    }
}

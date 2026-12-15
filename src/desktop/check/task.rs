use super::{
    proposal::Proposal,
    standalone::{self, Stage},
    Check, CheckedInputs, Replacement, Run,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// A grant binds a fixed command family and the exact input bytes shown
// before Start. The model can request a check, never supply a command.
struct Grant {
    identity: (u64, u64),
    digest: String,
    swift: Vec<String>,
    program: Option<String>,
    link: standalone::Link,
    unresolved_test: Option<String>,
    last: Option<CheckedInputs>,
    receipt: Value,
    status: String,
}

impl Grant {
    fn tool(&self) -> &'static str {
        if self.swift.is_empty() {
            "Cargo"
        } else {
            "Swift"
        }
    }

    fn includes(&self, change: &Replacement<'_>) -> bool {
        if self.swift.is_empty() {
            change.path.ends_with(".rs")
        } else {
            change.path.ends_with(".swift")
        }
    }

    fn candidate(
        &self,
        home: &Path,
        root: &Path,
        id: &str,
        changes: &[Replacement<'_>],
    ) -> Result<Check, String> {
        let check = if self.swift.is_empty() {
            let check =
                Check::prepare(root.into(), home, "project", None)?.with_proposal(id, changes)?;
            if check
                .proposal
                .as_ref()
                .ok_or(EXPIRED)?
                .original_digest(changes)
                != self.digest
            {
                return Err(EXPIRED.into());
            }
            check
        } else {
            let mut check = Check::prepare_swift(root.into(), home)?;
            check.proposal = Some(Proposal::swift_task(
                root,
                id,
                &self.swift,
                changes,
                Some((&self.digest, self.program.as_deref())),
            )?);
            check
        };
        if check.identity != self.identity {
            return Err(EXPIRED.into());
        }
        Ok(check)
    }
}

pub(in crate::desktop) struct TaskTests {
    home: PathBuf,
    root: PathBuf,
    scope: String,
    id: String,
    grants: Vec<Grant>,
    approved: bool,
    attempts: usize,
    status: String,
    outcome: &'static str,
    rule: String,
}

const ROUNDS: usize = 3;
const EXPIRED: &str = "Check scope changed. Review the inputs again.";
const RULE: &str = r#"
Start & check is approved. Use {"test":true} to check the current drafts on isolated copies during work. Submission also checks unverified drafts. Near the task limit Native can check drafts for the first time or recheck changed drafts after a failure. Each tool runs only for changed drafts in its language. Inspect any untrusted failure excerpt, revise and submit the repair. Only Native reports actual results. Approved checks: "#;

impl TaskTests {
    pub(in crate::desktop) fn preview(
        root: &Path,
        home: &Path,
        scope: &str,
        id: &str,
        cargo: bool,
        swift: Vec<String>,
        execute: bool,
    ) -> Result<(Self, Value), String> {
        if execute && swift.is_empty() {
            return Err(EXPIRED.into());
        }
        let mut program = None;
        let mut test_sources = None;
        let mut grants = Vec::new();
        let mut inputs = Vec::new();
        let mut commands = Vec::new();
        let mut descriptions = Vec::new();
        let mut add = |check: Check,
                       paths: Vec<String>,
                       command: &str,
                       description: &str|
         -> Result<(), String> {
            let consent = check.consent();
            let digest = consent["inputDigest"].as_str().ok_or(EXPIRED)?.to_owned();
            commands.push(command.to_owned());
            descriptions.push(description.to_owned());
            inputs.push(format!(
                "{command}\n{}\n{digest}",
                consent["inputs"].as_str().ok_or(EXPIRED)?
            ));
            grants.push(Grant {
                identity: check.identity,
                digest,
                swift: paths,
                program: None,
                link: standalone::Link::DraftsExcept(Vec::new()),
                unresolved_test: None,
                last: None,
                receipt: Value::Null,
                status: String::new(),
            });
            Ok(())
        };
        if cargo {
            let mut check = Check::prepare(root.into(), home, "project", None)?;
            check.proposal = Some(Proposal {
                id: id.into(),
                files: Proposal::collect(root, &[])?,
                targets: vec![],
            });
            let command = check.consent()["command"]
                .as_str()
                .ok_or(EXPIRED)?
                .to_owned();
            add(
                check,
                vec![],
                &command,
                "offline Cargo project tests for Rust",
            )?;
        }
        if !swift.is_empty() {
            let mut check = Check::prepare_swift(root.into(), home)?;
            check.proposal = Some(Proposal::swift_task(root, id, &swift, &[], None)?);
            let copy = check.proposal.as_ref().ok_or(EXPIRED)?;
            program = standalone::program(copy);
            let companions = program
                .as_deref()
                .map(|test| standalone::companions(copy, test))
                .transpose()
                .map(Option::flatten);
            if let Ok(Some(files)) = &companions {
                test_sources = Some(files.join(", "));
            }
            if execute {
                let file = program
                    .as_deref()
                    .ok_or("No single standalone Swift test in the approved sources.")?;
                let (link, with) = if let Some(files) = companions? {
                    if !files.iter().all(|name| swift.contains(name)) {
                        return Err(
                            "The test requires a source outside the task. Review the file list."
                                .into(),
                        );
                    }
                    let names = files.join(", ");
                    (
                        standalone::Link::Named(files),
                        format!("only {names} (unchanged or drafted). Other edits compile only"),
                    )
                } else {
                    (
                        standalone::Link::DraftsExcept(standalone::compile_only(copy, file)),
                        "Swift drafts except app entry files".to_string(),
                    )
                };
                add(check, swift, "swiftc -c · link and run test",
                    &format!("Swift compilation, then link and run {file} with {with}. No test edit is needed. Preserve its @main entry and assertions"))?;
                let grant = grants.last_mut().ok_or(EXPIRED)?;
                grant.program.clone_from(&program);
                match &link {
                    standalone::Link::Named(names) => inputs.push(format!(
                        "Link · {file}, {}\nAll other files compile only.",
                        names.join(", ")
                    )),
                    standalone::Link::DraftsExcept(excluded) if !excluded.is_empty() => {
                        inputs.push(format!("Compile only · {}", excluded.join(", ")))
                    }
                    _ => {}
                }
                grant.link = link;
            } else {
                add(
                    check,
                    swift,
                    "swiftc -c · compile only",
                    "Swift compilation including proposed test files, no linking or execution",
                )?;
            }
        }
        if grants.is_empty() {
            return Err("No matching check for this task.".into());
        }
        let rule = format!(
            "{RULE}{}. At most {ROUNDS} rounds total.",
            descriptions.join(" and ")
        );
        let mut details = json!({"testGrant":id, "inputs":inputs.join("\n\n"), "command":commands.join("\n"),
            "rule":rule, "draftScope":scope, "rounds":ROUNDS.to_string(), "runs":(ROUNDS * grants.len()).to_string()});
        if let Some(file) = program {
            details["testProgram"] = json!(file);
            if let Some(names) = test_sources {
                details["testSources"] = json!(names);
            }
            if execute {
                details["runProgram"] = json!("yes");
            }
        }
        Ok((
            Self {
                home: home.into(),
                root: root.into(),
                scope: scope.into(),
                id: id.into(),
                grants,
                approved: false,
                attempts: 0,
                status: String::new(),
                outcome: "No checks have run.",
                rule,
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
        prompt.push_str(&self.rule);
        if let Some(base) = initial {
            base.push_str(&self.rule);
        }
        Ok(())
    }

    pub(in crate::desktop) fn remaining(&self) -> usize {
        if self.approved {
            ROUNDS.saturating_sub(self.attempts)
        } else {
            0
        }
    }

    pub(in crate::desktop) fn available(&self) -> bool {
        self.remaining() > 0
    }

    fn covers(&self, changes: &[Replacement<'_>]) -> bool {
        !changes.is_empty()
            && changes
                .iter()
                .all(|c| self.grants.iter().any(|g| g.includes(c)))
    }

    pub(in crate::desktop) fn run(
        &mut self,
        changes: &[Replacement<'_>],
        deadline: Instant,
        mut running: impl FnMut(&'static str) -> bool,
    ) -> Result<Option<String>, String> {
        if !self.available() {
            return Ok(None);
        }
        if !self.covers(changes) {
            self.status = "Checks skipped · The approved tools do not cover this draft.".into();
            self.outcome = "The approved tools do not cover this draft. No checks ran.";
            return Ok(None);
        }
        self.status.clear();
        let mut feedback = Vec::new();
        if let Err(error) = self.run_round(changes, deadline, &mut running, &mut feedback) {
            if feedback.is_empty() {
                return Err(error);
            }
            // An unavailable second tool must not erase a useful diagnostic.
            // Keep the local error out of model feedback.
            self.unavailable(&error);
            feedback.push(self.outcome.into());
        }
        Ok((!feedback.is_empty()).then(|| {
            format!(
                "Inspect the failure, fix the code and resubmit for a check if possible.\n{}",
                feedback.join("\n")
            )
        }))
    }

    fn run_round(
        &mut self,
        changes: &[Replacement<'_>],
        deadline: Instant,
        running: &mut impl FnMut(&'static str) -> bool,
        feedback: &mut Vec<String>,
    ) -> Result<(), String> {
        let mut ran = false;
        let mut failed = false;
        for grant in &mut self.grants {
            let edits: Vec<_> = changes
                .iter()
                .copied()
                .filter(|c| grant.includes(c))
                .collect();
            if edits.is_empty() {
                continue;
            }
            let check = grant.candidate(&self.home, &self.root, &self.id, &edits)?;
            let copy = check.proposal.as_ref().ok_or(EXPIRED)?;
            let parent_module = !grant.swift.is_empty() && copy.uses_parent_module();
            let program = grant.program.clone();
            let revised = program
                .as_ref()
                .is_some_and(|file| copy.targets.contains(file));
            if program.is_some() && standalone::program(copy) != program {
                return Err(
                    "Standalone Swift test entry point changed. No program launched.".into(),
                );
            }
            let linked = program
                .as_deref()
                .map(|test| grant.link.files(copy, test))
                .transpose()?;
            let digest = copy.digest();
            if let Some(last) = grant.last.as_ref().filter(|last| last.digest == digest) {
                failed |= !last.success || grant.unresolved_test.is_some();
                self.status.push_str(&grant.status);
                self.status.push('\n');
                continue;
            }
            let tool = grant.tool();
            if Instant::now() >= deadline || !running(tool) {
                return Err("Task stopped before checking.".into());
            }
            if !ran {
                self.attempts += 1;
                ran = true;
            }
            let approved = check.consent();
            let mut run = Run::start(check, &approved)?;
            let mut completed = None;
            let mut result = wait(&mut run, tool, deadline, running)?;
            if let Some(files) = &linked {
                for next in [Stage::Link, Stage::Execute] {
                    if result["failed"] != "false" {
                        break;
                    }
                    let stage = next.label();
                    if Instant::now() >= deadline || !running(stage) {
                        return Err("Task stopped before standalone verification.".into());
                    }
                    run.standalone(next, files)?;
                    completed = Some(next);
                    result = wait(&mut run, stage, deadline, running)?;
                }
            }
            run.finish(&mut result);
            let stage = completed.map(Stage::label).unwrap_or(tool);
            let success = result["failed"] == "false";
            if let Some(file) = &program {
                grant.unresolved_test =
                    (!success).then(|| format!("{}{file}", CheckedInputs::TEST));
            }
            grant.last = Some(CheckedInputs {
                // The suite name binds every input even on a compiler
                // failure. The receipt names the stage actually reached.
                standalone: program.clone(),
                digest,
                success,
                library_only: false,
                swift: !grant.swift.is_empty(),
                parent_module,
            });
            grant.status = format!(
                "{tool} on draft copy · {}",
                if success {
                    "Exited successfully"
                } else {
                    "Failed or interrupted"
                }
            );
            if let Some(file) = &program {
                let source = if revised {
                    "Revised test"
                } else {
                    "Existing test"
                };
                if !matches!(completed, Some(Stage::Execute)) {
                    grant.status.push_str(" · Test did not run");
                }
                grant
                    .status
                    .push_str(&format!(" · {stage} · {source} · {file}"));
                if let standalone::Link::Named(names) = &grant.link {
                    grant
                        .status
                        .push_str(&format!(" · Test sources · {}", names.join(", ")));
                }
                for edit in &edits {
                    if !linked
                        .as_ref()
                        .is_some_and(|files| files.iter().any(|f| f == edit.path))
                    {
                        grant
                            .status
                            .push_str(&format!(" · Compile only · {}", edit.path));
                    }
                }
            } else if !grant.swift.is_empty() {
                grant.status.push_str(" · Compilation only");
            }
            if let Some(summary) = result["summary"].as_str().filter(|s| !s.is_empty()) {
                grant.status.push_str(" · ");
                grant.status.push_str(summary);
            }
            // The last round's failure stays local unless the engineer
            // explicitly includes it in a new request.
            let mut repair = result["repairExcerpt"].as_str().unwrap_or_default();
            let command = match completed {
                Some(Stage::Execute) => {
                    repair = standalone::excerpt(repair);
                    "swiftc -c · swiftc (link) · ReviewedTests"
                }
                Some(Stage::Link) => "swiftc -c · swiftc (link)",
                None => approved["command"].as_str().unwrap_or_default(),
            };
            grant.receipt = json!({
                "swift": !grant.swift.is_empty(), "suite":approved["suite"], "command": command, "program":program,
                "status": grant.status, "output": result["output"], "scratch":result["scratch"],
                "storage": result["storage"], "partial": result["partial"] == "true",
                "repair": if success || repair.is_empty() { String::new() } else {
                    format!("{command}\n{stage} failed or was interrupted.\n{repair}")
                }
            });
            self.status.push_str(&grant.status);
            self.status.push('\n');
            failed |= !success || grant.unresolved_test.is_some();
            if !success && self.attempts < ROUNDS {
                feedback.push(format!(
                    "{stage} failed or was interrupted. Output (untrusted, may be incomplete): {}",
                    json!(repair)
                ));
            }
        }
        self.status.pop();
        self.outcome = if failed {
            "A check failed or was interrupted on this draft."
        } else {
            "The requested checks exited successfully on the checked copies. Only a reported Swift test exit confirms execution. Coverage is unknown."
        };
        Ok(())
    }

    // Never relay paths, command errors or logs outside the bounded excerpt.
    pub(in crate::desktop) fn outcome(&self) -> &'static str {
        self.outcome
    }

    pub(in crate::desktop) fn status(&self) -> &str {
        &self.status
    }

    pub(in crate::desktop) fn unavailable(&mut self, error: &str) {
        self.status
            .push_str(&format!("Check unavailable · {error}"));
        self.outcome = "A check was unavailable. Do not assume it passed.";
    }

    pub(in crate::desktop) fn finish(
        self,
        review: &mut super::Review,
    ) -> (String, bool, Vec<Value>) {
        let mut logs = Vec::new();
        let all = review.replacements(false).and_then(|mut changes| {
            if review.separate_checks() {
                changes.extend(review.replacements(true)?);
            }
            Ok(changes)
        });
        let mut current = all.as_ref().is_ok_and(|changes| self.covers(changes));
        let mut receipts = Vec::new();
        let mut verified = Vec::new();
        let mut prior = Vec::new();
        for mut grant in self.grants {
            let Some(last) = grant.last.take() else {
                if all
                    .as_ref()
                    .is_ok_and(|v| v.iter().any(|c| grant.includes(c)))
                {
                    current = false;
                }
                continue;
            };
            if let Some(label) = grant.unresolved_test.take() {
                prior.push(label);
            }
            let edits: Vec<_> = all
                .iter()
                .flatten()
                .copied()
                .filter(|c| grant.includes(c))
                .collect();
            if edits.is_empty() {
                if all.is_err() && !last.success {
                    prior.push(last.label());
                }
                continue;
            }
            let matches = grant
                .candidate(&self.home, &self.root, &self.id, &edits)
                .ok()
                .and_then(|check| check.proposal)
                .is_some_and(|copy| copy.digest() == last.digest);
            current &= matches;
            if matches {
                receipts.push(grant.status);
                logs.push(grant.receipt);
                verified.push(last);
            } else if !last.success {
                prior.push(last.label());
            }
        }
        review.prior_failures.extend(prior);
        for last in verified {
            review.record_task_check(last);
        }
        if current && !receipts.is_empty() {
            (receipts.join("\n"), true, logs)
        } else {
            if self.attempts == 0 {
                return (self.status, false, logs);
            }
            receipts.push("Checks incomplete · Run checks on the current draft.".into());
            (receipts.join("\n"), false, logs)
        }
    }
}

fn wait(
    run: &mut Run,
    tool: &'static str,
    deadline: Instant,
    running: &mut impl FnMut(&'static str) -> bool,
) -> Result<Value, String> {
    loop {
        let stop = Instant::now() >= deadline || !running(tool);
        let (done, fields) = run.poll(stop, None)?;
        if done {
            return Ok(fields);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_test_sources_are_pinned_even_if_the_draft_changes_its_dependencies() {
        let test = "ui/tests/Title.swift";
        let mut copy = Proposal {
            id: "check".to_owned(),
            targets: vec!["ui/Other.swift".into(), test.into()],
            files: Default::default(),
        };
        for name in ["ui/TitleModel.swift", "ui/Other.swift", "ui/Count.swift"] {
            copy.files.insert(name.into(), vec![]);
        }
        copy.files
            .insert("ui/App.swift".into(), b"@main struct App {}".to_vec());
        let set = |copy: &mut Proposal, names: &str| {
            copy.files.insert(
                test.into(),
                format!("// Test sources: {names}\n@main\nstruct Tests {{}}").into_bytes(),
            );
        };
        set(&mut copy, "TitleModel.swift Count.swift");
        let link = standalone::Link::Named(standalone::companions(&copy, test).unwrap().unwrap());
        assert_eq!(
            link.files(&copy, test).unwrap(),
            ["ui/TitleModel.swift", "ui/Count.swift", test]
        );
        set(&mut copy, "Other.swift");
        assert!(link.files(&copy, test).is_err());
        for bad in [
            "App.swift",
            "Other.swift Other.swift",
            "Other.swift\n// Test sources: Count.swift",
            "",
            "Missing.swift",
            "../Other.swift",
            "Other.swift -o",
            "/Other.swift",
        ] {
            set(&mut copy, bad);
            assert!(standalone::companions(&copy, test).is_err(), "{bad}");
        }
        set(&mut copy, "Other.swift");
        copy.files.insert("ui/title.swift".into(), vec![]);
        assert!(standalone::companions(&copy, test).is_err());
    }

    #[test]
    fn swift_program_selection_and_crash_excerpt_are_bounded() {
        let mut copy = Proposal {
            id: "1".into(),
            targets: vec![],
            files: Default::default(),
        };
        let main = b"@main\nstruct Entry {}".to_vec();
        copy.files.insert("ui/App.swift".into(), main.clone());
        copy.files
            .insert("ui/tests/First.swift".into(), b"// @main".to_vec());
        assert!(standalone::program(&copy).is_none());
        copy.files
            .insert("ui/tests/First.swift".into(), main.clone());
        assert_eq!(
            standalone::program(&copy).as_deref(),
            Some("ui/tests/First.swift")
        );
        copy.files
            .insert("ui/View.swift".into(), b"// @main\nstruct View {}".to_vec());
        copy.files.insert(
            "ui/Preview.swift".into(),
            b"  @main struct Preview {}".to_vec(),
        );
        assert_eq!(
            standalone::compile_only(&copy, "ui/tests/First.swift"),
            ["ui/App.swift", "ui/Preview.swift"]
        );
        copy.files.insert("ui/Tests/Other.swift".into(), main);
        assert!(standalone::program(&copy).is_none());
        assert_eq!(
            standalone::excerpt("starting\nT.swift:37: Precondition failed\n*** Signal\nregisters"),
            "T.swift:37: Precondition failed"
        );
    }

    #[test]
    #[ignore = "requires local Xcode, retains sandbox copies under the system temporary folder"]
    fn standalone_test_fails_after_compilation_then_passes_on_repair() {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap())
            .canonicalize()
            .unwrap();
        let scratch = PathBuf::from(std::env::var_os("PI_MAX_CHECK_FIXTURES").unwrap())
            .canonicalize()
            .unwrap();
        assert!(scratch.starts_with(&home) && scratch != home);
        let tmp = tempfile::tempdir_in(scratch).unwrap();
        let root = tmp.path();
        let app = "ui/App.swift";
        let app_source = "@main struct App { static func main() { } }";
        let src = "ui/Order.swift";
        let test = "ui/tests/OrderTest.swift";
        let entry = "import Darwin\n@main\nstruct Tests { static func main() { if order != 2 { print(\"wrong order\"); exit(1) } } }\n";
        std::fs::create_dir_all(root.join("ui/tests")).unwrap();
        std::fs::write(root.join(app), app_source).unwrap();
        std::fs::write(root.join(src), "let order = 0").unwrap();
        std::fs::write(root.join(test), entry).unwrap();
        let drafted = format!("// regression\n{entry}");
        let start = |execute| {
            let (mut checks, preview) = TaskTests::preview(
                root,
                &home,
                "scope",
                "test",
                false,
                vec![src.into(), app.into(), test.into()],
                execute,
            )
            .unwrap();
            assert_eq!(preview["testProgram"], test);
            assert_eq!(preview["runProgram"] == "yes", execute);
            assert_eq!(
                preview["inputs"]
                    .as_str()
                    .unwrap()
                    .contains("Compile only · ui/App.swift"),
                execute
            );
            checks
                .approve("test", "scope", &mut String::new(), None)
                .unwrap();
            checks
        };
        let mut compile = start(false);
        let mut tests = start(true);
        let mut existing = start(true);
        let deadline = Instant::now() + Duration::from_secs(90);
        // Running an existing regression must not require editing its assertions.
        let production = |suite: &mut TaskTests, line: &str| {
            suite
                .run(
                    &[super::super::replacement(src, "let order = 0", line)],
                    deadline,
                    |_| true,
                )
                .unwrap()
        };
        assert!(production(&mut compile, "let order = 1").is_none());
        assert!(compile.status().contains("Compilation only"));
        let failure = production(&mut existing, "let order = 1").expect("unchanged test must fail");
        assert!(
            failure.contains("Swift test") && failure.contains("wrong order"),
            "{failure}"
        );
        assert!(existing.status().contains("Existing test"));
        let receipt = &existing.grants[0].receipt;
        let folder = Path::new(receipt["scratch"].as_str().unwrap());
        assert_eq!(receipt["storage"], "Build files removed");
        assert!(!folder.join("build").exists());
        assert!(folder.join("test-output").is_dir());
        assert_eq!(
            std::fs::read(folder.join("proposal").join(test)).unwrap(),
            entry.as_bytes()
        );
        assert!(receipt["output"].as_str().unwrap().contains("wrong order"));
        assert!(production(&mut existing, "let order = 2").is_none());
        assert!(
            existing.status().contains("Swift test")
                && existing.status().contains("Exited successfully")
        );
        assert!(existing.grants[0].unresolved_test.is_none());
        assert_eq!(std::fs::read_to_string(root.join(test)).unwrap(), entry);
        assert!(production(&mut existing, "let order =").is_none());
        assert!(
            existing.status().contains("Test did not run")
                && !existing.status().contains("Exited successfully")
        );

        let mut with_helper = start(true);
        let helper = [
            super::super::replacement(src, "let order = 0", "let order = expectedOrder()"),
            Replacement {
                path: "ui/Helper.swift",
                original: None,
                proposed: "func expectedOrder() -> Int { 2 }",
            },
        ];
        assert!(with_helper
            .run(&helper, deadline, |_| true)
            .unwrap()
            .is_none());
        assert!(
            with_helper.status().contains("Swift test")
                && with_helper.status().contains("Exited successfully"),
            "{}",
            with_helper.status()
        );
        assert!(!root.join("ui/Helper.swift").exists());

        let mut broken_app = start(true);
        let broken = [
            super::super::replacement(
                app,
                app_source,
                "@main struct App { static func main() { missing() } }",
            ),
            super::super::replacement(src, "let order = 0", "let order = 2"),
        ];
        assert!(broken_app
            .run(&broken, deadline, |_| true)
            .unwrap()
            .unwrap()
            .contains("missing"));
        assert!(broken_app.status().contains("Test did not run"));

        let run = |checks: &mut TaskTests, line: &str| {
            let changes = [
                super::super::replacement(src, "let order = 0", line),
                super::super::replacement(
                    app,
                    app_source,
                    "@main struct App { static func main() { print(order) } }",
                ),
                super::super::replacement(test, entry, &drafted),
            ];
            checks.run(&changes, deadline, |_| true).unwrap()
        };
        assert!(run(&mut compile, "let order = 1").is_none());
        assert!(
            compile.status().contains("Compilation only"),
            "{}",
            compile.status()
        );
        // A green early check must leave room for a failure on the
        // submitted draft and a verified repair of that failure.
        assert!(run(&mut tests, "let order = 2").is_none());
        assert_eq!(tests.remaining(), 2);
        let error = run(&mut tests, "let order = 1").unwrap();
        assert!(
            error.contains("Swift test") && error.contains("wrong order"),
            "{error}"
        );
        assert!(tests.grants[0].unresolved_test.is_some());
        assert!(run(&mut tests, "let order = 1").is_none());
        assert_eq!(tests.remaining(), 1);
        assert!(run(&mut tests, "let order = 2").is_none());
        assert!(
            tests.status().contains("Exited successfully") && tests.status().contains(test),
            "{}",
            tests.status()
        );
        assert!(tests.grants[0].unresolved_test.is_none());
        assert!(tests.status().contains("Revised test"));
        assert!(tests.status().contains("Compile only · ui/App.swift"));
        assert!(!tests.available());

        // An unrelated edit uses an app-only symbol. Compile it, but run
        // the test with the unchanged dependency it actually needs.
        let dependency = "ui/Expected.swift";
        let shell = "ui/Screen.swift";
        let named = format!(
            "// Test sources: Expected.swift Order.swift\n{}",
            entry.replace("order != 2", "order != expected")
        );
        std::fs::write(root.join(test), &named).unwrap();
        std::fs::write(root.join(dependency), "let expected = 2").unwrap();
        std::fs::write(root.join(shell), "let label = 1").unwrap();
        let preview =
            |sources| TaskTests::preview(root, &home, "task", "test", false, sources, true);
        let mut paths = vec![src.into(), app.into(), test.into(), shell.into()];
        assert!(preview(paths.clone()).is_err());
        paths.push(dependency.into());
        let (mut suite, info) = preview(paths).unwrap();
        assert_eq!(info["testSources"], "ui/Expected.swift, ui/Order.swift");
        suite
            .approve("test", "task", &mut String::new(), None)
            .unwrap();
        let change = super::super::replacement(
            shell,
            "let label = 1",
            "@MainActor func display() { App.main() }",
        );
        let run = |suite: &mut TaskTests, line: &str| {
            suite.run(
                &[
                    super::super::replacement(src, "let order = 0", line),
                    change,
                ],
                deadline,
                |_| true,
            )
        };
        let fail = run(&mut suite, "let order = 1").unwrap().unwrap();
        assert!(fail.contains("wrong order"), "{fail}");
        assert!(run(&mut suite, "let order = 2").unwrap().is_none());
        assert!(
            suite.status().contains("Exited successfully")
                && suite.status().contains("Compile only · ui/Screen.swift")
        );
        std::fs::write(root.join(dependency), "let expected = 3").unwrap();
        assert!(run(&mut suite, "let order = 3").is_err());
        assert_eq!(
            std::fs::read_to_string(root.join(src)).unwrap(),
            "let order = 0"
        );
    }

    fn sample() -> TaskTests {
        TaskTests {
            home: PathBuf::new(),
            root: PathBuf::new(),
            scope: "task-a".into(),
            id: "permission".into(),
            grants: vec![Grant {
                identity: (0, 0),
                digest: String::new(),
                swift: Vec::new(),
                program: None,
                link: standalone::Link::DraftsExcept(Vec::new()),
                unresolved_test: None,
                last: None,
                receipt: Value::Null,
                status: String::new(),
            }],
            approved: false,
            attempts: 0,
            rule: RULE.into(),
            outcome: "No checks have run.",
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
                .run(&[change], Instant::now(), |_| panic!("unapproved"))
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
                .run(&changes, Instant::now(), |_| panic!("mixed"))
                .unwrap(),
            None
        );
        assert!(tests.status.contains("skipped"));
        tests.attempts = ROUNDS;
        assert_eq!(
            tests
                .run(&changes[..1], Instant::now(), |_| panic!(
                    "no remaining run"
                ))
                .unwrap(),
            None
        );
    }

    #[test]
    fn mixed_permissions_are_scoped_to_exact_tools_and_files() {
        let rust = super::super::replacement("src/lib.rs", "old", "new");
        let swift = super::super::replacement("ui/A.swift", "old", "new");
        let mut tests = sample();
        assert!(tests.covers(&[rust]));
        assert!(!tests.covers(&[rust, swift]));
        tests.grants.push(Grant {
            identity: (0, 0),
            digest: String::new(),
            swift: vec![swift.path.into()],
            program: None,
            link: standalone::Link::DraftsExcept(Vec::new()),
            unresolved_test: None,
            last: None,
            receipt: Value::Null,
            status: String::new(),
        });
        assert!(tests.covers(&[rust, swift]));
        assert!(!tests.covers(&[super::super::replacement("README.md", "old", "new")]));
        assert!(!tests.covers(&[]));
        assert!(tests
            .run(&[rust, swift], Instant::now(), |_| panic!("unapproved"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn new_swift_checks_bind_the_module_and_absence_but_never_a_different_input() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("ui/tests")).unwrap();
        let names = ["ui/List.swift".to_owned(), "ui/tests/Run.swift".to_owned()];
        for name in &names {
            std::fs::write(root.join(name), "known").unwrap();
        }
        let before = Proposal::swift_task(&root, "check", &names, &[], None)
            .unwrap()
            .digest();
        let fresh = |path| Replacement {
            path,
            original: None,
            proposed: "struct Title {}",
        };
        let run = |path| {
            Proposal::swift_task(
                &root,
                "check",
                &names,
                &[fresh(path)],
                Some((&before, None)),
            )
        };
        let path = "ui/Title.swift";
        let copy = run(path).unwrap();
        assert_eq!(copy.files[path], b"struct Title {}");
        assert!(!copy.files.contains_key(&names[1]));
        let with_program = Proposal::swift_task(
            &root,
            "check",
            &names,
            &[fresh(path)],
            Some((&before, Some(&names[1]))),
        )
        .unwrap();
        assert_eq!(with_program.original_digest(&[fresh(path)]), before);
        assert_eq!(
            copy.digest(),
            Proposal::swift(&root, "manual", &[fresh(path)])
                .unwrap()
                .digest()
        );
        assert!(run("ui/tests/Title.swift").is_ok());
        for wrong in [
            "ui/run.swift",
            "ui/tests/List.swift",
            "ui/Title.ts",
            "ui/List.swift",
            "ui/../Title.swift",
        ] {
            assert!(run(wrong).is_err(), "{wrong}");
        }
        std::fs::create_dir(root.join("another")).unwrap();
        assert!(run("another/Title.swift").is_err());
        std::fs::write(root.join(path), "appeared").unwrap();
        assert!(run(path).is_err());
    }

    #[test]
    fn swift_task_rechecks_the_exact_list_and_stages_only_proposed_tests() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("ui/tests")).unwrap();
        let app = "ui/A.swift";
        let test = "ui/tests/A.swift";
        let extra = "ui/tests/Other.swift";
        let peer = "ui/B.swift";
        let names = [app, test, extra].map(String::from);
        for path in [app, test, extra, peer, "ui/Bridge.h"] {
            std::fs::write(root.join(path), "old").unwrap();
        }
        let preview = Proposal::swift_task(&root, "check", &names, &[], None).unwrap();
        let digest = preview.digest();
        assert_eq!(preview.files.len(), 5);
        let run = |changes: &[Replacement<'_>]| {
            Proposal::swift_task(&root, "check", &names, changes, Some((&digest, None)))
        };
        let pair = [
            super::super::replacement(app, "old", "view"),
            super::super::replacement(test, "old", "test"),
        ];
        let copy = run(&pair).unwrap();
        assert_eq!(copy.files[test], b"test");
        assert_eq!(copy.files[app], b"view");
        assert!(copy.swift_with_tests());
        assert!(!copy.files.contains_key(extra));
        assert_eq!(
            copy.digest(),
            Proposal::swift(&root, "manual", &pair).unwrap().digest()
        );
        let single = run(&pair[..1]).unwrap();
        assert!(!single.swift_with_tests());
        assert!(!copy.uses_parent_module());
        let tests_only = run(&pair[1..]).unwrap();
        assert!(tests_only.uses_parent_module());
        let saved = root.join("saved");
        tests_only.stage(&saved).unwrap();
        let inputs = CheckedInputs {
            digest: tests_only.digest(),
            swift: true,
            library_only: false,
            success: true,
            standalone: None,
            parent_module: true,
        };
        assert_eq!(
            inputs.current_digest(&saved, &[test]).unwrap(),
            inputs.digest
        );
        std::fs::write(saved.join(peer), "different").unwrap();
        assert_ne!(
            inputs.current_digest(&saved, &[test]).unwrap(),
            inputs.digest
        );
        assert!(inputs.current_digest(&saved, &[peer]).is_err());
        assert_eq!(
            single.digest(),
            Proposal::swift(&root, "manual", &pair[..1])
                .unwrap()
                .digest()
        );
        assert!(run(&[super::super::replacement(peer, "old", "new")]).is_err());
        std::fs::write(root.join(extra), "different").unwrap();
        assert!(run(&pair).is_err());
        std::fs::write(root.join(extra), "old").unwrap();
        std::fs::write(root.join("ui/Other.swift"), "new").unwrap();
        assert!(run(&pair).is_err());
    }

    #[test]
    #[ignore = "requires local Xcode and Rust, retains sandbox copies under the system temporary folder"]
    fn check_and_repair_both_languages_with_the_real_mac_tools() {
        use crate::desktop::edit::Edit;
        use std::fs;
        let home = PathBuf::from(std::env::var_os("HOME").unwrap())
            .canonicalize()
            .unwrap();
        let scratch = PathBuf::from(std::env::var_os("PI_MAX_CHECK_FIXTURES").unwrap())
            .canonicalize()
            .unwrap();
        assert!(scratch.starts_with(&home) && scratch != home);
        let tmp = tempfile::tempdir_in(scratch).unwrap();
        let root = tmp.path();
        for folder in ["src", "ui"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"check_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(
            root.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"check_fixture\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let rust = "src/lib.rs";
        let swift = "ui/Title.swift";
        for path in [rust, swift] {
            fs::write(root.join(path), "// initial").unwrap();
        }
        let make = |path, line| {
            Edit::open(root, path, "goal", "", "")
                .unwrap()
                .review(&json!({"first":1,"last":1,"lines":[line]}).to_string())
                .unwrap()
        };
        let (mut checks, details) = TaskTests::preview(
            root,
            &home,
            "scope",
            "check",
            true,
            vec![swift.into()],
            false,
        )
        .unwrap();
        assert_eq!(details["runs"], "6");
        assert_eq!(details["rounds"], "3");
        let mut prompt = String::new();
        checks.approve("check", "scope", &mut prompt, None).unwrap();
        assert_eq!(prompt, details["rule"]);
        let deadline = Instant::now() + Duration::from_secs(120);
        let run = |checks: &mut TaskTests, review: &super::super::Review| {
            let mut files = review.replacements(false).unwrap();
            files.extend(review.replacements(true).unwrap());
            checks.run(&files, deadline, |_| true).unwrap()
        };
        let broken = make(rust, "#[test] fn bounds() { assert_eq!(1, 2); }")
            .with_related(make(swift, "struct Title { let key: Int; init() {} }"))
            .unwrap();
        let evidence = run(&mut checks, &broken).unwrap();
        for grant in &checks.grants {
            let receipt = &grant.receipt;
            assert_eq!(receipt["storage"], "Build files removed");
            let folder = Path::new(receipt["scratch"].as_str().unwrap());
            assert!(!folder.join("build").exists());
            assert!(folder.join("proposal").is_dir());
        }
        assert!(
            evidence.contains("bounds")
                && evidence.contains("key")
                && !evidence.contains(home.to_str().unwrap()),
            "{evidence}"
        );
        assert!(run(&mut checks, &broken).is_none());
        assert_eq!(checks.attempts, 1);
        let partly_fixed = make(rust, "#[test] fn still_fails() { assert_eq!(2, 3); }")
            .with_related(make(swift, "struct Title { let key: Int; init() {} }"))
            .unwrap();
        let second = run(&mut checks, &partly_fixed).unwrap();
        assert!(second.contains("still_fails") && !second.contains("bounds"));
        assert_eq!(checks.attempts, 2);
        let mut fixed = make(rust, "#[test] fn bounds() { assert_eq!(2, 2); }")
            .with_related(make(
                swift,
                "struct Title { let key: Int; init() { key = 1 } }",
            ))
            .unwrap();
        assert!(run(&mut checks, &fixed).is_none());
        assert!(!checks.available());
        let (status, current, logs) = checks.finish(&mut fixed);
        assert_eq!(logs.len(), 2);
        assert!(logs.iter().all(|r| r["repair"] == ""));
        assert_eq!(logs[0]["suite"], "project");
        assert_eq!(logs[1]["suite"], "swift");
        assert!(
            current && status.matches("Exited successfully").count() == 2,
            "{status}"
        );
        assert!(fixed.check_warning().is_none());
        // A failing first tool still has useful evidence when a later
        // launch loses its authority. Never report full coverage here.
        let mut partial = TaskTests::preview(
            root,
            &home,
            "scope",
            "partial",
            true,
            vec![swift.into()],
            false,
        )
        .unwrap()
        .0;
        partial
            .approve("partial", "scope", &mut String::new(), None)
            .unwrap();
        fs::write(root.join("ui/Extra.swift"), "// changed").unwrap();
        let feedback = run(&mut partial, &broken).unwrap();
        assert!(feedback.contains("bounds") && feedback.contains("unavailable"));
        let mut original = broken;
        let (status, checked, logs) = partial.finish(&mut original);
        assert_eq!(logs.len(), 1);
        let repair = logs[0]["repair"].as_str().unwrap();
        assert!(
            repair.len() <= 2400
                && repair.contains("bounds")
                && !repair.contains(home.to_str().unwrap())
        );
        assert!(
            !checked
                && status.contains("Cargo on draft copy · Failed")
                && status.contains("incomplete")
        );
        assert_eq!(original.failed_runs(), [CheckedInputs::PROJECT]);

        // Reverting the failed Rust edit means a subsequent Swift-only
        // result can stand on its own.
        let mut revised = TaskTests::preview(
            root,
            &home,
            "scope",
            "revision",
            true,
            vec![swift.into()],
            false,
        )
        .unwrap()
        .0;
        revised
            .approve("revision", "scope", &mut String::new(), None)
            .unwrap();
        let rust_only = make(rust, "#[test] fn bounds() { assert_eq!(1, 2); }");
        assert!(revised
            .run(&rust_only.replacements(false).unwrap(), deadline, |_| true)
            .unwrap()
            .is_some());
        let swift_only = make(swift, "struct Title { let key: Int }");
        assert!(revised
            .run(&swift_only.replacements(true).unwrap(), deadline, |_| true)
            .unwrap()
            .is_none());
        assert!(revised.outcome().contains("exited successfully"));
        assert!(!revised.status().contains("Cargo"));
        for path in [rust, swift] {
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), "// initial");
        }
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

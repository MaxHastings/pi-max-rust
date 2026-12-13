//! Fixed local checks from the native consent sheet. No shell, free-form
//! arguments, inherited environment, shared target directory or fallback.
mod proposal;
use super::{
    edit::{Applied, Review},
    plan::Plan,
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DEVELOPER: &str = "/Applications/Xcode.app/Contents/Developer";
const REGISTRY: &str = "index.crates.io-1949cf8c6b5b557f";
#[derive(Clone, Copy)]
enum Suite {
    Library,
    Project,
}

impl Suite {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "library" => Ok(Self::Library),
            "project" => Ok(Self::Project),
            _ => Err("Choose a supported Cargo check.".into()),
        }
    }

    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Library => &["test", "--offline", "--locked", "--all-features", "--lib"],
            Self::Project => &["test", "--offline", "--locked", "--all-features"],
        }
    }
}

const MAX_OUTPUT: usize = 32768;

// A saved fingerprint is an untrusted local comparison, never a write
// receipt. Reopen it by the exact revision at each verification point.
pub(super) enum Reference {
    Applied(Applied),
    Saved {
        profile: PathBuf,
        revision: String,
        file: String,
    },
}

impl Reference {
    fn verify(&self, root: &Path) -> Result<(), String> {
        match self {
            Self::Applied(edit) => edit.verify(root),
            Self::Saved {
                profile,
                revision,
                file,
            } => {
                if !Plan::open(profile, root)?.matches(root, revision, file)? {
                    return Err(format!(
                        "{file} differs from the saved fingerprint. Review the current file first."
                    ));
                }
                Ok(())
            }
        }
    }

    fn outcome(&self, root: &Path) -> String {
        let (file, source) = match self {
            Self::Applied(edit) => (&edit.file, "the approved edit"),
            Self::Saved { file, .. } => (file, "the saved fingerprint"),
        };
        if self.verify(root).is_ok() {
            format!("{file} matched {source} before launch and after Cargo exited. Coverage is unknown.")
        } else {
            format!("{file} matched {source} before launch but the comparison changed or could not be verified afterward. Do not rely on this run for the current file.")
        }
    }
}

enum Runner {
    Cargo {
        suite: Suite,
        toolchain: PathBuf,
        registry: PathBuf,
    },
    Swift,
}

pub(super) struct Check {
    runner: Runner,
    root: PathBuf,
    identity: (u64, u64),
    reference: Option<Reference>,
    proposal: Option<proposal::Proposal>,
}

fn directory(path: PathBuf) -> Result<PathBuf, String> {
    if !path.is_absolute()
        || !path.is_dir()
        || path.canonicalize().ok().as_ref() != Some(&path)
        || path
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
    {
        return Err(format!(
            "Expected an available directory without links at {}",
            path.display()
        ));
    }
    Ok(path)
}

impl Check {
    pub(super) fn prepare(
        root: PathBuf,
        home: &Path,
        suite: &str,
        reference: Option<Reference>,
    ) -> Result<Self, String> {
        let suite = Suite::parse(suite)?;
        let root = directory(root)?;
        if home.starts_with(&root)
            || !root.starts_with(home)
            || ["Cargo.toml", "Cargo.lock"]
                .iter()
                .any(|f| !root.join(f).symlink_metadata().is_ok_and(|m| m.is_file()))
        {
            return Err("Choose a trusted Cargo project below your home folder with a manifest and lockfile.".into());
        }
        let meta = root.metadata().map_err(|e| e.to_string())?;
        if let Some(reference) = &reference {
            reference.verify(&root)?;
        }
        let toolchain = directory(home.join(format!(
            ".rustup/toolchains/stable-{}-apple-darwin",
            std::env::consts::ARCH
        )))?;
        let registry = home.join(".cargo/registry");
        for kind in ["cache", "index"] {
            directory(registry.join(kind).join(REGISTRY))?;
        }
        directory(DEVELOPER.into())?;
        Ok(Self {
            runner: Runner::Cargo {
                suite,
                toolchain,
                registry,
            },
            root,
            identity: (meta.dev(), meta.ino()),
            reference,
            proposal: None,
        })
    }

    pub(super) fn swift(
        root: PathBuf,
        home: &Path,
        id: &str,
        file: &str,
        original: &str,
        proposed: &str,
    ) -> Result<Self, String> {
        let root = directory(root)?;
        if home.starts_with(&root) || !root.starts_with(home) {
            return Err("Choose a trusted Swift project below your home folder.".into());
        }
        directory(DEVELOPER.into())?;
        let meta = root.metadata().map_err(|e| e.to_string())?;
        let proposal = proposal::Proposal::swift(&root, id, file, original, proposed)?;
        Ok(Self {
            runner: Runner::Swift,
            root,
            identity: (meta.dev(), meta.ino()),
            reference: None,
            proposal: Some(proposal),
        })
    }

    pub(super) fn with_proposal(
        mut self,
        id: &str,
        file: &str,
        original: &str,
        proposed: &str,
    ) -> Result<Self, String> {
        self.proposal = Some(proposal::Proposal::capture(
            &self.root, id, file, original, proposed,
        )?);
        Ok(self)
    }

    pub(super) fn consent(&self) -> Value {
        let mut details = match &self.runner {
            Runner::Cargo {
                suite,
                toolchain,
                registry,
            } => json!({"suite":match suite { Suite::Library=>"library",Suite::Project=>"project"},
                "command":format!("cargo {}",suite.args().join(" ")),"toolchain":toolchain,"registry":registry}),
            Runner::Swift => {
                json!({"suite":"swift","command":"swiftc -typecheck · one module, listed Swift files and any listed bridging header"})
            }
        };
        let (change, revision, file) = match &self.reference {
            Some(Reference::Applied(edit)) => (edit.id.as_str(), "", edit.file.as_str()),
            Some(Reference::Saved { revision, file, .. }) => ("", revision.as_str(), file.as_str()),
            None => ("", "", ""),
        };
        details["root"] = json!(self.root);
        details["identity"] = json!(format!("{}:{}", self.identity.0, self.identity.1));
        details["changeId"] = json!(change);
        details["planRevision"] = json!(revision);
        details["linkedFile"] = json!(file);
        if let Some(copy) = &self.proposal {
            details["proposalId"] = json!(copy.id);
            details["candidateFile"] = json!(copy.target);
            details["inputDigest"] = json!(copy.digest());
            details["inputs"] = json!(copy.files.keys().cloned().collect::<Vec<_>>().join("\n"));
        }
        details
    }

    fn launch(self) -> io::Result<Run> {
        let folder = tempfile::Builder::new()
            .prefix("pimax-check-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?
            .keep()
            .canonicalize()?;
        // The proposal copy is a read-only sibling of the writable scratch
        // directory. The original project is absent from the sandbox grants.
        let (project, scratch) = if let Some(copy) = &self.proposal {
            let project = folder.join("proposal");
            let scratch = folder.join("build");
            copy.stage(&project)?;
            std::fs::create_dir(&scratch)?;
            (project, scratch)
        } else {
            (self.root.clone(), folder.clone())
        };
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        let mut policy = include_str!("check.sb").to_string();
        // Canonicalizing Cargo's unpack directory requires ancestor metadata.
        // Paths are always parameters, never interpolated into the policy.
        for (i, parent) in scratch
            .ancestors()
            .skip(1)
            .chain(project.ancestors().skip(1))
            .enumerate()
        {
            policy.push_str(&format!(
                "(allow file-read-metadata (literal (param \"P{i}\")))\n"
            ));
            cmd.arg("-D").arg(format!("P{i}={}", parent.display()));
        }
        cmd.arg("-D")
            .arg(format!("PROJECT={}", project.display()))
            .arg("-D")
            .arg(format!("SCRATCH={}", scratch.display()));
        let tools = format!("{DEVELOPER}/Toolchains/XcodeDefault.xctoolchain/usr/bin");
        cmd.env_clear()
            .env("HOME", &scratch)
            .env("TMPDIR", &scratch);
        let swift = matches!(self.runner, Runner::Swift);
        match &self.runner {
            Runner::Cargo {
                suite,
                toolchain,
                registry,
            } => {
                policy.push_str(include_str!("cargo.sb"));
                cmd.arg("-D").arg(format!("RUST={}", toolchain.display()));
                for kind in ["cache", "index"] {
                    let target = registry.join(kind).join(REGISTRY);
                    let folder = scratch.join("registry").join(kind);
                    std::fs::create_dir_all(&folder)?;
                    symlink(&target, folder.join(REGISTRY))?;
                    cmd.arg("-D")
                        .arg(format!("{}={}", kind.to_uppercase(), target.display()));
                }
                let bin = toolchain.join("bin");
                cmd.arg("-p")
                    .arg(policy)
                    .arg(bin.join("cargo"))
                    .args(suite.args())
                    .env("CARGO_HOME", &scratch)
                    .env("CARGO_TARGET_DIR", scratch.join("target"))
                    .env(
                        "PATH",
                        format!(
                            "{}:{tools}:{DEVELOPER}/usr/bin:/usr/bin:/bin",
                            bin.display()
                        ),
                    )
                    .env("CC", format!("{tools}/clang"))
                    .env("AR", format!("{tools}/ar"));
            }
            Runner::Swift => {
                let copy = self
                    .proposal
                    .as_ref()
                    .ok_or_else(|| io::Error::other("Swift requires a proposal copy."))?;
                policy.push_str(include_str!("swift.sb"));
                // Xcode's plugin server cannot nest sandbox-exec. Enclose
                // the entire toolchain in one deny-default sandbox instead.
                cmd.arg("-p")
                    .arg(policy)
                    .arg(format!("{tools}/swiftc"))
                    .args([
                        "-typecheck",
                        "-diagnostic-style",
                        "llvm",
                        "-Xfrontend",
                        "-disable-sandbox",
                        "-parse-as-library",
                        "-whole-module-optimization",
                        "-module-name",
                        "Reviewed",
                        "-module-cache-path",
                    ])
                    .arg(scratch.join("cache"))
                    .env("PATH", format!("{tools}:/usr/bin:/bin"));
                if let Some(header) = copy.files.keys().find(|name| name.ends_with(".h")) {
                    cmd.arg("-import-objc-header").arg(format!("./{header}"));
                }
                for file in copy.files.keys().filter(|name| name.ends_with(".swift")) {
                    cmd.arg(format!("./{file}"));
                }
            }
        }
        let (mut reader, writer) = io::pipe()?;
        let child = cmd
            .current_dir(&project)
            .env("MACOSX_DEPLOYMENT_TARGET", "26.0")
            .env(
                "SDKROOT",
                format!("{DEVELOPER}/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"),
            )
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        let output = Arc::new(Mutex::new(Output {
            keep_first: swift,
            ..Output::default()
        }));
        let copy = output.clone();
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 {
                    break;
                }
                copy.lock().unwrap().append(&bytes[..n]);
            }
            copy.lock().unwrap().closed = true;
        });
        Ok(Run {
            child,
            swift,
            output,
            scratch: folder,
            candidate: self.proposal.map(|copy| Candidate {
                digest: copy.digest(),
                file: copy.target,
                review: copy.id,
                library_only: matches!(
                    self.runner,
                    Runner::Cargo {
                        suite: Suite::Library,
                        ..
                    }
                ),
            }),
            root: self.root,
            reference: self.reference,
        })
    }
}

#[derive(Default)]
struct Output {
    // Compiler diagnostics often cascade after an early syntax error.
    // Test reports, in contrast, normally appear at the end.
    keep_first: bool,
    bytes: VecDeque<u8>,
    truncated: bool,
    closed: bool,
}

impl Output {
    fn append(&mut self, data: &[u8]) {
        self.bytes.extend(data);
        if self.bytes.len() > MAX_OUTPUT {
            self.truncated = true;
            if self.keep_first {
                self.bytes.truncate(MAX_OUTPUT);
            } else {
                self.bytes.drain(..self.bytes.len() - MAX_OUTPUT);
            }
        }
    }

    fn text(&mut self) -> String {
        String::from_utf8_lossy(self.bytes.make_contiguous())
            .chars()
            .map(|c| {
                if (c.is_control() && !matches!(c, '\n' | '\t'))
                    || matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                {
                    '�'
                } else {
                    c
                }
            })
            .collect()
    }
}

// Cargo and project code share the output stream. These are observations
// about standard libtest reports, never a verdict or a reason to run anything.
fn reported_tests(text: &str, partial: bool) -> Option<String> {
    let mut in_tests = false;
    let mut expected = None;
    let (mut passed, mut failed, mut ignored, mut integration) = (0u64, 0u64, 0u64, 0u64);
    let mut reports = 0;
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("Running ") || line.starts_with("Doc-tests ") {
            in_tests = line.starts_with("Running tests/");
            expected = None;
        } else if let Some(rest) = line.strip_prefix("running ") {
            expected = rest.split_once(' ').and_then(|(n, kind)| {
                matches!(kind, "test" | "tests")
                    .then(|| n.parse::<u32>().ok())
                    .flatten()
            });
        } else if let Some(rest) = line.strip_prefix("test result: ") {
            let Some(count) = expected.take() else {
                continue;
            };
            let Some(summary) = rest
                .strip_prefix("ok. ")
                .or_else(|| rest.strip_prefix("FAILED. "))
            else {
                continue;
            };
            let mut fields = summary.split("; ");
            let mut number = |name: &str| {
                fields
                    .next()?
                    .strip_suffix(name)?
                    .parse::<u32>()
                    .ok()
                    .map(u64::from)
            };
            let (Some(p), Some(f), Some(i)) =
                (number(" passed"), number(" failed"), number(" ignored"))
            else {
                continue;
            };
            if p + f + i != u64::from(count) {
                continue;
            }
            reports += 1;
            passed += p;
            failed += f;
            ignored += i;
            if in_tests {
                integration += p + f;
            }
            in_tests = false;
        }
    }
    if reports == 0 {
        return None;
    }
    let label = if partial {
        "Partial output reports"
    } else {
        "Test output reports"
    };
    if passed == 0 && failed == 0 {
        return Some(format!("{label} no executed tests. {ignored} ignored."));
    }
    let mut summary = format!("{label} {passed} passed, {failed} failed, {ignored} ignored.");
    if integration > 0 {
        summary.push_str(&format!(" {integration} ran under tests/."));
    }
    Some(summary)
}

struct Candidate {
    file: String,
    review: String,
    digest: String,
    library_only: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CheckedInputs {
    pub digest: String,
    pub library_only: bool,
    pub success: bool,
    #[serde(default)]
    pub swift: bool,
}

impl CheckedInputs {
    pub fn label(&self) -> &'static str {
        if self.swift {
            "Swift type check"
        } else if self.library_only {
            "Library only"
        } else {
            "Project tests"
        }
    }

    pub fn matches(&self, root: &Path, file: &str) -> Result<bool, String> {
        if self.swift {
            return Ok(proposal::Proposal::swift_digest(root, file)? == self.digest);
        }
        Ok(proposal::Proposal::current_digest(root)? == self.digest)
    }
}

pub(super) struct Run {
    child: Child,
    swift: bool,
    output: Arc<Mutex<Output>>,
    scratch: PathBuf,
    candidate: Option<Candidate>,
    root: PathBuf,
    reference: Option<Reference>,
}

impl Run {
    pub(super) fn start(check: Check, input: &Value) -> Result<Self, String> {
        let consent = check.consent();
        if consent
            .as_object()
            .unwrap()
            .iter()
            .any(|(key, value)| input[key] != *value)
        {
            return Err("Check details changed. Review again.".into());
        }
        check
            .launch()
            .map_err(|e| format!("Could not start the local check. {e}"))
    }

    pub(super) fn poll(
        &mut self,
        stop: bool,
        review: Option<&mut Review>,
    ) -> Result<(bool, Value), String> {
        let stop_error = stop.then(|| self.child.kill().err()).flatten();
        let exit = self.child.try_wait().map_err(|e| e.to_string())?;
        if exit.is_some() {
            // A helper can keep the pipe open after Cargo exits.
            for _ in 0..10 {
                if self.output.lock().unwrap().closed {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let mut output = self.output.lock().unwrap();
        let tool = if self.swift {
            "Swift type check"
        } else {
            "Cargo"
        };
        let status = match exit {
            Some(code) if code.success() => format!("{tool} exited successfully"),
            Some(code) => format!("Check failed or interrupted ({code})"),
            None if stop_error.is_some() => format!("Could not stop {tool}. Still running."),
            None => format!("Running {tool}…"),
        };
        let partial = output.truncated || (exit.is_some() && !output.closed);
        let text = output.text();
        let summary = if exit.is_some() && !self.swift {
            reported_tests(&text, partial).unwrap_or_default()
        } else {
            String::new()
        };
        let mut warning = None;
        let link = match (&self.reference, &self.candidate, exit) {
            (Some(reference), _, Some(_)) => reference.outcome(&self.root),
            (_, Some(copy), Some(code)) => {
                if let Some(review) = review {
                    review.record_check(
                        &copy.review,
                        CheckedInputs {
                            digest: copy.digest.clone(),
                            library_only: copy.library_only,
                            success: code.success(),
                            swift: self.swift,
                        },
                    );
                    warning = review.check_warning();
                }
                if self.swift {
                    format!("Swift type check on a copy with the proposal for {}. No linking, app launch or tests. Working files may differ.",copy.file)
                } else {
                    format!("Cargo ran on a copy with the proposal for {}. Working files may differ. Coverage is unknown.", copy.file)
                }
            }
            _ => String::new(),
        };
        Ok((
            exit.is_some(),
            json!({"status":status,"link":link,"checkWarning":warning.unwrap_or_default(),"output":text,"summary":summary,"scratch":self.scratch,
            "partial":partial.to_string(),
            "failed":exit.is_some_and(|code| !code.success()).to_string(),
            "done":exit.is_some().to_string()}),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_covers_every_execution_field() {
        let fixture = || Check {
            root: "project".into(),
            runner: Runner::Cargo {
                suite: Suite::Library,
                toolchain: "rust".into(),
                registry: "registry".into(),
            },
            identity: (1, 2),
            reference: None,
            proposal: None,
        };
        let details = fixture().consent();
        assert_eq!(
            details["command"],
            "cargo test --offline --locked --all-features --lib"
        );
        assert!(Suite::parse("test --workspace").is_err());
        let project = Check {
            runner: Runner::Cargo {
                suite: Suite::parse("project").unwrap(),
                toolchain: "rust".into(),
                registry: "registry".into(),
            },
            ..fixture()
        };
        let other = project.consent();
        assert_eq!(
            other["command"],
            "cargo test --offline --locked --all-features"
        );
        assert_eq!(other["suite"], "project");
        assert!(
            matches!(Run::start(project, &details), Err(message) if message.contains("changed"))
        );
        assert!(
            matches!(Run::start(fixture(), &other), Err(message) if message.contains("changed"))
        );
        for key in [
            "root",
            "suite",
            "command",
            "identity",
            "changeId",
            "planRevision",
            "linkedFile",
            "toolchain",
            "registry",
        ] {
            let mut altered = details.clone();
            altered[key] = json!("other");
            assert!(
                matches!(Run::start(fixture(), &altered), Err(message) if message.contains("changed"))
            );
        }
    }

    #[test]
    fn saved_inputs_are_opt_in_and_bound_to_the_checked_proposal() {
        use super::super::edit::Edit;
        use std::fs;
        let profile = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let file = "src/lib.rs";
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join(file), "before").unwrap();
        fs::write(root.join("Cargo.toml"), "manifest").unwrap();
        fs::write(root.join("Cargo.lock"), "locked").unwrap();
        let digest = proposal::Proposal::capture(&root, "1", file, "before", "after")
            .unwrap()
            .digest();
        let mut review = Edit::open(&root, file, "goal", "", "")
            .unwrap()
            .review(r#"{"first":1,"last":1,"lines":["after"]}"#)
            .unwrap();
        let approval = review.fields();
        let record = CheckedInputs {
            digest: digest.clone(),
            library_only: true,
            success: false,
            swift: false,
        };
        review.record_check(approval["review"].as_str().unwrap(), record);
        review.record_check(
            "another",
            CheckedInputs {
                digest: "wrong".into(),
                library_only: false,
                success: true,
                swift: false,
            },
        );
        let acceptance = review.fields();
        assert_eq!(
            acceptance["checkWarning"],
            "Failed or interrupted · Library only"
        );
        let (_, applied) = review.apply(&acceptance).unwrap();
        let open = || Plan::open(profile.path(), &root).unwrap();
        let mut plan = open();
        let start = plan.fields();
        plan.select(&root, Some(&applied), false).unwrap();
        let first = plan
            .save("note", start["revision"].as_str().unwrap())
            .unwrap();
        let old = first["revision"].as_str().unwrap();
        assert!(open().compare_inputs(&root, old, file).is_err());
        let mut plan = open();
        plan.select(&root, Some(&applied), true).unwrap();
        let saved = plan.save("note", old).unwrap();
        assert_eq!(saved["inputCheck"], "Library only · Failed or interrupted");
        let revision = saved["revision"].as_str().unwrap();
        assert!(open().compare_inputs(&root, old, file).is_err());
        let mut prompt = String::new();
        open().include(&mut prompt, revision).unwrap();
        assert!(!prompt.contains(&digest) && !saved.to_string().contains(&digest));
        let compare = || open().compare_inputs(&root, revision, file);
        assert_eq!(compare().unwrap()["matches"], "true");
        fs::write(root.join("Cargo.lock"), "different").unwrap();
        assert!(open().matches(&root, revision, file).unwrap());
        assert_eq!(compare().unwrap()["matches"], "false");
        fs::write(root.join("Cargo.lock"), "locked").unwrap();
        fs::write(root.join("src/.hidden.rs"), "hidden").unwrap();
        assert_eq!(compare().unwrap()["matches"], "true");
        fs::write(root.join("src/new.rs"), "new").unwrap();
        assert_eq!(compare().unwrap()["matches"], "false");
        symlink(root.join(file), root.join("src/link.rs")).unwrap();
        assert!(compare().is_err());
    }

    #[test]
    fn saved_reference_is_bound_to_its_file_and_plan_without_becoming_a_receipt() {
        let profile = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let meta = root.metadata().unwrap();
        let file = "item.rs";
        let edit = Applied {
            id: "original".into(),
            root: root.clone(),
            file: file.into(),
            project: (meta.dev(), meta.ino()),
            digest: crate::sha256_hex(b"first"),
            checked: None,
        };
        let open = || Plan::open(profile.path(), &root).unwrap();
        let mut plan = open();
        let before = plan.fields();
        plan.select(&root, Some(&edit), false).unwrap();
        let saved = plan
            .save("pending", before["revision"].as_str().unwrap())
            .unwrap();
        let revision = saved["revision"].as_str().unwrap();
        let saved_ref = || Reference::Saved {
            profile: profile.path().into(),
            file: file.into(),
            revision: revision.into(),
        };
        let check = Check {
            root: root.clone(),
            identity: edit.project,
            runner: Runner::Cargo {
                suite: Suite::Project,
                toolchain: "rust".into(),
                registry: "registry".into(),
            },
            reference: Some(saved_ref()),
            proposal: None,
        };
        let details = check.consent();
        assert_eq!(details["changeId"], "");
        assert_eq!(details["planRevision"], revision);
        assert_eq!(details["linkedFile"], file);
        assert!(!details.to_string().contains(&edit.digest));
        let path = root.join(file);
        std::fs::write(&path, "first").unwrap();
        saved_ref().verify(&root).unwrap();
        assert!(saved_ref()
            .outcome(&root)
            .contains("matched the saved fingerprint before launch and after"));
        std::fs::write(&path, "different").unwrap();
        assert!(saved_ref().verify(&root).is_err());
        assert!(saved_ref().outcome(&root).contains("Do not rely"));
        std::fs::write(&path, "first").unwrap();
        open().save("another objective", revision).unwrap();
        assert!(saved_ref().verify(&root).is_err());
        assert!(saved_ref().outcome(&root).contains("Do not rely"));
        assert!(Reference::Applied(edit)
            .outcome(&root)
            .contains("matched the approved edit"));
    }

    #[test]
    fn reports_only_complete_matching_counts_without_copying_log_text() {
        let text = "Running unittests src/lib.rs\nrunning 3 tests\ntest PRIVATE ... ignored\n\
            test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n\
            Running tests/private.rs (target/debug/deps/private)\nrunning 1 test\n\
            test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out\n\
            Doc-tests private\nrunning 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured";
        assert_eq!(
            reported_tests(text, false).unwrap(),
            "Test output reports 3 passed, 1 failed, 1 ignored. 1 ran under tests/."
        );
        assert!(reported_tests(text, true)
            .unwrap()
            .starts_with("Partial output"));
        for bad in [
            "",
            "running 10 tests",
            "test result: ok. 8 passed; 0 failed; 0 ignored",
            "running 2 tests\ntest result: ok. 1 passed; 0 failed; 0 ignored",
            "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored PRIVATE",
        ] {
            assert!(reported_tests(bad, false).is_none());
        }
    }

    #[test]
    fn distinguishes_empty_reports_from_missing_output_and_mixed_suites() {
        let empty = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored";
        let skipped = "running 1 test\ntest result: ok. 0 passed; 0 failed; 1 ignored";
        let ran = "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored";
        let failed = "running 1 test\ntest result: FAILED. 0 passed; 1 failed; 0 ignored";
        assert!(reported_tests("running 1 test", true).is_none());
        for (report, partial, label, ignored) in [
            (empty, false, "Test output reports", 0),
            (skipped, false, "Test output reports", 1),
            (skipped, true, "Partial output reports", 1),
        ] {
            assert_eq!(
                reported_tests(report, partial).unwrap(),
                format!("{label} no executed tests. {ignored} ignored.")
            );
        }
        for executed in [ran, failed] {
            let mixed = format!("{empty}\n{executed}\n{skipped}");
            let summary = reported_tests(&mixed, true).unwrap();
            assert!(summary.starts_with("Partial output reports"));
            assert!(summary.contains("1 ignored"));
            assert!(!summary.contains("no executed tests"));
        }
    }

    #[test]
    fn output_limits_and_marks_control_characters() {
        let mut output = Output::default();
        output.append(&vec![b'a'; MAX_OUTPUT]);
        output.append(b"\0\x1b\xff\n");
        assert_eq!(output.bytes.len(), MAX_OUTPUT);
        assert!(output.truncated);
        assert!(output.text().ends_with("���\n"));
    }

    #[test]
    fn swift_copy_binds_siblings_header_and_target_before_launch() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().canonicalize().unwrap();
        let root = base.join("Module");
        let folder = root.join("UI");
        std::fs::create_dir_all(&folder).unwrap();
        let file = "UI/Screen.swift";
        let header = folder.join("Shared.h");
        std::fs::write(root.join(file), "before").unwrap();
        std::fs::write(folder.join("Other.swift"), "helper").unwrap();
        std::fs::write(folder.join(".secret.swift"), "hidden").unwrap();
        std::fs::write(root.join("Elsewhere.swift"), "excluded").unwrap();
        std::fs::write(&header, "header").unwrap();
        let capture = || proposal::Proposal::swift(&root, "42", file, "before", "after");
        let copy = capture().unwrap();
        assert_eq!(copy.files.len(), 3);
        assert_eq!(copy.files[file], b"after");
        assert_eq!(copy.files["UI/Shared.h"], b"header");
        let digest = copy.digest();
        let prepare = || Check {
            root: root.clone(),
            identity: (1, 1),
            runner: Runner::Swift,
            reference: None,
            proposal: Some(capture().unwrap()),
        };
        let details = prepare().consent();
        assert_eq!(details["suite"], "swift");
        assert_eq!(
            details["inputs"],
            "UI/Other.swift\nUI/Screen.swift\nUI/Shared.h"
        );
        assert!(details.get("registry").is_none());
        std::fs::write(&header, "changed").unwrap();
        assert_ne!(capture().unwrap().digest(), digest);
        assert!(matches!(Run::start(prepare(),&details),Err(e) if e.contains("changed")));
        std::fs::write(&header, "header").unwrap();
        std::fs::write(folder.join("Another.h"), "ambiguous").unwrap();
        assert!(capture().is_err());
        assert!(Suite::parse("swift").is_err());
    }

    #[test]
    fn swift_sources_refuse_links_and_compare_only_the_reviewed_folder() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let name = "Test.swift";
        let path = root.join(name);
        std::fs::write(&path, "before").unwrap();
        let proposal = proposal::Proposal::swift(&root, "1", name, "before", "after").unwrap();
        let checked = CheckedInputs {
            swift: true,
            library_only: false,
            success: true,
            digest: proposal.digest(),
        };
        assert!(!checked.matches(&root, name).unwrap());
        std::fs::write(&path, "after").unwrap();
        assert!(checked.matches(&root, name).unwrap());
        std::fs::write(root.join("Other.swift"), "more").unwrap();
        assert!(!checked.matches(&root, name).unwrap());
        symlink(&path, root.join("Link.swift")).unwrap();
        assert!(checked.matches(&root, name).is_err());
        assert!(
            proposal::Proposal::swift(&root, "1", "../Secret.swift", "before", "after").is_err()
        );
    }

    #[test]
    fn bounded_compiler_output_keeps_first_diagnostic() {
        let mut out = Output {
            keep_first: true,
            ..Output::default()
        };
        out.append(b"missing declaration\n");
        out.append(&vec![b'x'; MAX_OUTPUT]);
        out.append(b"last");
        assert!(out.truncated);
        assert_eq!(out.bytes.len(), MAX_OUTPUT);
        assert!(out.text().starts_with("missing declaration\n"));
    }
}

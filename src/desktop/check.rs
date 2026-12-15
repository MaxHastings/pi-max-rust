//! Fixed local checks from the native consent sheet. No shell, free-form
//! arguments, inherited environment, shared target directory or fallback.
mod proposal;
mod reports;
mod standalone;
mod task;
use super::{
    edit::{Applied, Review},
    plan::Plan,
};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::unix::fs::{symlink, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
pub(super) use task::TaskTests;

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

#[derive(Clone, Copy)]
pub(super) struct Replacement<'a> {
    pub path: &'a str,
    pub original: Option<&'a str>,
    pub proposed: &'a str,
}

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
            Self::Applied(edit) => (edit.label(), "the approved edit"),
            Self::Saved { file, .. } => (file.clone(), "the saved fingerprint"),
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

// A metadata-only hint for the desktop. Check preparation repeats it
// against the current directory before inspecting a toolchain or inputs.
pub(super) fn cargo_project(root: &Path, home: &Path) -> bool {
    root != home
        && root.starts_with(home)
        && ["Cargo.toml", "Cargo.lock"]
            .iter()
            .all(|f| root.join(f).symlink_metadata().is_ok_and(|m| m.is_file()))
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
        if !cargo_project(&root, home) {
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
        changes: &[Replacement<'_>],
    ) -> Result<Self, String> {
        let mut check = Self::prepare_swift(root, home)?;
        check.proposal = Some(proposal::Proposal::swift(&check.root, id, changes)?);
        Ok(check)
    }

    fn prepare_swift(root: PathBuf, home: &Path) -> Result<Self, String> {
        let root = directory(root)?;
        if home.starts_with(&root) || !root.starts_with(home) {
            return Err("Choose a trusted Swift project below your home folder.".into());
        }
        directory(DEVELOPER.into())?;
        let meta = root.metadata().map_err(|e| e.to_string())?;
        Ok(Self {
            runner: Runner::Swift,
            root,
            identity: (meta.dev(), meta.ino()),
            reference: None,
            proposal: None,
        })
    }

    pub(super) fn with_proposal(
        mut self,
        id: &str,
        changes: &[Replacement<'_>],
    ) -> Result<Self, String> {
        self.proposal = Some(proposal::Proposal::capture(&self.root, id, changes)?);
        Ok(self)
    }

    pub(super) fn consent(&self) -> Value {
        let mut details = match &self.runner {
            Runner::Cargo {
                suite,
                toolchain,
                registry,
            } => {
                let mut command = format!("cargo {}", suite.args().join(" "));
                if self.proposal.is_some() {
                    command.push_str(" · no debug info or incremental cache");
                }
                json!({"suite":match suite { Suite::Library=>"library",Suite::Project=>"project"},
                "command":command,"toolchain":toolchain,"registry":registry})
            }
            Runner::Swift => {
                let command = if self
                    .proposal
                    .as_ref()
                    .is_some_and(proposal::Proposal::swift_with_tests)
                {
                    "swiftc -c · compile each file with proposed test sources and any listed bridging header. No whole-module check, linking or test execution."
                } else {
                    "swiftc -c · compile one module with the listed Swift files and any listed bridging header. No linking or test execution."
                };
                json!({"suite":"swift","command":command})
            }
        };
        let (change, revision, file) = match &self.reference {
            Some(Reference::Applied(edit)) => (edit.id.as_str(), "", edit.label()),
            Some(Reference::Saved { revision, file, .. }) => ("", revision.as_str(), file.clone()),
            None => ("", "", String::new()),
        };
        details["root"] = json!(self.root);
        details["identity"] = json!(format!("{}:{}", self.identity.0, self.identity.1));
        details["changeId"] = json!(change);
        details["planRevision"] = json!(revision);
        details["linkedFile"] = json!(file);
        if let Some(copy) = &self.proposal {
            details["proposalId"] = json!(copy.id);
            details["candidateFile"] = json!(copy.targets.join("\n"));
            details["candidateCount"] = json!(copy.targets.len().to_string());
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
        // Only this run's compiler workspace is disposable. Neither the
        // source copy nor test output is under it, even for direct Cargo.
        let project = if let Some(copy) = &self.proposal {
            let project = folder.join("proposal");
            copy.stage(&project)?;
            project
        } else {
            self.root.clone()
        };
        let build = BuildDirectory::create(&folder)?;
        let scratch = &build.path;
        let (mut cmd, mut policy) = sandbox(&project, scratch);
        let tools = swift_tools();
        let swift = matches!(self.runner, Runner::Swift);
        match &self.runner {
            Runner::Cargo {
                suite,
                toolchain,
                registry,
            } => {
                policy.push_str(include_str!("cargo.sb"));
                let output = folder.join("test-output");
                std::fs::create_dir(&output)?;
                cmd.arg("-D")
                    .arg(format!("OUTPUT={}", output.display()))
                    .env("HOME", &output)
                    .env("TMPDIR", &output);
                cmd.arg("-D").arg(format!("RUST={}", toolchain.display()));
                for kind in ["cache", "index"] {
                    let target = registry.join(kind).join(REGISTRY);
                    let folder = scratch.join("registry").join(kind);
                    std::fs::create_dir_all(&folder)?;
                    symlink(&target, folder.join(REGISTRY))?;
                    cmd.arg("-D")
                        .arg(format!("{}={}", kind.to_uppercase(), target.display()));
                }
                // A proposal build is used once and never shared with
                // later candidates. Keep test assertions and checks on.
                if self.proposal.is_some() {
                    cmd.env("CARGO_PROFILE_TEST_DEBUG", "0")
                        .env("CARGO_PROFILE_DEV_DEBUG", "0")
                        .env("CARGO_INCREMENTAL", "0");
                }
                let bin = toolchain.join("bin");
                cmd.arg("-p")
                    .arg(policy)
                    .arg(bin.join("cargo"))
                    .args(suite.args())
                    .env("CARGO_HOME", scratch)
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
                        "-c",
                        "-diagnostic-style",
                        "llvm",
                        "-Xfrontend",
                        "-disable-sandbox",
                        "-parse-as-library",
                        "-module-name",
                        "Reviewed",
                        "-module-cache-path",
                    ])
                    .arg(scratch.join("cache"))
                    .env("PATH", format!("{tools}:/usr/bin:/bin"));
                // A standalone test can have its own entry point. Ask
                // Swift to check each primary file with its peers visible.
                if copy.swift_with_tests() {
                    cmd.args(["-j", "2"]);
                } else {
                    cmd.arg("-whole-module-optimization")
                        .arg("-o")
                        .arg(scratch.join("Reviewed.o"));
                }
                if let Some(header) = copy.files.keys().find(|name| name.ends_with(".h")) {
                    cmd.arg("-import-objc-header").arg(project.join(header));
                }
                for file in copy.files.keys().filter(|name| name.ends_with(".swift")) {
                    cmd.arg(project.join(file));
                }
            }
        }
        let (child, output) = spawn_check(cmd, if swift { scratch } else { &project }, swift)?;
        Ok(Run {
            child,
            queued: None,
            swift,
            output,
            scratch: folder,
            build,
            candidate: self.proposal.map(|copy| Candidate {
                digest: copy.digest(),
                file: copy.targets.join("\n"),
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

fn swift_tools() -> String {
    format!("{DEVELOPER}/Toolchains/XcodeDefault.xctoolchain/usr/bin")
}

fn sandbox(project: &Path, scratch: &Path) -> (Command, String) {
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
    cmd.env_clear().env("HOME", scratch).env("TMPDIR", scratch);
    (cmd, policy)
}

fn spawn_check(
    mut cmd: Command,
    directory: &Path,
    swift: bool,
) -> io::Result<(Child, Arc<Mutex<Output>>)> {
    let (mut reader, writer) = io::pipe()?;
    // The Swift driver writes one object per primary file in its
    // working directory. Keep all outputs away from the proposal.
    let child = cmd
        .process_group(0)
        .current_dir(directory)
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
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => {
                    copy.lock().unwrap().closed = true;
                    break;
                }
                Ok(n) => copy.lock().unwrap().append(&bytes[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });
    Ok((child, output))
}

#[derive(Default)]
struct Output {
    // Compiler diagnostics often cascade after an early syntax error.
    // Test reports, in contrast, normally appear at the end.
    keep_first: bool,
    bytes: VecDeque<u8>,
    reports: reports::Reports,
    truncated: bool,
    closed: bool,
}

impl Output {
    fn append(&mut self, data: &[u8]) {
        if !self.keep_first {
            self.reports.append(data);
        }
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
        display_output(self.bytes.make_contiguous())
    }
}

fn display_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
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

// Keep the local log intact. Only the draft for disclosure substitutes
// these known absolute paths. Project output can contain other private data.
fn excerpt_source(text: &str, scratch: &Path, root: &Path) -> String {
    let mut draft = text.to_owned();
    for (path, label) in [(scratch, "<check>"), (root, "<project>")] {
        if let Some(path) = path.to_str() {
            draft = draft.replace(path, label);
            if let Some(short) = path.strip_prefix("/private/var/") {
                draft = draft.replace(&format!("/var/{short}"), label);
            }
        }
    }
    draft
}

// A local editing convenience only. Neither the contents of a log nor
// the presence of a "failures:" heading can mark a run successful.
fn repair_excerpt<'a>(output: &'a str, diagnostic: &'a str, swift: bool) -> &'a str {
    // Leave space for the command and exit status in the 2,400-byte attachment.
    const LIMIT: usize = 2_160;
    let start = if !diagnostic.trim().is_empty() {
        diagnostic
    } else if swift || output.starts_with("failures:\n") {
        output
    } else if let Some(index) = output.find("\nfailures:\n") {
        &output[index + 1..]
    } else {
        return &output[output.ceil_char_boundary(output.len().saturating_sub(LIMIT))..];
    };
    &start[..start.floor_char_boundary(LIMIT)]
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parent_module: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standalone: Option<String>,
}

impl CheckedInputs {
    // Legacy records cover type checking alone. The command in the
    // current receipt identifies the stronger compilation check.
    pub(super) const SWIFT: &'static str = "Swift check";
    pub(super) const PROJECT: &'static str = "Project tests";

    pub const TEST: &'static str = "Swift test · ";

    pub fn label(&self) -> String {
        if let Some(file) = &self.standalone {
            format!("{}{file}", Self::TEST)
        } else if self.swift {
            Self::SWIFT.into()
        } else if self.library_only {
            "Library only".into()
        } else {
            Self::PROJECT.into()
        }
    }

    pub fn current_digest(&self, root: &Path, swift_targets: &[&str]) -> Result<String, String> {
        if self.swift {
            let mut targets = swift_targets.to_vec();
            if let Some(test) = self.standalone.as_deref() {
                if !targets.contains(&test) {
                    targets.push(test);
                }
            }
            return proposal::Proposal::swift_digest(root, &targets, self.parent_module);
        }
        proposal::Proposal::current_digest(root)
    }
}

// A child can still be using the workspace when a check is abandoned.
// Release it only on an explicit, confirmed end of the entire check.
struct BuildDirectory {
    path: PathBuf,
    original: std::fs::File,
    may_release: bool,
}

impl BuildDirectory {
    fn open(path: &Path) -> io::Result<std::fs::File> {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(path)
    }

    fn create(folder: &Path) -> io::Result<Self> {
        let path = folder.join("build");
        std::fs::create_dir(&path)?;
        Ok(Self {
            original: Self::open(&path)?,
            path,
            may_release: true,
        })
    }

    fn observe_exit(&mut self, pid: u32, closed: bool) {
        // Each stage starts a fresh process group. A helper can close both
        // pipes and continue to use files. Any uncertain result keeps them.
        // SAFETY: signal 0 only checks for group existence. The PID comes
        // from our reaped child and is never supplied by a caller.
        let gone = pid > 1
            && pid <= i32::MAX as u32
            && unsafe { libc::kill(-(pid as i32), 0) } == -1
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        self.may_release &= closed && gone;
    }

    fn release(self) -> io::Result<bool> {
        if !self.may_release {
            return Ok(false);
        }
        let before = self.original.metadata()?;
        let current = Self::open(&self.path)?.metadata()?;
        if (before.dev(), before.ino()) != (current.dev(), current.ino()) {
            return Ok(false);
        }
        // The enclosing run folder is outside every command's write grant.
        // remove_dir_all unlinks the registry symlinks without following them.
        std::fs::remove_dir_all(self.path)?;
        Ok(true)
    }
}

pub(super) struct Run {
    child: Child,
    // The first child owns the one-shot approval. Stop, lost status
    // and dropping that child all expire the second launch.
    pub(super) queued: Option<Value>,
    swift: bool,
    output: Arc<Mutex<Output>>,
    scratch: PathBuf,
    build: BuildDirectory,
    candidate: Option<Candidate>,
    root: PathBuf,
    reference: Option<Reference>,
}

// Use the same two manifests and launch checks as independent previews.
// Neither the model nor a client-supplied path selects an executable.
pub(super) fn pair(
    review: &Review,
    id: &str,
    suite: &str,
    home: &Path,
) -> Result<(Check, Check, Value), String> {
    Suite::parse(suite)?;
    if !review.separate_checks() {
        return Err("Choose a Rust and Swift proposal first.".into());
    }
    let cargo = review.test_copy(id, home, suite)?;
    let swift = review.test_copy(id, home, "swift")?;
    let mut details = cargo.consent();
    details["both"] = json!("yes");
    details["swiftCheck"] = json!(swift.consent().to_string());
    Ok((cargo, swift, details))
}

pub(super) fn next_check(review: &Review, home: &Path, approved: &Value) -> Result<Check, String> {
    let changed = "Check inputs changed. Review both checks again.";
    let id = approved["proposalId"].as_str().ok_or(changed)?;
    let suite = approved["suite"].as_str().ok_or(changed)?;
    let (_, swift, current) = pair(review, id, suite, home)?;
    if current != *approved {
        return Err(changed.into());
    }
    Ok(swift)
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

    pub(super) fn finish(self, result: &mut Value) {
        result["storage"] = json!(if matches!(self.build.release(), Ok(true)) {
            "Build files removed"
        } else {
            "Build files may remain in the check folder"
        });
    }

    pub(super) fn poll(
        &mut self,
        stop: bool,
        review: Option<&mut Review>,
    ) -> Result<(bool, Value), String> {
        self.build.may_release &= !stop;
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
        if let Some(status) = exit {
            self.build
                .observe_exit(self.child.id(), output.closed && status.code().is_some());
        }
        let tool = if self.swift {
            "Swift compilation"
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
            output
                .reports
                .summary(output.closed, output.truncated)
                .unwrap_or_default()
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
                            standalone: None,
                            parent_module: false,
                        },
                    );
                    warning = review.check_warning();
                }
                if self.swift {
                    format!("Swift compilation on a copy with the proposal for {}. No linking, app launch or tests. Working files may differ.",copy.file)
                } else {
                    format!("Cargo ran on a copy with the proposal for {}. Working files may differ. Coverage is unknown.", copy.file)
                }
            }
            _ => String::new(),
        };
        let failed = exit.is_some_and(|code| !code.success());
        let (excerpt, diagnostic) = if failed {
            (
                excerpt_source(&text, &self.scratch, &self.root),
                excerpt_source(
                    &display_output(output.reports.diagnostic()),
                    &self.scratch,
                    &self.root,
                ),
            )
        } else {
            (String::new(), String::new())
        };
        let draft = repair_excerpt(&excerpt, &diagnostic, self.swift);
        Ok((
            exit.is_some(),
            json!({"status":status,"link":link,"checkWarning":warning.unwrap_or_default(),"output":text,"summary":summary,"scratch":self.scratch,
            "partial":partial.to_string(),
            "failed":failed.to_string(),"excerptSource":excerpt,"firstDiagnostic":diagnostic,"repairExcerpt":draft,
            "done":exit.is_some().to_string()}),
        ))
    }
}

#[cfg(test)]
fn replacement<'a>(path: &'a str, original: &'a str, proposed: &'a str) -> Replacement<'a> {
    Replacement {
        path,
        original: Some(original),
        proposed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn build_storage_never_follows_links_or_revisits_a_previous_run() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let first = BuildDirectory::create(&root).unwrap();
        std::fs::write(first.path.join("old"), "untouched").unwrap();
        let check = tempfile::tempdir_in(&root).unwrap();
        let current = BuildDirectory::create(check.path()).unwrap();
        let copy = check.path().join("proposal");
        std::fs::write(&copy, "proposed").unwrap();
        symlink(&first.path, current.path.join("registry")).unwrap();
        assert!(current.release().unwrap());
        assert!(!check.path().join("build").exists());
        assert_eq!(std::fs::read(&copy).unwrap(), b"proposed");
        assert_eq!(std::fs::read(first.path.join("old")).unwrap(), b"untouched");
    }

    #[test]
    fn a_different_build_directory_or_link_cannot_be_removed() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let build = BuildDirectory::create(&root).unwrap();
        let original = root.join("original");
        std::fs::rename(&build.path, &original).unwrap();
        let next = BuildDirectory::create(&root).unwrap();
        std::fs::write(next.path.join("changed"), "other").unwrap();
        assert!(!build.release().unwrap());
        assert_eq!(std::fs::read(next.path.join("changed")).unwrap(), b"other");
        std::fs::rename(&next.path, root.join("other")).unwrap();
        symlink(&original, &next.path).unwrap();
        assert!(next.release().is_err());
        assert!(original.is_dir() && root.join("build").is_symlink());
    }

    #[test]
    fn a_live_group_or_uncertain_stage_keeps_the_build_folder() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let mut build = BuildDirectory::create(&root).unwrap();
        let mut child = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        build.observe_exit(child.id(), true);
        child.wait().unwrap();
        // Finishing another stage never clears a reason to retain.
        build.observe_exit(child.id(), true);
        assert!(!build.release().unwrap());
        assert!(root.join("build").is_dir());
        let mut second = BuildDirectory::create(&root.join("build")).unwrap();
        second.observe_exit(child.id(), false);
        assert!(!second.release().unwrap());
    }

    #[test]
    fn repair_excerpt_keeps_adjacent_failures_instead_of_passing_noise() {
        let failures = "failures:\n---- a stdout ----\nprimary\n---- b stdout ----\nsecondary\n";
        let output = format!("{}{failures}", "unrelated ... ok\n".repeat(400));
        assert_eq!(repair_excerpt(&output, "", false), failures);
        assert_eq!(
            repair_excerpt(&output, "compiler error", false),
            "compiler error"
        );
        let long = format!("first{}last", "🦀".repeat(2_000));
        let head = repair_excerpt(&long, "", true);
        let tail = repair_excerpt(&long, "", false);
        assert!(head.len() <= 2160 && head.starts_with("first"));
        assert!(tail.len() <= 2160 && tail.ends_with("last"));
    }

    #[test]
    fn correction_draft_substitutes_known_paths_only() {
        let scratch = Path::new("/private/var/runs/test run");
        let root = Path::new("/home/person/project");
        let original = "Compiling sample (/private/var/runs/test run/proposal)\n/var/runs/test run/build\n/home/person/project/src/lib.rs:2\nother data";
        let draft = excerpt_source(original, scratch, root);
        assert_eq!(draft, "Compiling sample (<check>/proposal)\n<check>/build\n<project>/src/lib.rs:2\nother data");
        assert_eq!(
            excerpt_source("error[E0609]", scratch, root),
            "error[E0609]"
        );
    }

    #[test]
    fn cargo_project_requires_both_files_under_home_and_rechecks_links() {
        use std::fs;
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        assert!(!cargo_project(&root, home.path()));
        fs::write(root.join("Cargo.lock"), "").unwrap();
        assert!(cargo_project(&root, home.path()));
        assert!(!cargo_project(&root, &root));
        assert!(!cargo_project(&root, &home.path().join("other")));
        fs::rename(root.join("Cargo.lock"), root.join("old")).unwrap();
        std::os::unix::fs::symlink("old", root.join("Cargo.lock")).unwrap();
        assert!(!cargo_project(&root, home.path()));
    }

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
        let mut proposal = fixture();
        proposal.proposal = Some(proposal::Proposal {
            id: "copy".into(),
            targets: vec![],
            files: Default::default(),
        });
        assert!(proposal.consent()["command"]
            .as_str()
            .unwrap()
            .ends_with("no debug info or incremental cache"));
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
        let digest =
            proposal::Proposal::capture(&root, "1", &[replacement(file, "before", "after")])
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
            standalone: None,
            parent_module: false,
        };
        review.record_check(approval["review"].as_str().unwrap(), record);
        review.record_check(
            "another",
            CheckedInputs {
                digest: "wrong".into(),
                library_only: false,
                success: true,
                swift: false,
                standalone: None,
                parent_module: false,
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
        assert!(open().compare_inputs(&root, old, file, "cargo").is_err());
        let mut plan = open();
        plan.select(&root, Some(&applied), true).unwrap();
        let saved = plan.save("note", old).unwrap();
        assert_eq!(saved["cargoCheck"], "Library only · Failed or interrupted");
        let revision = saved["revision"].as_str().unwrap();
        assert!(open().compare_inputs(&root, old, file, "cargo").is_err());
        let mut prompt = String::new();
        open().include(&mut prompt, revision).unwrap();
        assert!(!prompt.contains(&digest) && !saved.to_string().contains(&digest));
        let compare = || open().compare_inputs(&root, revision, file, "cargo");
        assert_eq!(compare().unwrap()["matches"], "true");
        fs::write(root.join(file), "changed after comparison").unwrap();
        let stale = compare().unwrap_err();
        assert!(stale.contains("File differs") && stale.contains("Input comparison skipped"));
        fs::write(root.join(file), "after").unwrap();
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
    #[cfg(target_os = "macos")]
    fn paired_check_revalidates_both_input_sets_before_swift() {
        use super::super::edit::Edit;
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let root = home.join("project");
        fs::create_dir_all(home.join(format!(
            ".rustup/toolchains/stable-{}-apple-darwin",
            std::env::consts::ARCH
        )))
        .unwrap();
        for kind in ["cache", "index"] {
            fs::create_dir_all(home.join(".cargo/registry").join(kind).join(REGISTRY)).unwrap();
        }
        for dir in ["src", "mac"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("Cargo.toml"), "manifest").unwrap();
        fs::write(root.join("Cargo.lock"), "first").unwrap();
        let make = |file| {
            fs::write(root.join(file), "original").unwrap();
            Edit::open(&root, file, "goal", "", "")
                .unwrap()
                .review(r#"{"first":1,"last":1,"lines":["draft"]}"#)
                .unwrap()
        };
        let review = make("src/lib.rs")
            .with_related(make("mac/Window.swift"))
            .unwrap();
        let id = review.fields()["review"].as_str().unwrap().to_owned();
        let (_, _, approved) = pair(&review, &id, "project", &home).unwrap();
        let swift = next_check(&review, &home, &approved).unwrap();
        assert_eq!(swift.consent()["suite"], "swift");
        assert_eq!(approved["candidateFile"], "src/lib.rs");
        assert_eq!(swift.consent()["candidateFile"], "mac/Window.swift");
        let mut changed = approved.clone();
        changed["suite"] = json!("library");
        assert!(next_check(&review, &home, &changed).is_err());
        fs::write(root.join("Cargo.lock"), "second").unwrap();
        assert!(next_check(&review, &home, &approved).is_err());
        let (_, _, current) = pair(&review, &id, "project", &home).unwrap();
        fs::write(root.join("mac/Other.swift"), "new").unwrap();
        assert!(next_check(&review, &home, &current).is_err());
    }

    #[test]
    fn reopened_pair_compares_each_suite_without_replaying_permissions() {
        use super::super::edit::Edit;
        use std::fs;
        for swift_first in [true, false] {
            let profile = tempfile::tempdir().unwrap();
            let project = tempfile::tempdir().unwrap();
            let root = project.path().canonicalize().unwrap();
            let rs = "src/lib.rs";
            let swift = "mac/Window.swift";
            for dir in ["src", "mac"] {
                fs::create_dir(root.join(dir)).unwrap();
            }
            fs::write(root.join("Cargo.toml"), "manifest").unwrap();
            fs::write(root.join("Cargo.lock"), "first").unwrap();
            let make = |file| {
                fs::write(root.join(file), "before").unwrap();
                Edit::open(&root, file, "goal", "", "")
                    .unwrap()
                    .review(r#"{"first":1,"last":1,"lines":["after"]}"#)
                    .unwrap()
            };
            let (one, two) = if swift_first {
                (swift, rs)
            } else {
                (rs, swift)
            };
            let mut pair = make(one).with_related(make(two)).unwrap();
            let id = pair.fields()["review"].as_str().unwrap().to_owned();
            let proposal = |library_only, success| CheckedInputs {
                digest: proposal::Proposal::capture(
                    &root,
                    &id,
                    &[replacement(rs, "before", "after")],
                )
                .unwrap()
                .digest(),
                library_only,
                success,
                swift: false,
                standalone: None,
                parent_module: false,
            };
            pair.record_check(&id, proposal(true, true));
            pair.record_check(&id, proposal(true, false));
            fs::write(root.join("Cargo.lock"), "second").unwrap();
            pair.record_check(&id, proposal(false, true));
            pair.record_check(
                &id,
                CheckedInputs {
                    digest: proposal::Proposal::swift(
                        &root,
                        &id,
                        &[replacement(swift, "before", "after")],
                    )
                    .unwrap()
                    .digest(),
                    library_only: false,
                    success: true,
                    swift: true,
                    standalone: None,
                    parent_module: false,
                },
            );
            let mut acceptance = pair.fields();
            assert!(acceptance["checkWarning"]
                .as_str()
                .unwrap()
                .contains("Library only"));
            acceptance["approveAll"] = json!("yes");
            let (_, applied) = pair.apply(&acceptance).unwrap();
            let open = || Plan::open(profile.path(), &root).unwrap();
            let mut plan = open();
            let start = plan.fields();
            plan.select(&root, Some(&applied), true).unwrap();
            let saved = plan
                .save("follow up", start["revision"].as_str().unwrap())
                .unwrap();
            assert_eq!(open().fields(), saved);
            assert_eq!(
                saved["cargoCheck"],
                "Library only · Failed or interrupted\nProject tests · Cargo exited successfully"
            );
            assert_eq!(
                saved["swiftCheck"],
                "Swift check · Compiler exited successfully"
            );
            let compare = |kind| {
                open().compare_inputs(
                    &root,
                    saved["revision"].as_str().unwrap(),
                    &applied.label(),
                    kind,
                )
            };
            assert!(compare("all").is_err());
            assert_eq!(compare("swift").unwrap()["matches"], "true");
            let cargo = compare("cargo").unwrap();
            assert_eq!(cargo["matches"], "false");
            assert_eq!(cargo["status"],"Library only · Inputs differ from the saved copy\nProject tests · Inputs match the saved copy");
            fs::write(root.join("mac/Other.swift"), "extra").unwrap();
            assert_eq!(compare("swift").unwrap()["matches"], "false");
            symlink(root.join(swift), root.join("mac/Link.swift")).unwrap();
            assert!(compare("swift").is_err());
            assert_eq!(compare("cargo").unwrap(), cargo);
            fs::write(root.join(swift), "changed").unwrap();
            assert!(compare("cargo")
                .unwrap_err()
                .contains("Input comparison skipped"));
        }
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
            related: vec![],
            checked: Vec::new(),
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
    fn cargo_counts_survive_eviction_of_both_headers_and_entire_suites() {
        let mut output = Output::default();
        output.append(b"warning: private detail\n");
        output.append(b"running 2 tests\ntest result: ok. 2 passed; 0 failed; 0 ignored\nRunning tests/noisy.rs\nrunning 1 test\n");
        for _ in 0..5000 {
            output.append(b"verbose output\n");
        }
        output.append(b"test result: ok. 1 passed; 0 failed; 0 ignored\nDoc-tests demo\nrunning 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored\n");
        assert_eq!(output.bytes.len(), MAX_OUTPUT);
        assert!(!output.text().contains("running 2 tests"));
        assert!(output.truncated);
        let summary = output.reports.summary(true, output.truncated).unwrap();
        assert_eq!(summary,"Reported totals including earlier output · 3 passed, 0 failed, 0 ignored. 1 ran under tests/. Output included warning lines.");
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
        let capture =
            || proposal::Proposal::swift(&root, "42", &[replacement(file, "before", "after")]);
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
        assert!(details["command"]
            .as_str()
            .unwrap()
            .starts_with("swiftc -c "));
        let mut old = details.clone();
        old["command"] = json!(
            "swiftc -typecheck · one module, listed Swift files and any listed bridging header"
        );
        assert!(matches!(Run::start(prepare(), &old), Err(e) if e.contains("changed")));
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
        let proposal =
            proposal::Proposal::swift(&root, "1", &[replacement(name, "before", "after")]).unwrap();
        let checked = CheckedInputs {
            swift: true,
            standalone: None,
            parent_module: false,
            library_only: false,
            success: true,
            digest: proposal.digest(),
        };
        assert_ne!(
            checked.current_digest(&root, &[name]).unwrap(),
            checked.digest
        );
        std::fs::write(&path, "after").unwrap();
        assert_eq!(
            checked.current_digest(&root, &[name]).unwrap(),
            checked.digest
        );
        std::fs::write(root.join("Other.swift"), "more").unwrap();
        assert_ne!(
            checked.current_digest(&root, &[name]).unwrap(),
            checked.digest
        );
        symlink(&path, root.join("Link.swift")).unwrap();
        assert!(checked.current_digest(&root, &[name]).is_err());
        assert!(proposal::Proposal::swift(
            &root,
            "1",
            &[replacement("../Secret.swift", "before", "after")]
        )
        .is_err());
    }

    #[test]
    fn cargo_diagnostic_survives_eviction_without_losing_the_tail() {
        let start = b"error[E0425]: missing item\n --> src/lib.rs:21\n";
        for split in 0..=start.len() {
            let mut out = Output::default();
            out.append(b"Compiling crate\nwarning: example error: skipped\n");
            out.append(&start[..split]);
            out.append(&start[split..]);
            out.append(&vec![b'x'; MAX_OUTPUT]);
            out.append(b"\nerror: could not compile crate\n");
            assert_eq!(out.reports.diagnostic().len(), MAX_OUTPUT);
            assert!(out.reports.diagnostic().starts_with(start));
            let tail = out.text();
            assert!(!tail.contains("missing item"));
            assert!(tail.ends_with("error: could not compile crate\n"));
        }
    }

    #[test]
    fn cargo_keeps_test_failures_and_treats_diagnostics_as_untrusted() {
        let mut out = Output::default();
        out.append(b"error: unexpected token\n --> /path/project/file.rs\n\x1b\xff\n");
        let source = excerpt_source(
            &display_output(out.reports.diagnostic()),
            Path::new("/path/build"),
            Path::new("/path/project"),
        );
        assert_eq!(
            source,
            "error: unexpected token\n --> <project>/file.rs\n\u{fffd}\u{fffd}\n"
        );
        out.append(b"running 1 test\nerror[E0123]: printed by a test\nassertion failed\nerror: test failed, to rerun pass --lib\n");
        assert!(out.reports.diagnostic().is_empty());
        assert!(out.text().contains("assertion failed"));
        let mut failed = Output::default();
        failed.append(b"assertion failed\nerror: test failed, to rerun pass --lib\n");
        assert!(failed.reports.diagnostic().is_empty());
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

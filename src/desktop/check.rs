//! Fixed Cargo actions from the native consent sheet. No shell, free-form
//! arguments, inherited environment, shared target directory or fallback.
use super::edit::Applied;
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

pub(super) struct Check {
    suite: Suite,
    root: PathBuf,
    toolchain: PathBuf,
    registry: PathBuf,
    identity: (u64, u64),
    applied: Option<Applied>,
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
        applied: Option<Applied>,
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
        if let Some(edit) = &applied {
            edit.verify(&root)?;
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
            suite,
            root,
            toolchain,
            registry,
            identity: (meta.dev(), meta.ino()),
            applied,
        })
    }

    pub(super) fn consent(&self) -> Value {
        let suite = match self.suite {
            Suite::Library => "library",
            Suite::Project => "project",
        };
        json!({"root":self.root,"suite":suite,"command": format!("cargo {}",self.suite.args().join(" ")),
               "identity":format!("{}:{}",self.identity.0,self.identity.1),
               "changeId":self.applied.as_ref().map_or("",|a|a.id.as_str()),
               "linkedFile":self.applied.as_ref().map_or("",|a|a.file.as_str()),
               "toolchain":self.toolchain,"registry":self.registry})
    }

    fn launch(self) -> io::Result<Run> {
        let scratch = tempfile::Builder::new()
            .prefix("pimax-check-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()?
            .keep()
            .canonicalize()?;
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        let mut policy = include_str!("check.sb").to_string();
        // Canonicalizing Cargo's unpack directory requires ancestor metadata.
        // Paths are always parameters, never interpolated into the policy.
        for (i, parent) in scratch
            .ancestors()
            .skip(1)
            .chain(self.root.ancestors().skip(1))
            .enumerate()
        {
            policy.push_str(&format!(
                "(allow file-read-metadata (literal (param \"P{i}\")))\n"
            ));
            cmd.arg("-D").arg(format!("P{i}={}", parent.display()));
        }
        for (key, path) in [
            ("PROJECT", &self.root),
            ("RUST", &self.toolchain),
            ("SCRATCH", &scratch),
        ] {
            cmd.arg("-D").arg(format!("{key}={}", path.display()));
        }
        for kind in ["cache", "index"] {
            let target = self.registry.join(kind).join(REGISTRY);
            let folder = scratch.join("registry").join(kind);
            std::fs::create_dir_all(&folder)?;
            symlink(&target, folder.join(REGISTRY))?;
            cmd.arg("-D")
                .arg(format!("{}={}", kind.to_uppercase(), target.display()));
        }
        let bin = self.toolchain.join("bin");
        let tools = format!("{DEVELOPER}/Toolchains/XcodeDefault.xctoolchain/usr/bin");
        let (mut reader, writer) = io::pipe()?;
        let child = cmd
            .arg("-p")
            .arg(policy)
            .arg(bin.join("cargo"))
            .args(self.suite.args())
            .current_dir(&self.root)
            .env_clear()
            .env("HOME", &scratch)
            .env("TMPDIR", &scratch)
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
            .env("AR", format!("{tools}/ar"))
            .env("MACOSX_DEPLOYMENT_TARGET", "26.0")
            .env(
                "SDKROOT",
                format!("{DEVELOPER}/Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk"),
            )
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        let output = Arc::new(Mutex::new(Output::default()));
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
            output,
            scratch,
            root: self.root,
            applied: self.applied,
        })
    }
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    truncated: bool,
    closed: bool,
}

impl Output {
    fn append(&mut self, data: &[u8]) {
        self.bytes.extend(data);
        if self.bytes.len() > MAX_OUTPUT {
            self.truncated = true;
            self.bytes.drain(..self.bytes.len() - MAX_OUTPUT);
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
    let mut summary = format!("{label} {passed} passed, {failed} failed, {ignored} ignored.");
    if integration > 0 {
        summary.push_str(&format!(" {integration} ran under tests/."));
    }
    Some(summary)
}

pub(super) struct Run {
    child: Child,
    output: Arc<Mutex<Output>>,
    scratch: PathBuf,
    root: PathBuf,
    applied: Option<Applied>,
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

    pub(super) fn poll(&mut self, stop: bool) -> Result<(bool, Value), String> {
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
        let status = match exit {
            Some(code) if code.success() => "Cargo exited successfully".into(),
            Some(code) => format!("Check failed or interrupted ({code})"),
            None if stop_error.is_some() => "Could not stop Cargo. Still running.".into(),
            None => "Running Cargo…".into(),
        };
        let partial = output.truncated || (exit.is_some() && !output.closed);
        let text = output.text();
        let summary = if exit.is_some() {
            reported_tests(&text, partial).unwrap_or_default()
        } else {
            String::new()
        };
        let link = match (&self.applied, exit) {
            (Some(edit), Some(_)) if edit.verify(&self.root).is_ok() =>
                format!("{} matched the approved edit before launch and after Cargo exited. Coverage is unknown.",edit.file),
            (Some(edit), Some(_)) =>
                format!("{} matched before launch but changed or could not be verified afterward. Do not rely on this run for the current file.",edit.file),
            _ => String::new(),
        };
        Ok((
            exit.is_some(),
            json!({"status":status,"link":link,"output":text,"summary":summary,"scratch":self.scratch,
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
            suite: Suite::Library,
            root: "project".into(),
            toolchain: "rust".into(),
            registry: "registry".into(),
            identity: (1, 2),
            applied: None,
        };
        let details = fixture().consent();
        assert_eq!(
            details["command"],
            "cargo test --offline --locked --all-features --lib"
        );
        assert!(Suite::parse("test --workspace").is_err());
        let project = Check {
            suite: Suite::parse("project").unwrap(),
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
    fn output_limits_and_marks_control_characters() {
        let mut output = Output::default();
        output.append(&vec![b'a'; MAX_OUTPUT]);
        output.append(b"\0\x1b\xff\n");
        assert_eq!(output.bytes.len(), MAX_OUTPUT);
        assert!(output.truncated);
        assert!(output.text().ends_with("���\n"));
    }
}

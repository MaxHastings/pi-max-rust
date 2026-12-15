//! Optional standalone Swift regression program. The choice comes from
//! the preflight source list. Keep app entry files out of the test executable.
use super::{proposal::Proposal, sandbox, spawn_check, swift_tools, Run};
use std::path::Path;

pub(super) fn program(copy: &Proposal) -> Option<String> {
    if !copy.swift_with_tests() {
        return None;
    }
    let mut candidates = copy.files.iter().filter_map(|(file, bytes)| {
        let path = Path::new(file);
        if !file.ends_with(".swift")
            || !matches!(path.parent()?.file_name()?.to_str()?, "tests" | "Tests")
            || !std::str::from_utf8(bytes)
                .ok()?
                .lines()
                .any(|line| line.trim() == "@main")
        {
            return None;
        }
        Some(file)
    });
    let only = candidates.next()?;
    candidates.next().is_none().then(|| only.clone())
}

// Fix the exclusions when the engineer previews the original sources.
// Removing an entry marker in a draft cannot opt that file into execution.
// This is a narrow convention, not a Swift parser or dependency resolver.
pub(super) fn compile_only(copy: &Proposal, test: &str) -> Vec<String> {
    copy.files
        .iter()
        .filter(|(path, bytes)| {
            path.as_str() != test
                && path.ends_with(".swift")
                && std::str::from_utf8(bytes).is_ok_and(|source| {
                    source
                        .lines()
                        .any(|line| line.split_whitespace().next() == Some("@main"))
                })
        })
        .map(|(path, _)| path.clone())
        .collect()
}

#[derive(Copy, Clone)]
pub(super) enum Stage {
    Link,
    Execute,
}

impl Stage {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Link => "Swift link",
            Self::Execute => "Swift test",
        }
    }
}

// Keep crash backtraces and register dumps local.
pub(super) fn excerpt(output: &str) -> &str {
    for line in output.lines() {
        if line.contains("Precondition failed")
            || line.contains("Fatal error")
            || line.contains("Assertion failed")
        {
            return line;
        }
        if line.starts_with("***") || line.starts_with("Thread ") {
            return output.split_once(line).unwrap().0;
        }
    }
    output
}

impl Run {
    // The compiler emitted one object per source into its private
    // scratch folder. Neither a model nor a file supplies command text.
    pub(super) fn standalone(
        &mut self,
        stage: Stage,
        program: &str,
        compile_only: &[String],
    ) -> Result<(), String> {
        let copy = self
            .candidate
            .as_ref()
            .filter(|_| self.swift)
            .ok_or("No Swift draft.")?;
        let build = self.scratch.join("build");
        let binary = build.join("ReviewedTests");
        let project = self.scratch.join("proposal");
        let failed = "Could not start standalone Swift verification.";
        let (command, cwd) = match stage {
            Stage::Link => {
                let (mut cmd, mut policy) = sandbox(&project, &build);
                policy.push_str(include_str!("../swift.sb"));
                let tools = swift_tools();
                cmd.arg("-p")
                    .arg(policy)
                    .arg(format!("{tools}/swiftc"))
                    .env("PATH", format!("{tools}:/usr/bin:/bin"));
                let existing = (!copy.file.lines().any(|path| path == program)).then_some(program);
                for file in copy.file.lines().chain(existing) {
                    if compile_only.iter().any(|skip| skip == file) {
                        continue;
                    }
                    let stem = Path::new(file).file_stem().ok_or(failed)?;
                    let mut object = stem.to_os_string();
                    object.push(".o");
                    let path = build.join(object);
                    if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
                        return Err(failed.into());
                    }
                    cmd.arg(path);
                }
                cmd.arg("-o").arg(&binary);
                (cmd, build)
            }
            Stage::Execute => {
                let output = self.scratch.join("test-output");
                std::fs::create_dir(&output).map_err(|_| failed)?;
                if !binary.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
                    return Err(failed.into());
                }
                let (mut cmd, mut policy) = sandbox(&project, &output);
                policy.push_str("(allow file-read* file-map-executable process-exec (literal (param \"TEST\")))\n");
                cmd.arg("-D")
                    .arg(format!("TEST={}", binary.display()))
                    .arg("-p")
                    .arg(policy)
                    .arg(binary);
                (cmd, output)
            }
        };
        (self.child, self.output) = spawn_check(command, &cwd, true).map_err(|_| failed)?;
        Ok(())
    }
}

//! A new target names an absent source under an existing, pinned
//! directory. A task can grant a basename choice beside a reviewed source.
use super::{Candidate, Edit, Review, WorkspacePin, EDIT_CAP};
use crate::desktop::evidence;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;

const UNAVAILABLE: &str =
    "Choose an unused source path in an existing project subfolder. Rust files belong in src, tests, examples or benches.";

// New sources require a subfolder. Keep existing Rust paths restorable.
// A named Rust sibling has a narrower scope than a user-specified path.
fn source_type(name: &str, sibling: bool) -> Option<&str> {
    let (parent, leaf) = name.rsplit_once('/')?;
    let (stem, ext) = leaf.rsplit_once('.')?;
    if stem.is_empty()
        || !evidence::code_extension(ext)
        || name.matches('/').count() > 12
        || (ext != "rs"
            && parent
                .split('/')
                .any(|dir| matches!(dir, "node_modules" | "vendor" | "build" | "dist")))
    {
        return None;
    }
    if ext == "rs" {
        match parent.split('/').next()? {
            "src" | "tests" => (),
            "examples" | "benches" if !sibling => (),
            _ => return None,
        }
    }
    Some(ext)
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Pin {
    Existing(WorkspacePin),
    New {
        path: PathBuf,
        project: (u64, u64),
        directory: (u64, u64),
    },
}

impl Pin {
    pub(super) fn resolved(&self) -> &Path {
        match self {
            Self::Existing(pin) => pin.resolved(),
            Self::New { path, .. } => path,
        }
    }

    pub(super) fn identity(&self) -> Option<(u64, u64)> {
        match self {
            Self::Existing(pin) => pin.identity(),
            Self::New { directory, .. } => Some(*directory),
        }
    }

    fn absent(root: &Path, name: &str) -> Result<Self, String> {
        evidence::check_path(name)?;
        let (parent, leaf) = name.rsplit_once('/').ok_or(UNAVAILABLE)?;
        if source_type(name, false).is_none()
            || !super::displayable(name)
            || root.canonicalize().as_deref().ok() != Some(root)
        {
            return Err(UNAVAILABLE.into());
        }
        let folder = evidence::directory(root, parent).map_err(|_| UNAVAILABLE)?;
        let path = folder.join(leaf);
        if !matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
            return Err(UNAVAILABLE.into());
        }
        let project = root.metadata().map_err(|_| UNAVAILABLE)?;
        let dir = folder.symlink_metadata().map_err(|_| UNAVAILABLE)?;
        Ok(Self::New {
            path,
            project: (project.dev(), project.ino()),
            directory: (dir.dev(), dir.ino()),
        })
    }
}

impl Edit {
    pub(in crate::desktop) fn sibling_parent(root: &Path, source: &str) -> Option<(u64, u64)> {
        source_type(source, true)?;
        let folder = evidence::directory(root, source.rsplit_once('/')?.0).ok()?;
        let meta = folder.symlink_metadata().ok()?;
        meta.is_dir().then(|| (meta.dev(), meta.ino()))
    }

    pub(in crate::desktop) fn new_sibling(
        root: &Path,
        project: (u64, u64),
        source: &str,
        parent: (u64, u64),
        name: &str,
        goal: &str,
    ) -> Option<(String, Self)> {
        let (stem, ext) = name.rsplit_once('.')?;
        if ext != source_type(source, true)?
            || stem.is_empty()
            || name.len() > 128
            || !stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || Self::sibling_parent(root, source) != Some(parent)
        {
            return None;
        }
        let path = format!("{}/{name}", source.rsplit_once('/')?.0);
        let edit = Self::new_source(root, &path, goal).ok()?;
        if !matches!(edit.pin, Pin::New { project: p, directory: d, .. } if p == project && d == parent)
        {
            return None;
        }
        Some((path, edit))
    }

    pub(in crate::desktop) fn new_source(
        root: &Path,
        file: &str,
        instruction: &str,
    ) -> Result<Self, String> {
        if instruction.trim().is_empty() {
            return Err("Describe the new source first.".into());
        }
        Ok(Self::initial(
            root,
            file,
            instruction,
            Pin::absent(root, file)?,
            String::new(),
        ))
    }

    pub(in crate::desktop) fn validate_destination(root: &Path, file: &str) -> Result<(), String> {
        Pin::absent(root, file).map(|_| ())
    }

    pub(super) fn creating(&self) -> bool {
        matches!(self.pin, Pin::New { .. })
    }

    pub(super) fn check_absent(&self) -> Result<(), String> {
        if Pin::absent(&self.root, &self.file).as_ref() == Ok(&self.pin) {
            Ok(())
        } else {
            Err("The new path is occupied or its folder changed. No file was replaced.".into())
        }
    }

    pub(in crate::desktop) fn create(
        mut self,
        mut text: String,
        plan: &str,
        task: &str,
    ) -> Result<Review, String> {
        if !self.creating() || text.trim().is_empty() || !super::displayable(&text) {
            return Err("Supply nonempty LF source for the new file.".into());
        }
        if !text.ends_with('\n') {
            text.push('\n');
        }
        if text.len() >= EDIT_CAP {
            return Err("The new source exceeds 512 KiB.".into());
        }
        self.plan = plan.into();
        self.task_files = Some(task.into());
        let editable = vec![true; text.lines().count()];
        self.finish_review(Candidate { text, editable }, None)
    }

    pub(super) fn stage<'a>(&'a self, text: &str) -> Result<Prepared<'a>, String> {
        self.check()?;
        if self.creating() {
            let path = self.pin.resolved();
            let mut temp = NamedTempFile::new_in(path.parent().ok_or(UNAVAILABLE)?)
                .map_err(|e| e.to_string())?;
            temp.write_all(text.as_bytes())
                .and_then(|_| temp.as_file().sync_all())
                .map_err(|e| e.to_string())?;
            return Ok(Prepared::New(path, temp));
        }
        let change = crate::stage_with_cap(
            &self.root,
            self.file.as_ref(),
            &self.original,
            text,
            EDIT_CAP,
        )
        .map_err(|e| e.to_string())?;
        if change.resolved != self.pin.resolved() {
            return Err("The reviewed location changed. No change applied.".into());
        }
        Ok(Prepared::Existing(change))
    }
}

pub(super) enum Prepared<'a> {
    Existing(crate::StagedChange<'a>),
    New(&'a Path, NamedTempFile),
}

impl Prepared<'_> {
    pub(super) fn file(&self) -> &std::fs::File {
        match self {
            Self::Existing(change) => change.temp_file.as_file(),
            Self::New(_, temp) => temp.as_file(),
        }
    }

    pub(super) fn commit(self) -> io::Result<()> {
        match self {
            Self::Existing(change) => change.commit(),
            Self::New(path, temp) => temp
                .persist_noclobber(path)
                .map(|_| ())
                .map_err(|e| e.error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn new_siblings_stay_in_the_listed_language_and_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let meta = root.metadata().unwrap();
        let project = (meta.dev(), meta.ino());
        fs::create_dir(root.join("ui")).unwrap();
        let source = "ui/Order.tsx";
        fs::write(root.join(source), "export const order = 1").unwrap();
        let pin = Edit::sibling_parent(&root, source).unwrap();
        let choose = |name| Edit::new_sibling(&root, project, source, pin, name, "add a test");
        for name in [
            "Order.tsx",
            "../bad.tsx",
            ".hidden.tsx",
            "test.py",
            "test.sh",
            "test.rs",
            "test.TSX",
        ] {
            assert!(choose(name).is_none(), "{name}");
        }
        for path in [
            "App.swift",
            "lib.py",
            "ui/build.sh",
            "ui/private.toml",
            "ui/example.rs",
        ] {
            assert!(Edit::sibling_parent(&root, path).is_none(), "{path}");
        }
        assert_eq!(choose("OrderTest.tsx").unwrap().0, "ui/OrderTest.tsx");
        fs::rename(root.join("ui"), root.join("old")).unwrap();
        fs::create_dir(root.join("ui")).unwrap();
        assert!(choose("OrderTest.tsx").is_none());
    }

    #[test]
    fn new_source_requires_an_absent_pinned_target_and_never_clobbers_a_late_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let tests = root.join("tests");
        fs::create_dir(&tests).unwrap();
        symlink(&tests, root.join("src")).unwrap();
        symlink("missing", tests.join("dangling.rs")).unwrap();
        for path in [
            "tests/../a.rs",
            "build.rs",
            "src/link.rs",
            "tests/dangling.rs",
            "tests/target/a.rs",
            "tests/.secret.rs",
            "tests/no/a.rs",
            "tests/name.txt",
        ] {
            assert!(Edit::new_source(&root, path, "new").is_err(), "{path}");
        }
        let target = Edit::new_source(&root, "tests/new.rs", "new").unwrap();
        let prepared = target.stage("fn test() {}\n").unwrap();
        let path = tests.join("new.rs");
        fs::write(&path, "someone else's work").unwrap();
        assert!(prepared.commit().is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "someone else's work");
        fs::rename(&tests, root.join("before")).unwrap();
        fs::create_dir(&tests).unwrap();
        assert!(target.check().is_err());
        assert!(!path.exists());
    }

    #[test]
    fn new_file_review_requires_explicit_creation_and_rejects_a_changed_destination() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("tests")).unwrap();
        let prepare = || {
            Edit::new_source(&root, "tests/check.rs", "test it")
                .unwrap()
                .create("#[test] fn check() {}".into(), "", "task")
                .unwrap()
        };
        let review = prepare();
        let mut fields = review.fields();
        assert_eq!(fields["newSource"], "tests/check.rs");
        assert_eq!(fields["proposed"], "#[test] fn check() {}\n");
        fields.as_object_mut().unwrap().remove("newSource");
        assert!(review.apply(&fields).is_err());
        let review = prepare();
        let fields = review.fields();
        let file = root.join("tests/check.rs");
        assert!(!file.exists());
        fs::write(&file, "existing").unwrap();
        assert!(review.apply(&fields).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "existing");
    }
}

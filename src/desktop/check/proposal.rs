//! An explicit copy of bounded inputs for a local check. Collect
//! bytes before launch so the bytes reviewed by digest are the ones staged.
use super::Replacement;
use crate::desktop::evidence;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const LIMIT: usize = 8 * 1024 * 1024;
const TOO_LARGE: &str = "Proposal checks support up to 512 entries and 8 MiB of inputs.";

pub(super) struct Proposal {
    pub id: String,
    pub targets: Vec<String>,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Proposal {
    pub fn capture(root: &Path, id: &str, changes: &[Replacement<'_>]) -> Result<Self, String> {
        let files = Self::collect(root, changes)?;
        Self::new(id, changes, files)
    }

    fn new(
        id: &str,
        changes: &[Replacement<'_>],
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        if changes.is_empty() {
            return Err("Review a proposed change first.".into());
        }
        Ok(Self {
            id: id.into(),
            targets: changes
                .iter()
                .map(|change| change.path.to_owned())
                .collect(),
            files,
        })
    }

    pub(super) fn collect(
        root: &Path,
        changes: &[Replacement<'_>],
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut paths = vec!["Cargo.toml".to_owned(), "Cargo.lock".to_owned()];
        let mut queue = vec![
            "src".to_owned(),
            "tests".into(),
            "examples".into(),
            "benches".into(),
            "build.rs".into(),
        ];
        let mut entries =
            paths.len() + queue.len() + changes.iter().filter(|c| c.original.is_none()).count();
        while let Some(name) = queue.pop() {
            evidence::check_path(&name)?;
            let path = root.join(&name);
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound && !name.contains('/') => {
                    continue
                }
                Err(e) => return Err(format!("{name}: {e}")),
            };
            if meta.is_dir() {
                if name == "build.rs" || name.matches('/').count() >= 12 {
                    return Err(format!("Unsupported Cargo directory layout at {name}."));
                }
                let dir = evidence::directory(root, &name).map_err(|e| format!("{name}: {e}"))?;
                for child in fs::read_dir(dir).map_err(|e| format!("{name}: {e}"))? {
                    entries += 1;
                    if entries > 512 {
                        return Err(TOO_LARGE.into());
                    }
                    let part = child.map_err(|e| format!("{name}: {e}"))?.file_name();
                    if crate::is_hidden_search_entry(&part) {
                        continue;
                    }
                    let part = part
                        .to_str()
                        .filter(|s| super::super::edit::displayable(s))
                        .ok_or_else(|| format!("Unsupported input name in {name}."))?;
                    queue.push(format!("{name}/{part}"));
                }
            } else if !meta.is_file() {
                return Err(format!("Unsupported Cargo input or link at {name}."));
            } else if name.ends_with(".rs") || name.ends_with(".sb") {
                paths.push(name);
            }
        }
        Self::read_inputs(root, paths, changes, ".rs")
    }

    // Read peers of the app files. Include only explicitly proposed test
    // files in a direct tests subfolder, never a recursive directory walk.
    fn swift_inputs(
        root: &Path,
        targets: &[&str],
        changes: &[Replacement<'_>],
        parent_module: bool,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let parent = targets
            .iter()
            .map(|target| target.rsplit_once('/').map_or("", |(dir, _)| dir))
            .min_by_key(|dir| Path::new(dir).components().count())
            .ok_or("Review a Swift proposal first.")?;
        let parent = if parent_module {
            let (dir, child) = parent.rsplit_once('/').unwrap_or(("", parent));
            if !matches!(child, "tests" | "Tests") {
                return Err("Missing Swift test folder.".into());
            }
            dir
        } else {
            parent
        };
        let creating = |path: &str| {
            changes
                .iter()
                .any(|c| c.original.is_none() && c.path == path)
        };
        let mut paths = Vec::new();
        for &target in targets {
            evidence::check_path(target)?;
            if !target.ends_with(".swift") || !super::super::edit::displayable(target) {
                return Err("Choose only Swift targets for this check.".into());
            }
            let dir = target.rsplit_once('/').map_or("", |(dir, _)| dir);
            if dir != parent {
                let child = Path::new(dir)
                    .strip_prefix(parent)
                    .ok()
                    .and_then(Path::to_str);
                if !matches!(child, Some("tests" | "Tests")) {
                    return Err("Check Swift files in one folder and proposed files directly under its tests folder.".into());
                }
                if !creating(target) {
                    paths.push(target.to_owned());
                }
            }
        }
        let folder = evidence::directory(root, parent)?;
        let nested = paths.len();
        let mut header = false;
        for (index, entry) in fs::read_dir(folder).map_err(|e| e.to_string())?.enumerate() {
            if index + nested >= 512 {
                return Err(TOO_LARGE.into());
            }
            let name = entry.map_err(|e| e.to_string())?.file_name();
            if crate::is_hidden_search_entry(&name) {
                continue;
            }
            let name = name.to_str().ok_or("Unsupported name in Swift folder.")?;
            if !name.ends_with(".swift") && !name.ends_with(".h") {
                continue;
            }
            if name.ends_with(".h") && std::mem::replace(&mut header, true) {
                return Err(
                    "Swift checks support at most one bridging header in the folder.".into(),
                );
            }
            let path = Path::new(parent).join(name).to_string_lossy().into_owned();
            evidence::check_path(&path)?;
            if !super::super::edit::displayable(&path) {
                return Err("Unsupported Swift input name.".into());
            }
            paths.push(path);
        }
        if targets
            .iter()
            .any(|&target| !creating(target) && !paths.iter().any(|p| p == target))
        {
            return Err("Swift target missing from the folder.".into());
        }
        // The compiler and standalone linker both name objects by stem.
        // A new source must not shadow a different module or test input.
        for new in changes.iter().filter(|c| c.original.is_none()) {
            let leaf = Path::new(new.path)
                .file_name()
                .ok_or("Missing Swift filename.")?;
            if paths.iter().any(|p| {
                Path::new(p)
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case(leaf))
            }) {
                return Err("Use a different filename for the new Swift source.".into());
            }
        }
        Self::read_inputs(root, paths, changes, ".swift")
    }

    pub fn swift(root: &Path, id: &str, changes: &[Replacement<'_>]) -> Result<Self, String> {
        let targets: Vec<_> = changes.iter().map(|c| c.path).collect();
        let files = Self::swift_inputs(root, &targets, changes, false)?;
        Self::new(id, changes, files)
    }

    // A task authorizes one fixed module. Revalidate the entire preview
    // before each compilation, including tests that may be edited later.
    // Keep the selected program even when the agent only edits production
    // files. It is an input, never an additional draft or write target.
    pub(super) fn swift_task(
        root: &Path,
        id: &str,
        scope: &[String],
        changes: &[Replacement<'_>],
        approved: Option<(&str, Option<&str>)>,
    ) -> Result<Self, String> {
        let targets: Vec<_> = scope.iter().map(String::as_str).collect();
        // Approval binds all existing inputs. One absent Swift sibling
        // may be staged beside a listed source without reading a new path.
        if changes.iter().any(|c| {
            if c.original.is_some() {
                !targets.contains(&c.path)
            } else {
                !targets
                    .iter()
                    .any(|p| Path::new(p).parent() == Path::new(c.path).parent())
            }
        }) {
            return Err("Swift draft outside the approved module.".into());
        }
        let files = Self::swift_inputs(root, &targets, changes, false)?;
        let mut copy = Self {
            id: id.into(),
            targets: scope.to_vec(),
            files,
        };
        if let Some((expected, program)) = approved {
            if expected != copy.original_digest(changes) {
                return Err("Swift inputs changed. Review the check again.".into());
            }
            let depth = scope
                .iter()
                .map(|name| name.matches('/').count())
                .min()
                .unwrap();
            copy.targets = changes.iter().map(|c| c.path.to_owned()).collect();
            copy.files.retain(|name, _| {
                name.matches('/').count() == depth
                    || copy.targets.contains(name)
                    || program == Some(name.as_str())
            });
        }
        Ok(copy)
    }

    pub fn swift_with_tests(&self) -> bool {
        let mut folders = self.files.keys().map(|path| Path::new(path).parent());
        let first = folders.next().flatten();
        folders.any(|folder| folder != first)
    }

    pub fn uses_parent_module(&self) -> bool {
        // Test-only task edits can still compile against their approved
        // module. Reconstruct it on comparison without saving another path.
        self.files.keys().any(|name| {
            self.targets
                .iter()
                .all(|target| name.matches('/').count() < target.matches('/').count())
        })
    }

    pub fn swift_digest(
        root: &Path,
        targets: &[&str],
        parent_module: bool,
    ) -> Result<String, String> {
        Ok(Self::fingerprint(&Self::swift_inputs(
            root,
            targets,
            &[],
            parent_module,
        )?))
    }

    fn read_inputs(
        root: &Path,
        paths: Vec<String>,
        changes: &[Replacement<'_>],
        new_suffix: &str,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        // Only locally discovered paths can be opened. Every replacement
        // must match one distinct input before a preview can be issued.
        let mut pending = BTreeMap::new();
        for change in changes {
            if pending.insert(change.path, change).is_some() {
                return Err("Duplicate proposal target.".into());
            }
        }
        let additions = changes.iter().filter(|c| c.original.is_none()).count();
        if additions > 1 || paths.len() + additions > 512 {
            return Err(TOO_LARGE.into());
        }
        let mut remaining = LIMIT;
        let mut files = BTreeMap::new();
        for name in paths {
            let input = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK)
                .open(root.join(&name))
                .map_err(|e| format!("{name}: {e}"))?;
            let meta = input.metadata().map_err(|e| format!("{name}: {e}"))?;
            if !meta.is_file() || meta.nlink() != 1 {
                return Err(format!("Expected an ordinary unlinked file at {name}."));
            }
            let mut bytes = Vec::new();
            input
                .take((remaining + 1) as u64)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("{name}: {e}"))?;
            if bytes.len() > remaining {
                return Err(TOO_LARGE.into());
            }
            if let Some(change) = pending.remove(name.as_str()) {
                if Some(bytes.as_slice()) != change.original.map(str::as_bytes) {
                    return Err("Review the changed file again.".into());
                }
                bytes = change.proposed.as_bytes().to_vec();
            }
            remaining = remaining.checked_sub(bytes.len()).ok_or(TOO_LARGE)?;
            files.insert(name, bytes);
        }
        for (name, change) in pending {
            if change.original.is_some() || !name.ends_with(new_suffix) {
                return Err("A proposed file is outside the inputs for this check.".into());
            }
            // Revalidate the approved new target before staging its bytes.
            crate::desktop::edit::Edit::validate_destination(root, name)?;
            remaining = remaining
                .checked_sub(change.proposed.len())
                .ok_or(TOO_LARGE)?;
            files.insert(name.to_owned(), change.proposed.as_bytes().to_vec());
        }
        Ok(files)
    }

    pub fn current_digest(root: &Path) -> Result<String, String> {
        Ok(Self::fingerprint(&Self::collect(root, &[])?))
    }

    pub fn digest(&self) -> String {
        Self::fingerprint(&self.files)
    }

    // Compare the exact bytes we are about to stage with the preview,
    // accounting only for replacements validated by read_inputs. A separate
    // walk of the directory would leave a race between validation and copy.
    pub(super) fn original_digest(&self, changes: &[Replacement<'_>]) -> String {
        let mut originals = self.files.clone();
        for change in changes {
            if let Some(text) = change.original {
                originals.insert(change.path.into(), text.as_bytes().to_vec());
            } else {
                originals.remove(change.path);
            }
        }
        Self::fingerprint(&originals)
    }

    fn fingerprint(files: &BTreeMap<String, Vec<u8>>) -> String {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        for (name, data) in files {
            digest.update(name.len().to_be_bytes());
            digest.update(name.as_bytes());
            digest.update(data.len().to_be_bytes());
            digest.update(data);
        }
        format!("{:x}", digest.finalize())
    }

    pub fn stage(&self, dest: &Path) -> std::io::Result<()> {
        fs::create_dir(dest)?;
        for (name, bytes) in &self.files {
            let path = dest.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            let mut file = fs::File::create_new(path)?;
            file.write_all(bytes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    use super::super::replacement;

    #[test]
    fn every_edit_must_be_present_unique_and_current_in_the_same_copy() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::create_dir(root.join("tests")).unwrap();
        for name in ["Cargo.toml", "Cargo.lock", "src/lib.rs", "tests/score.rs"] {
            fs::write(root.join(name), "original").unwrap();
        }
        let library = || replacement("src/lib.rs", "original", "new library");
        let test = || replacement("tests/score.rs", "original", "new test");
        let capture = |changes: &[Replacement<'_>]| Proposal::capture(&root, "1", changes);
        let pair = capture(&[library(), test()]).unwrap();
        assert_eq!(pair.targets, ["src/lib.rs", "tests/score.rs"]);
        assert_ne!(pair.digest(), capture(&[library()]).unwrap().digest());
        assert_ne!(pair.digest(), capture(&[test()]).unwrap().digest());
        let copy = root.join("copy");
        pair.stage(&copy).unwrap();
        assert_eq!(fs::read(copy.join("src/lib.rs")).unwrap(), b"new library");
        assert_eq!(fs::read(copy.join("tests/score.rs")).unwrap(), b"new test");
        assert_eq!(pair.digest(), Proposal::current_digest(&copy).unwrap());
        assert!(capture(&[]).is_err());
        assert!(capture(&[library(), library()]).is_err());
        assert!(capture(&[library(), replacement("../other.rs", "original", "new")]).is_err());
        fs::write(root.join("tests/score.rs"), "user work").unwrap();
        assert!(capture(&[library(), test()]).is_err());
        assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), b"original");
        assert_eq!(fs::read(root.join("tests/score.rs")).unwrap(), b"user work");
    }

    #[test]
    fn new_integration_test_is_staged_and_fingerprinted_without_creating_it_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for path in ["Cargo.toml", "Cargo.lock"] {
            fs::write(root.join(path), "inputs").unwrap();
        }
        fs::create_dir(root.join("tests")).unwrap();
        let new = || Replacement {
            path: "tests/navigation.rs",
            original: None,
            proposed: "#[test] fn proof() {}\n",
        };
        let proposal = Proposal::capture(&root, "review", &[new()]).unwrap();
        let copy = root.join("copy");
        proposal.stage(&copy).unwrap();
        assert_eq!(
            fs::read_to_string(copy.join(new().path)).unwrap(),
            new().proposed
        );
        assert_eq!(proposal.digest(), Proposal::current_digest(&copy).unwrap());
        assert!(!root.join(new().path).exists());
        assert_ne!(proposal.digest(), Proposal::current_digest(&root).unwrap());
        fs::write(root.join(new().path), "other").unwrap();
        assert!(Proposal::capture(&root, "review", &[new()]).is_err());
    }

    #[test]
    fn swift_proposed_tests_travel_with_the_module_without_reading_other_tests() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("ui/tests")).unwrap();
        let file = "ui/View.swift";
        let test = "ui/tests/ViewTests.swift";
        let peer = "ui/Model.swift";
        for name in [file, test, peer, "ui/tests/Other.swift", "ui/tests/Other.h"] {
            fs::write(root.join(name), "before").unwrap();
        }
        let capture = || {
            Proposal::swift(
                &root,
                "2",
                &[
                    replacement(test, "before", "checks"),
                    replacement(file, "before", "view"),
                ],
            )
        };
        let copy = capture().unwrap();
        assert!(copy.swift_with_tests());
        assert_eq!(copy.files.len(), 3);
        assert_eq!(copy.files[test], b"checks");
        assert_eq!(copy.files[file], b"view");
        assert_eq!(copy.files[peer], b"before");
        let applied = root.join("applied");
        copy.stage(&applied).unwrap();
        let fresh = || Proposal::swift_digest(&applied, &[file, test], false);
        assert_eq!(copy.digest(), fresh().unwrap());
        fs::write(applied.join(test), "different").unwrap();
        assert_ne!(copy.digest(), fresh().unwrap());
        fs::write(root.join(test), "raced").unwrap();
        assert!(capture().is_err());
        let link = "ui/tests/Link.swift";
        symlink(root.join(peer), root.join(link)).unwrap();
        assert!(Proposal::swift(
            &root,
            "3",
            &[
                replacement(file, "before", "view"),
                replacement(link, "before", "other"),
            ]
        )
        .is_err());
    }

    #[test]
    fn swift_changes_must_be_in_one_module_and_cannot_replace_the_bridge() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir(root.join("other")).unwrap();
        for name in ["A.swift", "B.swift", "Bridge.h", "other/B.swift"] {
            fs::write(root.join(name), "original").unwrap();
        }
        let change = |other: &'static str| {
            Proposal::swift(
                &root,
                "1",
                &[
                    replacement("A.swift", "original", "a"),
                    replacement(other, "original", "b"),
                ],
            )
        };
        let pair = change("B.swift").unwrap();
        assert_eq!(pair.files["A.swift"], b"a");
        assert_eq!(pair.files["B.swift"], b"b");
        assert_eq!(pair.files["Bridge.h"], b"original");
        assert!(change("other/B.swift").is_err());
        assert!(change("Bridge.h").is_err());
    }

    #[test]
    fn consent_covers_exact_staged_inputs_and_never_edits_the_original() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        for (file, text) in [
            ("Cargo.toml", "test"),
            ("Cargo.lock", "lock"),
            ("src/lib.rs", "before"),
            ("src/check.sb", "policy"),
            ("src/.secret.rs", "hidden"),
            ("src/other.txt", "excluded"),
        ] {
            fs::write(root.join(file), text).unwrap();
        }
        let capture =
            || Proposal::capture(&root, "1", &[replacement("src/lib.rs", "before", "after")]);
        let snapshot = capture().unwrap();
        assert_eq!(snapshot.files.len(), 4);
        assert_eq!(snapshot.digest(), capture().unwrap().digest());
        fs::write(root.join("src/check.sb"), "changed").unwrap();
        assert_ne!(snapshot.digest(), capture().unwrap().digest());
        let output = tempfile::tempdir().unwrap();
        let copy = output.path().join("candidate");
        snapshot.stage(&copy).unwrap();
        assert_eq!(fs::read(copy.join("src/lib.rs")).unwrap(), b"after");
        assert_eq!(fs::read(copy.join("src/check.sb")).unwrap(), b"policy");
        assert_eq!(fs::read(root.join("src/lib.rs")).unwrap(), b"before");
        assert!(!copy.join("src/.secret.rs").exists());
        assert!(!copy.join("src/other.txt").exists());
        assert!(snapshot.stage(&copy).is_err());
        assert!(Proposal::capture(
            &root,
            "1",
            &[replacement("src/other.txt", "excluded", "after")]
        )
        .is_err());
        fs::write(root.join("src/lib.rs"), "new work").unwrap();
        assert!(capture().is_err());
    }

    #[test]
    fn unavailable_input_identifies_only_its_relative_path() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::write(root.join("Cargo.toml"), "private contents").unwrap();
        // Simulate a lockfile disappearing between preflight and opening.
        let error = Proposal::capture(
            &root,
            "1",
            &[replacement("Cargo.toml", "private contents", "after")],
        )
        .err()
        .unwrap();
        assert!(error.starts_with("Cargo.lock: "));
        assert!(!error.contains(root.to_str().unwrap()));
        assert!(!error.contains("private contents"));
    }

    #[test]
    fn unsupported_layout_identifies_the_directory() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let nested = format!("tests/{}", ["nested"; 12].join("/"));
        fs::create_dir_all(root.join(&nested)).unwrap();
        let error = Proposal::capture(&root, "1", &[replacement("src/lib.rs", "before", "after")])
            .err()
            .unwrap();
        assert_eq!(
            error,
            format!("Unsupported Cargo directory layout at {nested}.")
        );
    }

    #[test]
    fn staging_rejects_file_and_directory_links_and_oversized_inputs() {
        for case in ["symlink", "directory", "hard", "size"] {
            let project = tempfile::tempdir().unwrap();
            let root = project.path().canonicalize().unwrap();
            fs::create_dir(root.join("src")).unwrap();
            fs::write(root.join("Cargo.toml"), "test").unwrap();
            fs::write(root.join("Cargo.lock"), "lock").unwrap();
            let file = root.join("src/lib.rs");
            fs::write(&file, "before").unwrap();
            match case {
                "symlink" => symlink(&file, root.join("src/link.rs")).unwrap(),
                "directory" => symlink(root.join("src"), root.join("tests")).unwrap(),
                "hard" => fs::hard_link(&file, root.join("elsewhere")).unwrap(),
                _ => fs::File::create_new(root.join("src/big.rs"))
                    .unwrap()
                    .set_len(LIMIT as u64 + 1)
                    .unwrap(),
            }
            assert!(
                Proposal::capture(&root, "1", &[replacement("src/lib.rs", "before", "after")])
                    .is_err()
            );
        }
    }
}

//! An explicit copy of bounded inputs for a local check. Collect
//! bytes before launch so the bytes reviewed by digest are the ones staged.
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
    pub target: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Proposal {
    pub fn capture(
        root: &Path,
        id: &str,
        target: &str,
        original: &str,
        proposed: &str,
    ) -> Result<Self, String> {
        let files = Self::collect(root, Some((target, original, proposed)))?;
        if !files.contains_key(target) {
            return Err("The proposed file is outside the supported Cargo inputs.".into());
        }
        Ok(Self {
            id: id.into(),
            target: target.into(),
            files,
        })
    }

    fn collect(
        root: &Path,
        change: Option<(&str, &str, &str)>,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut paths = vec!["Cargo.toml".to_owned(), "Cargo.lock".to_owned()];
        let mut queue = vec![
            "src".to_owned(),
            "tests".into(),
            "examples".into(),
            "benches".into(),
            "build.rs".into(),
        ];
        let mut entries = paths.len() + queue.len();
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
        Self::read_inputs(root, paths, change)
    }

    // One flat module. No manifests, package plugins, recursive search or
    // project-supplied build options. A solitary header is the bridge.
    fn swift_inputs(
        root: &Path,
        target: &str,
        change: Option<(&str, &str, &str)>,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
        evidence::check_path(target)?;
        if !target.ends_with(".swift") {
            return Err("Choose a Swift proposal.".into());
        }
        let parent = target.rsplit_once('/').map_or("", |(dir, _)| dir);
        let folder = evidence::directory(root, parent)?;
        let mut paths = Vec::new();
        let mut header = false;
        for (index, entry) in fs::read_dir(folder).map_err(|e| e.to_string())?.enumerate() {
            if index >= 512 {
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
        if !paths.iter().any(|p| p == target) {
            return Err("Swift target missing from the folder.".into());
        }
        Self::read_inputs(root, paths, change)
    }

    pub fn swift(
        root: &Path,
        id: &str,
        target: &str,
        original: &str,
        proposed: &str,
    ) -> Result<Self, String> {
        Ok(Self {
            id: id.into(),
            target: target.into(),
            files: Self::swift_inputs(root, target, Some((target, original, proposed)))?,
        })
    }

    pub fn swift_digest(root: &Path, file: &str) -> Result<String, String> {
        Ok(Self::fingerprint(&Self::swift_inputs(root, file, None)?))
    }

    fn read_inputs(
        root: &Path,
        paths: Vec<String>,
        change: Option<(&str, &str, &str)>,
    ) -> Result<BTreeMap<String, Vec<u8>>, String> {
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
            if let Some((_, original, proposed)) = change.filter(|(target, _, _)| name == *target) {
                if bytes != original.as_bytes() {
                    return Err("Review the changed file again.".into());
                }
                bytes = proposed.as_bytes().to_vec();
            }
            remaining = remaining.checked_sub(bytes.len()).ok_or(TOO_LARGE)?;
            files.insert(name, bytes);
        }
        Ok(files)
    }

    pub fn current_digest(root: &Path) -> Result<String, String> {
        Ok(Self::fingerprint(&Self::collect(root, None)?))
    }

    pub fn digest(&self) -> String {
        Self::fingerprint(&self.files)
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
        let capture = || Proposal::capture(&root, "1", "src/lib.rs", "before", "after");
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
        assert!(Proposal::capture(&root, "1", "src/other.txt", "excluded", "after").is_err());
        fs::write(root.join("src/lib.rs"), "new work").unwrap();
        assert!(capture().is_err());
    }

    #[test]
    fn unavailable_input_identifies_only_its_relative_path() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        fs::write(root.join("Cargo.toml"), "private contents").unwrap();
        // Simulate a lockfile disappearing between preflight and opening.
        let error = Proposal::capture(&root, "1", "Cargo.toml", "private contents", "after")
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
        let error = Proposal::capture(&root, "1", "src/lib.rs", "before", "after")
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
            assert!(Proposal::capture(&root, "1", "src/lib.rs", "before", "after").is_err());
        }
    }
}

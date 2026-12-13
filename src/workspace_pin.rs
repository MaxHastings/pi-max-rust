//! Binding one workspace file to the exact text a reviewer saw.
//!
//! A relative workspace path can stop naming the same file while a review runs:
//! it can be replaced by a symlink to another file, or edited in place by another
//! program. These helpers pin which file a chosen path resolves to - the resolved
//! path inside the canonical root plus, on Unix, the device and inode it resolves
//! to - so a caller can recheck both the file's identity and its bytes right
//! before writing, and stop instead of replacing a file nobody reviewed.
//!
//! Two paths with the same name can name different files, so the identity is the
//! inode, not the name. The pin resolves through the same rules the workspace
//! reader uses - escaping path, regular file, UTF-8 and size - so a pinned file
//! is always one the reader will accept again.
//!
//! The checks are best-effort, not atomic: the recheck and the write that follows
//! it are separate steps, so a hostile edit landing in between still wins. What
//! they do rule out is the common case, a file edited or swapped after the diff
//! was shown.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::resolve_workspace_file;

/// Which file a chosen workspace path resolved to when it was read.
///
/// The resolved path plus the device and inode it resolved to (on Unix). Keep one
/// of these next to the text read from it, and recheck both before writing, so a
/// path swapped to another file cannot quietly become the write target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspacePin {
    resolved: PathBuf,
    cap: usize,
    identity: Option<(u64, u64)>,
}

impl WorkspacePin {
    /// The canonical path inside the project root that this pin names.
    ///
    /// Useful for telling two same-named files apart, and for showing a reviewer
    /// exactly which file a change would land in.
    pub fn resolved(&self) -> &Path {
        &self.resolved
    }

    /// The device and inode this path resolved to, when the platform reports them.
    ///
    /// `None` off Unix, where no device and inode pair is available; the resolved
    /// path is then the only identity recorded.
    pub fn identity(&self) -> Option<(u64, u64)> {
        self.identity
    }
}

/// Pin the file that `relative` resolves to inside the canonical workspace root.
///
/// Resolves and validates the path with the same rules [`crate::read_workspace_file`]
/// applies, so the pin only names a regular UTF-8 file inside the root that stays
/// within the preview size limit, and records which file that is. Nothing is
/// written: this is a read-only record of the file's identity.
pub fn pin_workspace_file(workspace_root: &Path, relative: &Path) -> io::Result<WorkspacePin> {
    pin_with_cap(workspace_root, relative, crate::MAX_PREVIEW_BYTES)
}

pub(crate) fn pin_with_cap(
    workspace_root: &Path,
    relative: &Path,
    cap: usize,
) -> io::Result<WorkspacePin> {
    let (resolved, _) = resolve_workspace_file(workspace_root, relative, cap)?;
    let identity = identity_of(&resolved)?;
    Ok(WorkspacePin {
        resolved,
        identity,
        cap,
    })
}

/// Refuse to carry on when the pinned file is not the file the review was about.
///
/// Fails when `relative` no longer resolves to the pinned path or inode, or when
/// the file's current text is no longer `original` - the bytes the reviewer saw.
/// Nothing is written either way: a failure means the caller must stop before any
/// write, because the target changed after it was reviewed.
pub fn verify_workspace_pin(
    workspace_root: &Path,
    relative: &Path,
    pin: &WorkspacePin,
    original: &str,
) -> io::Result<()> {
    let (resolved, text) = resolve_workspace_file(workspace_root, relative, pin.cap)?;
    let now = identity_of(&resolved)?;
    if resolved != pin.resolved || now != pin.identity {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} no longer resolves to the file that was reviewed, \
                 so nothing was written",
                relative.display()
            ),
        ));
    }
    if text != original {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{} changed since it was read, so nothing was written",
                relative.display()
            ),
        ));
    }
    Ok(())
}

/// Which file a path resolved to: the device and inode, on platforms that report
/// both. `None` elsewhere, where the resolved path is the only identity recorded.
fn identity_of(path: &Path) -> io::Result<Option<(u64, u64)>> {
    let meta = fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Some((meta.dev(), meta.ino())))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_records_the_resolved_file_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "alpha\n").unwrap();
        let pin = pin_workspace_file(dir.path(), Path::new("notes.txt")).unwrap();
        assert_eq!(
            pin.resolved(),
            dir.path().canonicalize().unwrap().join("notes.txt")
        );
        // The identity is a platform property: on Unix the pin records a device
        // and inode, and off Unix the API returns None and the resolved path is
        // the only identity. Assert what the platform actually reports.
        #[cfg(unix)]
        assert!(
            pin.identity().is_some(),
            "Unix should record a device and inode identity"
        );
        #[cfg(not(unix))]
        assert!(
            pin.identity().is_none(),
            "non-Unix platforms report no device and inode pair"
        );
    }

    #[test]
    fn verify_passes_while_the_file_is_the_pinned_one_with_the_same_bytes() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "alpha\n").unwrap();
        let pin = pin_workspace_file(dir.path(), Path::new("notes.txt")).unwrap();
        verify_workspace_pin(dir.path(), Path::new("notes.txt"), &pin, "alpha\n").unwrap();
    }

    #[test]
    fn verify_refuses_a_file_edited_after_the_pin() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "alpha\n").unwrap();
        let pin = pin_workspace_file(dir.path(), Path::new("notes.txt")).unwrap();
        fs::write(dir.path().join("notes.txt"), "beta\n").unwrap();
        let err = verify_workspace_pin(dir.path(), Path::new("notes.txt"), &pin, "alpha\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("notes.txt"), "{err}");
        assert!(err.contains("changed since it was read"), "{err}");
        assert_eq!(
            fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "beta\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn verify_refuses_a_path_swapped_to_another_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "alpha\n").unwrap();
        fs::write(dir.path().join("other.txt"), "alpha\n").unwrap();
        let pin = pin_workspace_file(dir.path(), Path::new("notes.txt")).unwrap();
        fs::remove_file(dir.path().join("notes.txt")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("other.txt"), dir.path().join("notes.txt"))
            .unwrap();
        let err = verify_workspace_pin(dir.path(), Path::new("notes.txt"), &pin, "alpha\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("no longer resolves"), "{err}");
    }

    #[test]
    fn pin_refuses_a_path_that_resolves_outside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(dir.path().join("outside.txt"), "alpha\n").unwrap();
        let err = pin_workspace_file(&root, Path::new("../outside.txt")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(err.to_string(), "path escapes the workspace root");
    }
}

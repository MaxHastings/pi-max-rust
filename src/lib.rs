//! Load and save the project direction (goal) that guides Build proposals.
//!
//! Ported from the read-only reference
//! `apps/desktop/electron/platform/files/suggestion-project-goal.ts` in pi-gui-fork.
//!
//! Storage layout matches the reference: for each project, the file
//! `<data_dir>/project-directions/<sha256(realpath(workspace))>.json` holds
//! `{"text": "..."}`. The revision is the sha256 hex of the raw file content
//! (empty string hash when the file is missing), and saves are guarded by a
//! revision check plus an atomic replacement with a final revision recheck.
//!
//! The approved task follows the same layout: for each project
//! `<data_dir>/project-directions/<sha256(realpath(workspace))>.approved-task.json`
//! holds `{"text": "..."}`, next to the direction file for that same project.

pub mod diff;
pub mod proposal;

pub use diff::unified_diff;

#[cfg(feature = "chat")]
pub mod chat;

#[cfg(all(feature = "macos-review", target_os = "macos"))]
pub mod review;

#[cfg(all(feature = "macos-review", target_os = "macos"))]
pub use review::review_draft;

pub use proposal::{
    approve_and_save, build, build_prompt, clarify, create_task, discover, save_and_build,
    save_and_maintain, ApprovedTask, Draft, Intent, Proposal, ProposalError, SavedTask,
    MAX_EXCERPT_LENGTH, MAX_TASK_DRAFT_LENGTH,
};

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use tempfile::NamedTempFile;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The project direction: normalized text plus its on-disk revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGoal {
    pub text: String,
    pub revision: String,
}

pub enum GoalError {
    Io(io::Error),
    Invalid,
    Conflict(&'static str),
}

impl fmt::Display for GoalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GoalError::Io(err) => write!(f, "{err}"),
            GoalError::Invalid => write!(f, "Saved project direction is invalid."),
            GoalError::Conflict(message) => write!(f, "{message}"),
        }
    }
}

impl fmt::Debug for GoalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

impl std::error::Error for GoalError {}

impl From<io::Error> for GoalError {
    fn from(err: io::Error) -> Self {
        GoalError::Io(err)
    }
}

const STALE_REVISION: &str =
    "Project direction changed. Close and reopen the editor to load the latest direction.";
const SAVE_IN_PROGRESS: &str = "A project direction save is in progress.";

fn sha256_hex(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

/// Whitespace as JavaScript defines it for `\s`: U+FEFF counts, U+0085 does
/// not, unlike Rust's `char::is_whitespace`.
pub(crate) fn is_js_whitespace(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
        | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// Matches the reference `text.replace(/\s+/g, " ").trim()`.
fn normalize_goal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for c in text.chars() {
        if is_js_whitespace(c) {
            pending_space = true;
        } else {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push(c);
        }
    }
    out
}

/// Per-project file names, all keyed by the sha256 of the canonical workspace
/// path so the direction and the approved task of one project share a prefix.
const DIRECTION_FILE: &str = ".json";
const APPROVED_TASK_FILE: &str = ".approved-task.json";

/// The profile directory holding every per-project file.
fn directions_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("project-directions")
}

/// The sha256 hex key naming one project's files, matching the reference.
fn project_key(workspace_path: &Path) -> Result<String, io::Error> {
    let project = fs::canonicalize(workspace_path)?;
    Ok(sha256_hex(project.to_string_lossy().as_bytes()))
}

fn project_file(
    data_dir: &Path,
    workspace_path: &Path,
    suffix: &str,
) -> Result<PathBuf, io::Error> {
    Ok(directions_dir(data_dir).join(format!("{}{suffix}", project_key(workspace_path)?)))
}

fn goal_path(data_dir: &Path, workspace_path: &Path) -> Result<PathBuf, GoalError> {
    Ok(project_file(data_dir, workspace_path, DIRECTION_FILE)?)
}

fn approved_task_path(data_dir: &Path, workspace_path: &Path) -> Result<PathBuf, TaskError> {
    Ok(project_file(data_dir, workspace_path, APPROVED_TASK_FILE)?)
}

fn read_goal(file_path: &Path) -> Result<ProjectGoal, GoalError> {
    let content = match fs::read(file_path) {
        Ok(content) => content,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(GoalError::Io(err)),
    };
    let mut text = String::new();
    if !content.is_empty() {
        let parsed: Value = serde_json::from_slice(&content).map_err(|_| GoalError::Invalid)?;
        match parsed.get("text") {
            Some(Value::String(value)) => text = value.clone(),
            _ => return Err(GoalError::Invalid),
        }
    }
    Ok(ProjectGoal {
        text,
        revision: sha256_hex(&content),
    })
}

/// Read the saved project direction for a workspace. Returns an empty goal
/// when no file exists yet.
pub fn read_project_goal(data_dir: &Path, workspace_path: &Path) -> Result<ProjectGoal, GoalError> {
    read_goal(&goal_path(data_dir, workspace_path)?)
}

/// Save the project direction for a workspace. `revision` must be the revision
/// returned by the most recent read; a stale revision is rejected and nothing
/// is overwritten. The file is replaced atomically after a final revision
/// recheck.
pub fn save_project_goal(
    data_dir: &Path,
    workspace_path: &Path,
    text: &str,
    revision: &str,
) -> Result<ProjectGoal, GoalError> {
    let goal = normalize_goal(text);
    let file_path = goal_path(data_dir, workspace_path)?;

    // The guard is only held while inserting into (and later removing from) the
    // pending set, so the per-file busy check is reachable while I/O runs.
    {
        let mut pending = SAVE_GUARD.lock().unwrap_or_else(|err| err.into_inner());
        if !pending.insert(file_path.clone()) {
            return Err(GoalError::Conflict(SAVE_IN_PROGRESS));
        }
    }
    let result = save_inner(&file_path, data_dir, &goal, revision);
    SAVE_GUARD
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .remove(&file_path);
    result
}

static SAVE_GUARD: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

fn save_inner(
    file_path: &Path,
    data_dir: &Path,
    goal: &str,
    revision: &str,
) -> Result<ProjectGoal, GoalError> {
    let current = read_goal(file_path)?;
    if revision != current.revision {
        return Err(GoalError::Conflict(STALE_REVISION));
    }
    if goal == current.text {
        return Ok(current);
    }
    let dir = directions_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let payload = json!({ "text": goal }).to_string();
    // Unique temp file in the same directory; sync_all before the rename so
    // concurrent processes never share a temp path.
    let mut temp_file = NamedTempFile::new_in(&dir)?;
    temp_file.write_all(payload.as_bytes())?;
    temp_file.as_file().sync_all()?;
    if read_goal(file_path)?.revision != revision {
        return Err(GoalError::Conflict(STALE_REVISION));
    }
    temp_file
        .persist(file_path)
        .map_err(|err| GoalError::Io(err.error))?;
    // Best-effort directory sync; failures (e.g. platforms without directory
    // handles) must not fail the save.
    if let Ok(handle) = File::open(&dir) {
        let _ = handle.sync_all();
    }
    read_goal(file_path)
}

/// Failure modes for the per-project approved-task file.
#[derive(Debug)]
pub enum TaskError {
    /// Reading, writing or replacing the file failed.
    Io(io::Error),
    /// The saved file could not be understood.
    Invalid,
}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskError::Io(err) => write!(f, "{err}"),
            TaskError::Invalid => write!(f, "Saved approved task is invalid."),
        }
    }
}

impl std::error::Error for TaskError {}

impl From<io::Error> for TaskError {
    fn from(err: io::Error) -> Self {
        TaskError::Io(err)
    }
}

/// Read the project's saved task record, or `None` when none was saved.
///
/// Reopening is read-only and unvalidated: whatever the file holds (blank,
/// over-long or completely different text) comes back as the exact [`SavedTask`]
/// text and grants no permission to act. Only `Draft::start_task` approves a
/// task, and a [`SavedTask`] cannot be turned into an `ApprovedTask`.
///
/// No file is created and nothing else is read.
pub fn read_approved_task(
    data_dir: &Path,
    workspace_path: &Path,
) -> Result<Option<SavedTask>, TaskError> {
    let content = match fs::read(approved_task_path(data_dir, workspace_path)?) {
        Ok(content) => content,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(TaskError::Io(err)),
    };
    let parsed: Value = serde_json::from_slice(&content).map_err(|_| TaskError::Invalid)?;
    match parsed.get("text") {
        Some(Value::String(text)) => Ok(Some(SavedTask::new(text.clone()))),
        _ => Err(TaskError::Invalid),
    }
}

/// Save the approved task for a project next to its direction file, replacing any
/// earlier one with an atomic rename. Returns the saved task unchanged.
pub fn save_approved_task(
    data_dir: &Path,
    workspace_path: &Path,
    task: &ApprovedTask,
) -> Result<ApprovedTask, TaskError> {
    let file_path = approved_task_path(data_dir, workspace_path)?;
    let dir = directions_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let payload = json!({ "text": task.text() }).to_string();
    // Unique temp file in the same directory, synced before the rename so a
    // concurrent reader never sees a half-written task.
    let mut temp_file = NamedTempFile::new_in(&dir)?;
    temp_file.write_all(payload.as_bytes())?;
    temp_file.as_file().sync_all()?;
    temp_file
        .persist(file_path)
        .map_err(|err| TaskError::Io(err.error))?;
    // Best-effort directory sync; failures must not fail the save.
    if let Ok(handle) = File::open(&dir) {
        let _ = handle.sync_all();
    }
    Ok(task.clone())
}

/// Entry names hidden from the project listing.
fn is_hidden_entry(name: &OsStr) -> bool {
    name == ".git" || name == "target"
}

/// List the project root's immediate entries, skipping `.git` and `target`,
/// returned sorted by native name.
pub fn inspect_project(workspace_path: &Path) -> io::Result<Vec<OsString>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(workspace_path)? {
        let entry = entry?;
        let name = entry.file_name();
        if is_hidden_entry(&name) {
            continue;
        }
        entries.push(name);
    }
    entries.sort();
    Ok(entries)
}

/// Hard byte ceiling for a preview read: three UTF-8 bytes per accepted
/// excerpt code unit, plus one sentinel byte that makes input filling the
/// ceiling detectably too large. This bounds how much bytes are pulled into
/// memory; it is not a statement about how much text may be sent to a model.
const MAX_PREVIEW_BYTES: usize = MAX_EXCERPT_LENGTH * 3 + 1;

/// Read one UTF-8 file inside `workspace_root` and return its text.
///
/// Read-only: nothing is created, modified or deleted, and the path is resolved
/// before opening, so a `relative` path that escapes the root (for example
/// `../secret`, an absolute path outside the root, or a symlink resolving
/// outside it) is refused with an error.
///
/// Non-regular files (named pipes, devices, directories, ...) are refused, and
/// the read is bounded to the preview ceiling (`MAX_PREVIEW_BYTES`): input at or
/// over that byte ceiling is refused instead of loaded fully, so a file that
/// grows while being read still yields at most that many bytes.
///
/// The returned text is not automatically eligible as a proposal excerpt.
/// [`MAX_EXCERPT_LENGTH`] UTF-16 code units is still enforced when an excerpt is
/// handed to `discover`, `clarify` or the prompt builders, and an over-long
/// excerpt is rejected there before any completion runs. This reader therefore
/// does not widen what can reach a model; it only limits how much a preview may
/// read locally.
///
/// Concurrency caveat: the protections are best-effort, not atomic, because the
/// type check, the open and the read are separate steps. A path swapped to a
/// named pipe after the pre-open check but before `open` still blocks in `open`,
/// since the standard library offers no non-blocking open; a file swapped,
/// truncated or grown meanwhile is read as whatever is on disk up to the byte
/// ceiling. The handle's own metadata is rechecked, so a swap to a non-regular
/// file that did open successfully is still refused after the fact. Callers
/// facing hostile concurrent edits should not treat these checks as a guarantee.
pub fn read_workspace_file(workspace_root: &Path, relative: &Path) -> io::Result<String> {
    let root = fs::canonicalize(workspace_root)?;
    let target = root.join(relative);
    let resolved = fs::canonicalize(&target)?;
    if !resolved.starts_with(&root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "path escapes the workspace root",
        ));
    }
    // Refuse non-regular files before opening: opening a FIFO for reading
    // blocks until a writer appears.
    if !fs::metadata(&resolved)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file is not a regular file",
        ));
    }
    let file = File::open(&resolved)?;
    // Recheck the handle in case the path changed between the check and open.
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file is not a regular file",
        ));
    }
    if meta.len() > MAX_PREVIEW_BYTES as u64 {
        return Err(too_large_error());
    }
    // Bounded read: even if the file grows during the read, at most
    // MAX_PREVIEW_BYTES are consumed.
    let mut buf = Vec::new();
    let mut limited = file.take(MAX_PREVIEW_BYTES as u64);
    limited.read_to_end(&mut buf)?;
    if buf.len() >= MAX_PREVIEW_BYTES {
        return Err(too_large_error());
    }
    String::from_utf8(buf)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file is not valid UTF-8"))
}

/// Render what a proposed edit of one workspace file would look like.
///
/// Read-only: the current content is read through [`read_workspace_file`], so
/// the same escaping-path, regular-file, UTF-8 and size rules apply, and the
/// proposed `new_text` is only diffed in memory. Nothing is created, modified
/// or deleted, no approval is implied, and the file's bytes are untouched even
/// when the diff is non-empty - the returned text is what a reviewer sees before
/// approving anything.
///
/// Returns an empty string when the proposed text equals the current content,
/// and a unified diff of the current content -> proposed text otherwise.
pub fn preview_workspace_change(
    workspace_root: &Path,
    relative: &Path,
    new_text: &str,
) -> io::Result<String> {
    let current = read_workspace_file(workspace_root, relative)?;
    Ok(unified_diff(&current, new_text))
}

fn too_large_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "workspace file exceeds the preview size limit",
    )
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::is_hidden_entry;

    #[test]
    fn hidden_entry_matches_git_and_target_only() {
        for name in [".git", "target"] {
            assert!(is_hidden_entry(OsStr::new(name)));
        }
        for name in [".gitignore", "target.txt"] {
            assert!(!is_hidden_entry(OsStr::new(name)));
        }
    }
}

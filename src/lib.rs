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
pub mod workspace_pin;

pub use diff::unified_diff;
pub use workspace_pin::{pin_workspace_file, verify_workspace_pin, WorkspacePin};

#[cfg(feature = "chat")]
pub mod chat;

#[cfg(all(feature = "macos-review", target_os = "macos"))]
pub mod review;

#[cfg(all(feature = "macos-review", target_os = "macos"))]
pub use review::{
    review_change, review_consent_stale, review_draft, review_draft_for_file,
    review_draft_for_task_search, review_file_change, review_file_change_with_fix, review_outcome,
    review_search, review_search_phrase, review_task_search_consent, ChangeTarget, FixReview,
};

pub use proposal::{
    approve_and_save, build, build_prompt, clarify, create_task, discover, discover_from_snapshot,
    revise_file_edit, save_and_build, save_and_maintain, ApprovedTask, Draft, Intent, Proposal,
    ProposalError, SavedTask, MAX_EXCERPT_LENGTH, MAX_TASK_DRAFT_LENGTH,
};

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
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
const SAVE_IN_PROGRESS: &str = "Another save is in progress. Try again.";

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

/// The exact path this project's approved task file lives at, for naming it in a
/// window before a save replaces it.
///
/// Read-only: nothing is created, read or written, and the directory is not made.
/// It resolves through the same key and file name [`save_approved_task`] writes
/// to, so the path shown here is the file that write replaces - which is what lets
/// a reviewer see the write before consenting to it. Fails the same way the save
/// does when the workspace path cannot be canonicalized.
pub fn approved_task_file(data_dir: &Path, workspace_path: &Path) -> Result<PathBuf, TaskError> {
    approved_task_path(data_dir, workspace_path)
}

fn read_goal(file_path: &Path) -> Result<ProjectGoal, GoalError> {
    Ok(read_record(file_path)?.0)
}

// Only plan storage consumes the optional local comparison. Direction and
// request building continue to use just the note and its revision.
fn read_record(file_path: &Path) -> Result<(ProjectGoal, Option<Value>), GoalError> {
    let (goal, mut document) = read_document(file_path)?;
    let comparison = document
        .as_object_mut()
        .and_then(|map| map.remove("comparison"));
    Ok((goal, comparison))
}

fn read_document(file_path: &Path) -> Result<(ProjectGoal, Value), GoalError> {
    let content = match fs::read(file_path) {
        Ok(content) => content,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(GoalError::Io(err)),
    };
    let document = if content.is_empty() {
        json!({"text":""})
    } else {
        serde_json::from_slice(&content).map_err(|_| GoalError::Invalid)?
    };
    let text = document["text"]
        .as_str()
        .ok_or(GoalError::Invalid)?
        .to_owned();
    Ok((
        ProjectGoal {
            text,
            revision: sha256_hex(&content),
        },
        document,
    ))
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
    let path = goal_path(data_dir, workspace_path)?;
    // A text-only caller must preserve objectives and focus set on the Mac.
    let (_, mut record) = read_document(&path)?;
    let text = normalize_goal(text);
    if record["text"] != text {
        record
            .as_object_mut()
            .ok_or(GoalError::Invalid)?
            .remove("beforeImport");
        record["text"] = json!(text);
    }
    save_document(path, data_dir, revision, record)
}

// Direction and the optional Mac plan share the same atomic text record format.
// Each record has its own path, revision and independent save guard.
fn save_record(
    file_path: PathBuf,
    data_dir: &Path,
    text: &str,
    revision: &str,
    comparison: Option<Value>,
) -> Result<ProjectGoal, GoalError> {
    let mut record = json!({"text":text});
    if let Some(value) = comparison {
        record["comparison"] = value;
    }
    save_document(file_path, data_dir, revision, record)
}

fn save_document(
    file_path: PathBuf,
    data_dir: &Path,
    revision: &str,
    record: Value,
) -> Result<ProjectGoal, GoalError> {
    // The guard is only held while inserting into (and later removing from) the
    // pending set, so the per-file busy check is reachable while I/O runs.
    {
        let mut pending = SAVE_GUARD.lock().unwrap_or_else(|err| err.into_inner());
        if !pending.insert(file_path.clone()) {
            return Err(GoalError::Conflict(SAVE_IN_PROGRESS));
        }
    }
    let result = save_inner(&file_path, data_dir, revision, record);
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
    revision: &str,
    record: Value,
) -> Result<ProjectGoal, GoalError> {
    let (current, previous) = read_document(file_path)?;
    if revision != current.revision {
        return Err(GoalError::Conflict(STALE_REVISION));
    }
    if record == previous {
        return Ok(current);
    }
    let dir = directions_dir(data_dir);
    fs::create_dir_all(&dir)?;
    let payload = record.to_string();
    // Unique temp file in the same directory; sync_all before the rename so
    // concurrent processes never share a temp path.
    let mut temp_file = NamedTempFile::new_in(&dir)?;
    temp_file.write_all(payload.as_bytes())?;
    temp_file.as_file().sync_all()?;
    // A replacement changes the file inode. Lock the stable parent instead,
    // only across the final check, replacement and readback. Don't block the UI.
    #[cfg(unix)]
    let directory = File::open(&dir)?;
    #[cfg(unix)]
    directory.try_lock().map_err(|err| match err {
        fs::TryLockError::WouldBlock => GoalError::Conflict(SAVE_IN_PROGRESS),
        fs::TryLockError::Error(err) => GoalError::Io(err),
    })?;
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
    let saved = read_goal(file_path)?;
    if saved.revision != sha256_hex(payload.as_bytes()) {
        return Err(GoalError::Conflict(STALE_REVISION));
    }
    Ok(saved)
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

/// Entry names that [`search_workspace_text`] stays out of: `.git` and
/// `target`, plus every other dot file and dot folder (for example `.env`,
/// `.stuff/`). The search promises the window that hidden files are skipped,
/// so a leading dot is skipped here rather than read.
///
/// [`inspect_project`] keeps the narrower rule: a dot file that is not `.git`
/// stays a listed project entry.
fn is_hidden_search_entry(name: &OsStr) -> bool {
    is_hidden_entry(name) || name.to_string_lossy().starts_with('.')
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
pub const MAX_PREVIEW_BYTES: usize = MAX_EXCERPT_LENGTH * 3 + 1;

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
    Ok(resolve_workspace_file(workspace_root, relative, MAX_PREVIEW_BYTES)?.1)
}

/// Resolve `relative` inside the canonical workspace root and read it.
///
/// Returns the resolved path together with its text, so callers that validate
/// and then act on the same file (see [`apply_workspace_change`]) can stage a
/// replacement against the exact path the checks passed, instead of resolving
/// the path a second time where the link could have been swapped in between.
fn resolve_workspace_file(
    workspace_root: &Path,
    relative: &Path,
    cap: usize,
) -> io::Result<(PathBuf, String)> {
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
    let text = read_regular_utf8(&resolved, cap)?;
    Ok((resolved, text))
}

fn read_regular_utf8(path: &Path, cap: usize) -> io::Result<String> {
    read_bounded_utf8(
        path,
        cap as u64,
        "workspace file exceeds the preview size limit",
    )
}

/// Bound both the metadata check and the actual read, even if the file grows.
fn read_bounded_utf8(path: &Path, cap: u64, too_large_message: &str) -> io::Result<String> {
    let file = File::open(path)?;
    // Recheck the handle in case the path changed between the check and open.
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file is not a regular file",
        ));
    }
    if meta.len() >= cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            too_large_message,
        ));
    }
    // Bounded read: even if the file grows during the read, at most
    // `cap` bytes are consumed.
    let mut buf = Vec::new();
    let mut limited = file.take(cap);
    limited.read_to_end(&mut buf)?;
    if buf.len() >= cap as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            too_large_message,
        ));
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

/// Write an approved edit of one workspace file after a preview.
///
/// The same escaping-path, regular-file, UTF-8 and size rules as
/// [`read_workspace_file`] apply, because the current content is read through
/// that reader. The write happens only if the file's current content still
/// equals `previewed_text`, the exact text the reviewer saw when the preview
/// was rendered; if the file changed since the preview, nothing is written and
/// a conflict error is returned instead. When the write proceeds, exactly
/// `approved_text` is written and no other file is created or removed.
///
/// The write is an atomic replacement, not an in-place edit: a unique temp file
/// in the file's own directory is staged with the approved text, synced, then
/// renamed over the original. The original inode stays intact until the rename,
/// so on a failed save (or even a partial staging failure) the original bytes
/// remain exactly as they were, and hard links to the original inode - possibly
/// outside the workspace - keep the old content instead of being clobbered. The
/// replacement carries the original file's permissions, including executable
/// bits, and a read-only original is refused with a permission error rather
/// than silently replaced.
///
/// Size rule: `approved_text` must stay under the preview ceiling (currently
/// 48,001 bytes). A file at or over that ceiling is refused by the reader, so
/// writing one would strand a workspace file that nothing in this crate can
/// read back; such text is rejected before anything is written.
///
/// Concurrency caveat: the previewed-text recheck and the rename are separate
/// steps, so the protection is best-effort. A hostile concurrent edit landing
/// between the final recheck and the rename is still replaced, and a symlink
/// swapped after the escape check still points the rename outside the root -
/// the checks and the rename are not atomic. The guard set used for
/// project-direction saves deliberately does not apply here: workspace edits
/// are per-file user actions, not serialized background saves, so no
/// global save-in-progress limit exists for them.
///
/// Metadata scope: the replacement carries the original file's permissions.
/// On platforms with a full `Permissions` implementation (Unix-like) that
/// includes the mode bits, so executable bits survive; on platforms where
/// `Permissions` only carries the read-only flag, nothing beyond that flag is
/// preserved. A file already marked read-only is refused before anything is
/// written, rather than silently replaced.
pub fn apply_workspace_change(
    workspace_root: &Path,
    relative: &Path,
    previewed_text: &str,
    approved_text: &str,
) -> io::Result<()> {
    apply_with_cap(
        workspace_root,
        relative,
        previewed_text,
        approved_text,
        MAX_PREVIEW_BYTES,
    )
}

// Local review surfaces can use a different read ceiling. Use the same
// exclusive cap for both revision checks and for the bytes written.
fn apply_with_cap(
    workspace_root: &Path,
    relative: &Path,
    previewed_text: &str,
    approved_text: &str,
    cap: usize,
) -> io::Result<()> {
    stage_with_cap(workspace_root, relative, previewed_text, approved_text, cap)?.commit()
}

// A coordinated review can prepare all payloads and recheck every original
// before replacing anything. Each rename is atomic only for its own path.
struct StagedChange<'a> {
    resolved: PathBuf,
    previewed_text: &'a str,
    cap: usize,
    temp_file: NamedTempFile,
}

fn stage_with_cap<'a>(
    workspace_root: &Path,
    relative: &Path,
    previewed_text: &'a str,
    approved_text: &str,
    cap: usize,
) -> io::Result<StagedChange<'a>> {
    if approved_text.len() >= cap {
        return Err(too_large_error());
    }
    // Reuse the preview reader's checks (escape, regular-file, UTF-8, size) and
    // keep the resolved path it validated: the rename targets that exact path,
    // not a second resolution where the link could have been swapped.
    let (resolved, current) = resolve_workspace_file(workspace_root, relative, cap)?;
    if current != previewed_text {
        return Err(changed_since_preview_error());
    }
    let meta = fs::metadata(&resolved)?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "workspace file is not a regular file",
        ));
    }
    // Keep read-only files protected: a rename would replace them anyway.
    if meta.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "workspace file is read-only",
        ));
    }
    let dir = resolved
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file has no parent"))?;
    // Unique temp file in the same directory; sync_all before the rename so a
    // failed save leaves the original bytes and every hard link untouched.
    let mut temp_file = NamedTempFile::new_in(dir)?;
    temp_file.write_all(approved_text.as_bytes())?;
    temp_file.as_file().sync_all()?;
    // Carry the original file's permissions onto the replacement so the rename
    // cannot silently strip them. On platforms without a full `Permissions`
    // representation, `set_permissions` reports an error rather than faking it.
    fs::set_permissions(temp_file.path(), meta.permissions())?;
    Ok(StagedChange {
        resolved,
        previewed_text,
        cap,
        temp_file,
    })
}

impl StagedChange<'_> {
    fn commit(self) -> io::Result<()> {
        let Self {
            resolved,
            previewed_text,
            cap,
            temp_file,
        } = self;
        let dir = resolved
            .parent()
            .ok_or_else(|| io::Error::other("Missing parent folder"))?;
        // Final revision recheck now that the payload is fully staged. Read the
        // resolved path itself - the same path the rename will use - rather than
        // re-resolving the relative path, so the comparison and the rename cannot
        // disagree about which file they refer to.
        if read_regular_utf8(&resolved, cap)? != previewed_text {
            return Err(changed_since_preview_error());
        }
        // Best-effort directory sync; failures must not fail the save.
        temp_file.persist(&resolved).map_err(|err| err.error)?;
        if let Ok(handle) = File::open(dir) {
            let _ = handle.sync_all();
        }
        Ok(())
    }
}

/// Hard cap on how many matches [`search_workspace_text`] returns.
/// Search is capped so a needle matching everywhere cannot pull the whole
/// project into memory or the UI.
pub const MAX_SEARCH_MATCHES: usize = 200;

/// Hard byte ceiling for one file scanned by [`search_workspace_text`]:
/// local source files may legitimately be much larger than the preview
/// ceiling (`MAX_PREVIEW_BYTES`), and a headline in a large source file must
/// still be findable, so search reads up to this cap instead. Files at or over
/// the cap are skipped, and the search itself remains bounded and read-only;
/// the preview ceiling is unchanged for previews, model excerpts and writes.
pub const MAX_SEARCH_FILE_BYTES: usize = 1_048_576;

/// One line of one workspace file that contains the search needle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchMatch {
    /// The match's path relative to the workspace root, `/`-separated.
    pub relative_path: String,
    /// 1-based line number within the file.
    pub line_number: usize,
    /// The full line's text.
    pub line: String,
}

/// Search every UTF-8 file under `workspace_root` for `needle` (substring,
/// case-sensitive) and return at most [`MAX_SEARCH_MATCHES`] matches sorted by
/// relative path and line number.
///
/// Read-only: nothing is created, modified or deleted. `.git`, `target` and
/// every other dot file or dot folder (`is_hidden_search_entry`) are never
/// entered. Per file, the same rules as
/// [`read_workspace_file`] apply: regular files only (the handle is rechecked
/// after open) and non-UTF-8 files are refused. Unlike the preview reader, the
/// byte ceiling is `MAX_SEARCH_FILE_BYTES` rather than `MAX_PREVIEW_BYTES`, so
/// large local source files are searched while previews, model excerpts and
/// writes stay capped at the preview ceiling. Files that fail the checks are
/// skipped rather than raising an error, and symlinks are never followed
/// (`symlink_metadata`), so a link resolving outside the root is simply not
/// read. Files at or over the search ceiling are skipped too.
pub fn search_workspace_text(workspace_root: &Path, needle: &str) -> io::Result<Vec<SearchMatch>> {
    search_files(
        workspace_root,
        |line| line.contains(needle),
        |_| true,
        str::to_owned,
    )
}

// Filter paths before opening them. Location-only searches need not retain
// source lines after the match has been identified.
fn search_files(
    workspace_root: &Path,
    matches_line: impl Fn(&str) -> bool,
    eligible: impl Fn(&Path) -> bool,
    keep: impl Fn(&str) -> String,
) -> io::Result<Vec<SearchMatch>> {
    let root = fs::canonicalize(workspace_root)?;
    let mut matches = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if is_hidden_search_entry(&name) {
                continue;
            }
            let path = entry.path();
            // Never follow symlinks, so a link resolving outside the root is
            // skipped instead of read.
            let meta = fs::symlink_metadata(&path)?;
            if !meta.is_file() {
                if meta.is_dir() {
                    dirs.push(path);
                }
                continue;
            }
            // Skip files at or over the search ceiling: search is bounded at
            // MAX_SEARCH_FILE_BYTES rather than the preview ceiling.
            if meta.len() >= MAX_SEARCH_FILE_BYTES as u64 || !eligible(&path) {
                continue;
            }
            // Skip non-UTF-8 files: the same UTF-8 rule, without an error.
            let Ok(text) = read_bounded_utf8(
                &path,
                MAX_SEARCH_FILE_BYTES as u64,
                "file exceeds the search size limit",
            ) else {
                continue;
            };
            // A lossy name or a literal Unix backslash treated as a separator
            // can point the next read at an entirely different file.
            let Some(relative) = path
                .strip_prefix(&root)
                .map_err(|_| io::Error::other("path is not under the root"))?
                .to_str()
            else {
                continue;
            };
            let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
            for (index, line) in text.lines().enumerate() {
                if matches_line(line) {
                    matches.push(SearchMatch {
                        relative_path: relative.clone(),
                        line_number: index + 1,
                        line: keep(line),
                    });
                    if matches.len() >= MAX_SEARCH_MATCHES {
                        matches.sort_by(|a, b| {
                            (&a.relative_path, a.line_number)
                                .cmp(&(&b.relative_path, b.line_number))
                        });
                        return Ok(matches);
                    }
                }
            }
        }
    }
    matches
        .sort_by(|a, b| (&a.relative_path, a.line_number).cmp(&(&b.relative_path, b.line_number)));
    Ok(matches)
}

/// One quoted before-line a reply named: the `path:line` location it cited, plus
/// the original and the replacement it fenced there.
///
/// `original` is `None` when the reply fenced no original-and-replacement pair at
/// this location - no fence at all, a single lone fence, an empty fence, or a
/// first fence holding more than one non-blank line - so no text is attributed as
/// the quoted original and there is nothing to compare with the file.
///
/// `replacement` is the **single** fenced replacement for that one `path:line`, and
/// is `None` whenever the span cannot name exactly one: no pair at all, several
/// blocks, blocks with no before/after distinction, a reversed pair, or a second
/// block holding more than one non-blank line. `replacement` is only `Some` when
/// `original` is `Some` too, so a pair is never reported half-attributed.
///
/// A location the reply cites **more than once** with conflicting fenced pairs is
/// `None` for every citation of it: two citations of the same `path:line` naming
/// different replacements - or one naming a replacement and the other fencing text that
/// cannot be read as one - leave no unambiguous change, so neither is shown as the
/// change for that line. Only a repeat that fenced no block at all is a reminder naming
/// the same line, and it alone leaves the one fenced pair alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedQuote {
    /// The path the reply cited, relative to the workspace root, `/`-separated.
    pub relative_path: String,
    /// The 1-based line number the reply cited at that path.
    pub line_number: usize,
    /// The single quoted before-line read as the original, or `None` when no
    /// original-and-replacement pair was fenced and nothing can be attributed.
    pub original: Option<String>,
    /// The single fenced replacement for this `path:line`, or `None` when the
    /// span holds no pair, several pairs, or repeated conflicting replacements.
    pub replacement: Option<String>,
}

/// Collect the quoted before-lines a reply named, from its own text.
///
/// A citation is found by **shape alone**, never by the wording around it: a token
/// holding a path with no whitespace, a `:` and a non-empty run of ASCII digits,
/// delimited by backticks, whitespace or the end of the line. `reads:`, `now
/// reads:`, `before:`, `Quote of the line to change,`, bold, and any other lead-in
/// are all treated the same, so the check does not depend on any particular
/// English phrasing.
///
/// The text attributed as the original is deliberately narrow, and every fence a
/// citation can borrow is bounded to that citation's own span:
///
/// - A citation's span ends at the **next** citation in the reply, so one
///   citation's fences can never be read as another's original. A citation whose
///   span holds a lone fence yields `None`, because a lone block is just as likely
///   to be a replacement as an original and nothing in the shape says which.
/// - A span holding **two or more distinct** blocks yields the first block's single
///   non-blank line as [`NamedQuote::original`].
/// - [`NamedQuote::replacement`] is narrower: only a span holding **exactly two**
///   distinct blocks yields one. No block, a lone fence, three or more blocks, a
///   reversed pair, or a second block holding more than one non-blank line all
///   leave it `None`, so several or conflicting replacements are never collapsed
///   into one change that the reply never gave.
/// - A location cited **again later in the reply** with a different fenced pair - or
///   with a fenced pair that cannot be read as one - leaves every citation of that
///   location with `None`. The span rule alone cannot see this, because each
///   citation's span ends at the next citation, so the conflict is resolved across
///   all citations of the same `path:line` instead. Only a repeat that fenced **no
///   block at all** - a reminder naming the same line, fencing nothing - is left out;
///   any fenced text there, a lone fence included, competes and leaves the pair
///   unresolved.
/// - A span whose blocks are **all the same text** yields `None`: it carries no
///   before/after distinction, so nothing is attributed and a reversed or
///   no-op pair is never read as a quoted original that matches.
/// - A span whose own wording puts the blocks the **other way round** - the lead-in
///   above the first fence says `after:` / `replacement:` where `before:` / `original:`
///   was expected - yields `None` too: the pair is reversed, so the first block is
///   the proposed text and comparing it with the file would call a replacement a
///   confirmed quote.
/// - A span holding **no fenced block at all** - the reply wrote its before-line
///   inline, as in "currently reads `Shortcut one` and would become `New`" - still
///   yields a named location with `None`. The citation is reported rather than
///   dropped, because dropping it lets a window claim the reply named no quoted
///   before-line, when the truth is only that no quote could be recognized.
///
/// Prose is never read as a quote, and an unclear or reversed pair is left
/// unverified rather than called a match.
///
/// This is a shape check over the reply's own text: nothing is read from disk
/// here, and a named location carries no authority to read it - see
/// [`verify_quoted_lines`], which only re-checks locations the caller's own
/// search already disclosed, so a shape match that names no real location costs
/// nothing but an unverified pair.
pub fn quoted_lines_named_by(reply: &str) -> Vec<NamedQuote> {
    let normalized = reply.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    // Which lines cite a location, so each citation's span stops at the next one.
    let cited: Vec<Option<(String, usize)>> =
        lines.iter().map(|line| cited_location(line)).collect();
    let mut named = Vec::new();
    // One flag per named quote, aligned with `named`: its span fenced no block.
    let mut reminders: Vec<bool> = Vec::new();
    for index in 0..lines.len() {
        let Some((relative_path, line_number)) = cited[index].clone() else {
            continue;
        };
        // This citation's span: everything up to the next citation. Without that
        // bound, a replacement-only first citation would borrow the second
        // citation's before and after blocks and be read as having quoted one.
        let end = cited[index + 1..]
            .iter()
            .position(Option::is_some)
            .map_or(lines.len(), |offset| index + 1 + offset);
        // A span with no fenced block still names a location. The reply cited it,
        // so it is reported with nothing attributed - unverified - instead of being
        // dropped, which would read as the reply having named no quoted before-line.
        let blocks = fenced_blocks(&lines[index + 1..end]);
        // Whether this citation fenced *anything*. A citation that fenced nothing is the
        // only repeat that carries no competing change; a lone fence is fenced text, so
        // it stays a competing candidate even though no pair can be read from it.
        reminders.push(blocks.is_empty());
        named.push(NamedQuote {
            relative_path,
            line_number,
            original: original_from(&blocks),
            replacement: replacement_from(&blocks),
        });
    }
    clear_conflicting_replacements(&mut named, &reminders);
    named
}

/// Drop every attributed replacement for a `path:line` the reply cites more than
/// once with conflicting replacements.
///
/// Two citations of the same location each bound their own span, so each can carry a
/// replacement on its own - and a reply that cites `docs/guide.md:1` first with one
/// replacement and then with another would show two arrows, both looking like the
/// change for that line. Which one is *the* change is not something the reply said,
/// so all replacements for a repeatedly cited location are cleared whenever they do
/// not all agree, `None` counted as one of the values. A location cited twice with
/// the same replacement is left as it was: the repetition says nothing conflicting.
///
/// Only `replacement` is cleared. `original` keeps what its own span attributed, so
/// the quoted before-line is still reported and still re-checked against the file -
/// an unclear replacement is never presented as ready, and the review still names the
/// location rather than dropping it.
///
/// **A reminder is not an edit.** A citation that fenced **no block at all** - the
/// reply only named the location in passing, as a task reminder pointing back at the
/// same line - carries no competing change, so it is left out of this conflict pass
/// and can never erase the one real pair the reply fenced for that `path:line`.
/// Anything the citation *did* fence stays a competing candidate, even when no pair
/// can be read from it: a lone fence after a complete pair is an alternative text the
/// reply offered for that line, not a reminder, so it still clears the location and
/// the reply's choice between them is left unresolved. Only the bare repeat is
/// ignored, so genuine conflicts, alternatives and partial changes stay untrusted.
fn clear_conflicting_replacements(named: &mut [NamedQuote], fenced: &[bool]) {
    let mut seen: HashMap<(String, usize), Vec<Option<String>>> = HashMap::new();
    for (quote, fenced_no_block) in named.iter().zip(fenced) {
        if *fenced_no_block {
            continue;
        }
        seen.entry((quote.relative_path.clone(), quote.line_number))
            .or_default()
            .push(quote.replacement.clone());
    }
    let conflicting: HashSet<(String, usize)> = seen
        .into_iter()
        .filter(|(_, replacements)| replacements.len() > 1)
        .filter(|(_, replacements)| replacements.windows(2).any(|pair| pair[0] != pair[1]))
        .map(|(location, _)| location)
        .collect();
    if conflicting.is_empty() {
        return;
    }
    for quote in named.iter_mut() {
        if conflicting.contains(&(quote.relative_path.clone(), quote.line_number)) {
            quote.replacement = None;
        }
    }
}

/// The `path:line` citation a line carries, by shape alone: the first token with
/// no whitespace holding a `:` and a non-empty run of ASCII digits. Backticks and
/// trailing punctuation are stripped, so a backticked citation and one ending in
/// `reads:` or `before:` both parse. Nothing about the surrounding wording is
/// consulted.
fn cited_location(line: &str) -> Option<(String, usize)> {
    line.split(['`', ' ', '\t', '(', ')', '[', ']'])
        .filter_map(citation_in_token)
        .next()
}

/// One token as a `path:line` citation: a non-empty path with no whitespace, a
/// `:`, and a non-empty run of ASCII digits after any trailing punctuation.
fn citation_in_token(token: &str) -> Option<(String, usize)> {
    let token = token.trim_end_matches([':', '.', ',', ';']);
    let (path, number) = token.split_once(':')?;
    if path.is_empty() || path.chars().any(char::is_whitespace) {
        return None;
    }
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((path.to_string(), number.parse().ok()?))
}

/// One fenced block in a citation's span, with the wording the reply wrote
/// immediately above its opening fence. The lead-in is what the order guard below
/// reads; it is evidence about order only, never a quote.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FencedBlock {
    /// The block's text, fence lines excluded.
    text: String,
    /// The reply's own lines directly above the opening fence, lowercased and
    /// joined. Empty when the fence opens the span with no wording before it.
    lead_in: String,
}

/// The raw contents of every fenced block in `lines`, in order, each with the
/// wording written just above its opening fence. An unterminated fence is dropped,
/// so a block the reply never closes is not read as quoted text, and a fence
/// holding no text at all is dropped too, so an empty block cannot stand in for a
/// quoted line or break the before/after comparison below.
fn fenced_blocks(lines: &[&str]) -> Vec<FencedBlock> {
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if !is_fence_line(lines[index]) {
            index += 1;
            continue;
        }
        // The wording this block was led in with: the contiguous run of non-fence
        // lines straight above the opening fence, so prose between two blocks
        // labels the block after it and never the block before it.
        let mut lead_in_start = index;
        while lead_in_start > 0 && !is_fence_line(lines[lead_in_start - 1]) {
            lead_in_start -= 1;
        }
        // The citation line itself is not a label: it names a location, so it is
        // left out and only the reply's own wording around the fence is read.
        let lead_in = lines[lead_in_start..index]
            .iter()
            .copied()
            .filter(|line| cited_location(line).is_none())
            .map(|line| line.to_lowercase())
            .collect::<Vec<String>>()
            .join("\n");
        let mut block: Vec<&str> = Vec::new();
        index += 1;
        while index < lines.len() && !is_fence_line(lines[index]) {
            block.push(lines[index]);
            index += 1;
        }
        // An unterminated fence has no closing line, so it bounds no text.
        if index >= lines.len() {
            break;
        }
        // An empty fence quotes no text, so it is not a block at all.
        if block.iter().any(|line| !line.trim().is_empty()) {
            blocks.push(FencedBlock {
                text: block.join("\n"),
                lead_in,
            });
        }
        // The closing fence belongs to this block, so the next block opens after
        // it. Without this, a fence line closing one block would open the next, and
        // a label written between two fences would be fenced as text.
        index += 1;
    }
    blocks
}

/// Words that mark a block as the *proposed* text rather than the quoted original.
/// Only these are consulted for order, never for what a block says.
const AFTER_MARKERS: &[&str] = &[
    "after:",
    "after ",
    "replacement",
    "replace ",
    "new:",
    "new ",
];

/// Words that mark a block as the quoted original. Consulted for order only.
const BEFORE_MARKERS: &[&str] = &["before:", "before ", "original", "old:", "old ", "current:"];

/// Whether `lead_in` carries a word marking the block as the proposed text.
fn marks_after(lead_in: &str) -> bool {
    AFTER_MARKERS.iter().any(|marker| lead_in.contains(marker))
}

/// Whether `lead_in` carries a word marking the block as the quoted original.
fn marks_before(lead_in: &str) -> bool {
    BEFORE_MARKERS.iter().any(|marker| lead_in.contains(marker))
}

/// The text read as the quoted original: the first block's single non-blank line,
/// and only when the citation's own span fenced a second, *different* block after
/// it.
///
/// No block at all - an inline before-line with no fence - yields `None`: nothing is
/// attributed, and the location the reply cited is still reported as unverified.
///
/// A lone fence is refused on purpose. With nothing but shape to go on, one block
/// after a citation is just as likely to be the replacement as the original, so
/// attributing it would let a replacement-only reply be read as a quote it never
/// made. Two distinct blocks is the reply offering an original and a replacement,
/// so the first is the one the shape calls the original.
///
/// A span whose blocks are all identical is refused too: there is no before and no
/// after to tell apart, so a reversed pair - or a replacement that happens to be
/// the current line - is left unverified instead of reported as an original that
/// matches.
///
/// The **order guard**: when the reply's own lead-ins contradict the assumed order,
/// nothing is attributed. If the wording above the first fence marks that block as
/// the replacement (`after:`, `replacement:`, `new:`) or the wording above the
/// second marks it as the original (`before:`, `original:`, `old:`), the pair is
/// written after-before, so the first block is the proposed text. Attributing it
/// would let a replacement that equals the current line be reported as a confirmed
/// quote - false confidence - so the pair is left unverified instead.
///
/// This is still shape-and-wording only, not proof: a pair written with no order
/// wording is assumed to run before-then-after, and that assumption is a limitation
/// of the check rather than a verified fact. It is why a `StillMatches` is never
/// presented as proof the proposed change works, and why an unclear pair is never
/// called a match.
///
/// Text a reply wrote inline rather than fenced is never attributed: no fence means
/// no block, so such a pair is `None` here and reported as unverified, not as a
/// quote the reply never made.
fn original_from(blocks: &[FencedBlock]) -> Option<String> {
    if blocks.len() < 2 {
        return None;
    }
    // No before/after distinction in the span: nothing can be attributed.
    if blocks.windows(2).all(|pair| pair[0].text == pair[1].text) {
        return None;
    }
    // The order guard: the reply's own wording says the first block is the
    // replacement, so there is no quoted original to attribute.
    if marks_after(&blocks[0].lead_in) || marks_before(&blocks[1].lead_in) {
        return None;
    }
    let non_blank: Vec<&str> = blocks[0]
        .text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    (non_blank.len() == 1).then(|| non_blank[0].to_string())
}

/// The single fenced replacement the citation's span carries for its own
/// `path:line`, or `None` when the span cannot name exactly one.
///
/// The span must hold **exactly two** blocks. No block or a lone fence holds no
/// pair; three or more blocks hold several, and collapsing them would report one
/// change where the reply offered several. Blocks that are all the same text carry
/// no before/after distinction, and a reversed pair - the reply's own lead-ins
/// marking the first block as the replacement - is refused by the same order guard
/// [`original_from`] uses, so no replacement is attributed where no original can be.
///
/// The second block must hold **one** non-blank line. A block carrying more than one
/// is a partial suggestion - several candidate replacements in one fence - and is
/// left `None` rather than guessed at.
///
/// This is shape-and-wording only. A `Some` here is the reply's own fenced text read
/// by one narrow rule, not proof the change is complete or safe.
fn replacement_from(blocks: &[FencedBlock]) -> Option<String> {
    // Exactly one pair: a lone fence, no fence, or several blocks all refuse.
    if blocks.len() != 2 {
        return None;
    }
    // The same before-then-after reading as the original, so a replacement is never
    // attributed where no quoted original is.
    original_from(blocks)?;
    let non_blank: Vec<&str> = blocks[1]
        .text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    (non_blank.len() == 1).then(|| non_blank[0].to_string())
}

/// A fence line: leading whitespace followed by ```` ``` ````.
fn is_fence_line(line: &str) -> bool {
    line.trim_start().starts_with("```")
}

/// What a read-only re-check of one quoted before-line found at its cited
/// location.
///
/// The cases stay apart and none is reported as another: a line that still
/// equals the quote, a line that differs from the quote (carrying the current
/// text so the reviewer can see what is there now), a disclosed line that no
/// longer equals the text the search saw when it disclosed it (a statement about
/// the shift only, never a verdict about the quote), a location the current file
/// does not reach, a file that could not be read under the existing read caps,
/// a location the caller's search never disclosed, and a location the reply
/// fenced no original for. The last three leave the pair unverified, never
/// reported as a wrong quote. A [`QuotedLineStatus::StillMatches`] is a statement
/// about that one line only: it is not proof the proposed change works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotedLineStatus {
    /// The current line at the cited location equals the quoted before-line.
    StillMatches,
    /// The current line at the cited location does not equal the quoted line;
    /// `current` is its text. This does not prove the file changed: the quote
    /// may have been wrong or invented from the start.
    Mismatched {
        /// The current line's text, exactly as the file holds it now.
        current: String,
    },
    /// The current line no longer equals the text the disclosure search itself
    /// returned for this location; `current` is the text the file holds now. The
    /// location was disclosed and read, but this reports only the shift from
    /// disclosure: it neither proves the quote was invented nor proves the
    /// proposed change is safe.
    DisclosureDiffers {
        /// The current line's text, exactly as the file holds it now.
        current: String,
    },
    /// The current file holds no line at the cited number.
    LineMissing,
    /// The file could not be read under the existing read caps, so the quote is
    /// unverified rather than wrong.
    NotRead,
    /// The cited location was not among the search results the caller disclosed,
    /// so no file was read for it at all. The reply's own text never authorizes
    /// a read beyond what the search returned.
    Undisclosed,
    /// The reply named this location but nothing in its own span can be attributed
    /// as the quoted original, so there is nothing to compare with the file. Either
    /// the reply fenced no text here at all - its before-line sat inline, so no quote
    /// could be recognized - or it fenced text that cannot be read as a quoted
    /// original: a lone fence is just as likely to be a replacement, and blocks that
    /// are all the same text have no before to tell from their after. Either way the
    /// pair is unverified, never a match, and it is reported rather than dropped: an
    /// unrecognizable quote is not a reply that named none.
    NothingQuoted,
}

/// Re-check the quoted before-lines a reply named against the current files,
/// read-only, and only where the caller's own search already disclosed them.
///
/// `quotes` are the pairs [`quoted_lines_named_by`] collected from the reply's
/// own text - the original it fenced, not the search hits. `disclosed` is the
/// `path:line` set [`search_workspace_text`] returned: the read authority. A
/// quoted location outside that set is [`QuotedLineStatus::Undisclosed`] and
/// **no file is read for it**, so model text never authorizes a read beyond what
/// the search returned; a location the reply fenced no original-and-replacement
/// pair for - or fenced nothing at all, leaving its before-line inline - is
/// [`QuotedLineStatus::NothingQuoted`], reported as unverified rather than dropped,
/// so a window never says the reply named no quoted before-line when one was cited.
///
/// For a disclosed location with a quoted original, the distinct file is read
/// once under the **search** read ceiling ([`MAX_SEARCH_FILE_BYTES`]) - the same
/// cap the disclosure search ran under, so a file the search disclosed is
/// re-checkable even when it is over the preview ceiling - and the line at the
/// cited number is compared with the quoted original. The disclosed hit carries
/// the line text the search saw, so a line that no longer equals it comes back
/// [`QuotedLineStatus::DisclosureDiffers`]: a statement about the shift from
/// disclosure only, never a verdict about the quote - it neither proves the quote
/// was invented nor proves the change is safe. A file at or over the
/// search cap, missing, unreadable or reached through a symlink is
/// [`QuotedLineStatus::NotRead`] - unverified, never a wrong quote - and a cited
/// number the file does not reach is [`QuotedLineStatus::LineMissing`]; neither
/// fails the whole check.
///
/// Nothing is created, modified, deleted, sent or executed here: the result is
/// only what a review window can report per pair. A `StillMatches` says only
/// that the quoted original equals the current line - not that the proposed
/// change works - and a [`QuotedLineStatus::Mismatched`] says only that the two
/// differ: the file may have changed, or the quote may have been invented from
/// the start.
pub fn verify_quoted_lines(
    workspace_root: &Path,
    quotes: &[NamedQuote],
    disclosed: &[SearchMatch],
) -> Vec<(NamedQuote, QuotedLineStatus)> {
    // The disclosed read authority, exactly as the search returned it: each
    // location keeps the line text the search saw, so a line that has shifted
    // since disclosure is reported apart from the quote check. Anything else the
    // reply names is left unverified and unread.
    let disclosed: HashMap<(&str, usize), &str> = disclosed
        .iter()
        .map(|hit| {
            (
                (hit.relative_path.as_str(), hit.line_number),
                hit.line.as_str(),
            )
        })
        .collect();
    // One read per distinct path, cached: a file over the cap or unreadable is
    // cached as such, so the caps are exercised once per file, not once per
    // quoted line.
    let mut cache: std::collections::HashMap<&str, Option<Vec<String>>> =
        std::collections::HashMap::new();
    quotes
        .iter()
        .map(|quote| {
            let status = if !disclosed
                .contains_key(&(quote.relative_path.as_str(), quote.line_number))
            {
                QuotedLineStatus::Undisclosed
            } else if quote.original.is_none() {
                QuotedLineStatus::NothingQuoted
            } else {
                // The original is `Some` on this branch; the check above decided.
                let quoted = quote.original.as_deref().unwrap_or("");
                let lines = cache
                    .entry(quote.relative_path.as_str())
                    .or_insert_with(|| {
                        read_under_search_cap(workspace_root, Path::new(&quote.relative_path))
                            .ok()
                            .map(|text| text.lines().map(str::to_owned).collect())
                    });
                match lines {
                    None => QuotedLineStatus::NotRead,
                    Some(lines) => {
                        // Line numbers are 1-based; a zero or absent number simply
                        // reaches no line, which is reported as LineMissing.
                        let index = quote.line_number.checked_sub(1).unwrap_or(usize::MAX);
                        // The line text the search saw at this location. When the
                        // current line no longer equals it, the shift is reported as
                        // its own status, before any verdict about the quote.
                        let disclosed_line = disclosed
                            .get(&(quote.relative_path.as_str(), quote.line_number))
                            .copied();
                        match lines.get(index) {
                            Some(current) if disclosed_line != Some(current.as_str()) => {
                                QuotedLineStatus::DisclosureDiffers {
                                    current: current.clone(),
                                }
                            }
                            Some(current) if current == quoted => QuotedLineStatus::StillMatches,
                            Some(current) => QuotedLineStatus::Mismatched {
                                current: current.clone(),
                            },
                            None => QuotedLineStatus::LineMissing,
                        }
                    }
                }
            };
            (quote.clone(), status)
        })
        .collect()
}

/// Read `relative` under the search ceiling, following no symlink.
///
/// This mirrors what the disclosure search itself did: only a clean relative
/// path is walked, and every component - directories included - is checked with
/// `symlink_metadata`, so a symlink is never followed. A link swapped to point at
/// a *different* file, even one inside the workspace root, is therefore refused
/// as [`QuotedLineStatus::NotRead`] rather than read as a verdict about some file
/// the search never disclosed. The byte ceiling is [`MAX_SEARCH_FILE_BYTES`]
/// rather than [`MAX_PREVIEW_BYTES`] for the same reason the search uses it. The
/// `..`-free path check is lexical, so no resolution step can be swapped in
/// between the check and the read.
fn read_under_search_cap(workspace_root: &Path, relative: &Path) -> io::Result<String> {
    let root = fs::canonicalize(workspace_root)?;
    // Refuse anything that could name a path outside the root before touching it.
    if relative.is_absolute() {
        return Err(escapes_root_error());
    }
    let mut path = root.clone();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        // Only a plain name may appear: `..`, `.` and absolute prefixes are refused.
        if !matches!(component, Component::Normal(_)) {
            return Err(escapes_root_error());
        }
        path.push(component.as_os_str());
        // symlink_metadata never follows the link, so a symlink is not a regular
        // file here and is refused instead of read through.
        let meta = fs::symlink_metadata(&path)?;
        if components.peek().is_none() {
            if !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "workspace file is not a regular file",
                ));
            }
        } else if !meta.is_dir() || meta.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "workspace directory is not a real directory",
            ));
        }
    }
    read_bounded_utf8(
        &path,
        MAX_SEARCH_FILE_BYTES as u64,
        "file exceeds the search size limit",
    )
}

fn escapes_root_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "path escapes the workspace root",
    )
}

fn changed_since_preview_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "workspace file changed since the preview",
    )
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

    use super::{is_hidden_entry, is_hidden_search_entry};

    #[test]
    fn hidden_entry_matches_git_and_target_only() {
        for name in [".git", "target"] {
            assert!(is_hidden_entry(OsStr::new(name)));
        }
        for name in [".gitignore", "target.txt"] {
            assert!(!is_hidden_entry(OsStr::new(name)));
        }
    }

    #[test]
    fn search_skips_dot_files_and_dot_folders_but_listing_does_not() {
        for name in [".git", "target", ".env", ".stuff", ".hidden.rs"] {
            assert!(is_hidden_search_entry(OsStr::new(name)), "{name:?}");
        }
        for name in ["src", "README.md", "stuff.txt"] {
            assert!(!is_hidden_search_entry(OsStr::new(name)), "{name:?}");
        }
        // The narrower listing rule is unchanged: only `.git` and `target`.
        assert!(!is_hidden_entry(OsStr::new(".stuff")));

        // The real case: a dot folder in the project is not searched, while an
        // ordinary project directory next to it still is.
        let parent = tempfile::tempdir().expect("temp dir");
        let root = parent.path();
        std::fs::create_dir_all(root.join(".stuff/source")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join(".stuff/source/notes.md"), b"needle hidden\n").unwrap();
        std::fs::write(root.join("src/lib.rs"), b"needle in source\n").unwrap();

        let matches = super::search_workspace_text(root, "needle").unwrap();
        assert_eq!(
            matches,
            vec![super::SearchMatch {
                relative_path: "src/lib.rs".to_string(),
                line_number: 1,
                line: "needle in source".to_string(),
            }]
        );
        // Inspection still lists the dot folder as a project entry.
        let listed = super::inspect_project(root).unwrap();
        assert!(listed.iter().any(|name| name == ".stuff"));
        assert!(listed.iter().any(|name| name == "src"));
    }
}

#[cfg(all(feature = "desktop", target_os = "macos"))]
mod desktop;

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

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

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
    let mut hasher = Sha256::new();
    hasher.update(data);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(char::from_digit(u32::from(byte >> 4), 16).expect("hex digit"));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).expect("hex digit"));
    }
    out
}

fn goal_path(data_dir: &Path, workspace_path: &Path) -> Result<PathBuf, GoalError> {
    let project = fs::canonicalize(workspace_path)?;
    let key = sha256_hex(project.to_string_lossy().as_bytes());
    Ok(data_dir
        .join("project-directions")
        .join(format!("{key}.json")))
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
    let goal = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let file_path = goal_path(data_dir, workspace_path)?;

    let mut pending = SAVE_GUARD.lock().unwrap_or_else(|err| err.into_inner());
    if !pending.insert(file_path.clone()) {
        return Err(GoalError::Conflict(SAVE_IN_PROGRESS));
    }
    let result = save_inner(&file_path, data_dir, &goal, revision);
    pending.remove(&file_path);
    result
}

static SAVE_GUARD: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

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
    let dir = data_dir.join("project-directions");
    fs::create_dir_all(&dir)?;
    let payload = json!({ "text": goal }).to_string();
    let temp_path = temp_path(file_path);
    let write_result = (|| -> Result<(), GoalError> {
        fs::write(&temp_path, payload.as_bytes())?;
        if read_goal(file_path)?.revision != revision {
            return Err(GoalError::Conflict(STALE_REVISION));
        }
        fs::rename(&temp_path, file_path)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result?;
    read_goal(file_path)
}

fn temp_path(file_path: &Path) -> PathBuf {
    let name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "goal".to_string());
    let unique = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    file_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{name}.{unique}.tmp"))
}

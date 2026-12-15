//! Live threads for one open project. Switching moves completed context,
//! never a running request, a preview, a check or permission to write.
use super::{edit, investigation, Session};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Default)]
pub(super) struct Thread {
    pub conversation: Option<String>,
    // Only plain questions and their replies can continue with one Send.
    // Reviewed plans, historical evidence and model tools have other grants.
    pub chat_turns: usize,
    pub last_task: Option<investigation::TaskRecord>,
    // Retry metadata remains with its own thread. Keep no source or grants here.
    pub retries: HashMap<String, super::history::SavedTask>,
    pub applied: HashMap<String, edit::Applied>,
    draft: String,
}

#[derive(Default)]
pub(super) struct Threads {
    project: Option<(PathBuf, u64, u64)>,
    current: String,
    others: HashMap<String, Thread>,
}

fn identity(root: &Path) -> Result<(PathBuf, u64, u64), String> {
    let err = "Reopen the project folder.";
    let meta = root.symlink_metadata().map_err(|_| err)?;
    if !meta.is_dir() || root.canonicalize().as_deref().ok() != Some(root) {
        return Err(err.into());
    }
    Ok((root.to_owned(), meta.dev(), meta.ino()))
}

fn next_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed).to_string()
}

impl Session {
    pub(super) fn verify_project(&self, root: &Path) -> Result<(u64, u64), String> {
        let current = identity(root)?;
        if self.threads.project.as_ref() != Some(&current) {
            return Err("Project changed. Reopen the folder.".into());
        }
        Ok((current.1, current.2))
    }

    pub(super) fn open_threads(&mut self, root: &Path) -> Result<&str, String> {
        self.browser = None;
        self.threads = Threads {
            project: Some(identity(root)?),
            current: next_id(),
            others: HashMap::new(),
        };
        self.thread = Thread::default();
        Ok(&self.threads.current)
    }

    pub(super) fn require_idle(&self) -> Result<(), String> {
        if self.running.is_some()
            || self.check.is_some()
            || self.check_preview.is_some()
            || self.review.is_some()
            || self.preview.is_some()
            || self.investigation.is_some()
            || self.catalog.is_some()
            || self.edit.is_some()
            || self.reconsider.is_some()
        {
            return Err("Finish the current request or review first.".into());
        }
        Ok(())
    }

    pub(super) fn switch_thread(&mut self, input: &Value) -> Result<Value, String> {
        self.require_idle()?;
        let stale = "Thread unavailable. Choose an open thread in this project.";
        let threads = &mut self.threads;
        let root = Path::new(input["root"].as_str().ok_or(stale)?);
        if input["current"] != threads.current || threads.project != Some(identity(root)?) {
            return Err(stale.into());
        }
        let draft = input["draft"].as_str().ok_or(stale)?;
        let target = input["target"].as_str().ok_or(stale)?;
        let (id, mut next) = if target == "new" {
            (next_id(), Thread::default())
        } else {
            (
                target.to_owned(),
                threads.others.remove(target).ok_or(stale)?,
            )
        };
        let result = json!({
            "thread":id,
            "draft":std::mem::take(&mut next.draft),
            "canReply": if next.conversation.is_some() { "yes" } else { "no" },
            "chatTurns": if next.conversation.is_some() { next.chat_turns } else { 0 }.to_string(),
        });
        self.thread.draft = draft.to_owned();
        let former = std::mem::replace(&mut self.thread, next);
        threads
            .others
            .insert(std::mem::replace(&mut threads.current, id), former);
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_and_drafts_follow_the_selected_thread_without_carrying_grants() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut session = Session::default();
        let a = session.open_threads(&root).unwrap().to_owned();
        let new = json!({"current":a,"target":"new","root":root,"draft":"unsent A"});
        session.thread.conversation = Some("private A".into());
        session.thread.chat_turns = 2;
        session.preview("held".into()).unwrap();
        assert!(session.switch_thread(&new).is_err());
        assert_eq!(session.preview.take().unwrap(), "held");
        let b = session.switch_thread(&new).unwrap();
        assert_eq!(b["draft"], "");
        assert_eq!(b["canReply"], "no");
        assert!(session.thread.conversation.is_none());
        assert_eq!(b["chatTurns"], "0");
        assert!(session.switch_thread(&new).is_err());
        session.thread.conversation = Some("private B".into());
        let back = json!({"root":root,"current":b["thread"],"target":a,"draft":"unsent B"});
        let restored = session.switch_thread(&back).unwrap();
        assert_eq!(restored["draft"], "unsent A");
        assert_eq!(restored["canReply"], "yes");
        assert_eq!(session.thread.conversation.as_deref(), Some("private A"));
        assert_eq!(session.thread.chat_turns, 2);
        let again = json!({"root":root,"current":a,"target":b["thread"],"draft":""});
        assert_eq!(session.switch_thread(&again).unwrap()["draft"], "unsent B");
        assert_eq!(session.thread.conversation.as_deref(), Some("private B"));
        session.open_threads(&root).unwrap();
        assert!(session.thread.conversation.is_none());
        assert!(session.switch_thread(&back).is_err());
    }

    #[test]
    fn stale_or_replaced_projects_cannot_take_a_parked_thread() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("project");
        std::fs::create_dir(&root).unwrap();
        let mut session = Session::default();
        let current = session.open_threads(&root).unwrap().to_owned();
        let switch = json!({"root":root,"current":current,"target":"new","draft":""});
        session.running = Some(std::sync::Arc::new(()));
        assert!(session.switch_thread(&switch).is_err());
        session.stop();
        std::fs::rename(&root, base.join("prior")).unwrap();
        std::fs::create_dir(&root).unwrap();
        assert!(session.switch_thread(&switch).is_err());
        assert_eq!(session.threads.current, current);
    }
}

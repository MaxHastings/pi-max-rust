//! The selected file and its original bytes come only from the local editor.
//! A model response supplies text, never a destination or authority to write.
use crate::{pin_workspace_file, proposal, unified_diff, verify_workspace_pin, WorkspacePin};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Edit {
    root: PathBuf,
    file: String,
    pin: WorkspacePin,
    original: String,
    instruction: String,
}

pub(super) struct Review {
    id: u64,
    target: Edit,
    proposed: String,
    diff: String,
}

fn displayable(text: &str) -> bool {
    !text.chars().any(|c| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    })
}

impl Edit {
    pub(super) fn open(root: &Path, file: &str, instruction: &str) -> Result<Self, String> {
        if instruction.trim().is_empty() || !displayable(file) {
            return Err("Choose a file and describe the change.".into());
        }
        let original = super::evidence::source_text(root, file)?;
        if !displayable(&original)
            || original
                .lines()
                .any(|line| line.trim_start().starts_with("```"))
        {
            return Err(
                "Choose a plain LF text file without nested code fences or control characters."
                    .into(),
            );
        }
        let pin = pin_workspace_file(root, file.as_ref()).map_err(|e| e.to_string())?;
        let edit = Self {
            root: root.to_owned(),
            file: file.into(),
            pin,
            original,
            instruction: instruction.into(),
        };
        edit.check()?;
        Ok(edit)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if super::evidence::source_text(&self.root, &self.file)? != self.original {
            return Err("The selected file changed. Start a new edit.".into());
        }
        verify_workspace_pin(&self.root, self.file.as_ref(), &self.pin, &self.original)
            .map_err(|e| e.to_string())
    }

    pub(super) fn prompt(&self) -> String {
        proposal::edit_prompt(self.file.as_ref(), &self.instruction, &self.original)
    }

    pub(super) fn review(self, reply: &str) -> Result<Review, String> {
        // Native accepts LF originals only. The newline before the closing
        // fence is framing when the original has no final newline.
        let mut proposed = proposal::parse_edit_reply(reply)
            .map_err(|e| e.to_string())?
            .replace("\r\n", "\n");
        if !self.original.ends_with('\n') {
            if proposed.pop() != Some('\n') {
                return Err("Missing newline before the closing fence.".into());
            }
            if proposed.ends_with('\n') {
                return Err(
                    "The proposal adds a trailing blank line to a file without a final newline."
                        .into(),
                );
            }
        }
        if !displayable(&proposed) || proposed == self.original {
            return Err(
                "No reviewable change. The reply was unchanged or contained unsupported controls."
                    .into(),
            );
        }
        self.check()?;
        let diff = unified_diff(&self.original, &proposed);
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Review {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            target: self,
            proposed,
            diff,
        })
    }
}

impl Review {
    pub(super) fn syntax(&self, id: &str) -> Result<Value, String> {
        if id != self.id.to_string() {
            return Err("Choose the current proposal.".into());
        }
        super::syntax::check(&self.target.file, &self.target.original, &self.proposed)
    }

    pub(super) fn revision(&self, id: &str, note: &str) -> Result<String, String> {
        if id != self.id.to_string() || note.trim().is_empty() {
            return Err("Choose the current change and explain what needs correcting.".into());
        }
        let edit = &self.target;
        edit.check()?;
        Ok(proposal::revision_prompt(
            edit.file.as_ref(),
            &edit.instruction,
            note,
            &edit.original,
            &self.proposed,
        ))
    }

    pub(super) fn into_target(self) -> Edit {
        self.target
    }

    pub(super) fn fields(&self) -> Value {
        json!({
            "review": self.id.to_string(),
            "language": super::syntax::language(&self.target.file).unwrap_or_default(),
            "path": self.target.pin.resolved(),
            "lines": format!("Lines · {} before · {} after", self.target.original.lines().count(), self.proposed.lines().count()),
            "diff": self.diff,
            "proposed": self.proposed,
        })
    }

    pub(super) fn apply(self, input: &Value) -> Result<Value, String> {
        let fields = self.fields();
        for key in ["review", "path", "diff", "proposed"] {
            if input[key] != fields[key] {
                return Err("The approval does not match the displayed proposal.".into());
            }
        }
        let edit = self.target;
        edit.check()?;
        // Serialize cooperating Native writers through the replacement and
        // readback. The target inode itself is replaced during a save.
        #[cfg(unix)]
        let _directory = {
            let parent = edit
                .pin
                .resolved()
                .parent()
                .ok_or("Missing parent folder.")?;
            let dir = std::fs::File::open(parent).map_err(|e| e.to_string())?;
            dir.try_lock()
                .map_err(|_| "Could not lock the folder. Review a new edit.")?;
            edit.check()?;
            dir
        };
        crate::apply_workspace_change(
            &edit.root,
            edit.file.as_ref(),
            &edit.original,
            &self.proposed,
        )
        .map_err(|e| e.to_string())?;
        if super::evidence::source_text(&edit.root, &edit.file).as_ref() != Ok(&self.proposed) {
            return Err("The write completed but the file could not be verified. Inspect it before continuing.".into());
        }
        Ok(json!({"status":"Applied. File contents match the reviewed change. No tests were run."}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn insertions_and_deletions_preserve_the_final_newline_policy() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("file");
        for (before, block, after) in [
            ("a\nc\n", "a\nb\nc\n", "a\nb\nc\n"),
            ("a\nc", "a\r\nb\r\nc\r\n", "a\nb\nc"),
            ("a\nb\nc", "c\n", "c"),
            ("a\nb\n", "b\n", "b\n"),
        ] {
            fs::write(&path, before).unwrap();
            let review = Edit::open(t.path(), "file", "adjust lines")
                .unwrap()
                .review(&format!("```\n{block}```"))
                .unwrap();
            assert_eq!(review.proposed, after);
            assert_eq!(fs::read_to_string(&path).unwrap(), before);
            let approval = review.fields();
            review.apply(&approval).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), after);
        }
    }

    #[test]
    fn revision_keeps_the_original_and_only_the_latest_candidate() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("file");
        fs::write(&path, "original").unwrap();
        let edit = Edit::open(t.path(), "file", "edit request").unwrap();
        let first = edit.review("```\ncandidate one\n```").unwrap();
        let id = first.id.to_string();
        assert!(first.revision("other", "feedback").is_err());
        assert!(first.revision(&id, " ").is_err());
        let second = first
            .into_target()
            .review("```\ncandidate two\n```")
            .unwrap();
        let next = second.id.to_string();
        assert!(second.revision(&id, "feedback").is_err());
        let prompt = second.revision(&next, "feedback").unwrap();
        for term in ["edit request", "original", "candidate two", "feedback"] {
            assert!(prompt.contains(term));
        }
        assert!(!prompt.contains("candidate one"));
        fs::write(&path, "local work").unwrap();
        assert!(second.revision(&next, "feedback").is_err());
    }

    #[test]
    fn scoped_approval_requires_the_original_and_the_actual_proposal() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let path = root.join("note");
        fs::write(&path, "before\nkeep").unwrap();
        fs::write(root.join(".secret"), "private").unwrap();
        std::os::unix::fs::symlink(&path, root.join("alias")).unwrap();
        for invalid in [".secret", "alias", "../note", "/note"] {
            assert!(Edit::open(root, invalid, "change").is_err());
        }
        let edit = || Edit::open(root, "note", "change").unwrap();
        assert!(!edit().prompt().contains("private"));
        for invalid in [
            "plain",
            "```\nextra\n\n```",
            "```\nbefore\nkeep\n```",
            "```\na\u{202e}b\nkeep\n```",
        ] {
            assert!(edit().review(invalid).is_err());
        }
        let review = || edit().review("```\nafter\nkeep\n```").unwrap();
        for key in ["review", "path", "diff", "proposed"] {
            let r = review();
            let mut input = r.fields();
            input[key] = json!("other");
            assert!(r.apply(&input).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), "before\nkeep");
        }
        let old = review();
        let approval = old.fields();
        fs::write(&path, "intervening").unwrap();
        assert!(old.apply(&approval).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "intervening");
        fs::write(&path, "before\nkeep").unwrap();
        assert!(review().apply(&approval).is_err());
        let swapped = review();
        let fields = swapped.fields();
        fs::rename(&path, root.join("old")).unwrap();
        fs::write(&path, "before\nkeep").unwrap();
        assert!(swapped.apply(&fields).is_err());
        let r = review();
        let approval = r.fields();
        r.apply(&approval).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "after\nkeep");
    }
}

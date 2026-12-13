//! Optional, one-shot continuation from a task suggestion to a file review.
//! The UI can authorize this separately on the same snapshot. The model
//! never supplies an absolute path or an instruction to run a command.
use super::{Evidence, Snapshot, ID, MAX_PROMPT, WINDOW};
use crate::desktop::edit::{Edit, Review};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub(in crate::desktop) struct Pending {
    pub snapshot: Snapshot,
    pub rows: Evidence,
    draft: Option<Draft>,
}

struct Draft {
    scope: String,
    root: PathBuf,
    goal: String,
    output: String,
    plan: String,
}

impl Pending {
    pub fn new(
        snapshot: Snapshot,
        rows: Evidence,
        details: &mut Value,
        root: PathBuf,
        goal: &str,
        output: &str,
        plan: String,
    ) -> Self {
        let draft = snapshot.plan_edit.then(|| {
            let scope = format!("draft-{}", ID.fetch_add(1, Ordering::Relaxed));
            details["draftScope"] = json!(scope);
            Draft {
                scope,
                root,
                goal: goal.into(),
                output: output.into(),
                plan,
            }
        });
        Self {
            snapshot,
            rows,
            draft,
        }
    }

    pub fn accepts(&self, scope: &str) -> bool {
        self.snapshot.matches(scope) || self.draft.as_ref().is_some_and(|d| d.scope == scope)
    }

    pub fn run(
        &mut self,
        prompt: &str,
        scope: &str,
        mut send: impl FnMut(&str, &str, bool) -> Result<String, String>,
    ) -> Result<(Value, Option<Review>), String> {
        if !self.accepts(scope) {
            return Err("Review this snapshot again.".into());
        }
        let start = Instant::now();
        let mut result = self
            .snapshot
            .investigate(prompt, &mut self.rows, &mut send)?;
        let Some(draft) = self.draft.as_ref().filter(|d| d.scope == scope) else {
            return Ok((result, None));
        };
        let Some(file) = result["suggestedFile"].as_str() else {
            return Ok((result, None));
        };
        let update = format!("Drafting a change to {file}\n");
        let available = || {
            (start.elapsed() < WINDOW)
                .then_some(())
                .ok_or_else(|| "The task time limit was reached before drafting.".to_string())
        };
        let prepared = available()
            .and_then(|()| self.prepare(draft, file, &result))
            .and_then(|(target, request)| {
                available()?;
                result["activity"] = json!(format!(
                    "{}{update}",
                    result["activity"].as_str().unwrap_or_default()
                ));
                result["evidence"] = json!(request);
                let reply = send(&request, &update, true)?;
                target.review(&reply)
            });
        match prepared {
            Ok(review) => {
                let mut fields = review.fields();
                for key in ["activity", "evidence", "excerpts", "reply"] {
                    fields[key] = result[key].take();
                }
                Ok((fields, Some(review)))
            }
            Err(error) => {
                // Keep a useful investigation available even if the edit
                // failed. Never fabricate an empty change or retry silently.
                let suggestion = result["reply"].as_str().unwrap_or_default();
                result["reply"] = json!(format!(
                    "No diff prepared. {error}\n\nSuggestion only · {suggestion}"
                ));
                Ok((result, None))
            }
        }
    }

    fn prepare(&self, draft: &Draft, file: &str, result: &Value) -> Result<(Edit, String), String> {
        let changed = "The selected file or project changed. Review a new snapshot.";
        let (path, source) = self
            .snapshot
            .files
            .iter()
            .find(|(path, _)| path == file)
            .ok_or(changed)?;
        if draft.root.canonicalize().as_ref().ok() != Some(&draft.root)
            || !draft
                .root
                .metadata()
                .is_ok_and(|m| (m.dev(), m.ino()) == self.snapshot.project)
        {
            return Err(changed.into());
        }
        let references = self
            .rows
            .excerpts
            .iter()
            .filter(|row| row.recommended && row.path != *path)
            .map(|row| row.text.as_str())
            .collect::<String>();
        let edit = Edit::open(
            &draft.root,
            path,
            &draft.goal,
            &draft.output,
            result["focus"].as_str().ok_or(changed)?,
        )?
        .with_background(&references, result["change"].as_str().ok_or(changed)?)?;
        edit.for_snapshot(source, &draft.plan, MAX_PROMPT)
    }
}

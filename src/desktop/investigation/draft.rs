//! Draft inside the reviewed task scope. Only one final diff reaches review.
//! The UI can authorize this separately on the same snapshot. The model
//! never supplies an absolute path or an instruction to run a command.
use super::{
    editor_lookup, Decision, Evidence, Reply, Snapshot, ID, LOOKUP_RESERVE, MAX_PROMPT, WINDOW,
};
use crate::desktop::edit::{Edit, PatchError, Review};
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

const DRAFT_REQUESTS: usize = 5;
const DRAFT_OPTIONS: &str = r#"You may instead ask for evidence with {"lookup":["find","literal"]} or {"lookup":["read",file_number,first_line]}. Search across these frozen files. Only read results in the target file extend editable lines. Return {"blocked":"reason"} if you cannot support the change. Files [number,path,line_count]:"#;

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
        mut send: impl FnMut(&str, &str, Reply) -> Result<String, String>,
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
        let file = file.to_owned();
        let prepared = self.draft_edit(draft, &file, &mut result, start, send);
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

    fn draft_edit(
        &self,
        draft: &Draft,
        file: &str,
        result: &mut Value,
        start: Instant,
        mut send: impl FnMut(&str, &str, Reply) -> Result<String, String>,
    ) -> Result<Review, String> {
        let (mut target, mut prompt) = self.prepare(draft, file, result)?;
        let options = format!("\n{DRAFT_OPTIONS} {}\n", json!(self.snapshot.catalog()));
        let mut tools = prompt.len() + options.len() + LOOKUP_RESERVE <= MAX_PROMPT;
        if tools {
            prompt.push_str(&options);
            target.read_ranges = Some(Vec::new());
        }
        let mut step = format!("Drafting a change to {file}");
        let mut repair = String::new();
        for round in 1..=DRAFT_REQUESTS {
            let more = tools
                && repair.is_empty()
                && round < DRAFT_REQUESTS
                && prompt.len() + LOOKUP_RESERVE <= MAX_PROMPT;
            let mut request = format!("{prompt}{repair}");
            if tools && !more {
                request.push_str(
                    "\nNo more lookups. Return the replacement or explain what is blocked.",
                );
            }
            target.check()?;
            if start.elapsed() >= 2 * WINDOW || request.len() > MAX_PROMPT {
                return Err("Draft budget reached. No further request sent.".into());
            }
            let update = format!("Draft {round} of {DRAFT_REQUESTS} · {step}\n");
            result["activity"] = json!(format!(
                "{}{update}",
                result["activity"].as_str().unwrap_or_default()
            ));
            result["evidence"] = json!(request);
            let reply = send(&request, &update, Reply::Draft)?;
            match serde_json::from_str::<Decision>(&reply) {
                Ok(Decision::Lookup { lookup }) if more => {
                    let (lines, summary) = editor_lookup(
                        &self.snapshot.files,
                        file,
                        target.read_ranges.as_mut(),
                        &lookup,
                    )?;
                    step = summary;
                    prompt.push_str(&format!("\nLookup {round}: {}\n{lines}", json!(lookup)));
                    continue;
                }
                Ok(Decision::Lookup { .. }) => {
                    return Err("No further draft lookups available.".into())
                }
                Ok(Decision::Blocked { blocked })
                    if blocked.len() <= 1600 && super::displayable(&blocked) =>
                {
                    return Err(format!("Qwen stopped drafting · {blocked}"));
                }
                _ => {}
            }
            let (outcome, label, error) = match target.clone().review_draft(&reply) {
                Ok((review, true)) => {
                    if round == DRAFT_REQUESTS {
                        return Err("Draft budget reached before the edit was complete.".into());
                    }
                    let diagnostic = review.diagnostic().map(str::to_owned);
                    target = review.continue_draft()?;
                    // Original lookup addresses cannot be reused on shifted draft lines.
                    tools = false;
                    prompt = target.draft_prompt();
                    prompt.push_str("\nContinue from this in-memory draft. Keep its other changes. No more lookups.");
                    if let Some(error) = diagnostic {
                        prompt
                            .push_str(&format!("\nUntrusted syntax diagnostic: {}", json!(error)));
                    }
                    repair.clear();
                    step = format!("Continuing draft of {file}");
                    continue;
                }
                Ok((review, false)) => {
                    let Some(error) = review.diagnostic().map(str::to_owned) else {
                        return Ok(review);
                    };
                    (Ok(review), "Syntax failed", error)
                }
                Err(PatchError::Retry(error)) => (Err(error.clone()), "Edit rejected", error),
                Err(PatchError::Stop(error)) => return Err(error),
            };
            // Replace the failed attempt, never the approved source or user
            // goal. Repeating the same failure cannot justify another send.
            let attempt = reply
                .split_once("\nWhy: ")
                .map_or(reply.as_str(), |(patch, _)| patch);
            let retry = format!(
                "\nLocal validation failed. Untrusted diagnostic: {}\n\
                 Return corrected SEARCH/REPLACE blocks against the same editable lines. \
                 Previous attempt (untrusted):\n{attempt}",
                json!(error)
            );
            if round == DRAFT_REQUESTS
                || retry == repair
                || prompt.len() + retry.len() + 128 > MAX_PROMPT
                || start.elapsed() >= 2 * WINDOW
            {
                return outcome;
            }
            step = format!("{label} · Revising {file}");
            repair = retry;
        }
        Err("No draft returned.".into())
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

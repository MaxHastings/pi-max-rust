//! Draft inside the reviewed task scope. Related edits reach review together.
//! The UI can authorize this separately on the same snapshot. The model
//! never supplies an absolute path or an instruction to run a command.
use super::{
    editor_lookup, Decision, Evidence, Reply, Snapshot, ID, LOOKUP_BYTES, LOOKUP_RESERVE,
    MAX_PROMPT, WINDOW,
};
use crate::chat::stream::Failure;
use crate::desktop::edit::{Edit, PatchError, Review};
use crate::desktop::history::SavedTask;
use serde_json::{json, Value};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Instant;

pub(super) const DRAFT_REQUESTS: usize = 5;
const CREATE_RULE: &str = r#"
You may draft ONE new source beside a listed file in a subfolder (Rust only in src/ or tests/). Use the same extension. Choose an unused name with ASCII letters, digits and underscores before the extension. No paths. Use {"create":"complete source","destination":{"beside":file_number,"name":"stem.ext"}}. It counts toward the file limit. Include finish or revise using the new file number."#;
pub(super) const GROUPS: &str = "For independent lookups return up to four JSON objects, one per line. They share one result budget.";
const DRAFT_OPTIONS: &str = r#"You may instead ask for evidence with {"lookup":["find","literal"]} or {"lookup":["read",file_number,first_line]}. Only reads of the target extend editable lines. Return {"blocked":"reason"} if you cannot support the change. Files [number,path,line_count]:"#;

pub(in crate::desktop) struct Pending {
    pub snapshot: Snapshot,
    pub rows: Evidence,
    pub retry_interrupted: bool,
    pub previous: Option<std::collections::BTreeMap<String, String>>,
    pub rechecks: std::collections::BTreeSet<String>,
    pub(super) draft: Option<Draft>,
    pub(super) iterative: bool,
    pub(super) retrying_failure: bool,
    pub steering: Option<super::Steering>,
    pub(super) tests: Option<crate::desktop::check::TaskTests>,
    pub(super) initial: Option<String>,
    pub(super) staged: std::collections::BTreeMap<usize, super::agent::Change>,
}

pub(super) struct Draft {
    scope: String,
    // Only a fresh, unsent selection can be reopened. Its prefix ends
    // before the generated permission rule, independent of user text.
    selection_start: Option<usize>,
    pub(super) root: PathBuf,
    pub(super) goal: String,
    pub(super) new_source: Option<(String, Edit)>,
    pub(super) sibling_parents: std::collections::BTreeMap<usize, (u64, u64)>,
    pub(super) name_source: bool,
    pub(super) targets: Option<Vec<usize>>,
    pub(super) output: String,
    pub(super) plan: String,
}

#[derive(PartialEq)]
enum Selection {
    Inherited,
    Initial,
    Replace,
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
        let draft = (snapshot.purpose == super::Purpose::Task).then(|| {
            let scope = format!("draft-{}", ID.fetch_add(1, Ordering::Relaxed));
            details["draftScope"] = json!(scope);
            if snapshot.allow_related {
                details["allowRelated"] = json!("yes");
            }
            Draft {
                scope,
                selection_start: None,
                root,
                goal: goal.into(),
                new_source: None,
                sibling_parents: Default::default(),
                name_source: false,
                targets: None,
                output: output.into(),
                plan,
            }
        });
        Self {
            snapshot,
            rows,
            previous: None,
            rechecks: Default::default(),
            retry_interrupted: false,
            retrying_failure: false,
            steering: None,
            tests: None,
            initial: None,
            staged: Default::default(),
            iterative: details["iterative"] == "yes",
            draft,
        }
    }

    // Wording, existing paths and any edit limits. The caller must separately
    // select the turn and opt in before anything is saved to the profile.
    pub fn retry_task(&self) -> Option<(&str, SavedTask)> {
        if self.snapshot.files.is_empty() {
            // A new-file-only review has no existing input list to reopen.
            return None;
        }
        let draft = self.draft.as_ref()?;
        Some(self.task_paths(draft.goal.clone(), false))
    }

    // Only a validated recommendation gets a path list. This never
    // promotes discovery into a draft or carries the old excerpts.
    pub fn recommendation(&self, reply: &Value) -> Option<(&str, SavedTask)> {
        if self.snapshot.purpose != super::Purpose::Discovery {
            return None;
        }
        let change = reply["change"].as_str()?;
        Some(self.task_paths(change.to_owned(), true))
    }

    fn task_paths(&self, goal: String, suggested: bool) -> (&str, SavedTask) {
        (
            &self.snapshot.id,
            SavedTask {
                goal,
                suggested,
                paths: self
                    .snapshot
                    .files
                    .iter()
                    .map(|(name, _)| name.clone())
                    .collect(),
                targets: self.existing_targets(),
            },
        )
    }

    // A reserved new path is a separate, explicit choice on every attempt.
    pub fn existing_targets(&self) -> Option<Vec<usize>> {
        let targets = self.draft.as_ref()?.targets.as_ref()?;
        Some(
            targets
                .iter()
                .copied()
                .filter(|n| *n <= self.snapshot.files.len())
                .collect(),
        )
    }

    pub fn into_record(self) -> super::TaskRecord {
        let targets = self.existing_targets();
        let mut record = self.snapshot.into_record(self.rows);
        record.targets = targets;
        record.rechecks = self.rechecks;
        record
    }

    pub fn limit_retry(&mut self, details: &mut Value, targets: Vec<usize>) -> Result<(), String> {
        let invalid = "Keep the same editable files with Work iteratively, or start a new task.";
        let scope = details["draftScope"].as_str().ok_or(invalid)?;
        let mut prompt = details["prompt"].as_str().ok_or(invalid)?.to_owned();
        if targets.is_empty()
            && self
                .draft
                .as_ref()
                .is_none_or(|draft| draft.new_source.is_none())
        {
            return Err(
                "The original inputs were read-only. Select a new source file or start a new task."
                    .into(),
            );
        }
        let updated = self.limit_targets(&mut prompt, scope, targets, Selection::Inherited)?;
        for key in ["draftScope", "prompt", "targetNames", "canAdd"] {
            details[key] = updated[key].clone();
        }
        Ok(())
    }

    // Narrow the immutable preview in place. No source is read again. A
    // fresh grant ID invalidates the broader send, even for identical paths.
    pub fn restrict_draft(
        &mut self,
        prompt: &mut String,
        scope: &str,
        selection: &str,
        replace: bool,
    ) -> Result<Value, String> {
        let targets = serde_json::from_str(selection)
            .map_err(|_| "Choose draft targets from the current task.")?;
        let mode = if replace {
            Selection::Replace
        } else {
            Selection::Initial
        };
        self.limit_targets(prompt, scope, targets, mode)
    }

    fn limit_targets(
        &mut self,
        prompt: &mut String,
        scope: &str,
        mut targets: Vec<usize>,
        mode: Selection,
    ) -> Result<Value, String> {
        let invalid = "Choose draft targets from the current task.";
        if !self.iterative || !self.accepts_draft(scope) {
            return Err(invalid.into());
        }
        let draft = self.draft.as_mut().ok_or(invalid)?;
        if draft.targets.is_some() != (mode == Selection::Replace)
            || targets.windows(2).any(|w| w[0] >= w[1])
            || targets
                .iter()
                .any(|n| *n == 0 || *n > self.snapshot.files.len())
        {
            return Err(invalid.into());
        }
        let start = match mode {
            Selection::Replace => draft
                .selection_start
                .filter(|&n| prompt.is_char_boundary(n))
                .ok_or(invalid)?,
            _ => prompt.len(),
        };
        let chosen = json!(targets).to_string();
        let mut names: Vec<&str> = targets
            .iter()
            .map(|i| self.snapshot.files[*i - 1].0.as_str())
            .collect();
        if let Some((file, _)) = &draft.new_source {
            targets.push(self.snapshot.files.len() + 1);
            names.push(file);
        }
        if targets.is_empty() || self.staged.keys().any(|i| !targets.contains(i)) {
            return Err(
                "Select at least one target and include all drafts being continued.".into(),
            );
        }
        let rule = format!("\nEdit permission: ONLY file numbers {} may change. Other files are read-only context. If the task needs another file, report a blocker.", json!(targets));
        if start + rule.len() + LOOKUP_RESERVE > super::TASK_BYTES {
            return Err("Shorten the request or choose fewer files.".into());
        }
        prompt.truncate(start);
        prompt.push_str(&rule);
        if let Some(initial) = &mut self.initial {
            initial.push_str(&rule);
        }
        draft.targets = Some(targets);
        draft.scope = format!("draft-{}", ID.fetch_add(1, Ordering::Relaxed));
        let mut result = json!({"draftScope":draft.scope,"prompt":prompt,"targetNames":names.join("\n"),"canAdd":"no"});
        if mode != Selection::Inherited && self.staged.is_empty() && self.initial.is_none() {
            draft.selection_start = Some(start);
            result["targetNumbers"] = json!(chosen);
        }
        Ok(result)
    }

    pub fn accepts(&self, scope: &str) -> bool {
        (!self.iterative && self.snapshot.matches(scope)) || self.accepts_draft(scope)
    }

    pub fn offer_source_name(&mut self, details: &mut Value) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        if !self.iterative
            || !self.snapshot.draft_set
            || !self.snapshot.allow_related
            || self.initial.is_some()
            || draft.targets.is_some()
            || draft.new_source.is_some()
        {
            return;
        }
        for (index, (source, _)) in self.snapshot.files.iter().enumerate() {
            if let Some(pin) = Edit::sibling_parent(&draft.root, source) {
                draft.sibling_parents.insert(index + 1, pin);
            }
        }
        if !draft.sibling_parents.is_empty() {
            let extensions: std::collections::BTreeSet<_> = draft
                .sibling_parents
                .keys()
                .filter_map(|n| {
                    self.snapshot.files[n - 1]
                        .0
                        .rsplit_once('.')
                        .map(|(_, ext)| ext)
                })
                .collect();
            details["creationTypes"] = json!(extensions.into_iter().collect::<Vec<_>>().join(", "));
            details["creationRule"] = json!(CREATE_RULE);
            details["creationScope"] = json!(draft.scope);
        }
    }

    pub fn approve_source_name(&mut self, scope: &str, prompt: &mut String) -> Result<(), String> {
        let invalid = "Review the new file permission again.";
        let draft = self.draft.as_mut().ok_or(invalid)?;
        if draft.scope != scope
            || draft.sibling_parents.is_empty()
            || draft.name_source
            || draft.targets.is_some()
            || draft.new_source.is_some()
            || self.initial.is_some()
        {
            return Err(invalid.into());
        }
        draft.name_source = true;
        prompt.push_str(CREATE_RULE);
        Ok(())
    }

    pub fn preview_tests(
        &mut self,
        home: &std::path::Path,
        scope: &str,
        checks: &str,
    ) -> Result<Value, String> {
        self.tests = None;
        let draft = self
            .draft
            .as_ref()
            .filter(|d| self.iterative && d.scope == scope)
            .ok_or("Review an iterative task first.")?;
        let id = format!("tests-{}", ID.fetch_add(1, Ordering::Relaxed));
        let execute = checks.ends_with("+run");
        let checks = checks.strip_suffix("+run").unwrap_or(checks);
        let cargo = matches!(checks, "cargo" | "both");
        let swift = matches!(checks, "swift" | "both");
        let files = &self.snapshot.files;
        let sources: Vec<_> = files
            .iter()
            .filter(|(path, _)| swift && path.ends_with(".swift"))
            .map(|(path, _)| path.clone())
            .collect();
        if (swift && sources.is_empty())
            || (cargo && !files.iter().any(|(path, _)| path.ends_with(".rs")))
        {
            return Err("Choose checks for the listed languages.".into());
        }
        let (tests, details) = crate::desktop::check::TaskTests::preview(
            &draft.root,
            home,
            scope,
            &id,
            cargo,
            sources,
            execute,
        )?;
        self.tests = Some(tests);
        Ok(details)
    }

    pub fn choose_tests(
        &mut self,
        id: &str,
        scope: &str,
        prompt: &mut String,
    ) -> Result<(), String> {
        if id.is_empty() {
            self.tests = None;
            return Ok(());
        }
        if !self.iterative || !self.accepts_draft(scope) {
            return Err("Review the task again.".into());
        }
        self.tests
            .as_mut()
            .ok_or("Preview project tests first.")?
            .approve(id, scope, prompt, self.initial.as_mut())?;
        if prompt.len() + LOOKUP_RESERVE > super::TASK_BYTES {
            return Err("Shorten the task before testing.".into());
        }
        Ok(())
    }

    pub fn enable_steering(&mut self, scope: &str) -> Option<super::Steering> {
        if self.iterative && self.accepts_draft(scope) {
            self.steering = Some(super::Steering::new(scope));
        }
        self.steering.clone()
    }

    pub fn accepts_draft(&self, scope: &str) -> bool {
        self.draft.as_ref().is_some_and(|d| d.scope == scope)
    }

    pub(super) fn prepare_review(&mut self, review: &mut Review) {
        review.unchanged = self
            .previous
            .as_ref()
            .is_some_and(|hashes| *hashes == review.proposed_hashes());
        review.prior_failures = std::mem::take(&mut self.rechecks);
    }

    pub fn run(
        &mut self,
        prompt: &str,
        scope: &str,
        mut send: impl FnMut(&str, &str, Reply) -> Result<String, Failure>,
    ) -> Result<(Value, Option<Review>), String> {
        if !self.accepts(scope) {
            return Err("Review this snapshot again.".into());
        }
        if self.iterative {
            return self.work(prompt, send);
        }
        let start = Instant::now();
        let mut retry_interrupted = std::mem::take(&mut self.retry_interrupted);
        let mut result =
            self.snapshot
                .investigate(&mut retry_interrupted, prompt, &mut self.rows, &mut send)?;
        let related = result
            .as_object_mut()
            .unwrap()
            .remove("related")
            .unwrap_or(Value::Null);
        let Some(draft) = self.draft.as_ref().filter(|d| d.scope == scope) else {
            if !related.is_null() {
                result.as_object_mut().unwrap().remove("suggestedFile");
            }
            return Ok((result, None));
        };
        let Some(file) = result["suggestedFile"].as_str() else {
            return Ok((result, None));
        };
        let file = file.to_owned();
        let prepared = (|| {
            let (target, prompt) = self.prepare(draft, &file, &result, "")?;
            let review = draft_edit(
                target,
                prompt,
                DraftScope::Task(&self.snapshot, &file, &mut retry_interrupted),
                &mut result,
                start,
                &mut send,
            )?;
            let Some(other) = related["suggestedFile"].as_str() else {
                return Ok(review);
            };
            let first = review.fields();
            let context = format!(
                "\nCoordinated draft for {} (untrusted diff, already staged in memory):\n{}",
                json!(file),
                first["diff"].as_str().unwrap_or_default()
            );
            let (target, prompt) = self.prepare(draft, other, &related, &context)?;
            let second = draft_edit(
                target,
                prompt,
                DraftScope::Task(&self.snapshot, other, &mut retry_interrupted),
                &mut result,
                start,
                send,
            )?;
            review.with_related(second)
        })();
        match prepared {
            Ok(mut review) => {
                // A suggestion without a usable draft leaves the reminder
                // with this task for the next explicitly scoped retry.
                self.prepare_review(&mut review);
                let mut fields = review.fields();
                for key in ["activity", "evidence", "excerpts", "reply"] {
                    fields[key] = result[key].take();
                }
                Ok((fields, Some(review)))
            }
            Err(error) => {
                // Keep a useful investigation available even if the edit
                // failed. Never fabricate an empty change or retry silently.
                if !related.is_null() {
                    // Never offer a single-file fallback for half a coordinated edit.
                    result.as_object_mut().unwrap().remove("suggestedFile");
                }
                let suggestion = result["reply"].as_str().unwrap_or_default();
                result["reply"] = json!(format!(
                    "No diff prepared. {error}\n\nSuggestion only · {suggestion}"
                ));
                Ok((result, None))
            }
        }
    }

    fn prepare(
        &self,
        draft: &Draft,
        file: &str,
        result: &Value,
        companion: &str,
    ) -> Result<(Edit, String), String> {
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
        let (mut edit, mut prompt) = edit.for_snapshot(source, &draft.plan, MAX_PROMPT)?;
        if self.snapshot.files.len() > 1 {
            edit.task_files = Some(self.snapshot.id.clone());
        }
        if prompt.len() + companion.len() > MAX_PROMPT {
            return Err("The related diff is too large for a coordinated draft.".into());
        }
        let options = format!(
            "\n{GROUPS} {DRAFT_OPTIONS} {}\n",
            self.snapshot.catalog(
                &[],
                MAX_PROMPT.saturating_sub(
                    prompt.len()
                        + companion.len()
                        + LOOKUP_RESERVE
                        + GROUPS.len()
                        + DRAFT_OPTIONS.len()
                        + 4
                )
            )
        );
        let overhead = companion.len() + options.len() + LOOKUP_RESERVE;
        if prompt.len() + overhead <= MAX_PROMPT {
            // Keep room for another lookup. Mirror only completed, direct reads of
            // this target in the editable text, never a search hit or a clipped row.
            let reads = self.rows.excerpts[..self.rows.completed]
                .iter()
                .rev()
                .filter(|row| row.direct_read && row.path == file)
                .map(|row| row.first..=row.last);
            edit.include_draft_reads(reads, &mut prompt, MAX_PROMPT - overhead);
            prompt.push_str(companion);
            prompt.push_str(&options);
        } else {
            prompt.push_str(companion);
        }
        Ok((edit, prompt))
    }
}

pub(in crate::desktop) fn correction_scope(prompt: &str) -> Option<String> {
    // Reserve room for a short diagnostic in the same byte budget.
    (prompt.len() + 256 <= MAX_PROMPT)
        .then(|| format!("correct-{}", ID.fetch_add(1, Ordering::Relaxed)))
}

// Looking up original source during a correction never extends the
// editable lines of the current proposal, even on a matching path.
pub(in crate::desktop) enum DraftScope<'a> {
    Task(&'a Snapshot, &'a str, &'a mut bool),
    Correction(Option<&'a Snapshot>),
}

const NO_MORE: &str = "\nNo more lookups. Return the replacement or explain what is blocked.";

// Parse the complete response before using any member. Keep the strict
// decision decoder so a duplicate key cannot silently select a lookup.
fn draft_lookups(reply: &str) -> Result<Vec<Vec<Value>>, String> {
    const INVALID: &str = "Expected only independent lookup objects. No results sent.";
    let mut stream = serde_json::Deserializer::from_str(reply).into_iter::<Decision>();
    let mut actions = Vec::new();
    while !reply[stream.byte_offset()..].trim().is_empty() {
        if actions.len() == 4 {
            return Err("At most four draft lookups fit in a group. No results sent.".into());
        }
        if !reply[stream.byte_offset()..].trim_start().starts_with('{') {
            return Err(INVALID.into());
        }
        match stream.next() {
            Some(Ok(Decision::Lookup { lookup })) => actions.push(lookup),
            Some(Ok(Decision::Blocked { blocked }))
                if actions.is_empty() && blocked.len() <= 1600 && super::displayable(&blocked) =>
            {
                return Err(format!("Qwen stopped drafting · {blocked}"));
            }
            _ => return Err(INVALID.into()),
        }
    }
    Ok(actions)
}

pub(in crate::desktop) fn draft_edit(
    mut target: Edit,
    mut prompt: String,
    scope: DraftScope<'_>,
    result: &mut Value,
    start: Instant,
    mut send: impl FnMut(&str, &str, Reply) -> Result<String, Failure>,
) -> Result<Review, String> {
    let task = matches!(scope, DraftScope::Task(..));
    let (limit, window, budget, label, file, snapshot, mut retry) = match scope {
        DraftScope::Task(files, file, retry) => (
            DRAFT_REQUESTS,
            2 * WINDOW,
            MAX_PROMPT,
            "Draft",
            file,
            target.read_ranges.is_some().then_some(files),
            Some(retry),
        ),
        DraftScope::Correction(None) => (
            3,
            WINDOW,
            MAX_PROMPT,
            "Correction",
            "the proposal",
            None,
            None,
        ),
        DraftScope::Correction(Some(files)) => (
            DRAFT_REQUESTS,
            WINDOW,
            super::INVESTIGATION_BYTES,
            "Correction",
            "the proposal",
            Some(files),
            None,
        ),
    };
    let mut sources = snapshot.map(|s| s.files.as_slice());
    let mut step = format!("Drafting a change to {file}");
    let mut repair = String::new();
    let mut staged = None;
    for round in 1..=limit {
        let more = sources.is_some()
            && repair.is_empty()
            && round < limit
            && prompt.len() + LOOKUP_RESERVE <= budget;
        let mut request = format!("{prompt}{repair}");
        if sources.is_some() && !more {
            request.push_str(NO_MORE);
        }
        target.check()?;
        if start.elapsed() >= window || request.len() > budget {
            return Err("Draft budget reached. No further request sent.".into());
        }
        let update = format!("{label} {round} of {limit} · {step}\n");
        result["activity"] = json!(format!(
            "{}{update}",
            result["activity"].as_str().unwrap_or_default()
        ));
        result["evidence"] = json!(request);
        let reply = match send(&request, &update, Reply::Draft) {
            Ok(reply) => reply,
            Err(Failure::Interrupted(_))
                if round < limit
                    && (!more || round + 1 < limit)
                    && retry.take().is_some_and(std::mem::take) =>
            {
                step = format!("Retry interrupted draft {round} · {file}");
                continue;
            }
            Err(Failure::OutputLimit) => {
                let reason = Failure::OutputLimit.to_string();
                let hint = "\nThe previous reply reached the output limit and was discarded. Return a compact edit with only the necessary blocks.";
                if !repair.is_empty() || round == limit || prompt.len() + hint.len() + 128 > budget
                {
                    return Err(reason);
                }
                repair.push_str(hint);
                step = format!("Output limit · Retrying {file}");
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        if reply.trim() == "DONE" {
            target.check()?;
            return staged.ok_or_else(|| "No staged edit to finish.".into());
        }
        if reply.trim_start().starts_with('{') {
            let lookups = draft_lookups(&reply).inspect_err(|_| {
                result["unusedReply"] = json!(reply);
            })?;
            if !more {
                return Err("No further draft lookups available.".into());
            }
            let files = sources.ok_or("No lookup grant.")?;
            // Assemble a single request in memory. Nothing is sent and no
            // editable lines survive if any member or the combined request fails.
            let mut ranges = Vec::new();
            let mut summaries = Vec::new();
            let mut remaining = LOOKUP_BYTES;
            for (index, lookup) in lookups.iter().enumerate() {
                let share = remaining / (lookups.len() - index);
                let (lines, summary) =
                    editor_lookup(files, file, task.then_some(&mut ranges), lookup, share)?;
                remaining = remaining.saturating_sub(lines.len());
                summaries.push(summary);
                prompt.push_str(&format!("\nLookup {round}: {}\n{lines}", json!(lookup)));
            }
            if prompt.len() + NO_MORE.len() > budget {
                return Err("Draft lookups exceed the request limit. No results sent.".into());
            }
            if let Some(allowed) = &mut target.read_ranges {
                allowed.extend(ranges);
            }
            step = summaries.join("\n");
            continue;
        }
        let (outcome, label, error) = match target.clone().review_draft(&reply) {
            Ok((review, true)) => {
                if !task {
                    return Err("The correction was incomplete. Review a fresh request.".into());
                }
                if round == limit {
                    return Err("Draft budget reached before the edit was complete.".into());
                }
                let diagnostic = review.diagnostic().map(str::to_owned);
                target = review.continue_draft()?;
                staged = Some(review);
                // Original lookup addresses cannot be reused on shifted draft lines.
                sources = None;
                prompt = target.draft_prompt();
                prompt.push_str("\nThis is the updated in-memory draft. Return DONE alone if complete, or edit it further. No more lookups.");
                if let Some(error) = diagnostic {
                    prompt.push_str(&format!("\nUntrusted syntax diagnostic: {}", json!(error)));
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
            Err(PatchError::Format(error)) => {
                // No malformed text is reused. A model refusal or unsupported
                // lookup must never be turned into a request for another edit.
                if !reply.lines().any(|line| line == "<<<<<<< SEARCH")
                    || !repair.is_empty()
                    || round == limit
                {
                    // A refusal or explanation can still be useful to the
                    // engineer. Never feed it back or interpret it as an edit.
                    if !reply.trim().is_empty() {
                        result["unusedReply"] = json!(reply);
                    }
                    return Err(error.into());
                }
                repair = format!("\nLocal validation failed. {error}");
                if prompt.len() + repair.len() + 128 > budget {
                    return Err(error.into());
                }
                step = format!("Incomplete blocks · Retrying {file}");
                continue;
            }
            Err(PatchError::Stop(error)) => return Err(error),
        };
        // Replace the failed attempt, never the approved source or user
        // goal. Repeating the same failure cannot justify another send.
        let attempt = reply
            .split_once("\nWhy: ")
            .map_or(reply.as_str(), |(patch, _)| patch);
        let mut retry = format!(
            "\nLocal validation failed. Untrusted diagnostic: {}\n\
                 Return corrected SEARCH/REPLACE blocks against the same editable lines.",
            json!(error)
        );
        let previous = format!("\nPrevious attempt (untrusted):\n{attempt}");
        if prompt.len() + retry.len() + previous.len() + 128 <= budget {
            retry.push_str(&previous);
        }
        if round == limit
            || retry == repair
            || prompt.len() + retry.len() + 128 > budget
            || start.elapsed() >= window
        {
            return outcome;
        }
        step = format!("{label} · Revising {file}");
        repair = retry;
    }
    Err("No draft returned.".into())
}

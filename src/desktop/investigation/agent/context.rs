//! Bounded, versioned evidence for the next model request. A lookup can
//! expire before delivery. Only retained direct reads describe edit ranges.
//! The task owns file identity checks, edit decisions and execution grants.
use super::super::{Evidence, Excerpt, LookupResult, Snapshot};
use super::{Work, GROUP_SIZE, LIMIT, RESULT, TURNS};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Context {
    lookups: VecDeque<Lookup>,
    notes: VecDeque<String>,
    empty_rounds: usize,
}

impl Context {
    pub(super) fn reads(&self) -> impl Iterator<Item = &Excerpt> {
        self.lookups
            .iter()
            .flat_map(|l| &l.rows.excerpts)
            .filter(|row| row.direct_read)
    }

    pub(super) fn invalidate(&mut self, file: usize) {
        self.lookups.retain(|result| {
            !result.search && !result.rows.excerpts.iter().any(|row| row.file == file)
        });
    }

    pub(super) fn note(&mut self, text: String) {
        if self.notes.len() == 3 {
            self.notes.pop_front();
        }
        self.notes.push_back(text);
    }

    pub(super) fn end_lookup_sequence(&mut self) {
        self.empty_rounds = 0;
    }
}

struct Lookup {
    text: String,
    rows: Evidence,
    search: bool,
    sent: bool,
}

impl Lookup {
    fn label(row: &Excerpt, version: usize) -> String {
        format!(
            "Read file {} version {version}, lines {}–{}",
            row.file, row.first, row.last
        )
    }

    // Whole reads are handled by covers. Keep just the non-overlapping
    // end of an older read, at its original eviction priority. Rebuild it
    // from the same in-memory version so text and editable rows agree.
    fn trim_overlap(
        &mut self,
        new: &Excerpt,
        files: &[(String, String)],
        version: usize,
    ) -> Result<(), String> {
        let [old] = self.rows.excerpts.as_slice() else {
            return Ok(());
        };
        if !old.direct_read || old.file != new.file || old.last < new.first || new.last < old.first
        {
            return Ok(());
        }
        let (first, last) = if old.first < new.first {
            (old.first, new.first - 1)
        } else {
            (new.last + 1, old.last)
        };
        let action = [json!("read"), json!(old.file), json!(first), json!(last)];
        let mut rows = Evidence::default();
        let (text, _) = Snapshot::lookup_with_limit(files, &action, &mut rows, self.text.len())?;
        let row = rows.excerpts.first().ok_or("Missing retained read.")?;
        self.text = format!("\n{} (untrusted):\n{text}", Self::label(row, version));
        self.rows = rows;
        Ok(())
    }

    // A search or a partial overlap cannot replace a contiguous read.
    // All reads of a file expire together whenever its version changes.
    fn covers(&self, other: &Self) -> bool {
        if self.text == other.text {
            return true;
        }
        match (
            self.rows.excerpts.as_slice(),
            other.rows.excerpts.as_slice(),
        ) {
            ([old], [new]) => {
                old.direct_read
                    && new.direct_read
                    && old.file == new.file
                    && old.first <= new.first
                    && old.last >= new.last
            }
            _ => false,
        }
    }
}

impl Work<'_> {
    // Keep a current diff for each staged file even when earlier reads expire.
    // Drop complete lookup results only, including their edit permissions.
    pub(super) fn prompt(
        &mut self,
        initial: &str,
        turn: usize,
        status: &str,
        failed_start: bool,
        time_left: Duration,
        earlier: &[Excerpt],
    ) -> Result<String, String> {
        if turn == 1 {
            return Ok(initial.to_owned());
        }
        let mut prompt = format!("{initial}\nCurrent drafts (untrusted):\n");
        self.append_drafts(&mut prompt);
        let next = if turn == TURNS {
            "Include finish in the final edit, submit existing drafts or report a blocker now."
        } else if self.context.empty_rounds >= 2 {
            "Consecutive rounds returned no new source lines. Reconsider the approach. Use current evidence, try a different route or report a concrete blocker."
        } else if failed_start {
            "Still on the starting drafts with an unsuccessful check. Compare a concrete reported failure with those lines. Stage a supported fix or report a blocker."
        } else if self.changes.is_empty() {
            "No change staged yet. Use the reads above to edit a small part now if supported. Only look up specific missing facts. Omit finish while more work remains."
        } else if self.snapshot.allow_related && self.changes.len() == 1 {
            "Trace the requested outcome through the code that uses this change. Check for missing implementation and tests. Continue if needed before submitting."
        } else {
            "Inspect the staged changes above. Continue with any missing changes or submit with finish if complete."
        };
        let seconds = time_left.as_secs();
        let suffix = format!("\nTask reminder (follow any later engineer guidance): {}\n{status}\nTurn {turn}/{TURNS}. About {seconds}s remain for new requests and any approved checks. {next} Return one JSON action.", json!(self.draft.goal));
        while prompt.len()
            + suffix.len()
            + self
                .context
                .lookups
                .iter()
                .map(|s| s.text.len())
                .sum::<usize>()
            > LIMIT
        {
            // A broad search should not push editable code out of view
            // while older search results are still taking up space.
            // Leave the newest group alone, even for a repeated search.
            let older = self.context.lookups.len().saturating_sub(GROUP_SIZE);
            let expired = self
                .context
                .lookups
                .iter()
                .take(older)
                .position(|lookup| lookup.search && lookup.sent)
                .unwrap_or(0);
            self.context
                .lookups
                .remove(expired)
                .ok_or("Task context limit reached.")?;
        }
        // Spare space only. A reminder must never displace a current read
        // or grant edit authority after that read expires.
        let spare = LIMIT
            - prompt.len()
            - suffix.len()
            - self
                .context
                .lookups
                .iter()
                .map(|s| s.text.len())
                .sum::<usize>();
        let mut reminders = String::new();
        for note in self.context.notes.iter().rev() {
            let line = format!(
                "Earlier model note (untrusted, may be outdated): {}\n",
                json!(note)
            );
            if reminders.len() + line.len() > spare {
                break;
            }
            reminders.insert_str(0, &line);
        }
        // Only locations actually sent in this task. A path or range in
        // this index cannot authorize an edit or bring back old text.
        let mut locations = Vec::new();
        for row in earlier.iter().rev() {
            if !row.direct_read || self.version(row.file) != 0 {
                continue;
            }
            let range = [row.file, row.first, row.last];
            if locations.contains(&range)
                || self.context.reads().any(|current| {
                    current.file == row.file
                        && current.first <= row.last
                        && row.first <= current.last
                })
            {
                continue;
            }
            locations.push(range);
            if locations.len() == 12 {
                break;
            }
        }
        if !locations.is_empty() {
            let line = format!("Earlier reads now out of context [file,first,last]: {}. Locations only. Read specific lines again if still needed.\n", json!(locations));
            if line.len() + reminders.len() <= spare {
                reminders.push_str(&line);
            }
        }
        for lookup in &self.context.lookups {
            prompt.push_str(&lookup.text);
        }
        prompt.push_str(&reminders);
        // Put the edit coordinates next to the next decision, after any
        // evictions. Never take space from evidence to fit this index.
        let index = self.edit_index();
        if reminders.len() + index.len() <= spare {
            prompt.push_str(&index);
        }
        prompt.push_str(&suffix);
        Ok(prompt)
    }

    fn edit_index(&self) -> String {
        let mut reads = BTreeMap::<usize, Vec<(usize, usize)>>::new();
        for row in self.context.reads() {
            if self.target_rejection(row.file).is_none() {
                reads
                    .entry(row.file)
                    .or_default()
                    .push((row.first, row.last));
            }
        }
        if reads.is_empty() {
            return String::new();
        }
        let mut index = String::from("\nCurrent edit options (inclusive lines):\n");
        for (file, mut ranges) in reads {
            ranges.sort_unstable();
            index.push_str(&format!(
                "edit {file}, version {}, ranges {}\n",
                self.version(file),
                json!(ranges)
            ));
        }
        index
    }

    pub(super) fn append_drafts(&self, prompt: &mut String) {
        for (file, version) in &self.restored {
            prompt.push_str(&format!(
                "File {file} version {version} matches the original. No staged edit.\n"
            ));
        }
        for (file, change) in &self.changes {
            if *file > self.snapshot.files.len() {
                prompt.push_str(&format!(
                    "New source {}. No additional creation.\n",
                    json!(self.files[file - 1].0)
                ));
            }
            let diff = change.review.staged_diff();
            // Leave room for fresh reads when several files have changed.
            let budget = (RESULT * 2) / self.changes.len();
            let body = if diff.len() <= budget.min(RESULT) {
                diff
            } else {
                "Large diff omitted. Read the changed file."
            };
            prompt.push_str(&format!(
                "File {file} version {} · {} lines\n{body}\n",
                change.version,
                self.files[file - 1].1.lines().count()
            ));
            if let Some(syntax) = change.review.parser_status() {
                prompt.push_str(&format!("Local parser only: {}\n", json!(syntax)));
            }
        }
    }

    pub(super) fn lookups(&mut self, actions: &[Vec<Value>]) -> Result<String, String> {
        // One long range and four short ranges share the same ceiling.
        // A group of searches alone uses just one page.
        let budget = if actions.iter().any(|a| a[0] == "read") {
            RESULT * GROUP_SIZE
        } else {
            RESULT
        };
        let results = Snapshot::lookup_group(&self.files, actions, budget)?;
        let mut summaries = Vec::new();
        let mut new_lines = false;
        for (action, result) in actions.iter().zip(results) {
            let LookupResult {
                text,
                summary,
                rows,
            } = result;
            let label = if let Some(row) = rows.excerpts.first().filter(|e| e.direct_read) {
                Lookup::label(row, self.version(row.file))
            } else {
                format!("Lookup {}", json!(action))
            };
            let text = format!("\n{label} (untrusted):\n{text}");
            let incoming = Lookup {
                text,
                rows,
                search: action[0] == "find",
                sent: false,
            };
            if let Some(index) = self
                .context
                .lookups
                .iter()
                .position(|old| old.covers(&incoming))
            {
                let repeated = self.context.lookups.remove(index).expect("existing lookup");
                self.context.lookups.push_back(repeated);
                summaries.push(format!("{summary} · Already in context · 0 new lines"));
            } else {
                new_lines |= !incoming.rows.excerpts.is_empty();
                self.context.lookups.retain(|old| !incoming.covers(old));
                if let Some(row) = incoming.rows.excerpts.first().filter(|row| row.direct_read) {
                    let version = self.version(row.file);
                    for old in &mut self.context.lookups {
                        old.trim_overlap(row, &self.files, version)?;
                    }
                }
                self.context.lookups.push_back(incoming);
                summaries.push(summary);
            }
        }
        self.context.empty_rounds = if new_lines {
            0
        } else {
            self.context.empty_rounds + 1
        };
        Ok(summaries.join("\n"))
    }

    // A whole lookup can expire before it fits in a request. Only record
    // original lines that reached a completed request, once per lookup.
    pub(super) fn remember(&mut self, original: &mut Evidence) {
        for lookup in self
            .context
            .lookups
            .iter_mut()
            .filter(|lookup| !lookup.sent)
        {
            original.excerpts.extend(
                lookup
                    .rows
                    .excerpts
                    .iter()
                    .filter(|row| !self.changes.contains_key(&row.file))
                    .cloned(),
            );
            lookup.sent = true;
        }
        original.completed = original.excerpts.len();
    }
}

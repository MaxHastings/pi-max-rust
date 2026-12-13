//! Build proposals: read the saved direction, inspect the root, ask a supplied
//! completion once, and parse the reply into an editable draft.
//!
//! The reply parsing follows the read-only reference
//! `apps/desktop/contracts/suggestion-turn.ts` (`suggestedTask`). Only an
//! explicit `start_task` consuming a draft produces an immutable
//! [`ApprovedTask`]; free-form questions and explanations never offer direct
//! approval.
//!
//! Nothing here reads file contents, writes files, opens a network connection,
//! spawns a process or renders UI. The only inputs are the saved direction and
//! the sorted entry names from [`crate::inspect_project`], and the only output
//! is a parsed reply.

use std::ffi::OsString;
use std::fmt;
use std::io;
use std::path::Path;

use crate::{GoalError, ProjectGoal};

/// Largest accepted approved-task length, in UTF-16 code units, matching
/// `MAX_TASK_DRAFT_LENGTH` in `apps/desktop/contracts/code-suggestion.ts`.
pub const MAX_TASK_DRAFT_LENGTH: usize = 16_000;

const TASK_LINE_RE: &str = "Task:";

/// Failure modes for a build turn and for approving a draft.
#[derive(Debug)]
pub enum ProposalError {
    /// Reading the direction or listing the root failed.
    Io(io::Error),
    /// The saved direction file could not be understood.
    Goal(GoalError),
    /// The supplied completion failed; nothing was parsed.
    Completion(String),
    /// The draft text is empty after trimming.
    BlankTask,
    /// The draft text exceeds [`MAX_TASK_DRAFT_LENGTH`] UTF-16 code units.
    TaskTooLong {
        /// Length of the rejected text in UTF-16 code units.
        length: usize,
    },
}

impl fmt::Display for ProposalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProposalError::Io(err) => write!(f, "{err}"),
            ProposalError::Goal(err) => write!(f, "{err}"),
            ProposalError::Completion(message) => {
                write!(f, "The completion failed: {message}")
            }
            ProposalError::BlankTask => write!(f, "An approved task cannot be empty."),
            ProposalError::TaskTooLong { length } => write!(
                f,
                "An approved task cannot exceed {MAX_TASK_DRAFT_LENGTH} characters (got {length})."
            ),
        }
    }
}

impl std::error::Error for ProposalError {}

impl From<io::Error> for ProposalError {
    fn from(err: io::Error) -> Self {
        ProposalError::Io(err)
    }
}

impl From<GoalError> for ProposalError {
    fn from(err: GoalError) -> Self {
        ProposalError::Goal(err)
    }
}

/// Trim with JavaScript `\s` rules, matching `String.prototype.trim`.
fn js_trim(text: &str) -> &str {
    text.trim_matches(crate::is_js_whitespace)
}

/// Trim the end with JavaScript `\s` rules, matching `String.prototype.trimEnd`.
fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(crate::is_js_whitespace)
}

/// UTF-16 code unit count, matching JavaScript `String.prototype.length`.
fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Escape prompt text the way the reference `escapePromptText` does, plus
/// neutralize the line breaks that would otherwise end a data line early.
fn escape_prompt_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// The read-only Build prompt: the direction and the sorted entry names, both
/// supplied as escaped data inside their own blocks.
pub fn build_prompt(goal: &ProjectGoal, entries: &[OsString]) -> String {
    let mut names = Vec::with_capacity(entries.len());
    for name in entries {
        names.push(escape_prompt_text(&name.to_string_lossy()));
    }
    format!(
        concat!(
            "Propose one small, observable missing step for this project. ",
            "Read-only turn: do not change files, run commands or print tool calls.\n\n",
            "Identify the intended workflow from the direction and the entry names below. ",
            "Nothing else has been supplied, so do not claim to know what any file contains and ",
            "do not invent a different interface.\n\n",
            "If the direction and the entry names do not establish the intended workflow, or ",
            "missing context would change the choice, ask one focused question instead of ",
            "proposing a task.\n\n",
            concat!(
                "Explain why in one sentence. If you have a concrete next step, finish with a ",
                "separate plain line starting with \"Task: \" followed by one short instruction ",
                "including how to check it. Omit the task line if you need clarification or have ",
                "no recommendation.\n\n"
            ),
            "Project direction (context only):\n<project_direction>\n{}\n</project_direction>\n\n",
            "Project entries at the root (names only, sorted):\n<project_entries>\n{}\n</project_entries>",
        ),
        escape_prompt_text(&goal.text),
        names.join("\n"),
    )
}

/// Runs one turn of the build flow.
///
/// Reads the saved direction from `profile` for the project rooted at `root`,
/// lists the root's entries, then calls `complete` exactly once with the
/// read-only prompt built by [`build_prompt`]. Any failure from reading, listing
/// or the completion is returned unchanged and nothing is parsed.
pub fn build<F>(profile: &Path, root: &Path, complete: F) -> Result<Proposal, ProposalError>
where
    F: FnOnce(&str) -> Result<String, ProposalError>,
{
    let goal = crate::read_project_goal(profile, root).map_err(|err| match err {
        // A direction read that fails on the filesystem is an IO failure.
        GoalError::Io(err) => ProposalError::Io(err),
        other => ProposalError::Goal(other),
    })?;
    let entries = crate::inspect_project(root)?;
    let reply = complete(&build_prompt(&goal, &entries))?;
    Ok(parse_reply(&reply))
}

/// A parsed reply: an explanation kept separate from the editable task text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    explanation: String,
    task: Option<String>,
}

impl Proposal {
    /// The explanation, which is never part of the approved task text.
    pub fn explanation(&self) -> &str {
        &self.explanation
    }

    /// The proposed task text, or `None` when the reply only explained or asked.
    pub fn task(&self) -> Option<&str> {
        self.task.as_deref()
    }

    /// An editable draft, but only when the reply carried a concrete task. A
    /// free-form question or explanation yields no draft and no approval path.
    pub fn draft(self) -> Option<Draft> {
        self.task.map(|task| Draft {
            explanation: self.explanation,
            task,
        })
    }
}

/// The editable task text a proposal carries. Editing replaces the text; the
/// last edit is what [`Draft::start_task`] may approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    explanation: String,
    task: String,
}

impl Draft {
    pub fn explanation(&self) -> &str {
        &self.explanation
    }

    pub fn task(&self) -> &str {
        &self.task
    }

    /// Replace the task text. No validation happens here; `start_task` rejects
    /// blank or over-long text when it is consumed.
    pub fn edit_task(&mut self, text: impl Into<String>) {
        self.task = text.into();
    }

    /// Consume the draft and approve its current task text as an immutable
    /// [`ApprovedTask`].
    pub fn start_task(self) -> Result<ApprovedTask, ProposalError> {
        // Trimming only decides whether the text is blank; the approved text is
        // the edited text unchanged, spaces and trailing newlines included.
        if js_trim(&self.task).is_empty() {
            return Err(ProposalError::BlankTask);
        }
        let length = utf16_len(&self.task);
        if length > MAX_TASK_DRAFT_LENGTH {
            return Err(ProposalError::TaskTooLong { length });
        }
        Ok(ApprovedTask { text: self.task })
    }
}

/// An immutable approved task. It carries exactly the last edited text,
/// including internal newlines, and offers no further mutation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedTask {
    text: String,
}

impl ApprovedTask {
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Parse a completed reply following the reference `suggestedTask`. Only a
/// single final `Task: ` line becomes editable task text; everything before it
/// is the explanation. Malformed replies (questions, tool-call shaped text,
/// duplicate task lines, over-long tasks) yield no task at all.
fn parse_reply(text: &str) -> Proposal {
    // Matches the reference `text.trimEnd()` and `text.split(/\r?\n/)`.
    let body = js_trim_end(text);
    // Matches the reference `text.split(/\r?\n/)`, applied after the trim.
    let normalized = body.replace("\r\n", "\n");
    let mut lines: Vec<&str> = normalized.split('\n').collect();
    // Only the final line can carry the task; the earlier lines are the explanation.
    let last = lines.pop().unwrap_or("");
    let task = js_trim(task_line(last).unwrap_or(""));
    let malformed = lines.iter().any(|line| is_task_line(line))
        || utf16_len(task) > MAX_TASK_DRAFT_LENGTH
        || is_question(task)
        || contains_line_terminator(task)
        || contains_tool_call(text);
    let task = (!task.is_empty() && !malformed).then(|| task.to_owned());
    Proposal {
        explanation: match &task {
            Some(_) => js_trim_end(&lines.join("\n")).to_owned(),
            None => body.to_owned(),
        },
        task,
    }
}

/// JavaScript line terminators that are not part of a newline pair. A task
/// carrying one is never a plain single line, so it stays unapproved.
fn contains_line_terminator(task: &str) -> bool {
    task.chars()
        .any(|c| matches!(c, '\r' | '\u{2028}' | '\u{2029}'))
}

/// Matches the reference `/^Task:[ \t]+(.+)$/i` on a single line.
fn task_line(line: &str) -> Option<&str> {
    // `^Task:[ \t]+(.+)$`, matched case-insensitively by the reference.
    if !line
        .get(..TASK_LINE_RE.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(TASK_LINE_RE))
    {
        return None;
    }
    let rest = &line[TASK_LINE_RE.len()..];
    if !matches!(rest.chars().next(), Some(' ') | Some('\t')) {
        return None;
    }
    let task = rest.trim_start_matches([' ', '\t']);
    (!task.is_empty()).then_some(task)
}

/// Matches the reference `/^\s*Task:/i` used to reject duplicate task lines.
fn is_task_line(line: &str) -> bool {
    let trimmed = line.trim_start_matches(crate::is_js_whitespace);
    trimmed
        .get(..TASK_LINE_RE.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(TASK_LINE_RE))
}

/// Matches the reference `/[?？]$/` for a task that is really a question.
fn is_question(task: &str) -> bool {
    task.chars().last().is_some_and(|c| c == '?' || c == '？')
}

/// Matches the reference `/<tool_call\b|<function=|```|~~~/i`.
fn contains_tool_call(text: &str) -> bool {
    if text.contains("```") || text.contains("~~~") {
        return true;
    }
    let lower = text.to_lowercase();
    tag_followed_by_boundary(&lower, "<tool_call") || lower.contains("<function=")
}

/// `<tool_call\b`: the boundary uses JavaScript's ASCII word characters.
fn tag_followed_by_boundary(lower: &str, tag: &str) -> bool {
    let mut from = 0;
    while let Some(offset) = lower[from..].find(tag) {
        let start = from + offset;
        match lower[start + tag.len()..].chars().next() {
            None => return true,
            Some(c) if !(c.is_ascii_alphanumeric() || c == '_') => return true,
            Some(_) => {}
        }
        from = start + tag.len();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_line_requires_several_spaces_after_the_label() {
        assert_eq!(task_line("Task: run tests"), Some("run tests"));
        assert_eq!(task_line("task:\trun tests"), Some("run tests"));
        assert_eq!(task_line("Task:run tests"), None);
        assert_eq!(task_line("Tasks: run tests"), None);
        assert_eq!(task_line("Task:   "), None);
    }

    #[test]
    fn escaping_keeps_data_inside_its_block() {
        assert_eq!(escape_prompt_text("a<b>&c\nd"), "a&lt;b&gt;&amp;c\\nd");
    }
}

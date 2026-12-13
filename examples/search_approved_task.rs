//! Search the project for the approved task's phrase and read the hits in the
//! native window.
//!
//! Behind the `macos-review` feature (macOS only). One approval drives the whole
//! run: `review_draft_for_task_search` opens the editable draft window - seeded from
//! the project's saved approved task when there is one, so a revisited run starts
//! from the last phrase instead of an empty box - and only an explicit Start task
//! click returns an [`ApprovedTask`]. Cancel or Escape approves nothing, searches
//! nothing and writes nothing. That window's note says the approval writes nothing
//! by itself and points at the consent window below, so it does not claim "no file
//! changes" - this flow does save the task, and the save is named first. That approved task's text is prose, so the search needle is the quoted search
//! term inside it: the first quoted span in document order, innermost preferred,
//! so a term quoted inside an example command is found even when the command
//! itself is wrapped in backticks, and it wins over any quote in the prose even
//! when a directory quote like 'src/' appears earlier in the task. Only when no
//! code span holds a quoted term does the first quoted span in document order
//! apply, innermost preferred, and a span that is just a path - a directory like
//! "src/" names where to look, not what to search for - is skipped. The prose is
//! never searched verbatim: it spans lines and matches no source line, which is
//! why searching the whole task text found nothing. Nothing in the task is executed or followed. The term goes
//! through the read-only [`search_workspace_text`] against the project root - no
//! filename, no network - and [`review_search`] shows every hit in its own
//! read-only window as `<path relative to the project>:<line number>: <the source
//! line>`, or says the term was not found. A task holding no quoted term ends with
//! an error before anything is searched *or* saved, so a termless task can never
//! replace the task already on disk.
//!
//! Consent comes before either action. Once the term exists,
//! `review_task_search_consent` shows the exact search term and the exact task file -
//! resolved read-only by [`approved_task_file`], the very path [`save_approved_task`]
//! writes to - and says whether that save replaces the task already there. It names
//! the action by the window's own button title, Search and save, and says the term is
//! looked for as one literal phrase, punctuation included, not as alternatives.
//! Cancel, Escape and the window close keep the previously saved task, search nothing,
//! write nothing and end the run. A task saved while that window is open is kept: the
//! file is read again before the write, and a task that arrived meanwhile stops the run
//! before anything is searched or written. So the reviewer sees what will be searched
//! and what will be saved before either happens, and the write is never made for a
//! term that cannot be used.
//!
//! Nothing is sent anywhere and nothing outside the two storage files is written:
//! after Start task, this example saves the approved task with
//! [`save_approved_task`] next to the project's direction file, so
//! `<data_dir>/project-directions/` still holds only the `*.json` direction and
//! the `*.approved-task.json` task for this project - no scratch file, no output
//! file, no third artifact. The search term, its match count and every hit stay
//! in the windows; the terminal only reports how the run ended, so it carries no
//! term and no location. The task text itself may be several lines of prose: only
//! the quoted term is searched, and a quoted span that is blank, spans lines, or
//! names only a path is skipped while the scan keeps looking.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --features macos-review --example search_approved_task -- \
//!     <data_dir> <project_root>
//! ```
//!
//! Check the result: launch it, type a task whose search term sits in quotes -
//! for example search for "search_workspace_text" in src - into the draft window
//! and click Start task. The consent window then shows the exact term and the exact
//! task file before anything is searched or saved: check those two, click Search and
//! save, and read the matched lines and their `path:line` locations in the results
//! window. Press Cancel there instead and confirm the `*.approved-task.json` file
//! still holds the previous task. Leave the consent window open and save a task from
//! another run: when you answer, the run stops and that task is kept. Afterwards,
//! list `<data_dir>/project-directions/`: it contains only the direction file and the
//! `*.approved-task.json` file. Use a disposable data directory for testing.

use std::path::PathBuf;
use std::process::ExitCode;

use pi_max::proposal::create_task;
use pi_max::{
    approved_task_file, read_approved_task, review_consent_stale, review_draft_for_task_search,
    review_search, review_task_search_consent, save_approved_task, search_workspace_text,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        return Err(
            "usage: cargo run --offline --features macos-review --example search_approved_task -- \
             <data_dir> <project_root>"
                .to_string(),
        );
    }
    let data_dir = PathBuf::from(&args[0]);
    let project = PathBuf::from(&args[1]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory (the project key is its canonical path)",
            project.display()
        ));
    }

    // Seed the window from the saved approved task so a revisited run starts
    // from the last phrase. The text stays private: only whether a seed exists
    // is reported, never the phrase itself.
    let saved = read_approved_task(&data_dir, &project)
        .map_err(|err| format!("could not read the saved approved task: {err}"))?;
    // The text as it stands now, so the consent window's claim about this file can be
    // checked again after the window closes.
    let described = saved.as_ref().map(|task| task.text().to_owned());
    let seed = described.clone().unwrap_or_default();
    if saved.is_some() {
        println!("Draft window seeded from the saved approved task.");
    } else {
        println!("No saved approved task; the draft window starts empty.");
    }

    // A blank editable draft: no inspection, no completion, nothing read from
    // the model. The caller supplies the text, which is only what the window
    // starts from.
    let mut draft = create_task();
    draft.edit_task(seed);

    // The native window blocks this main thread. Some(approved) comes only from
    // an explicit Start task click; Cancel and Escape yield None and nothing is
    // searched or written. The note says the approval writes nothing itself and
    // points at the consent window below, so it never claims "no file changes".
    let review = review_draft_for_task_search(draft);
    let approved = match review {
        Some(approved) => approved,
        None => {
            println!("Cancelled: nothing approved, nothing searched and nothing was written.");
            return Ok(());
        }
    };

    // The needle is chosen before anything is written: the quoted search term
    // inside the approved task text, not the whole prose, which spans lines and
    // matches no source line. Extracting it is pure text selection - nothing in the
    // task is executed. A task holding no quoted term ends here, so the saved task
    // is never replaced by a task that cannot be searched.
    let needle = match quoted_search_term(approved.text()) {
        Some(term) => term,
        None => {
            return Err(
                "the approved task holds no quoted search term, so nothing was \
                 searched and the previously saved task was kept; put the search \
                 term in quotes inside the task text and start again"
                    .to_string(),
            );
        }
    };

    // Consent before either action: the window names the exact term and the exact
    // task file, and whether the save replaces the task already there. Read-only
    // path resolution - naming the file creates nothing.
    let task_file = approved_task_file(&data_dir, &project)
        .map_err(|err| format!("could not work out the task file path: {err}"))?;
    if review_task_search_consent(&task_file, &needle, saved.is_some()).is_none() {
        println!(
            "Cancelled: nothing was searched and nothing was written; the previously \
             saved task was kept."
        );
        return Ok(());
    }

    // The consent window blocks the main thread, so another run or process can save a
    // task while the reviewer is deciding. The file is read again before the write:
    // if it no longer holds the task the window described, that newer task is kept,
    // nothing is searched and nothing is written.
    let now = read_approved_task(&data_dir, &project)
        .map_err(|err| format!("could not re-read the saved approved task: {err}"))?
        .map(|task| task.text().to_owned());
    if !task_file_still_as_described(described.as_deref(), now.as_deref()) {
        review_consent_stale(&task_file);
        println!(
            "Stopped: the approved task file changed while the consent window was open, so the \
             task saved meanwhile was kept and nothing was searched or written."
        );
        return Ok(());
    }

    // The one write of this run: the approved task file beside the direction
    // file, so the directions directory gains no other artifact.
    save_approved_task(&data_dir, &project, &approved)
        .map_err(|err| format!("could not save the approved task: {err}"))?;
    println!("Approved task saved.");

    // The search itself is read-only
    // against the project root, case-sensitive, with the skips the window states.
    let matches = search_workspace_text(&project, &needle)
        .map_err(|err| format!("could not search {}: {err}", project.display()))?;

    // Privacy: the phrase, the count and the hits are reported only in the
    // window below; the terminal holds no phrase and no location.
    match review_search(&needle, &matches) {
        Some(()) => println!("Done: results acknowledged, nothing was changed."),
        None => {
            println!("Cancelled: results were not acknowledged, nothing was changed.");
        }
    }
    Ok(())
}

/// Whether the consent answer can still be acted on: the approved task file must
/// still hold the task the consent window described. Pure comparison of the two
/// texts the run read - nothing is read or written here.
fn task_file_still_as_described(described: Option<&str>, now: Option<&str>) -> bool {
    described == now
}

/// Pull the first quoted search term out of the approved task text.
///
/// The task text is prose describing the investigation; the term worth searching
/// for is the one quoted inside it, for example inside an example command. The
/// whole prose is never the needle, and neither is a bare directory: a quoted
/// term inside a backtick code span wins over every quote in the prose, so an
/// unedited proposal that quotes the search location ('src/') before the command
/// still yields the term quoted inside the command. Only when no code span holds
/// a quoted term does the first quoted span in document order apply, innermost
/// preferred, and a span that is just a path (a slash, no whitespace - "src/" or
/// "src/lib.rs") is skipped while the scan keeps looking. Recognized quote
/// styles: `"..."`, `` `...` `` and `'...'`; a span must be closed, non-blank and
/// single-line. An apostrophe inside a word ("don't") never opens a span: single
/// quotes only count when the opening quote starts a word and the closing one
/// ends it. Pure text selection: nothing is read, written, or executed.
fn quoted_search_term(task: &str) -> Option<String> {
    let chars: Vec<char> = task.chars().collect();
    let limit = chars.len();

    // Pass one: the term is quoted inside the example command, so a quoted span
    // inside a backtick code span wins over any quote in the prose, including a
    // directory quote like 'src/' that appears earlier in the task.
    let mut i = 0;
    while i < limit {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let Some(offset) = chars[i + 1..limit].iter().position(|&c| c == '`') else {
            break; // no closing backtick: no span can close, so none follows
        };
        let j = i + 1 + offset;
        if let Some(inner) = first_innermost_span(&chars, i + 1, j, true) {
            return Some(inner.2);
        }
        i = j + 1;
    }

    // Pass two: no code span holds a quoted term. Fall back to the first quoted
    // span in document order, skipping spans that name only a path.
    first_innermost_span(&chars, 0, limit, false).map(|(_, _, text)| text)
}

/// True when `text` names a path rather than a search term: it holds a slash and
/// no whitespace, so it points at a location (`src/`, `src/lib.rs`) instead of
/// prose to find.
fn is_plain_path(text: &str) -> bool {
    text.contains('/') && !text.chars().any(char::is_whitespace)
}

/// The recognized quote style of `c`, as (open, close, word_bounds). Word bounds
/// mean the opening quote must start a word and the closing quote must end one,
/// which keeps an apostrophe inside prose out of the span rules.
fn quote_style(c: char) -> Option<(char, char, bool)> {
    match c {
        '"' => Some(('"', '"', false)),
        '`' => Some(('`', '`', false)),
        '\'' => Some(('\'', '\'', true)),
        _ => None,
    }
}

/// True when `chars[i]` is a quote that may open a span at a word start.
fn opens_a_word(chars: &[char], i: usize) -> bool {
    i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '('
}

/// True when `chars[j]` is a quote that may close a span at a word end.
fn closes_a_word(chars: &[char], j: usize) -> bool {
    j + 1 == chars.len() || chars[j + 1].is_whitespace() || chars[j + 1].is_ascii_punctuation()
}

/// The first innermost quoted span within `chars[from..limit]`, as
/// (open index, close index, trimmed text). Innermost means that when a span
/// wraps another quoted span, the nested one is returned instead, unless the
/// nested span names only a path and `allow_paths` is false. Blank spans and
/// spans that cross a newline are skipped - the search matches whole lines - and
/// the scan keeps looking after them.
fn first_innermost_span(
    chars: &[char],
    from: usize,
    limit: usize,
    allow_paths: bool,
) -> Option<(usize, usize, String)> {
    let mut i = from;
    while i < limit {
        let Some((_, close, word_bounds)) = quote_style(chars[i]) else {
            i += 1;
            continue;
        };
        if word_bounds && !opens_a_word(chars, i) {
            i += 1;
            continue;
        }
        let Some(offset) = chars[i + 1..limit].iter().position(|&c| c == close) else {
            i += 1;
            continue;
        };
        let j = i + 1 + offset;
        if word_bounds && !closes_a_word(chars, j) {
            i += 1;
            continue;
        }
        // A quoted span nested inside this one is the tighter term; take it,
        // unless it names only a path and paths are not allowed here.
        if let Some(inner) = first_innermost_span(chars, i + 1, j, allow_paths) {
            if allow_paths || !is_plain_path(&inner.2) {
                return Some(inner);
            }
        }
        let text: String = chars[i + 1..j].iter().collect();
        let trimmed = text.trim();
        if !trimmed.is_empty()
            && !trimmed.contains('\n')
            && (allow_paths || !is_plain_path(trimmed))
        {
            return Some((i, j, trimmed.to_string()));
        }
        i = j + 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The task the run would save, built the same way the window builds it.
    fn approved(text: &str) -> pi_max::ApprovedTask {
        let mut draft = create_task();
        draft.edit_task(text);
        draft.start_task().expect("a non-blank task approves")
    }

    /// The file did not move while the consent window was open, so the answer is
    /// still acted on.
    #[test]
    fn an_unchanged_task_file_is_still_acted_on() {
        assert!(task_file_still_as_described(Some("first"), Some("first")));
        assert!(task_file_still_as_described(None, None));
        assert!(!task_file_still_as_described(Some("first"), None));
        assert!(!task_file_still_as_described(None, Some("first")));
    }

    /// A task saved by another run while the consent window was open must survive:
    /// the re-read sees the move, so the run stops and nothing is overwritten.
    #[test]
    fn a_task_saved_while_the_window_was_open_survives() {
        let dir = tempfile::tempdir().expect("temp dir");
        let data_dir = dir.path().join("data");
        let project = dir.path();
        let first = "Search for \"first\" in src.";
        let newer = "Search for \"second\" in src.";

        // What the consent window described, before the window was opened.
        save_approved_task(&data_dir, project, &approved(first)).expect("save");
        let described: Option<String> = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());

        // Another run saves while the reviewer is deciding.
        save_approved_task(&data_dir, project, &approved(newer)).expect("save");
        let now: Option<String> = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());

        // The move is seen, so the write is skipped - and the check itself writes
        // nothing, so the newer task is what the file holds.
        assert!(!task_file_still_as_described(
            described.as_deref(),
            now.as_deref()
        ));
        let kept = read_approved_task(&data_dir, project)
            .expect("read")
            .map(|task| task.text().to_owned());
        assert_eq!(kept.as_deref(), Some(newer));

        // With no move, the same comparison lets the approved task be saved.
        assert!(task_file_still_as_described(now.as_deref(), now.as_deref()));
    }

    /// The reported failure: the unedited proposal quoted the directory 'src/'
    /// in its prose and the real term inside the example command; the window
    /// searched for 'src/' and matched unrelated fixtures instead.
    #[test]
    fn the_command_quote_wins_over_an_earlier_directory_quote() {
        let task = "Search for the prompt and choices in 'src/'. \
                    Example command: `rg -n \"prompt and choices\" src/`.";
        assert_eq!(
            quoted_search_term(task).as_deref(),
            Some("prompt and choices")
        );
    }

    #[test]
    fn code_span_wins_even_when_a_path_quote_follows() {
        let task = "Run `rg \"needle\" src` now; the directory \"src/\" is \
                    where to look.";
        assert_eq!(quoted_search_term(task).as_deref(), Some("needle"));
    }

    #[test]
    fn directory_quotes_alone_yield_no_term() {
        assert_eq!(
            quoted_search_term("Look in \"src/\" and in 'src/lib.rs'."),
            None
        );
    }

    #[test]
    fn prose_quote_is_used_when_no_code_span_holds_one() {
        assert_eq!(
            quoted_search_term("Find the prompt; the term is \"needle\" here.").as_deref(),
            Some("needle")
        );
    }

    #[test]
    fn innermost_term_inside_a_backticked_command() {
        assert_eq!(
            quoted_search_term("Run `grep -n \"search_workspace_text\" src`.").as_deref(),
            Some("search_workspace_text")
        );
    }

    #[test]
    fn apostrophes_inside_words_do_not_open_spans() {
        assert_eq!(
            quoted_search_term("Don't search for \"choices\" verbatim.").as_deref(),
            Some("choices")
        );
    }
}

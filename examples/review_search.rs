//! Look up one phrase across a whole project and read the matching source
//! lines and their locations in the native macOS window.
//!
//! Behind the `macos-review` feature (macOS only). The search itself is the
//! read-only [`search_workspace_text`]: it takes a project directory and a
//! phrase - no filename - and finds every line containing the phrase under
//! the project, skipping `.git`, `target` and every other dot file or dot
//! folder, never following symlinks and reading nothing that fails the UTF-8 or
//! size checks. This example prints nothing about the search itself - not the
//! phrase, not the match count, not any location: the query and every hit stay
//! in the window, which is where the read-only review window shows each match's
//! `<path>:<line number>` and source line once each. The terminal carries only
//! how the run ended, which reveals no phrase or location.
//!
//! The window has no default button: Cancel is only the cancel button and the
//! Escape target, and acknowledging the results needs an explicit Done click.
//! The phrase itself is typed in its own window first: launching with only the
//! project directory opens the phrase box (via [`review_search_phrase`]), and
//! Cancel or Escape there ends the run before anything is searched.
//! Cancelling the results window returns `None` and the example reports that
//! nothing was changed - which is always true here, because the search only reads.
//! The no-matches case opens the same window with the wording that says the
//! phrase was not found; both cases are tried by searching a phrase that is not
//! in the project.
//!
//! Nothing is written anywhere: no scratch file, no data directory, no output
//! file. Run with:
//!
//! ```text
//! cargo run --offline --features macos-review --example review_search -- <project>
//! ```
//!
//! Check the result: launch it with only the project directory, type a phrase you
//! saw in the app (for example `direction` in this project) into the phrase box and
//! click Search, then read the matched lines and their `path:line` locations in the
//! results window. The terminal shows no phrase and no location in either case, so
//! the query and the hits are only in the window. Press Escape or click Cancel in
//! either case and look for the `cancelled` line in the output - in the phrase box,
//! that ending happens before anything is searched.

use std::process::ExitCode;

use pi_max::review::review_search;
use pi_max::review::review_search_phrase;
use pi_max::search_workspace_text;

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
    let mut args = std::env::args().skip(1);
    let project = args
        .next()
        .ok_or_else(|| "usage: cargo run --example review_search -- <project>".to_string())?;
    if args.next().is_some() {
        return Err("expected exactly one project directory".to_string());
    }

    // The phrase is typed in its own window: launching with only the project
    // directory ends the run, before anything is searched, when the box is
    // cancelled. Nothing is searched until Search is clicked there.
    let needle = match review_search_phrase(&project) {
        Some(phrase) => phrase,
        None => {
            println!("cancelled: the phrase was not searched for, nothing was changed");
            return Ok(());
        }
    };
    if needle.trim().is_empty() {
        return Err("the phrase must not be blank".to_string());
    }

    // Read-only search: no file is created, modified or deleted by the run.
    let matches = search_workspace_text(std::path::Path::new(&project), &needle)
        .map_err(|err| format!("could not search {project:?}: {err}"))?;

    // Privacy: the phrase and the hits - count, paths and line numbers alike -
    // are reported only in the window below. Nothing about them is printed here,
    // so the terminal holds no query and no location.

    match review_search(&needle, &matches) {
        Some(()) => println!("done: results acknowledged, nothing was changed"),
        None => println!("cancelled: results were not acknowledged, nothing was changed"),
    }
    Ok(())
}

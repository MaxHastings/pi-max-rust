//! Propose from search hits: acknowledge the search results, join the hits into
//! one excerpt, show exactly what the send would carry, and only then run one
//! discovery turn with those hits as its excerpt.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint comes
//! from the caller's environment: `PI_MAX_CHAT_URL` (a full chat/completions URL),
//! `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The token is sent only to that URL
//! and is never printed or written anywhere.
//!
//! ```text
//! cargo run --offline --features chat,macos-review --example propose_from_search_hits -- \
//!     <data_dir> <project_root>
//! ```
//!
//! The run is the search flow continued into discovery, with the consent window
//! between them:
//!
//! 1. The phrase is typed in its own window (`review_search_phrase`); Cancel or
//!    Escape there ends the run before anything is searched.
//! 2. The read-only search (`search_workspace_text`) runs, and the results window
//!    (`review_search`) shows every hit as `<path>:<line>: <source line>`. Cancel
//!    there ends the run: nothing is sent and nothing is written. Only an explicit
//!    Done click continues.
//! 3. The acknowledged hits are selected with `select_matches_for_excerpt`: the
//!    selection fills `MAX_EXCERPT_LENGTH` without exceeding it, and the hits
//!    that did not fit are counted and named - never dropped silently. The
//!    selected hits are then joined with `excerpt_from_matches` into exactly the
//!    `path:line: text` lines that fit.
//! 4. The send-consent window (`review_send_consent`) names the exact URL and
//!    model, the saved direction verbatim, the project root's entry names, every
//!    hit line that will be sent and how many hits did not fit and will not be
//!    sent, so the reviewer sees exactly which project information would leave
//!    the machine. Only an explicit Send click continues; Cancel,
//!    Escape or the window close sends nothing: no request is made and nothing
//!    is written, and the run ends with success.
//! 5. On Send, one discovery turn runs over the very snapshot the window named -
//!    the direction read before the window opened, the entry names listed before
//!    it opened, and the joined hit lines - through `discover_from_snapshot`,
//!    which reads nothing from disk. A direction saved or a root file added while
//!    the consent window was open is therefore never sent: the request carries
//!    only what the reviewer saw. The reply is printed as a proposal, escaped so a
//!    reply cannot reconfigure the terminal. Nothing is executed and nothing is
//!    written by this run.
//!
//! The direction text and the hits stay in the windows: the terminal carries only
//! the direction's revision, how the run ended and the proposal itself. Check the
//! result: launch with a data directory and a project root that has a saved
//! direction, search a phrase you saw in the project, click Done in the results
//! window, read the listing in the consent window and click Send; the terminal
//! then shows the proposal built from exactly those hit lines. Cancel in the
//! consent window and look for the line saying nothing was sent.

use std::path::PathBuf;
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{
    discover_from_snapshot, excerpt_from_matches, select_matches_for_excerpt, Intent, Proposal,
};
use pi_max::review::{review_search, review_search_phrase, review_send_consent};
use pi_max::{inspect_project, read_project_goal, search_workspace_text};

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
        return Err("usage: cargo run --offline --features chat,macos-review \
             --example propose_from_search_hits -- <data_dir> <project_root>"
            .to_string());
    }
    let data_dir = PathBuf::from(&args[0]);
    let project = PathBuf::from(&args[1]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory (the project key is its canonical path)",
            project.display()
        ));
    }

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // The saved direction, read once. Its text stays in the consent window: only
    // the revision is reported in the terminal.
    let goal = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
    println!(
        "Saved direction for this project (revision {}); its text is only named \
         in the consent window.",
        goal.revision
    );

    // The phrase is typed in its own window: Cancel or Escape ends the run before
    // anything is searched.
    let needle = match review_search_phrase(&project.display().to_string()) {
        Some(phrase) => phrase,
        None => {
            println!("cancelled: the phrase was not searched for, nothing was sent");
            return Ok(());
        }
    };
    if needle.trim().is_empty() {
        return Err("the phrase must not be blank".to_string());
    }

    // Read-only search: no file is created, modified or deleted by the run.
    let matches = search_workspace_text(&project, &needle)
        .map_err(|err| format!("could not search {project:?}: {err}"))?;

    // The results window shows every hit once; Cancel there ends the run before
    // anything is joined or sent.
    match review_search(&needle, &matches) {
        Some(()) => {}
        None => {
            println!("cancelled: the results were not acknowledged, nothing was sent");
            return Ok(());
        }
    }

    // The acknowledged hits are selected before any window or request: the
    // selection fills the excerpt limit without exceeding it, and the hits that
    // did not fit are counted and named, so none is dropped silently and no
    // request can carry hits that did not fit.
    let (selected, dropped) = select_matches_for_excerpt(&matches);
    if dropped > 0 {
        println!(
            "Selected {} of {} hit line(s); {dropped} hit line(s) did not fit under the \
             excerpt limit and are neither sent nor named as hits below.",
            selected.len(),
            matches.len()
        );
    } else {
        println!(
            "All {} hit line(s) fit under the excerpt limit.",
            matches.len()
        );
    }
    let excerpt = excerpt_from_matches(&selected).map_err(|err| err.to_string())?;
    println!(
        "Joined the selected hit line(s) into one excerpt ({} characters) for discovery.",
        excerpt.chars().count()
    );

    // The entry names listed here and sent below come from this one listing, taken
    // before the consent window opens: the window and the request share it.
    let entry_names = inspect_project(&project)
        .map_err(|err| format!("could not list the project root: {err}"))?;

    // The one send window: it names the exact URL and model, the saved direction
    // verbatim, the entry names, every hit line that will be sent and how many
    // hits did not fit and will not be sent. Only an explicit Send click
    // continues; Cancel, Escape and the window close send nothing.
    let entries: Vec<String> = entry_names
        .iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    match review_send_consent(&url, &model, &goal.text, &entries, &selected, dropped) {
        Some(()) => {}
        None => {
            println!(
                "cancelled in the consent window: the request was not made, \
                 nothing was sent and nothing was written"
            );
            return Ok(());
        }
    }
    println!("Send clicked: running one discovery turn with the listed hits as the excerpt.");

    // One discovery turn over the consented snapshot only: the direction read
    // before the window opened, those entry names and the joined selected hit
    // lines. Nothing
    // is read from disk here, so a direction saved or a file added while the window
    // was open stays out of the request - the reviewer consented to what the window
    // named, and that is all that leaves the machine. The reply comes back as a
    // proposal only.
    let proposal = discover_from_snapshot(
        &goal,
        &entry_names,
        Intent::Build,
        Some(&excerpt),
        None,
        |prompt| complete(&url, &model, &token, prompt),
    )
    .map_err(|err| err.to_string())?;
    print_proposal(&proposal);
    println!("Proposal received: nothing was executed and nothing was written by this run.");
    Ok(())
}

/// Print the proposal, escaping both strings: they are model output, so a reply
/// must not be able to reconfigure the terminal or hide what it said.
fn print_proposal(proposal: &Proposal) {
    println!(
        "Proposal explanation: {}",
        display_safe(proposal.explanation())
    );
    match proposal.task() {
        Some(task) => println!("Proposed task: {}", display_safe(task)),
        None => println!("Proposed task: none"),
    }
}

/// Render text for printing with every control character escaped as `\xNN`.
///
/// A proposal can carry ESC or another control character; printed raw it would
/// reconfigure the terminal and hide what the model said. This is display only:
/// nothing is written by this run, so no bytes are touched either way.
fn display_safe(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            '\n' | '\t' => out.push(ch),
            _ if ch.is_control() => {
                let mut encoded = [0u8; 4];
                for byte in ch.encode_utf8(&mut encoded).as_bytes() {
                    out.push_str(&format!("\\x{byte:02x}"));
                }
            }
            _ => out.push(ch),
        }
    }
    out
}

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

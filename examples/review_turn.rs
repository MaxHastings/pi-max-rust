//! Run one real discovery turn and review the proposal in the native window.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint
//! comes from the caller's environment: `PI_MAX_CHAT_URL` (a full
//! chat/completions URL), `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The
//! token is sent only to that URL and is never printed or written anywhere.
//!
//! The turn is read-only: `discover` sends one prompt built from the saved
//! direction and the project's root entry names, and nothing is executed. With the
//! optional workspace file described below, that prompt also carries the file's
//! text, so its contents go to the endpoint alongside the names and direction.
//! Only that one file is read and sent; the excerpt and the answer are each limited
//! to `pi_max::MAX_EXCERPT_LENGTH` (16_000) UTF-16 code units and are rejected
//! before any completion runs when longer. The
//! proposal is printed; when the first turn only asks a question, the caller is
//! prompted once on stdin and `clarify` carries the question and answer into a
//! second turn of the same discovery, which may then propose a task. `review_draft`
//! opens the editable native window on this main thread. One Start task click is
//! exactly one approval: the window approves the reviewed text itself, and saving
//! it here writes that already approved task instead of approving again. Cancel or
//! Escape approves nothing and writes nothing, and giving no answer runs no
//! follow-up turn and writes nothing.
//!
//! Run with:
//!
//! An optional third argument names a file inside the project root whose text is
//! read through `read_workspace_file` and supplied to `discover` as the excerpt:
//! the escaping-path, regular-file and UTF-8 rules of that reader apply, so a path
//! like `../outside.txt` is refused before any completion runs. The reader's byte
//! ceiling (`MAX_PREVIEW_BYTES`, the local read limit) bounds how much is pulled
//! into memory, while the excerpt sent to the endpoint is bounded by
//! `MAX_EXCERPT_LENGTH` UTF-16 code units in both turns; an over-long excerpt or
//! answer fails with `ProposalError::ExcerptTooLong`. Nothing beyond this one file
//! is sent. The read is still read-only, and the same excerpt text is carried into
//! `clarify`, so the follow-up turn runs with the selected context and no other
//! file is read.
//!
//! ```text
//! cargo run --offline --example review_turn --features chat,macos-review -- \
//!     <data_dir> <project_root> [<workspace_file>]
//! ```
//!
//! Check the result by listing `<data_dir>/project-directions/` and looking for
//! the `*.approved-task.json` file: it appears only after Start task was chosen.
//! Use a disposable data directory for testing.

use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{clarify, discover, Intent, Proposal};
use pi_max::{read_workspace_file, review_draft, save_approved_task};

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
    if args.len() != 2 && args.len() != 3 {
        return Err(
            "usage: cargo run --offline --example review_turn --features chat,macos-review -- \
             <data_dir> <project_root> [<workspace_file>]"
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

    // Optional excerpt: read through the workspace reader, which refuses paths
    // that escape the project root before anything is sent to the endpoint.
    let excerpt = match args.get(2) {
        Some(relative) => Some(
            read_workspace_file(&project, Path::new(relative))
                .map_err(|err| format!("could not read workspace file {relative}: {err}"))?,
        ),
        None => None,
    };
    if let Some(text) = &excerpt {
        println!(
            "Excerpt supplied from workspace file {} ({} characters).",
            args[2],
            text.chars().count()
        );
    }

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // One read-only turn: the prompt carries the saved direction and the root's
    // entry names, and the completion is the caller's trusted endpoint.
    let mut proposal = discover(
        &data_dir,
        &project,
        Intent::Build,
        excerpt.as_deref(),
        |prompt| complete(&url, &model, &token, prompt),
    )
    .map_err(|err| err.to_string())?;
    print_proposal(&proposal);

    // A question-only first reply gets one chance to answer: the answer and the
    // model's question go into a follow-up turn of the same discovery. No answer
    // means no follow-up turn runs and nothing is written.
    if proposal.task().is_none() {
        let question = proposal.explanation().to_owned();
        match read_answer()? {
            Some(answer) => {
                // The selected excerpt is carried into the follow-up turn so the
                // same context the first turn saw is still there; no other file
                // is read or supplied.
                proposal = clarify(
                    &data_dir,
                    &project,
                    Intent::Build,
                    excerpt.as_deref(),
                    &question,
                    &answer,
                    |prompt| complete(&url, &model, &token, prompt),
                )
                .map_err(|err| err.to_string())?;
                print_proposal(&proposal);
            }
            None => {
                println!("No answer given, so no follow-up turn ran.");
                return Ok(());
            }
        }
    }

    // Without a proposed task there is nothing to review or approve.
    let draft = match proposal.draft() {
        Some(draft) => draft,
        None => {
            println!("No task proposed, so the review window is not opened.");
            return Ok(());
        }
    };

    // The native window blocks this main thread and performs the one approval for
    // an explicit Start task click, so this step only saves that approved task.
    // Approving a second draft here would approve the same task twice; Cancel and
    // Escape yield None, approving and writing nothing.
    let review = review_draft(draft.clone());
    match review {
        Some(approved) => {
            let task = save_approved_task(&data_dir, &project, &approved)
                .map_err(|err| err.to_string())?;
            println!("Approved task saved: {}", task.text());
        }
        None => {
            println!("Cancelled: nothing approved and nothing was written.");
        }
    }
    Ok(())
}

fn print_proposal(proposal: &Proposal) {
    println!("Proposal explanation: {}", proposal.explanation());
    match proposal.task() {
        Some(task) => println!("Proposed task: {}", task),
        None => println!("Proposed task: none"),
    }
}

/// One answer line from stdin, or `None` when nothing was typed. The answer is
/// only supplied to the read-only follow-up turn; it is never executed or saved.
fn read_answer() -> Result<Option<String>, String> {
    println!("Answer the question above (one line; leave blank to stop):");
    let mut answer = String::new();
    io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|err| format!("could not read the answer: {err}"))?;
    let trimmed = answer.trim_end_matches(['\n', '\r']).to_owned();
    if trimmed.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(trimmed))
}

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

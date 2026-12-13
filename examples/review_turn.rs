//! Run one real discovery turn and review the proposal in the native window.
//!
//! Behind the `chat` and `macos-review` features (macOS only). The endpoint
//! comes from the caller's environment: `PI_MAX_CHAT_URL` (a full
//! chat/completions URL), `PI_MAX_CHAT_MODEL` and `PI_MAX_CHAT_TOKEN`. The
//! token is sent only to that URL and is never printed or written anywhere.
//!
//! The turn is read-only: `discover` sends one prompt built from the saved
//! direction and the project's root entry names, and nothing is executed. The
//! proposal is printed, then `review_draft` opens the editable native window on
//! this main thread. One Start task click is exactly one approval: the window
//! approves the reviewed text itself, and saving it here writes that already
//! approved task instead of approving again. Cancel or Escape approves nothing
//! and writes nothing.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --example review_turn --features chat,macos-review -- \
//!     <data_dir> <project_root>
//! ```
//!
//! Check the result by listing `<data_dir>/project-directions/` and looking for
//! the `*.approved-task.json` file: it appears only after Start task was chosen.
//! Use a disposable data directory for testing.

use std::path::PathBuf;
use std::process::ExitCode;

use pi_max::chat::complete;
use pi_max::proposal::{discover, Intent, Proposal};
use pi_max::{review_draft, save_approved_task};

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
            "usage: cargo run --offline --example review_turn --features chat,macos-review -- \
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

    // The endpoint is the caller's: read it from the environment, never printed.
    let url = env("PI_MAX_CHAT_URL")?;
    let model = env("PI_MAX_CHAT_MODEL")?;
    let token = env("PI_MAX_CHAT_TOKEN")?;

    // One read-only turn: the prompt carries the saved direction and the root's
    // entry names, and the completion is the caller's trusted endpoint.
    let proposal = discover(&data_dir, &project, Intent::Build, None, |prompt| {
        complete(&url, &model, &token, prompt)
    })
    .map_err(|err| err.to_string())?;
    print_proposal(&proposal);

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

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set."))
}

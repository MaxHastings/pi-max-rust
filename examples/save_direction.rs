//! Save a project direction, run one read-only Build turn over it, print the
//! proposal, and (with `--start`) approve the proposed task into the profile.
//!
//! Nothing here touches the network and nothing is executed: the "completion"
//! is a canned reply supplied in a closure, so the turn only reads the saved
//! direction and the project root's entry names. The only writes are the two the
//! library performs — the direction file (only when none is saved yet, so an
//! existing direction is never replaced) and, with `--start`, the approved-task
//! file next to it (only when none is saved yet, so an existing task is never
//! replaced). Every run prints a SIMULATION banner so the output is never
//! mistaken for a real discovery turn; use a disposable data directory.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --example save_direction -- <data_dir> <project> [--start]
//! ```
//!
//! Rerun without `--start` (or read `<data_dir>/project-directions/` and look
//! for the `*.approved-task.json` file) to see the saved text come back through
//! [`pi_max::read_approved_task`].

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use pi_max::proposal::{approve_and_save, discover, Intent, Proposal};
use pi_max::{read_approved_task, read_project_goal, save_project_goal};

/// The canned completion reply: one sentence marking the reply as canned (so it
/// never asserts a fact about the real project) and a single final `Task: `
/// line, which is the only shape that yields editable task text.
const CANNED_REPLY: &str = concat!(
    "SIMULATION: this completion is canned, not generated from your project; the ",
    "only inputs were the saved direction text and the root's entry names.\n",
    "Task: Rerun this simulation with a disposable data directory under the ",
    "system temp directory.\n"
);

/// A direction to save on every run; text is the direction, not the task.
const DIRECTION: &str = "Make this project usable: add a small runnable example.";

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
    let start = args.iter().any(|arg| arg == "--start");
    let paths: Vec<&String> = args.iter().filter(|arg| *arg != "--start").collect();
    if paths.len() != 2 {
        return Err(
            "usage: cargo run --offline --example save_direction -- <data_dir> <project> [--start]"
                .to_string(),
        );
    }
    let data_dir = PathBuf::from(paths[0]);
    let project = PathBuf::from(paths[1]);
    if !project.is_dir() {
        return Err(format!(
            "project root {} is not a directory (the project key is its canonical path)",
            project.display()
        ));
    }

    println!("SIMULATION: canned completion, no network, nothing executed; the only writes land under {}.", data_dir.display());

    // Preserve any existing direction: save the sample text only when the
    // project has none yet, so a run never replaces what is already saved.
    let goal = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
    if goal.text.is_empty() {
        let saved = save_project_goal(&data_dir, &project, DIRECTION, &goal.revision)
            .map_err(|err| err.to_string())?;
        println!(
            "Saved simulation direction (revision {}):",
            &saved.revision[..8]
        );
        println!("  {}", saved.text);
    } else {
        println!(
            "Existing direction preserved (not overwritten): {}",
            goal.text
        );
    }

    // One read-only turn: the completion is canned, so no request leaves the
    // process and no reply is fetched.
    let proposal = discover(&data_dir, &project, Intent::Build, None, |_| {
        Ok(CANNED_REPLY.to_owned())
    })
    .map_err(|err| err.to_string())?;
    print_proposal(&proposal);

    match proposal.draft() {
        Some(draft) if start => {
            // Refuse to replace an already-saved task, so --start cannot risk
            // an existing task record.
            if read_approved_task(&data_dir, &project)
                .map_err(|err| err.to_string())?
                .is_some()
            {
                return Err("an approved task already exists for this project; refusing to replace it. Run against a fresh disposable data directory to simulate approval.".to_string());
            }
            let task =
                approve_and_save(&data_dir, &project, draft).map_err(|err| err.to_string())?;
            println!("Approved task saved: {}", task.text());
            reopen(&data_dir, &project)?;
        }
        Some(_) => {
            println!("Not approved: rerun with --start to approve the proposed task.");
            // Rerunning still shows what an earlier run left on disk.
            reopen(&data_dir, &project)?;
        }
        // A reply without a task line yields no draft and no approval path.
        None => println!("No task proposed, so there is nothing to approve."),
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

/// Read the approved task back through the reopening path, which is read-only.
fn reopen(data_dir: &Path, project: &Path) -> Result<(), String> {
    let reopened = read_approved_task(data_dir, project).map_err(|err| err.to_string())?;
    match reopened {
        Some(task) => println!("Reopened from profile: {}", task.text()),
        None => println!("No approved task on disk."),
    }
    Ok(())
}

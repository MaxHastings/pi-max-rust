//! Review and save this project's direction in the native macOS window.
//!
//! Behind the `macos-review` feature (macOS only). The window is seeded from
//! the saved direction read with `read_project_goal`, so an existing direction
//! is there to edit rather than to retype. `review_direction` itself reads and
//! writes nothing: only an explicit Save click with a non-blank direction
//! returns `Some(text)`, and this example saves exactly that text with
//! `save_project_goal` against the revision just read — a stale revision is
//! rejected and nothing is overwritten. Cancel, Escape and closing the window
//! return `None`, and the example reports only what it knows: this window
//! saved nothing, and whether the selected project's revision moved since it
//! read it. Storage rules stay in the library, so a revision move means some
//! other write happened while the window was open, not anything this Cancel did.
//!
//! Use a disposable data directory: run once, click Save with a direction, then
//! run again with the same arguments and the editor is seeded with the first
//! run's text; click Cancel on the second run and the revision is unchanged.
//!
//! The data directory is a shared profile: several projects may have saved
//! directions there, and only the selected project is read or reported on.
//! Direction text is never printed; only revisions are.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --features macos-review --example review_direction_window -- <data_dir> <project>
//! ```

use std::path::PathBuf;
use std::process::ExitCode;

use pi_max::review::review_direction;
use pi_max::{read_project_goal, save_project_goal};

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
            "usage: cargo run --offline --features macos-review --example review_direction_window -- <data_dir> <project>"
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

    // Seed the window from whatever is saved, without touching the file.
    let goal = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
    if goal.text.is_empty() {
        println!("No direction saved for this project yet; the window starts empty.");
    } else {
        // The text stays private: only the revision is reported.
        println!(
            "Seeded with the saved direction (revision {}).",
            goal.revision
        );
    }

    // The native window blocks this main thread. Some(text) comes only from an
    // explicit Save click with a real direction, and it is exactly what was
    // typed; Cancel, Escape and the close all return None.
    let typed = review_direction(&goal.text);
    match typed {
        Some(text) => {
            // Save the typed text with the revision just read, so a stale
            // revision is rejected instead of overwriting anything.
            let saved = save_project_goal(&data_dir, &project, &text, &goal.revision)
                .map_err(|err| err.to_string())?;
            println!("Saved direction, revision: {}", saved.revision);
            // This is what the next run seeds from; the text stays private.
            let reopened = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
            println!(
                "Reopened for the next run (revision {}).",
                reopened.revision
            );
            Ok(())
        }
        None => {
            println!("Cancel or Escape: nothing saved.");
            // Report the revision the library reports for this project, so a
            // direction written elsewhere while the window was open is stated
            // as it is, and never attributed to this Cancel.
            let reopened = read_project_goal(&data_dir, &project).map_err(|err| err.to_string())?;
            if reopened.revision == goal.revision {
                println!(
                    "This project's direction is unchanged (revision {}).",
                    reopened.revision
                );
            } else {
                println!(
                    "This project's direction was written while the window was open \
                     (revision {}); this window saved nothing.",
                    reopened.revision
                );
            }
            Ok(())
        }
    }
}

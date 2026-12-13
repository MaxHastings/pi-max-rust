//! Review one proposed file change as a read-only diff in the native window.
//!
//! Behind the `macos-review` feature (macOS only). The chosen file is a fresh,
//! uniquely named scratch file created exclusively in the system temp directory
//! (via the `TMPDIR` environment variable), so a file or symlink that already
//! exists at any fixed name is never opened and survives untouched. The scratch
//! file is kept after the run as evidence. The example renders the proposed
//! change with `unified_diff`, shows it in the read-only review window on this
//! main thread, and then prints the file's bytes before and after.
//!
//! `review_change` never writes anything: Cancel or Escape returns `None` and
//! the file's bytes are unchanged; an explicit Approve click returns `Some(())`
//! and still changes nothing here, because applying the change is a separate,
//! later step. A plain Return is not wired to any button, so it leaves the window
//! open.
//!
//! Run with:
//!
//! ```text
//! cargo run --offline --example review_change --features macos-review
//! ```
//!
//! Check the result: press Escape or click Cancel, then look for the
//! `file bytes unchanged` line in the output. It appears on Cancel or Escape,
//! proving the reviewed change was not applied to the file.

use std::fs;
use std::process::ExitCode;

use pi_max::{review_change, unified_diff};
use tempfile::Builder;

const BEFORE: &str = "alpha\nbeta\ngamma\n";
const AFTER: &str = "alpha\nBETA\ngamma\n";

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
    // A fresh, uniquely named scratch file in the system temp directory,
    // created exclusively: no fixed name is ever opened, so an existing file
    // or symlink at one survives untouched whatever the review decides.
    // Cleanup is disabled, so the file stays on disk after the run as scratch
    // evidence instead of being removed on drop.
    let scratch = Builder::new()
        .prefix("pi-max-review-change-demo-")
        .disable_cleanup(true)
        .tempfile()
        .map_err(|err| format!("could not create a scratch file: {err}"))?;
    let path = scratch.path().to_path_buf();
    fs::write(&path, BEFORE).map_err(|err| format!("could not write {path:?}: {err}"))?;
    let before = fs::read(&path).map_err(|err| format!("could not read {path:?}: {err}"))?;

    let diff = unified_diff(BEFORE, AFTER);
    println!("Proposed change for {}:\n{}", path.display(), diff);

    // The native window blocks this main thread and returns Some(()) only for
    // an explicit Approve click; Cancel or Escape returns None.
    match review_change(&diff) {
        Some(()) => println!("Approve clicked: the change is approved (nothing applied yet)."),
        None => println!("Cancel or Escape: nothing approved."),
    }

    // Verify the result: the review window itself never touched the file, so
    // the bytes on disk are exactly what the demo wrote at the start.
    let after = fs::read(&path).map_err(|err| format!("could not re-read {path:?}: {err}"))?;
    if before == after {
        println!(
            "file bytes unchanged: {}",
            String::from_utf8_lossy(&after).trim_end()
        );
        Ok(())
    } else {
        Err("file bytes changed unexpectedly".to_string())
    }
}

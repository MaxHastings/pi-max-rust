# Pi-Max

This repository contains the Rust rewrite of Pi-Max. The runnable macOS 26
alpha uses a SwiftUI window backed by Rust. See the [Mac guide](mac/README.md)
for setup, model access, local storage and known limitations.

## Desktop workflow

Build a separate app bundle with [the local packaging instructions](mac/README.md#local-packaging).
The script links the Rust library to the Mac window and signs the bundle locally.
Use a disposable copy of a trusted project while testing the alpha.

To edit a file without contacting a model, open a folder and press **⌘P**.
Choose **List project paths**, filter by name or abbreviation and open a
file. **Edit locally** lets you change the text and review the diff before
applying. You can also revise a model proposal in this editor. Earlier
checks stay with the previous version.

1. Open a folder. With an empty composer, **Maintain** investigates your
   chosen files for a concrete problem, even without a direction. **Build**
   looks for a next step toward your direction in files you choose.
   For an empty project, try **Direction and names only**. Type an
   objective first to go straight to an editable task.
2. Choose **Review task** on a source suggestion, **Create task** for
   a new task or **Use as task** on a draft. To let Qwen investigate and revise a change
   in memory, select **Work iteratively**. A second target needs its own
   opt-in. You can specify one new Rust source path for a module or test.
   Choose source files, read them locally and review the snapshot
   and first request before allowing a draft. You can also request a
   suggestion alone with iterative work off.
3. Review the diff and full proposal. Authorize a check on a copy if
   useful. You can provide feedback and approve a correction, pause a
   review locally, discard the proposal or explicitly apply it.
4. To verify the project, open **Cargo tests** and review the selected
   command. Starting it can execute project code. You can explicitly save
   a result with **Add to plan** and return with **Build from plan**.

The sections below describe the underlying library and its optional
standalone review window. Their approval controls differ from the Mac app.

## Current Rust library

This checkout holds the library that stores the project direction. The caller supplies
the project root and a separate profile directory. Directions are saved per project under
that profile. Reading a direction returns its text and a revision. The revision is a SHA-256
hash of the file contents and can repeat. Saving passes the latest revision, and a stale
write is rejected. On Unix, cooperating Pi-Max processes briefly lock the
profile's project-directions directory for the final revision check and
replacement of directions and plans. A simultaneous save in the same profile
can require a retry, even on a different project. External writers ignoring
this advisory lock and other platforms have only a best-effort revision check
across processes. There is no deletion API. Saving blank text with the current revision
clears a nonempty direction. Run `cargo test --offline`.

## Discovery proposals

`discover(profile, root, intent, excerpt, complete)` runs one turn for `Intent::Build` or
`Intent::Maintain` and shares the same path, direction read, sorted entry listing, single
completion, reply parsing and editable draft. `build` is the Build case with no excerpt. The
optional `excerpt` is text the caller already read: it is escaped inside its own untrusted
block and rejected over 16,000 UTF-16 units before the provider runs. No other file is read,
and a turn with no supported recommendation returns no task, so only Start task approves.

## Optional chat transport

Behind the `chat` feature, `pi_max::chat::complete(url, model, token, prompt)` sends one POST and can
be passed to `discover` or `build` as the `complete` callback. The closure trusts the full URL it is
given: it is used exactly as supplied, TLS verification is left to the caller, and the borrowed token
is sent only as an `Authorization` header to that URL. Plain HTTP has no TLS, so prompt and token
travel in the clear; use it only over an already protected connection. Only a completed `stop`
assistant text reply passes the response checks; anything else fails closed as a sanitized error.
Test it with `cargo test --offline --all-features`.

## Optional native macOS review window

Behind the `macos-review` feature on macOS, `pi_max::review_draft(draft)` opens one native
`NSAlert` window with a scrollable multiline text editor and blocks until the user chooses.
The proposal explanation is shown separately from the editable text, and typed whitespace is kept
exactly, so only Start task can approve. Cancel and Escape are the safe default, an invalid task
keeps your edits and explains why, and nothing is ever executed by the window. Build it with
`cargo build --offline --features macos-review` and call it from the main thread.

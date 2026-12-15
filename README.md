# Pi-Max

This repository contains the Rust rewrite of Pi-Max. The runnable macOS 26
alpha uses a SwiftUI window backed by Rust. See the [Mac guide](mac/README.md)
for setup, model access, local storage and known limitations.

## Desktop workflow

Build a separate app bundle with [the local packaging instructions](mac/README.md#local-packaging).
The script links the Rust library to the Mac window and signs the bundle locally.
Use a disposable copy of a trusted project while testing the alpha.

To edit a file without contacting a model, open a folder and press **⌘P**.
Type a name or abbreviation and press Return to open the first match.
Only the selected file is opened. **Edit locally** lets you change the text
and review the diff before applying. You can also revise a model proposal
in this editor. Earlier checks stay with the previous version.

With a model configured, start in the conversation.

- **Send** asks a question and continues the conversation. It includes
  your message and the context shown under the composer. It does not
  open project files. **Make task** turns your message into an editable task.
- Type an outcome and choose **Build** to go straight to a task.
  For a recommendation, leave the composer empty. **Build** uses your
  saved direction or objective. **Maintain** can look for a concrete
  problem without either. Review the request and choose **Allow and
  propose** for a read-only investigation. Edit a suggestion in the
  thread and choose **Try this**.
- Native prepares a local preview automatically. Choose **Start task**
  to let Qwen find files, read code and draft changes in memory. Expand
  a draft to follow the diff. You can inspect the request or exclude
  files before starting. A partial preview shows how much is in scope.
- To let Qwen check and repair its work, choose **Check and fix** before
  starting. Review the commands, inputs and permission to share failure
  excerpts. **Start & check** allows up to three rounds on isolated copies.
  Qwen can get failure excerpts from the first two rounds to repair the draft.
  Cargo tests can execute project code. Swift compiles by default. If a
  standalone test is available, you can also approve linking and running
  it against Swift drafts, even when the test stays unchanged.
- Review the diff and check results. You can request a fix, pause the
  review, discard it or **Apply** the changes to your working files.

### What still needs review

A task can search up to 8 MiB of approved sources and draft up to six files.
It works within a time and request budget. **Allow one new file** lets
Qwen name a source beside a listed file of the same type in a subfolder.
Built-in checks support Rust and Swift. Other languages have diff review
and Apply. Qwen has no general shell. A failed request can leave an
unfinished proposal.
**Continue task** starts from those drafts with fresh permissions.
After a pause, verify the current checks again before applying.

The Mac app keeps conversation history locally when you choose to save it.
Opening a saved thread displays its text. It never restores tool permissions.
Multi-file saves are sequential and can stop partway. Use the recovery
view to see which files reached disk. See the [Mac guide](mac/README.md)
for the limits of migration, checks and recovery.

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

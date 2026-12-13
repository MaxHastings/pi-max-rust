# Pi-Max

Pi-Max is a desktop app for the Pi coding agent.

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

## Desktop workflow

You open a local project and optionally enter a project direction. Build, Maintain, and
Create task each produce an editable draft. Build and Maintain inspect the project before
proposing. Only Start task approves work. Review opens
the diff captured for a turn. Request fix prepares another draft and you decide when to start
it. Changing course means editing the direction and choosing Save & Build or Save & Maintain.

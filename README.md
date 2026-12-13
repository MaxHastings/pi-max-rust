# Pi-Max

Pi-Max is a desktop app for the Pi coding agent.

## Current Rust library

This checkout holds the library that stores the project direction. The caller supplies
the project root and a separate profile directory. Directions are saved per project under
that profile. Reading a direction returns its text and a revision. The revision is a SHA-256
hash of the file contents and can repeat. Saving passes the latest revision, and a stale
write is rejected. There is no deletion API. Saving blank text with the current revision
clears a nonempty direction. Run `cargo test --offline`.

## Discovery proposals

`discover(profile, root, intent, excerpt, complete)` runs one turn for `Intent::Build` or
`Intent::Maintain` and shares the same path, direction read, sorted entry listing, single
completion, reply parsing and editable draft. `build` is the Build case with no excerpt. The
optional `excerpt` is text the caller already read: it is escaped inside its own untrusted
block and rejected over 16,000 UTF-16 units before the provider runs. No other file is read,
and a turn with no supported recommendation returns no task, so only Start task approves.

## Desktop workflow

You open a local project and optionally enter a project direction. Build, Maintain, and
Create task each produce an editable draft. Build and Maintain inspect the project before
proposing. Only Start task approves work. Review opens
the diff captured for a turn. Request fix prepares another draft and you decide when to start
it. Changing course means editing the direction and choosing Save & Build or Save & Maintain.

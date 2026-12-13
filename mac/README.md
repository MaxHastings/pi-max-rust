# Pi-Max Rust Alpha

Personal macOS 26 preview. Open a folder and save a direction. Build and
Maintain prepare read-only requests using only that direction and the immediate
entry names from Rust project inspection. Review the full prompt, destination
and model. Cancel discards it. Send makes one request. Responses are untrusted
text. The app has no command runner or project editing tools.

The conversation shows actual response progress and provisional answer text.
Scroll up to pause following, then use Jump to latest to catch up. You can type
during a run. Nothing is queued or sent automatically. Once a turn completes,
Review reply shows the original request, completed exchanges and your new
message. Cancel keeps your draft. Only Send continues. Failed or incomplete
answers do not enter the next prompt. A new Build or Maintain request starts
fresh with a new listing. Saving Direction ends the previous reply context.
The 16,000 UTF-16 unit prompt limit applies to the entire exchange. No history
is silently dropped to make a request fit.

The last folder is stored in app preferences. Saved directions live under
~/Library/Application Support/Pi-Max Rust Alpha, keyed by canonical project
path. Replies stay in the current window until you change projects or quit.
Save changes to Direction before quitting.

Rust owns storage, discovery, the pending prompt, the authorization check and
HTTP streaming and the active conversation context. SwiftUI provides the native folder picker, window, consent sheet and
the in-memory transcript. The C bridge exchanges UTF-8 JSON. A send consumes the
pending preview and must match it exactly.

## Local packaging

Use a trusted PI_MAX_CHAT_URL ending in /chat/completions and PI_MAX_CHAT_MODEL
in the build environment. PI_MAX_PROFILE_NAME optionally separates the local
directions folder for a test build. They are compiled into the app. Run
`mac/build.sh "/absolute/new/Pi-Max Rust Alpha.app"` with Xcode command line
tools, Rust and the locked dependencies cached. The script signs locally and
refuses existing destinations. This personal build reads STRATA_API_KEY from
the existing ~/.config/opencode/strata-remote/serve-web.sh as plain data at
send time. It never runs the script. The current personal endpoint uses HTTP,
so only use it on a trusted connection with non-sensitive project information.

## Returning to a plan

Write a plan or choose Use as plan on a completed reply. Edit the text and
check the displayed local destination. Save plan keeps just that note for the
project. Replace plan replaces it after a revision check. Cancel discards the
draft. The plan is plain text inside a private JSON record in the same app
profile as Direction. It grants no approval to edit files or run commands.

View plan shows the full note after reopening. Build from plan includes that
record in the review sheet alongside Direction and the current root listing.
Send starts a new conversation. Ordinary Build and Maintain omit the plan.
Follow-ups in a conversation begun from the plan include it again.

## Showing project evidence

After a completed answer, choose File outline and enter a project-relative
Markdown or Rust path. Read locally reads that one UTF-8 file under the
existing search limit of 1 MiB. Markdown headings or supported Rust names
and their original line numbers appear for local review. This is a snapshot.
It cannot show function bodies, prove behavior or establish test results.
The Rust parser skips macro-generated items and does not run project code.

Add to reply copies the displayed outline into the editable draft. Check for
sensitive names, remove anything unnecessary, then Review reply. Only Send
shares the reviewed request. A change on disk does not update that snapshot.
Reopen File outline to take a new one. The path and type checks share the
search reader's limitations under concurrent filesystem changes.

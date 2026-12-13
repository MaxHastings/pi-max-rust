# Pi-Max Rust Alpha

Personal macOS 26 preview. Open a folder to ask a question. Project files
works before the first question. Review question shows the exact prompt
including only the question and evidence you put in the draft. It does not
include Direction, the plan, a folder listing or earlier turns automatically.
Use Reply to continue a conversation and New question to start separately.

Save a project direction to request suggestions. Build and
Maintain prepare read-only requests using only that direction and the immediate
entry names from Rust project inspection. Review the full prompt, destination
and model. Cancel discards it. Send makes one request. Responses are untrusted
text. The app has no command runner or project editing tools.

The conversation shows actual response progress and provisional answer text.
Scroll up to pause following, then use Jump to latest to catch up. You can type
during a run. Stop reply discards the active turn locally and lets you continue
from the last completed exchange. It keeps your new draft or restores the
submitted question or reply if the draft is empty. Stop cannot retract a sent
request. The server may continue processing it and the connection may wait
for the next update or timeout. Nothing is queued or sent automatically. Once a turn completes,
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
draft. If another save intervenes, choose Compare with saved plan. Your
draft stays editable beneath a read-only copy of the saved version. Combine
the parts you want manually and choose Replace plan to save. A further
change requires another comparison. The plan is plain text inside a private JSON record in the same app
profile as Direction. It grants no approval to edit files or run commands.

View plan shows the full note after reopening. Build from plan includes that
record in the review sheet alongside Direction and the current root listing.
Send starts a new conversation. Ordinary Build and Maintain omit the plan.
Follow-ups in a conversation begun from the plan include it again.

## Showing project evidence

Open Project files from the message box. Folder names lists a single
directory without reading file contents. It skips links, hidden entries and
target. Choose Outline for Markdown headings or Rust declarations. The
parser skips macro-generated items and never runs project code.

Find in folder searches visible files under a folder you name. Specify one
exact extension and a literal search term. A–Z match a–z by default. Turn
on Match case for exact capitalization. Type a dot for the entire project.
Search locally reads matching file types recursively and returns locations
only. It skips links, hidden entries, target, files at or above 1 MiB and files
it cannot read as UTF-8. At 200 hits, narrow your search. The displayed
locations can be added without the search term or any code. Choose a match
to read the current line and up to four lines on either side locally. If the
term is no longer on that line, search again. Nearby lines may have changed.
Switch to Line range to adjust the selection starting at the matched line.

Keep excerpt stages the exact preview in this sheet while you inspect other
matches or run another search. Review kept lets you check and remove excerpts.
Add kept only appends just those snapshots to your draft, excluding any
unkept preview. Cancel discards all staged excerpts. Nothing is sent until
you review the complete request and choose Send.

Find text and Line range show up to ten numbered lines from a named file.
A literal search is case sensitive. Narrow the selection if there are more
than ten hits. Each explicit local read opens one UTF-8 file under 1 MiB.
Review the path and every line for private information before sharing.

Add to reply copies the displayed snapshot into the editable draft. Check for
sensitive names, remove anything unnecessary, then Review reply. Only Send
shares the reviewed request. A change on disk does not update that snapshot.
Reopen Project files to take a new one. The path and type checks share the
search reader's limitations under concurrent filesystem changes.

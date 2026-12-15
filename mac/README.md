# Pi-Max Rust Alpha

On first launch, choose **Open project** or use **Enter path** for a
folder such as a hidden checkout. Opening the folder stays local.
Use **Find files** (⌘P) to browse or edit. The local-only build also supports
Direction, objectives, plans, saved conversations and Cargo checks.

The sidebar lists open threads, with a pencil beside unsent drafts. Select
a thread to switch. The header uses the same title, preferring the
saved name and then the first request. Unsent words stay out. Use the
bookmark to save a thread. Open a saved thread directly under **Saved**.
Expand **Direction** to edit it or manage objectives. Use **⌘⌥S** to hide
or show the sidebar. The folder at the bottom switches projects.

With a model configured, type a change and choose **Build** (⌘B) to
review a task. On a blank project, **Build** before typing opens the task
editor. Press ⌘Return there to review, or **Back
to chat** to keep the words in the conversation. Neither starts the agent.

For conversation, type a message and press **Send** (⌘Return).
Qwen gets your message, including any text you pasted or added to it.
This asks for a read-only answer without opening files or including
Direction. The next message continues the exchange. **Tools (+) → New
question** starts fresh. The line below the composer tells you what goes with the message.
Hover over it to see the model and destination. Use **Tools → Preview
message** to inspect the exact request. Selecting a saved plan requires
review before sending.

**Make task** starts an editable task with your own message. The reply stays
in the thread. Choose **Include answer** to attach it. If you already have
a draft, **Make task** attaches the answer without replacing your words.
**Discuss** selects one result as background for a
question, including a historical turn after reopening. Check the selected
text before sending or choose **Remove**. A saved turn can contain code.
Neither action restores earlier permissions. Look under the ellipsis for
earlier answers, copying and **Use as plan**.

Use **Maintain** for a read-only project review or **Tools** for project
files, investigation and individual edits. Tasks, progress, diffs and
proposal checks appear in the thread. Each read, search and draft edit
appears as the task proceeds. Scroll up to stop following new activity.
Qwen can add brief, labeled notes about a finding or an edit. These are
model statements. They never authorize a change or prove a check passed.
Within a task, Qwen can see its last three updates again when there is
room after current evidence. This helps it track unfinished work without
losing source lines. These reminders expire with the task.
During iterative tasks the thread also shows what Qwen searched for.
Consecutive reads of the same file share a row. Each range lists the
lines returned. A partial read stopped at the result limit. A repeated
read added no new lines. Consecutive empty searches share a row showing the latest phrase.
Hover over the count for the other phrases. Expand a long search to
see its full list of paths and counts. These labels stay in memory
and are omitted from saved activity. The same text can still appear
in code, model messages or the detailed request.
Draft line counts compare the current version with the original file.
When several files change, the row below the latest file shows the
total additions and removals across all current drafts.
When an edit arrives, expand **Draft** below the activity to inspect
the current diff while work continues. Opening it keeps that file in
view as other files change. Select **New edit** to follow the latest
file, choose a file from the menu or collapse the diff to follow again.
Reads and searches appear live. **Activity** folds longer lists of lookups
when the task ends. Expand it to see their order. The latest step, Qwen
updates, draft changes, check results and warnings stay visible. Choose
the retry count to show automatic response format retries in place.
The current diff preview is in memory only and disappears when the task
stops or enters review.
Only Apply writes a proposal to the project.

After Apply, a typed Build or Maintain, a task from chat or a retry of
the latest live task can point Qwen to the last verified save in that
thread, even after a question or failure. The preview shows this hint only when
the new file list already includes every changed file and the bytes
match the verified save. No earlier chat or authority carries over.

Use **Refine direction** to review a single request with only the current
direction, including unsaved edits. The reply stays outside the conversation.
Compare it with the original, edit the proposed wording to answer any open
question, then choose **Keep original** or **Use draft**. Undo refinement
restores the prior text until you type or save.

Open **Objectives…** below Direction to add, focus, complete or reopen
objectives. The button shows the selected focus or the number of open
objectives. **Build** and **Maintain** use the focused objective alongside
Direction. **Let Pi choose** includes all open objectives instead. Completed
items stay local. You can start with an objective alone.

To bring over an existing project, open its original folder, then open
objectives and choose the Electron profile folder. **Preview import** reads
only that project's direction record. Compare both versions before **Import
into Native**. Reopen objectives for **Undo import**, available across
restarts until the next direction or objectives save. Native stores its own
copy. Electron retains its original data. Sessions, credentials, grants and
project files are outside this import.

**Save & Build** and **Save & Maintain** save first and then show the request
for review. Canceling the request leaves your direction saved.

Build and Maintain prepare a local preview automatically. Native scans
up to 32 folders deep and previews up to 8 MiB of eligible sources.
Use **Start task** or **Allow and propose** to share the request. You can
also press ⌘Return in this preview. No model request runs on opening it.
Use **Inspect request and files** to see the first request and snapshots.
Use **Change request** to exclude private files or edit the focus.
To restrict local reads in advance, turn on **Choose files before
Build or Maintain** in **Tools**. It resets when you leave the project.

Qwen can search all the files in the preview. When the full index is
large, the first request includes only a short guide and possible
starting points. Qwen can look up more paths by name or page through
the index, then read specific lines. Knowing a path does not count
as inspecting the source or authorize an edit.

If the project exceeds the preview budget, Native favors paths that
match your task and files near the project root. Automatic previews
reserve up to 512 KiB for relative names so that a saved task can
retain its retry paths. They skip non-UTF-8 files and unsupported
text such as CRLF. A partial preview shows the included count and
total. It can miss relevant code. The remaining files stay outside
this request. Use **Change request** to adjust the selection if needed.

For a specific objective, type it in the composer. Choose **Build** for
a change or **Maintain** for an issue. Both use your message and any
Direction, leaving prior chat out. With no Direction, **Build** uses your
words directly. Review the task and its scope. **Start task** lets
Qwen prepare an iterative draft of up to six files. You can limit editable
files or turn off **Allow edits across files** under **Change request**. It skips
the suggestion request. **Include saved plan** carries the plan selection
into the task. Cancel leaves the original message in the composer.
**Send** still asks an ordinary question without Direction.

With an empty composer, **Build** looks for a next step toward Direction.
**Maintain** looks for a concrete problem even with no saved direction.
Both start with a read-only source investigation. **Allow and propose**
lets Qwen group up to four reads or searches of those snapshots in each
request. It can recommend a complete task that spans files, citing a line
it inspected, or explain why the evidence is insufficient. Citations give
you evidence for the suggestion. You decide the scope for the later task.
If a suggestion fails a text or citation check, Native can use one remaining
request to ask for a corrected conclusion using only the same evidence.
A name list or an empty search alone cannot support a conclusion. If Qwen
tries to finish without inspecting a nonblank source line, Native can ask
once for a lookup within the original request limit. If the evidence stays
empty, Native reports that the review was inconclusive. No edit grant exists
during discovery.

Choose **Give me another** on a source recommendation to look for an
alternative. Review the editable focus, including the earlier suggestion
to skip, before reading the same paths locally. Review the new snapshot
and request before sharing. This is another read-only investigation. Both
suggestions remain in the thread. You can return to the first even if you
change Direction or switch threads.

Edit a fresh suggestion directly in the thread. **Try this** reads the
same files again locally and opens the current request for approval.
**Back to task** opens more options. Reusing prior excerpts is optional and requires
unchanged files. Review permissions before **Start task**. This can produce
an in-memory draft. Ordinary Start grants no permission to run commands.

During a task the status line shows the time and additional requests
available to Qwen. A retry counts as a request. Local checks use the same
clock. Once the budget is exhausted the current reply may still finish.

### Check and fix during a task

Select **Check and fix** to preview commands and local inputs before
**Start & check**. Native offers offline Cargo project tests for Rust and
Swift compilation for a supported module. In mixed projects, the arrow
beside **Check and fix** lets you preview just Cargo or just Swift without
reading both sets of inputs first. If the approved tools cannot cover every
draft, use the individual checks in review. Ordinary Start runs no commands.

Qwen can request checks while working. Submission also checks unverified
drafts. With 45 seconds or less left, or on the last turn, Native can
start the first approved check without waiting for submission. After
a failure, it can also recheck a changed draft near the limit, allowing
for the time the previous check took. Neither extends the budget or marks
unfinished work complete. In each of three rounds, each matching tool can
run once on changed inputs. Cargo runs `cargo test --offline --locked --all-features` and Swift
runs `swiftc -c` on separate sandboxed copies. Rust build scripts,
dependencies and tests can execute. Only use trusted projects. Native keeps
source copies and local test output. [Compiler files are temporary](#check-storage).
Stopping can leave files and helpers behind.

By default Swift compiles the module and proposed tests. If the module
has one listed test under `tests` or `Tests` with `@main` on its own line,
you can approve running that test in a separate sandbox. No test edit
is required. By default Native links the test with proposed Swift objects,
excluding other files with `@main` as the first word on a line.

For standalone tests with fixed dependencies, list the required Swift
filenames in a single line in the test, for example
`// Test sources: Changes.swift Helpers.swift`. Use space-separated names
from the parent module in the task. Paths, flags, duplicate names and app
entry files are rejected. The Run option shows the selection. **Inspect
inputs** lists the exact files for linking. Native links only that test
and those sources, including unchanged ones. It compiles the other module
files too, so a broken app entry still fails compilation. A draft cannot
change the approved list. An excluded dependency can still fail to link.

This runs project and draft code. Review identifies an existing or revised test
and distinguishes compilation, linking and program exit. Saved input
comparisons include the test even when it had no edits. A later successful compile leaves
a failed program unresolved until that same test runs successfully.

Review the commands, inputs and digests. The list can include files outside
Qwen’s read list. Each failed command in the first two rounds can send up to
2,160 bytes of output to the same provider. This may include private data
from any input. The excerpt stays available across edits until the next
attempt. If time and requests remain Qwen can repair and resubmit.
Permissions expire with the task. Only Apply changes working files.

Native rechecks the preview before launching each command. A changed
draft or changed input invalidates the corresponding result. An earlier
failure stays unresolved until a matching recheck. An exit code alone
cannot establish test coverage or app behavior.

Open **Check results** to see the commands and local output for the
reviewed drafts. If one current failure has a suggested excerpt,
even after a manual check or an interrupted task, you can preview a fix
directly from the diff. **Fix & recheck Cargo** and **Fix & recheck Swift**
also preview fresh inputs for the same project tests or Swift compilation.
Review the diagnostic and drafts before **Start & check**. Clear **Check
and fix** to use **Start fix** without commands.

Library-only tests, standalone programs and mixed drafts use **Review
Cargo fix** or **Review Swift fix**. Choose checks explicitly in the new
request. No earlier permission carries over. **Inspect request and files**
shows the full prompt and sources. To add your own feedback, choose
**Request fix** in **Change options**. With multiple failures, choose the excerpt
in **Check results**. Inspect the task, drafts and excerpt before sending.
The raw log is available during the open review. Saved conversations
keep the summary, excluding the raw log.

## Saving and continuing conversations

Use **New thread** (⌘N) to work on a separate question or task in the
same project. Choose an open thread in the sidebar to return to
its transcript, draft and reply context. Direction and plan belong to
the project. An old answer can refer to an earlier version of either.
Check the next request before sending. Finish the current request or
review before switching. Only one thread can run at a time.

Before quitting or opening another folder, Native offers to keep unsaved
work. **Stay** returns to the workspace. For one unsaved thread with no
Direction edits, **Save and quit** or **Save and switch** keeps the whole
thread and its draft. Check the thread number and title. It can be a
background thread. To save only part of it, choose **Stay**, open the
thread and use **Save thread**. With multiple threads or Direction edits,
select the items to keep. Check the suggested titles. When a new
request is available, Native suggests a title from it locally. Each thread saves
the displayed text including unsent guidance and the workspace draft in
the project archive on this Mac. To retry later, choose one task or suggestion
in a selected thread and review its wording and input paths. This is off by
default. Deselecting a thread also clears its retry choice. Separate
attachments and check excerpts are excluded. A draft from an edit request
reopens as plain text. Permissions expire. Unselected changes close without
saving.

Direction saves first and ends Undo import. The selected thread snapshots
save together. If that step fails, Direction stays saved and the threads
stay open. **Save thread** (⌘S) offers the current thread with a suggested
title. **Choose turns** lets you inspect the full text of any turn or
save a subset. Suggestions follow the selected requests until you edit
the title yourself. Check for sensitive data, including diffs, output, filenames
and pasted evidence. An unsent draft has a separate checkbox, selected
by default only when the thread has no turns.
**Save on this Mac** appends a snapshot to an unencrypted file. Expand
**Storage location** to see where. **Retry options** can include one task.
There is no automatic transcript saving or deletion. Each snapshot accepts
up to 256 turns and 2 MiB of plain text. The project archive holds up to
256 snapshots and 16 MiB including encoding. An unreadable archive, a
replaced folder or a concurrent update can prevent saving.

With the sidebar hidden, an empty thread offers **Open saved thread**
for the latest snapshot. Choose a saved title in the sidebar to restore its visible
turns and original draft alongside your current work. The old thread keeps
its own draft. Earlier failures and writes are historical text. They confer
no permission, current check result or model context. Review a fresh
question or select saved turns explicitly to share them.

To revisit a recommendation after quitting, select its turn and choose
**Remember suggestion and input paths for review**. Inspect the exact
wording, which may be shorter for long suggestions. **Review suggestion**
reads the listed inputs locally and previews a new task. Choose **Change
request** to edit it first. Previous excerpts and permissions stay out.
Only one set of details can be saved per snapshot.

To return to a specific task, select its turn. You can include other turns
such as corrections, check results and follow-up questions. If several
selected turns have retry details, **Remember for later** defaults to
**Transcript only**. Choose a task or suggestion by turn number to
preview its exact goal and input paths. You can switch choices without
changing the transcript. Changing the selected turns clears the choice.
With exactly one retryable task,
**Remember task wording and input paths for retry** adds the displayed
goal, existing input paths and any limits on editable files to this
snapshot. Review them before saving. It does not add file contents. The turn itself may still
include code, output and paths.

Use the magnifying glass beside **Saved** to search titles, saved drafts
and turns on this Mac. Results update as you type and ignore case. Choose
a turn to open the snapshot at that position. Clear the phrase to see
all saved threads. Searching grants no model access.

On reopening a long task, expand **Saved activity** to see the original
steps. Check results, warnings, diffs and write receipts stay in the
thread when routine activity is folded. These are historical records.

Opening a saved thread reads no task files. **Review retry** shows the
number of local files. Hover to see their paths. Choosing it reads fresh
copies and opens a new preview. Nothing is sent until you approve it.
An unsent message stays separate in the composer.

Saving a different conversation leaves an open retry usable. Native checks
the original entry, including the saved task and editable files, before
reading those paths. If the entry changed, reopen it. If a file is missing,
linked or no longer fits, start a new task with a different selection.
Choose **Change request** to edit the goal or review the original list.
**Read saved paths locally** refreshes the preview after your edits.
Retries start without historical turns, plan, attachments or old permissions.
If you narrowed the editable files, **Read same files locally** and
**Review retry** keep the other paths read-only. A new preview shows
the editable targets before Start. Choose a fresh file selection to change
this boundary. Older snapshots without limits show all paths for review.
Editing across files and creating a new source require fresh choices. Include
any guidance you still need in the goal.

To share multiple turns, open the menu beside a saved title and choose
**Choose turns for a question or task**. The saved draft, if any,
starts in the editable question box. **Use text as draft** transfers just
that text to the workspace. **Review question** previews a new conversation
with the selected history. **Create task** uses the selection in a new
iterative task and asks for a fresh source scope. Source name suggestions
omit historical turns. Check the complete first request before allowing
lookups. Shorten the selection if a request would exceed the prompt limit.

These are text snapshots. A saved decision, check report or diff has no
authority over current files. No live sessions, edit permissions, command
grants or provider credentials are restored. Use a paused review for
a pending proposal or a plan with comparisons for verified writes.

## Git changes

Choose **Read Git changes** under the project name to run local Git
status in the workspace. This view includes work from other threads and
tools. Git can read private project files and history. Nothing here is sent
to the model, saved in the thread, staged or applied.

Select a file under **Staged** to compare the index with HEAD or under
**Unstaged** to compare the working file with the index. Each click runs a fresh literal
path diff. The list is a snapshot. **Refresh changes** replaces it and
clears the comparison. **Back to thread** drops both. Untracked items and conflicts
show names only. Renames appear as separate paths. Submodules are skipped.

In a diff with multiple hunks, click inside the diff and press **⌘]**
for the next change or **⌘[** for the previous one. Navigation wraps
at the ends. The original selection stays available for copying.
The diff’s contextual menu also lists the shortcuts.

Requires Xcode Git and a regular checkout with a .git directory at the
selected root. Linked worktrees are unsupported. The read-only sandbox
blocks external commands and network access. A required filter, non-UTF-8
output, control characters in a name, a result over 512 KiB or a command
taking more than six seconds can prevent a comparison. No unsandboxed retry.

## Finding and opening files

Press **⌘P** or choose **Find files** in the sidebar. The file browser
opens in the workspace and lists names and metadata locally. Start typing
immediately. To limit the list, enter a project subfolder and choose
**Refresh paths**. Search by filename or several path fragments
in any order. A–Z match a–z. Exact names and stems rank above partial
matches. A single term of at least three characters can also match
abbreviated paths. For example, `dskbrs` matches the letters in
`src/desktop/investigation/browser.rs` in order. Literal matches come
first. Multiple terms still require literal matches. The first 80 results appear. Press Return in the filter to open
the first result or choose a path.

Opening a file reads that snapshot into memory. **Find next** looks for
exact text and wraps. Enter a line number and choose **Go** to mark a
line. Page through the numbered text or use **Add nearby lines to draft**
to append the marked line and up to four lines on each side. **Ask to edit line**
uses your draft as an editable instruction and sets the file and focus
line. Review reads from disk again. Nothing is sent without a separate
request review.

For a direct change, choose **Edit locally**. The full text of the open
snapshot starts in the editor. Your chat draft stays separate. Preserve
the final newline convention and choose **Review my changes**. If the
file has changed, cancel and refresh paths. Review the diff and check
the proposal before applying. Only Apply writes the project file.
Local editing, review and Apply work without a model request.

**Refresh paths** replaces the local list and clears the open snapshot.
Closing the browser drops the list and file. The browser skips hidden
entries, links, empty files, files over 512 KiB and common build folders.
It accepts UTF-8 LF text and searches up to 32 folders deep, 150,000
entries and 16 MiB of names. A changed file can require a refresh.
The browser index is separate from task permissions.

## Inspecting sources before a proposal

For a project without sources, open Build and choose **Direction and
names only** before editing the focus. This previews one request with
Direction and top-level names. A suggestion here can only use that context.
Choose **Inspect sources** in that preview or in Build from plan to switch
to read-only source investigation without sending the pending request.
Review the selected files before **Allow and propose**. Choose **Review
task** on a source suggestion to decide what to ask Qwen to implement.

Build from plan includes the saved plan as untrusted background on each
investigation request. Check the full first request before sharing.
A long plan can reduce the number of lookups or leave too little room for
evidence. Build and Maintain omit it. A retry or clarification starts with
the plan revision used for that task.
You can switch it off before previewing.

## Choosing what Qwen can investigate

In an investigation or task, **Review source files** and **List source names**
scan locally from the project root or the folder you enter, up to
32 folders deep.
Both look for common source types and Markdown and TOML unless you specify an
extension. Both skip hidden entries, target, node_modules, vendor, build and
dist during traversal. Narrow the folder if the scan exceeds 150,000 entries
or 16 MiB of path names,
or filter by extension if the request exceeds 16,000 bytes.

Use **Review source files** to search across folders without a preliminary
model request. Nothing is selected by default. **Filter paths** narrows
the list locally. **Only matches** selects just the visible files.
**Add matches** adds the visible files to your
selection. The total includes selected files outside the filter. Choose
**Show all** to review them or **Clear selection** to deselect all files.
Review the list, exclude
sensitive files and choose **Read selected locally** for up to 8 MiB
in total. Files over 512 KiB and empty files are omitted from both lists. Inspect the snapshot before allowing any disclosure. Qwen can
then search across all selected files, including ones whose names give
little indication of what they do. Choose Start over to change the set.

To have Qwen choose a smaller set (up to 12 files and 512 KiB), use
**List source names**. Review the exact request before **Send names and goal**.
This optional request shares the task or question, relative names and sizes, which can
themselves be sensitive. From Build from plan, **List names with plan**
also shows your saved plan. **Send names, goal and plan** includes it so
the model can choose files relevant to the next step. Choose ordinary
Build to omit the plan. Neither option attaches files or test logs. Qwen
suggests file numbers from this list. Deselect unwanted suggestions. If
Qwen missed a file, **Choose from full list** keeps your checked items
and opens the original list with local filters and selection limits.
It makes no additional model request and reads no file contents.
**Read selected locally** checks the chosen files against that list.
Changed or unavailable selections can require a fresh list. Review the resulting snapshot separately before authorizing
any investigation. Back returns to manual selection with your draft intact.

## Investigating a question

Type a new question with Include saved plan off and choose **Ask project**.
For a direct read, choose one project folder and one extension. Read locally takes a snapshot
of the matching direct children. No network call happens at this stage.
Use Add folder to include another folder or extension from this project.
Each Read locally keeps earlier snapshots unchanged. Back to review keeps
the previous scope after a failed addition. Start over drops all snapshots.
Each folder can contain up to 500 entries. The combined scope is limited
to 12 ordinary UTF-8 LF files totaling 512 KiB. Hidden paths, target,
links and nested files are excluded.

Review the first request and choose file names to inspect the snapshots.
Cancel discards them. Allow and investigate authorizes the configured model
to receive the question, names, line counts, locations of matching words,
selected Rust declaration names
and **any lines in this snapshot** through automatic follow-up requests.
Use a narrow scope without secrets. This starts a separate investigation.
Direction, plan, other turns and subsequent changes on disk are excluded.

On mixed-language projects, Native can point Qwen to matches for words
from your goal across the approved files. The first request shows up to
eight file numbers with matching words and their first line numbers.
Only Rust files in this shortlist are parsed for matching declaration
names. Qwen can search and read all approved files. It must still inspect
the code.

Qwen can search literal text, request numbered lines or end the search.
Rust answers from memory without command or write access. At most ten
lookups precede the final answer. The first request stays under 16,000
bytes. Later investigation requests repeat the earlier results, including
the first lookup, up to 40,000 bytes per request. The same limit applies
when you review an explanation or clarification with those results.
No new investigation requests start after 90 seconds. Stop reply cannot recall a request already in
flight. Live and completed activity show the relative paths and counts of
lines prepared for each request. A crowded search shares its space across
matching files and reports matching file numbers, counts and first line
numbers when they fit. Qwen can narrow the same literal search to one
file. A location without source cannot support a proposal. Only direct
reads of current lines can extend an iterative edit. Search
phrases and source lines stay out of the saved activity summary. Expand Latest investigation
request to see the evidence prepared for the most recent call, including
after a stop or failure. Delivery of an interrupted call is uncertain. Results can
be incomplete and citations can be wrong. The next question starts fresh.

**Retry once** starts checked for a fresh automatic Build or Maintain
preview. You can turn it off before starting. Manual selections,
retries and reopened tasks start with it off.
When enabled, Native can resend the exact request once if the stream
breaks or the provider signals an internal server error. The first request
may have reached the provider. The repeat discards partial text and uses
the same snapshot and response format. Activity shows each attempt.
One retry is shared across the investigation and any authorized drafts.
It consumes a remaining request within the same time and byte limits.

If the latest read-only Build or Maintain review fails, **Retry Build**
or **Retry Maintain** opens a fresh preview with the original focus.
Native rereads the same paths and drops the old excerpts. No model call
runs until you approve the preview.
A slot reserved for the final answer cannot be used to repeat a lookup.
Stop, refusals, unknown errors, rate limits and invalid replies do not
trigger this repeat. No permission carries over to another task.

During a task, if a JSON proposal has invalid fields but only proposal
keys, Native may spend one remaining investigation request to ask for a
fresh proposal using the completed evidence. This ends investigation
lookups. Native discards the rejected values and validates the new reply
against the same inspected lines and draft permissions. It cannot extend
the time or request limits. Invalid JSON, unsupported actions, attempted
lookups mixed with proposals and refusals do not start this recovery.

If the investigation stops or fails after preparing a request, choose
Retry answer to review a single explanation request. This reuses the
question and evidence from the latest request, even if files have since
changed. The request may contain only a catalog if the search stopped
early. Send shares the reviewed text again. It makes no new project reads
or lookups. A completed retry starts a chat with that evidence.

## Iterative tasks

A typed **Build** task already uses the iterative workflow. After a
read-only recommendation, edit the suggested task if needed and choose
**Try this**. In the manual workflow, **Work iteratively** and **Allow
edits across files** let Qwen draft changes to up to six approved files.
Turn off **Allow edits across files** to limit the draft to one file.
By default the agent can draft in any file in the reviewed list. Choose
**Limit edits** or **Choose editable files** to restrict changes while keeping
others available for reading. **Review limited request** replaces the broader
request. The new preview lists eligible files and adds a restriction to the
prompt. Rust enforces it on every edit, including after guidance. A reserved
new file remains eligible. Include every staged file when continuing a draft.
Before **Start task** on a fresh request, **Change editable files**
reopens the current selection. Filter by path to find another file.
Selections outside the filter stay checked and count toward the total.
Review the updated list before starting. Each revision invalidates the
old request, even if you later select the same files. Only the existing
snapshot is available. Start over to include other sources. Limits
inherited from a previous task stay locked, and continuing a draft
does not allow changing a confirmed selection.

**Start task** lets Qwen alternate searches, numbered reads
and edits to an in-memory copy. The model can revisit either draft after
working on the other. Each request can include the goal, the approved
attachments, source lines, current diffs and local Rust or JSON parse
results. A parser cannot verify behavior.

For a fresh task across files, **Allow one new file** starts checked when
the automatic preview offers it. You can turn it off. It lets Qwen choose
one unused name beside a listed source in a project subfolder. The new
file must have the same lowercase extension. The preview lists eligible
types, including Swift, Python, JavaScript and TypeScript when present.
Rust siblings require src/ or tests/. Names use letters, digits and
underscores before the extension. Qwen can check availability but cannot
read the contents of unlisted files. Limiting edits removes this option.
Permission expires with the task. Continuing keeps just the proposed path.

To specify the path yourself, use **New source path** before reading the
snapshot. Choose an existing subfolder. For Rust, choose a path under
src, tests, examples or benches. No directories are created. The path
is sent with the task. A new file counts toward the draft limit.

**Start & check** can compile new Swift sources beside approved module
inputs and run them with an approved Swift test. Cargo can execute new
Rust code on its copy. A new file cannot replace an existing input.
Other languages have diff review and Apply. If the selected tools cannot
cover every changed file, automatic checks skip the whole draft.

Review the new file and any related edit together. The draft is included
in compatible check copies. Only Apply can create the file in your
project. It refuses an occupied path, including a link. When a change creates a file,
Native creates it first and then replaces the existing files.
A partial save can leave just the new file in place. Inspect any recovery
notice before continuing. Checks on paths and directory identities are
best effort against concurrent changes. Use a trusted working folder.

An iterative task can start up to 40 requests of 80,000 bytes each in
ten minutes. This gives slower edits and checks more time under the
same request cap. With **Start & check**, Native allows for a full request
timeout when deciding whether to check a draft near the deadline. **Explain evidence** can reuse the last task
request under a separate preview. Ordinary investigations and file
corrections retain their smaller limits. Qwen
can group up to four searches or reads per request. A read with an
explicit end line can use the group's full 24,000 bytes of results.
Smaller lookups get their share first. Searches and reads without an
end line use up to 6,000 bytes each. A search-only group shares 6,000
bytes in total. Each response is requested as JSON. The limit
is 1,800 tokens, or 3,600 with a current read. If the provider cuts off
a reply at its output limit, the next draft requests with a current read
allow up to 6,000 tokens until the next accepted edit. Native discards the
incomplete reply and validates each complete object before acting on it.
Native reads up to 4 MiB per stream, including repeated provider
metadata. The total answer text and any single event must each fit in
1 MiB.

The current request repeats the approved task after the file excerpts.
Nested reads of the same version share one excerpt. When a read adds
no lines, activity says so. Partial overlaps and separate ranges stay
distinct. After two consecutive rounds of empty or repeated lookups,
Native points this out to Qwen. Qwen decides how to proceed.
Search results cannot replace a direct read.

Each edit replaces one or more ranges of numbered lines from current
reads of the same file version. Ranges may arrive in any order.
An overlap rejects the entire edit. Qwen can also correct invalid lines,
oversized replacements and empty-file proposals within the same task.
The last valid draft stays available at its current version. Search hits
cannot authorize edits.
After an edit, earlier results for that file expire. Native refreshes
up to four changed ranges in the new draft with at most four previously
read lines on each side. Unrelated ranges require a fresh read.
Only numbered lines that fit in the current request
can be edited again without another read. Older results can
also expire to make room for new evidence. When space runs low, Native
favors current reads over older search results already shown to Qwen.
With spare space it can list up to twelve earlier reads of unchanged
original files from this task by file number and line range. These
locations neither restore expired text nor allow edits. With room left,
Native also lists current file numbers, versions and line ranges eligible
for edits beside the next decision. The list excludes search hits,
read-only files and expired reads.
An identical lookup already
in context moves to the end without duplicating the result. Each follow-up
indicates how many turns have been used and whether any changes are staged.
Only original source excerpts
sent in completed requests can be reused for a later task.

Qwen can submit a final edit with its explanation in the same response.
When a task permits multiple draft targets and only one file has changed,
Native can use one remaining step to ask Qwen to check the full outcome,
including callers and tests. Qwen may finish with a single change.
You can still pause after that edit. A rejected
edit cannot submit an older proposal. A separate finish remains available
even when a draft has a parser warning. Review the actual diff and choose
which checks to run.

Native discards malformed actions in full, including a group with a
zero, non-numeric or reversed lookup position. A file number outside
the approved list rejects the whole action before any lookup or edit.
Native shows a brief reason and asks Qwen for a fresh action with
guidance specific to the rejected format. The rejected response stays
out of the conversation and subsequent requests. Qwen can retry up to
three times in a row with the usual reply size for its current reads.
A well-formed, supported action resets this count. A transport retry
or a truncated response neither resets nor consumes a format retry.
Native discards truncated replies and asks for a smaller action. It can do this a second time only after it accepts
a new edit. Each attempt counts against the request limit, as does the
optional transport retry. A local range or version error can also prompt
a new read or revised edit within the same limits.

Use **Pause after step** to see the next completed action and any staged
diffs before another step. A blocker from Qwen also pauses the task. A
request in progress can finish, fail or use a previously authorized retry.
The original clock keeps running. **Continue** proceeds unchanged at a
manual pause. **Send guidance** shares your note with Qwen on subsequent
requests in this task. The note becomes part of the edit request. It
cannot authorize more files, commands, time or writes. A question from
Qwen needs guidance to continue. **End and review** stops further work
and opens any staged changes as unfinished. **Stop reply** discards them.
A live pause is in memory only. Closing the app ends the task.

A completed draft opens ordinary review. If a provider error, incomplete
or ambiguous action or exhausted budget interrupts the task, Native can open the
last staged edits with an **Unfinished task** warning. These changes
may address only part of the request. No partial stream or rejected
edit is included. Stop cancels the whole run.

Test a copy, inspect both the diff and full proposal, pause for later,
discard, or approve the exact changes. An unfinished task stays labeled
even after a successful check. A check does not establish completeness.
Pausing stores a review locally only with your permission.

For interrupted work, **Continue task** opens a fresh preview with your
request, accepted guidance and the unapproved drafts. No extra message is
needed. Inspect or change the request, then choose **Start from drafts**.
Choose **Request fix** in **Change options** to give more feedback.
You can still review, check or apply the unfinished draft instead.
When pausing a multi-file task, you can save the source paths and edit
limits with the request. Clear the source list checkbox to omit them.
On return, **Continue** shows how many local files it will read. Choosing
it prepares a fresh preview of those exact paths, including the original
read-only restrictions. New files elsewhere in the project stay out.
You can go back to the change without sending. If a source moved,
use **Change request** to continue with just the drafts or choose other
read-only context. Without a saved list, the initial preview covers only
draft files. Earlier permissions and test access expire.

Qwen can undo a draft by restoring the exact original lines and continue
within the existing task. Old reads and versions expire. The file still
counts toward the approved file limit. An undone draft cannot be applied.
When a correction stops without a new draft, the earlier diff is reference
only. **Retry from project** can preview a fresh task after reopening with
your feedback, without carrying the rejected edits into the new attempt.

If a proposal check fails, inspect the suggested excerpt or choose
**Prepare correction**. For a live task, **Review task fix** opens the original task
with all unapproved drafts. The 2,400-byte
limit includes the command and status. Review or change the objective and output.
**Back to change** returns to the proposal without sending anything.
Edits to the attached output, including clearing it, carry back with you.
Native previews the same files locally. Inspect the originals, drafts and
first request. If you include check output, the preview also identifies
checks that failed or were interrupted on these starting drafts. This
record comes from Native. The excerpt is editable and other inputs
may have changed. Previous versions and pasted output alone cannot add
a check record. **Start from drafts** authorizes a fresh iterative attempt.
If Qwen tries to finish with the same files after such a failure, Native
flags the unchanged contents once and asks for a supported repair or
blocker within the remaining request budget. Check the result independently.
**Restart from disk** leaves the proposed edits out. A single-file
correction is also available through **Review correction**.

For other feedback on a live task, **Review task fix** also starts with
the unapproved drafts. Use **Back to task** to change that choice.
**Reconsider task** starts from disk for other proposals. Select **Use
unapproved drafts** to keep the current work. Original bytes of each target must still match.
Other files may have changed. No editable ranges, check logs or prior
approvals carry over. Sending retires the old review. A replacement needs
its own checks and approval.

When a review has no task list, including older paused reviews,
**Use unapproved drafts** requires a fresh source review. **Review draft
files locally** reads only the listed originals, including deeply nested
paths. A new file needs no other source. **Include other sources** lets
you select more context. Inspect the current files and drafts before
**Start from drafts**.
Only the draft files are editable. Extra sources are read-only, and old
lookups and permissions stay out. **Restart from disk** omits the drafts.

## Create task

Describe an outcome in Create task, or choose Use as task on a proposal
with a recognized final task line. Edit the description and select folders
as for Ask project. Read locally prepares a preview. Allow and propose
authorizes the bounded investigation above. By default Qwen can suggest one file
and focus line by number only after receiving that nonblank line. The suggestion
may still be wrong. **Retry task** reopens the wording and original list
of files in the same thread, even after working on a later task. Check the
list, read current files locally, and review before sharing. Earlier edit
limits still apply. The retry starts without earlier turns, plan, check
output or permission to create files. After a failed live task without
attachments, **Review retry** reads the same paths locally and goes
straight to a fresh preview with the earlier draft limit. For the same
task, it can point Qwen to the last four ranges it read in unchanged
files. These are locations only, available from the latest task in
that live thread. Editing still requires a fresh read. Check the
scope before starting. Change request lets you edit it. Use **Create task** to choose a
different scope. Explain evidence sends a
separately reviewed explanation request using the existing evidence only.

For a non-iterative proposal across files, choose **Allow edits across
files** before reading the snapshot. **Allow coordinated draft** permits up to two
targets from the selected snapshot. Both must have an inspected line.
Each draft has up to five requests within the same 180 seconds from
task start. The second can include the first diff. If either draft fails,
neither is offered. A single-file result uses the ordinary review.

### Reviewing changes across files

The list shows the file count, additions and removals. Select any filename
for its diff. The view menu switches to the proposed file, task details
or check results. **Conversation** returns to the messages above the review.
**Apply all** covers the entire list, including files you have not opened.
There is no need to click through every file to approve the set.

Qwen can suggest a first check. You choose what to run. Native tests the
supported Cargo changes together in one copy. Swift files must belong to
one supported module. For a mixed Rust and Swift proposal each preview
rechecks every original. The Cargo copy contains the proposed Rust files
and the Swift copy contains the proposed Swift files. Neither check links
the app or verifies behavior across the bridge.

Use **Request fix** to revisit the task. To correct one draft, select its
filename and expand **Correct only**. Check excerpts may contain details
from other files. Sending retires the previous approval for the entire set.
A successful single-file correction preserves the other proposals. Run new
checks before relying on the changed result.

Native stages every replacement and rechecks the originals before saving.
It saves the files in the order shown and verifies completed writes before
each subsequent save. An interruption can leave a partial change. Native
does not roll back over concurrent work.

Before writing, Native saves paths, file identities, original and proposed
fingerprints and any check warning in a local recovery record. It clears
the record after verifying the entire set. **Change options** can also
keep unencrypted copies of the remaining drafts. This is off by default.

If a record remains, choose **Inspect unfinished save** and **Compare
locally**. Native checks the named files. If the earlier saves still match
and the remaining originals are unchanged, you can inspect any retained
drafts. **Apply remaining changes** needs fresh approval and rechecks all
files. It writes only the remaining changes, without a model request or
command. A replaced file, missing draft or change since comparison can
prevent completion. **Clear record** forgets recovery data without changing
project files. Resolve this record before another multi-file save.

**Allow and draft edit** adds up to five drafting requests. No draft
request starts more than 180 seconds after the task began. Each request
is limited to 16,000 bytes and each draft reply to 3,600 tokens.
Native rechecks the suggested file locally
against the snapshot. Changed contents never replace the reviewed bytes.
Requests can repeat the task, attachments, suggestion, supporting excerpts
and the entire target file, or a focus of up to 40 lines on either side
of the suggested line for large files. When space permits, Native
extends this focus through Rust functions or methods that cross its
edges. A parse failure leaves the original focus in place. This does
not expand the lines in a manual **Edit file** request.

When space permits, Qwen can search and read the same snapshots while
drafting. In a task draft or a correction with approved task files, Qwen
can request up to four independent lookups together. They share a single
round’s result budget. Native rejects the whole group if any lookup is
invalid or mixed with another action. Grouping does not add model requests
or increase the byte limit. Native carries over complete reads of the target from this
investigation when they fit alongside the focus and another lookup.
These lines and new reads of the target are editable in the draft.
Search hits, other files and earlier tasks never extend the editable
range. Native verifies the reviewed original again before applying.
Qwen quotes the original lines and supplies their replacements. Each
quote must match exactly once in the editable lines. Native can send
a failed attempt and a matching, overlap or syntax diagnostic back for
repair. If a draft hits the output limit or returns malformed blocks,
Native can ask for a compact replacement within the same budget. It
discards incomplete output and never treats it as a proposal. Qwen can also work in stages on the updated draft in memory.
A further turn can finish the current draft or edit it again. No
intermediate draft is available to apply.
Once it does, no more source lookups are available. The same request
and time limits apply throughout. Review the combined diff against
the original file before applying.
No compiler, tests, commands or file changes are authorized by drafting.

You can follow the lookup and drafting activity in Conversation and
inspect the latest request. A failed draft leaves the suggestion
available for review. A successful draft opens normal file review.
Check the diff, test a copy, request a correction, apply or discard.
Each check, new model request and write needs its own approval from
this point. Revisiting an earlier task never restores drafting consent.

If the latest task with usable excerpts needs a different goal, choose
**Clarify task** on that turn. If the task failed after receiving evidence,
a clarification can reuse only rows from completed requests, even if the
last reply was malformed. Unfinished lookups stay out of the request. If the original task used
a plan, review the same plan again or deselect it. If the plan has changed,
Native refuses to substitute the new version. Omit the plan or reopen
the project and start from the current version.
Edit the goal and any attached output, then
review the request. Send makes one request with the earlier lookup rows.
It skips the previous proposal, unread file contents and new searches.
The rows may be stale. A revised
proposal must still point to an inspected line. Clarifying a task leaves
Direction unchanged and grants no permission to edit.

If the earlier lookups missed the relevant code, edit the goal in the same
sheet and choose **Read same files locally**. The last task with reusable
evidence keeps relative names and local SHA-256 digests in memory. Native rereads those
paths in the same project, including any replacements. A missing or linked
file blocks the refresh. New neighboring files stay out. Inspect the current
contents and first request before **Allow and propose**. This starts a new
bounded investigation. Cancel sends nothing. Back to task returns to your draft.

By default the fresh investigation starts without earlier excerpts. To
continue from earlier findings, select **Include earlier excerpts from
unchanged files** before reading locally. Native compares entire file
contents with the earlier snapshot using those digests. Only completed
lookups from matching files are eligible. It favors recent excerpts,
skips duplicates and reserves room for new searches. Review the count and
the exact excerpts in First request. Each lookup may resend them. The old
proposal, recommendations and digests stay out of the request. Qwen may
still request current lines from any file in the new scope.

Draft edit fills in the file and your original task without investigation
excerpts. When the task used a saved plan, its revision is selected for
the edit too. Deselect it to omit the plan. Review the full request before
sending. If you request a correction, it uses the plan shown in the initial
edit request even if you have since updated the note. Qwen’s proposed approach appears separately as untrusted
background in the request. Use Remove suggestion to leave it out.
When Qwen cites inspected lines elsewhere in the same file or in other
files, **Draft with
suggested excerpts** also attaches up to two earlier lookup results from
this task. Each includes the returned rows for the cited file in that lookup.
Check or remove them in Investigation excerpts before continuing.
Review edit reads the current file again and prepares a
separate request centered on the suggested line. The 16,000 UTF-16 unit
prompt limit still applies. Sending that request and applying the
resulting change each require separate approval. Task turns clear
with the conversation.

## Testing a proposal before applying

Failed or interrupted checks stay visible beside the approval controls.
**Apply despite failed check** accepts the exact proposal with those
failures outstanding. Each check clears its warning only after a successful
rerun of the same suite. A library check cannot clear a failed project
check. If a new check never starts, the previous result still applies.
A revision starts a new review with no check results. Before a completed
copy check, Apply names the missing test or Swift compiler result.
A local syntax parse does not count. Errors starting a check or losing
its status cannot clear an earlier result. Warnings about a failed check
or a syntax error take priority on the button.

When the requested proposal checks exit successfully with no outstanding
warnings, the diff returns automatically. Select the result beside the
check button for commands, summaries and local output. These logs stay
in the current review only. A successful exit cannot establish coverage.

### Mixed Rust and Swift proposals

**Check both** shows the Cargo suite and the Swift command with both
input lists. **Run both checks** approves one Cargo run followed
by one Swift compilation of the same proposal, even if tests fail. Each
uses its own retained copy and sandbox as described below. Native checks
both input sets again before each launch. Stop, a change in either set
or losing the first check's status cancels the remaining launch.

Review both outcomes and choose which log to inspect. A correction can
include an excerpt from that log only. Use **Check one** for either
individual preview. Neither check links or launches the app.

### Swift proposals

Choose **Check Swift** to inspect
the proposed file’s folder. Native checks the visible .swift files together
with at most one visible .h file as the bridging header. If the proposal
also changes Swift files directly inside that folder’s `tests` or `Tests`
subfolder, Native includes just those proposed tests. In that case Swift
compiles each file with its peers visible. A standalone test can have its
own entry point. This does not check whole-module constraints or run tests.
Native reads up to 512 entries and 8 MiB of inputs. It skips hidden
entries, avoids recursive scans and rejects linked inputs. No package
resolution, custom build flags, linking or app launch are included.

Review the file list. **Compile copy** rechecks the proposal
and input digest before running Xcode’s Swift compiler. It compiles to
object files in scratch storage so it can also catch missing initializers.
Old saved Swift checks may cover type checking alone. Use trusted inputs
only. The compiler and macro helpers run together inside one deny-default
macOS sandbox. Native turns off Swift’s nested subprocess sandbox inside
that boundary because the two cannot nest. The tools can read the staged
copy, system files and Xcode, execute Xcode tools and write to separate
scratch storage. The working project and network are outside that scope.
The private source copy stays on this Mac. Native keeps the objects through
linking when a standalone test is authorized.

Compiler output may include source and paths. Native keeps the first
32 KiB locally. When a model task fails a check, Native prepares an
editable excerpt of up to 2,160 bytes locally, favoring a compiler error
or the start of the test failures. **Review task fix** previews the
same files with this excerpt and the unapproved drafts. Check the exact
contents before sharing. For a different selection, use **Choose other
lines**. **Prepare correction** starts with the first 16 lines for Swift.
**Add later lines** extends that draft. Review the excerpt and the request
separately before sending. A successful compilation cannot establish
runtime behavior. After applying, verify the built app independently.

### Cargo proposals

For a trusted, single-package Cargo project, choose **Check Cargo**
in the change review. Native collects Cargo.toml, Cargo.lock,
optional build.rs and visible .rs and .sb files under src, tests, examples
and benches into memory. The working file stays untouched. Hidden entries
and target are skipped. Links, deep trees, more than 512 entries or more
than 8 MiB of inputs can prevent this check. Packages using other resources,
local dependencies or workspace configuration may fail or behave differently.

Review the file list, the proposed replacement and the Cargo command.
Choose **Project tests** to include integration tests. If that suite failed
or was interrupted, it is preselected for another attempt. Corrections and
reconsidered drafts keep a reminder until the same check finishes again.
A replacement does not inherit the previous result. Cancel returns to
the proposal without copying or running anything. **Test copy** authorizes
both. Native checks the proposal and input digest again before launch. Changed inputs require another review.

The run uses a private temporary folder with a read-only proposal copy
and a separate writable build directory. Each proposal builds once.
To reduce disk usage Native disables incremental compilation and debug
info for the dev and test profiles on these copies. This leaves assertions
enabled under Cargo’s default test profile. Build scripts that depend on
debug info can behave differently. The sandbox grants Cargo access
to the copy instead of the working project, with the same system tools
and cached packages as a regular check. Native keeps the source copy.
Only run code you trust, including the new proposal.

Close returns to the same diff. A successful exit cannot establish that
the changed code ran. The result covers only that snapshot. After a failure,
**Prepare correction** lets you edit an excerpt of the output. Native
substitutes `<check>` and `<project>` for known build and project paths
in the draft. The local log remains unchanged. Other paths, source and
secrets can still appear. Review and remove private details.

**Attach only** (or **Use excerpt** outside a live task) returns to the
proposal and attaches the command, exit status and edited excerpt
to the correction as untrusted evidence, separate from your instruction.
For a live task you can still choose **Review task fix** from there.
Choosing a new excerpt replaces that attachment. Expand it to inspect it
or choose **Remove output**. Review the full request before sending.
On a revised proposal, **Reuse last correction** restores the previous
note and its selected evidence to an empty draft. Check which details
still apply.
Nothing is sent by restoring the note. Each new proposal needs its own
check and separate approval to write. **Test project** after applying
checks the actual working project.

### Check storage

Each check gets a new private folder on this Mac. Proposal sources and
test output can contain private data. They stay in the check folder under
`proposal` and `test-output` when present. Cargo uses the latter as its
home and temporary directory. The standalone Swift test runs there too.
The conversation and review show check results independently of the build
directory. Saving a thread keeps the displayed summary.

The `build` directory is temporary. It contains the private Cargo home,
unpacked dependencies, targets, Swift module cache and any files a tool
writes there. Native removes that directory after the last stage exits,
including an ordinary test failure. Stopping, losing status, an open
output pipe, a remaining process in a tool's group or a filesystem error
can leave build files behind. The result reports whether the directory
was removed. Helpers that detach can outlive a check. Native never searches
for old runs or reuses a build directory across checks.

## Local Cargo tests

Native shows Cargo actions for folders below your home folder with a
regular Cargo.toml and Cargo.lock at the root. Reopen the project if you
add them. Draft checks require files included in the check copy. Preview
still validates the current inputs and tools before anything runs.

For a **trusted** Cargo project, choose Cargo tests or Test project on
an applied Cargo input. Library only is selected each time. It runs
`cargo test --offline --locked --all-features --lib`. Project tests omits
`--lib` so Cargo can also run integration tests and documentation tests
for the default packages. Review the folder and exact command before
starting either check. Changing the selection prepares a new preview.
The model has no execution tool. This runs current disk contents, including
build scripts, dependencies and tests. Files can change during a run.
A successful exit alone cannot establish test coverage or verify the app.

Test project compares the applied file with the reviewed edit when
opening the sheet, before launching Cargo and after exit. A mismatch
or unreadable file before launch stops the linked check. Cargo tests
remains available for checking the current project separately. A change
detected after a run is flagged even if Cargo succeeded. Matching at
both points cannot rule out intervening changes, establish what Cargo
compiled or verify other files. The comparison uses a local digest kept
in memory until project switch or quit. Saving an optional fingerprint
with the plan is a separate choice.

A refused launch says **No check ran**. If launch cannot be confirmed or
status is lost after launch, the check may still be running. Closing the
sheet records the warning in the conversation without offering to save it
as a test result. Only a confirmed exit can be added to a plan.

Requires a project under your home directory with Cargo.toml and Cargo.lock,
stable Rust installed via rustup for the host architecture, cached crates.io
packages, Xcode at its default location and macOS sandbox-exec. There is no
unsandboxed fallback. The profile permits reading the whole project including
hidden data, system files and tools, the toolchain and the crates.io index
and package cache. It blocks network access and confines ordinary file writes
to the current check's private directories. Builds can temporarily take
substantial space. See [Check storage](#check-storage) for what remains.
Project code can consume resources and start processes.
Stop Cargo targets the Cargo child only. Helpers may outlive Cargo or Native.
Use a disposable copy without secrets.

The sheet shows up to the last 32 KiB of combined Cargo output.
Native counts matching standard Rust test reports as they arrive,
including earlier suites that scroll out of the buffer. It identifies
integration runs from Cargo’s tests/ heading. It breaks out passed,
failed and ignored documentation tests within the overall totals.
One Doc-tests heading can cover multiple groups, such as merged
examples and compile-fail examples. Each suite needs a matching
test count and result. Native labels partial counts when reports disagree,
when it skips a line over 4 KiB or invalid UTF-8, or when output is
unfinished. If the test harness announces a count but exits before a
complete result, Native shows an unknown execution count or labels
earlier totals as partial. A compiler failure before the first test
count shows no test summary. Only complete reports can establish that
a suite ran zero tests. Project code can print arbitrary
text. Only the process exit determines Cargo status.

For a failed build before tests start, Native also keeps up to 32 KiB
from the first recognized Cargo or Rust compiler error in memory.
**Prepare correction** starts with its first 16 lines, even if that error
has scrolled out of the displayed log. **Add later lines** extends the
draft. Choose **Use log ending** instead to start from the tail.
Recognition uses complete plain-text lines starting with `error[E` or
`error: ` up to 4 KiB. Test failures, unrecognized output or missing
diagnostics start with the last 16 lines. **Add earlier lines** prepends
up to 16 more at a time, keeping your edits. Known project and build
paths are shortened in the draft. Edit out any remaining private details
before choosing Use excerpt. Review the entire request and target before
sending. Closing without using an excerpt puts only the command and status
in the session timeline. Run again explicitly to check a correction.

Optionally check **Keep this excerpt** before Use excerpt. The edited
excerpt stays with this local check in memory until you switch projects
or quit. Reuse excerpt starts a fresh draft without running tests or
sending anything. The output may be stale. Forget excerpt removes only
this copy. Drafts and requests you already made are unchanged. Keeping
is off by default and closing the sheet without Use excerpt keeps nothing
from the log.

When you start from an applied change with Test project or Request fix,
the editable correction includes that change’s original request. Check
it before sharing, especially if the goal has changed. Previous model
suggestions, correction notes and investigation excerpts stay out.
Starting from Cargo tests alone has no associated request.

If the target is unclear, choose Investigate failure in the edit draft.
Review the task and trim the check output to at most 2,400 bytes. Choose
folders and extensions, then Read locally. No path in a log grants access.
Allow and propose can send the reviewed excerpt on every lookup in this
task. Location and declaration hints can use words from the excerpt.
A retry needs fresh permission. Draft edit attaches the same excerpt
to the proposed target. Check the fresh source and remove the attachment
if needed before reviewing the edit request. Cancel before sharing to
return to the original edit draft.

## Reviewing a single file edit

Choose Edit file and select an existing project file. From excerpts
offers the last five files whose previews you added to drafts in the current
project session. Picking one fills the path only. Review reads the current
file, including lines outside any previous excerpt. Enter the change
you want. A blank Focus line shares the whole file. Enter a number to
limit disclosure and edits to that line with up to 40 lines on each side.
Check the current contents even if the location came from a task. Files
can change since investigation. The local file and result must each fit
512 KiB. Files over 48,000 bytes require a focus line. The request limit
still applies. Widely separated changes can exceed the diff computation
budget. In that case, review one section at a time. Review edit request shows the numbered source, relative name and instruction
to send and any attached plan. Standalone edits omit Direction, the plan and previous messages. A successful edit
proposal ends the prior reply context. Send does not authorize a write.

Review file change shows the original edit request alongside Qwen’s
explanation when provided. Each scrolls independently above the diff.
The request stays the same across corrections. It can differ from the
project Direction. A selected plan and check output are separate context.

One proposal can change several separate ranges within the shared lines,
for example a function and its regression test. Each range refers to the
original file. Native rejects overlapping or out-of-order edits. Review
the entire diff and Proposed file. Testing, correction and approval cover
the whole proposal together. For a correction, type what needs changing
and choose Review correction. Check the instruction, attached context,
editable source and correction. Each section begins with its starting
line in the proposed copy. Qwen quotes the lines to replace. Each quote
must match exactly once in the editable source. Overlapping edits and
unfinished drafts are rejected. Each correction reply can use up to
3,600 tokens. Qwen can repair one line without
repeating earlier edits. Unshared lines remain out of scope
as the proposal grows or shrinks. If a proposal removed every editable
line, review starts again from the original scope as shown in the request.
For a smaller request, limit the correction to editable lines in the diff.
This keeps the proposed side of the displayed changes and their context,
within the existing scope. Other proposed lines stay intact. Attachments
are still included. Check the editable sections before sending.
The final diff always compares all changes with the original on disk.

If a proposal lost important behavior, **Include removed lines** adds
the original lines marked as deletions within the shared source to
the correction preview. This is off by default. Check the text before
sending. It covers only the selected file. The removed lines are
background, and do not expand which lines Qwen can edit. The comparison
is always against the original file, even after several corrections.

After a correction, **Earlier feedback** shows which notes led to each
revision of this edit. A failed or stopped reply adds no revision.
**Include earlier feedback** adds those notes in order to the next
request. It starts off for each new proposal. Review the exact request
before sending. Notes can contain private text, including diagnostics
you added to them. The history excludes separately attached check
excerpts and previous model replies. The current correction takes
priority. Omit earlier feedback if it is stale or the request is too long.

Back to change keeps your note without
sending. Send retires the displayed proposal, even if the next request fails.
If sending fails or you stop the reply, the retired diff and your note
return for reference in this window. Review the request again to retry,
or discard it. Only a new proposal can be approved. Larger files may fit the initial request
but exceed the limit after proposed additions or a long correction.

To give the editor background from a completed investigation or task,
choose **Investigation excerpts** in an edit draft. Each selection includes
the returned lines for one file in one lookup. Review the rows and choose
**Update draft**. Only Draft with suggested excerpts preselects any.
These are earlier snapshots and may be stale. File numbers are local to each investigation.

Review the resulting request before sending. The selected excerpts also
accompany corrections. They grant no file access and cannot change the
edit target or its allowed range. Only the current target is read again.
Excerpts clear with the conversation and are omitted from the automatic
write summary.

For Rust and JSON, Native parses the original and proposed snapshots at review
in memory using syn or serde_json. It reads no other files and runs no code.
A parser result does not establish successful compilation, type checking,
macro expansion or test behavior. Use diagnostic adds a parse failure to the
editable correction. Review it before sending. Checks are advisory and
Native repeats the check for each new proposal. Review the warning before
choosing whether to apply a file with a parse error.

For a focused edit with missing context, **Review optional lookups across
this file** lets Qwen search or read anywhere in the selected file. Inspect
**Entire file** and **First request** before choosing **Allow file lookups
and send**. Any lines in that snapshot may be shared, including private
material. Other files stay out of reach. Existing attachments are still
part of the request. There are up to three lookups and four requests of
16,000 bytes each. Requests can repeat prior results. No new requests
start after 90 seconds. By default only the original focus is editable.

For work such as changing a function and its distant tests, also select
**Also allow proposals on lines Qwen reads** before reviewing the scope.
This lets Qwen propose edits to additional lines returned by its read
requests in the same file. Search hits alone and lines cut off by a limit
do not extend the scope. Review the combined diff before authorizing a write.

The timeline shows lookup activity. Expand the latest request to inspect
the prepared evidence. Canceling before sending shares nothing. Stopping
cannot recall a request already sent. **Review correction** includes any
additional editable lines unless you limit the correction to the diff.
**Send once** sends the reviewed request once. If the request leaves room
for diagnostics, **Allow repairs** lets Qwen revise a rejected edit or a
syntax error, or try again after a reported output limit. The first
request is the one displayed. Up to three requests can start within
90 seconds. Each can include the original request, prior attempt and
local diagnostic, up to 16,000 bytes. With no room for repairs, **Send**
sends once. Neither choice authorizes new lookups, tests or writes.
The original file is rechecked locally before each request. Review
any remaining syntax warnings before deciding whether to apply.

For a focused or diff-limited correction, **Review with file lookups**
offers a fresh grant under the same request and time limits. Check
**Entire file** before sending. It shows the current proposed file, or
the original if the proposal removed every editable line. Qwen can look
up other lines in this snapshot to investigate a failure. Only the
editable lines in **First request** may change, even if the
first draft allowed edits on lines returned by reads. Back to change
drops the lookup request. A retry needs a new review and grant.
Applying a change still requires review of the exact replacement.

After a correction or reconsideration, **No revision made** means the
proposed contents match the preceding draft for every path, even if the
explanation changed. The comparison is local. The notice stays with a
paused review and in the transcript. Review the result before applying.
Previous checks and approvals do not carry over.

When a proposal focused on the wrong place, enter feedback in
the review and choose **Reconsider task…** or, for a live task,
**Review task fix…** and then **Back to task**. The draft combines the
request, the previous proposal label and your new feedback. Edit it
before sharing. The request may already include previous feedback.
Only the current check excerpt is attached. The prior diff, separate
correction notes and model explanations stay out. You can
choose to include the saved plan or earlier evidence from unchanged files.

**Read same files locally** rereads the original task list when available.
Use **Choose different files** to start with a fresh selection. A resumed
review or standalone edit starts with this choice. **Review source files**
lists names locally. Select files to read and inspect before sharing.
Earlier excerpts are excluded from a fresh selection. Review the fresh
snapshots, task and request limits. Back to change keeps the proposal.
**Replace proposal and investigate** retires the whole proposal. If you stop or the run produces no replacement,
the retired diff reopens with your feedback and selected check excerpt.
Retry, pause or discard it. You cannot apply or test a retired proposal.
The previous task file list remains available in the current session.
Qwen can choose a new target from the reviewed files. To draft multiple files enable **Allow edits across files**. The new proposal needs its own checks and approval. Nothing
changes in the project until you approve the exact diff.

For a draft made directly from a multi-file task, **Inspect task files…**
lets Qwen check callers and other context while correcting the selected
file. Review the names first. **Read task files locally** reads only
that original list. If the project identity or file contents changed,
start a fresh task. The snapshots show original files, including the
original target, before the proposal. The first request shows the lines
Qwen can edit in the current proposal. No lookup extends this range.

Review the snapshots before **Allow task lookups and send**. Any of
their contents may be shared. Up to five requests can start within 90
seconds, each limited to 40,000 bytes including repeated results and
any repair attempts. New file contents after the preview are never
substituted. No commands or writes are authorized. Back, Stop and
retries never renew this permission. Sending retires the old proposal.
Review the new diff separately before applying it.

If a draft or correction cannot be read as an edit, **Unused model
reply** can show the rejected text. It stays out of further requests
and does not authorize a change.

During approval, **Changes** shows the full unified diff. Insertions
and removals keep their + and − markers, with color added on smaller
diffs. **Proposed file** shows the complete replacement.

In the transcript, **View diff** expands a captured block in place so
receipts can stay visible. The counts refer to added and removed lines.
This also works on saved text from older versions. The display recognizes
complete unified diff blocks in historical text, including quoted examples.
Expanding one never reads disk or verifies a change. Only the separate
write and check results describe what Native actually did.

When available, Qwen’s explanation appears alongside the proposed diff.
It is a model claim. Compare it with the actual change and the separate
local syntax result. Requesting a correction leaves the previous explanation
out of the next request.

Discard change writes nothing. The Apply button authorizes only this replacement at the displayed location.
Rust checks the file identity and original bytes again, replaces the file
and checks the saved text. No commands or tests run. The existing replacement
routine preserves mode bits but can lose extended metadata. Use disposable
projects. Concurrent external writes or path swaps during the final check
and replacement remain a race. Native writers on Unix take a short advisory
lock on the parent folder. This cannot constrain other editors.

On an applied task with retry details, **Request fix** opens the original
task for editing. Describe the problem and optionally paste a short check
excerpt. The same file list and edit limits apply after reading fresh
copies. Choosing an excerpt from a linked Cargo run opens the same task
with that excerpt. Remove private details before sharing.

For a standalone edit, you can save plain check output in a visible
project file under 1 MiB. Choose **Request fix** and enter the log path. Read locally previews the last
ten lines. Use Line range if the failure is earlier or the output contains
private details. Native cannot establish when, how or against which version
the check ran.

Use for correction attaches that snapshot to a new edit of the current
file at the applied path. Inspect the target and edit the instruction.
Remove check output drops the attachment. Review the full prompt before
sending. Further revisions include the attached output again. Saving an
applied turn to a plan omits the attachment. Every write needs new approval.
Run the check again separately after applying.

Native accepts nonempty plain LF text. Qwen proposes replacements using
inclusive ranges of numbered lines. Native checks each range against the
reviewed snapshot. A valid range can still target the
wrong lines. Native reconstructs the full proposed file
locally and preserves whether it ends in a newline. Lines may be inserted or
removed. Check both line counts and the entire diff for unintended omissions.
The whole request must fit the
16,000 unit limit. Hidden paths, target folders and symlinks are excluded.

When a stream carries a provider error, Native can recognize selected
context, rate, quota, authentication and overload codes. It shows local
guidance without copying provider error text. Other stream errors may
have an unknown cause. Unknown errors stop the request. An error cannot tell you
whether the provider processed a request before the failure.

During a task, the composer shows elapsed time and bytes of response
text received for the current request. Both reset on each call.
Only validated actions affect the task. Incomplete action text stays out
of the conversation. A read error is labeled a timeout only when the
transport identifies it as one.

The conversation shows actual response progress and provisional answer text.
Scroll up to pause following, then use Jump to latest to catch up. You can type
during a run. Stop reply discards the active turn locally and lets you continue
from the last completed exchange. It keeps your new draft or restores the
submitted question or reply if the draft is empty. Stop cannot retract a sent
request. The server may continue processing it and the connection may wait
for the next update or timeout. Nothing is queued or sent automatically.
Plain replies use **Send**. **Review reply** shows longer context such as
a saved plan. Cancel keeps your draft. Only Send continues. Failed or incomplete
answers do not enter the next prompt. A new Build or Maintain request starts
fresh with a new listing. Saving Direction ends the previous reply context.
The 16,000 UTF-16 unit prompt limit applies to the entire exchange. No history
is silently dropped to make a request fit.

The last folder is stored in app preferences. Saved directions live under
~/Library/Application Support/Pi-Max Rust Alpha, keyed by canonical project
path. Live reply context stays in memory. Saved thread text can be reviewed
again before starting a fresh conversation.

### Editing a proposal yourself

Choose **Edit locally** in a pending review to change the selected draft
directly. Clear unsent correction notes and selected check output first.
**Cancel local edit** returns to the previous review. **Review my changes**
creates a fresh diff against the same original bytes. It checks that the
files still match and preserves the final newline convention. Other files in
the proposal are preserved and the whole change needs fresh approval.

Local revisions have their own transcript entries. Earlier successful
checks and model explanations do not carry forward. Unresolved checks
and unfinished tasks keep their warnings. No request, command or write
is part of editing locally. Check the new proposal before applying.
For further model changes use **Reconsider task** with a fresh scope.
A local revision cannot reuse an earlier model correction permission.

### Pausing an unfinished review

**Pause review** opens a local storage preview. **Save and pause** closes
the proposal without applying it. One unencrypted record per project
holds the full proposed contents of all draft files, file identities and
original hashes, the request, explanations, earlier feedback, historical
check summaries, outstanding checks and the displayed transcript. This
can contain private source even for a focused edit. The default transcript
covers this turn. Earlier turns are optional. Review the text before saving.
Raw lookup caches, model context and task permissions are excluded.
Saving over another paused review requires explicit replacement.

If **Fix & recheck** is available for a failed Cargo project test or Swift
compile, you can keep its short failure excerpt here. This starts off.
Select it to see the exact text before saving. **Resume review** brings
back **Fix & recheck** with that historical failure. It opens a new local
preview of the request, drafts, output and check inputs. Check for private
or stale details before **Start & check**. New manual checks supersede
the saved excerpt. No command or permission is restored.

If you're correcting a proposal, the preview includes your current note,
the file it targets and any failure or stop message. The diff limit follows
your note. **Also keep selected check output on this Mac** adds the excerpt
you selected from the check. This starts off each time, even after reopening.
Any text you paste into the note itself will be saved with the note.
Reopening fills the correction editor. Check the excerpt for stale or
sensitive details before choosing whether to send it. A stopped or failed
revision leaves the earlier proposal retired. Only a successful new
correction can return it to review for testing and approval.

Use the app menu’s **Quit** or ⌘Q with a proposal open to see the same
preview. Choose **Keep reviewing**, **Quit without saving** or **Save and quit**.
A failed save leaves the review open. If a check or request preview is open
over the proposal, return to the review first. When there is other unsaved
work, **Discard proposal now** or **Save and pause** closes the proposal
before you choose what else to keep. **Stay** in that second step keeps
the workspace open. It cannot restore a discarded proposal. For an active
model request, stopping drops the in-progress response and any drafts it
was preparing. A forced quit bypasses these choices.

After reopening the project, **Paused review** shows the saved filenames
and status in the workspace. **Saved conversation** reveals the transcript
and **Not now** leaves the review on disk. An unfinished multi-file save
takes priority. **Resume review** reads the listed files locally and verifies their
identities and original bytes. If any changed, the saved review stays
in place. **Forget** clears a saved review after confirmation. Successful
transfer clears the saved copy and returns the drafts to memory, so pause
again before quitting to keep them. There is no automatic crash recovery.

The diff and syntax checks are rebuilt. A historical check does not certify
current inputs. Recheck the proposal explicitly. New corrections need a
new disclosure review. Earlier investigation grants and task-file lookups
are unavailable after the move. To investigate again, enter feedback and
choose **Reconsider task** with a fresh scope. Approval still requires reviewing the
current proposal as a whole.

Rust owns storage, discovery, the pending prompt, the authorization check and
HTTP streaming and the active conversation context. SwiftUI provides the native folder picker, window, consent sheet and
the in-memory transcript. The C bridge exchanges UTF-8 JSON. A send consumes the
pending preview and must match it exactly.

## Local packaging

Leave PI_MAX_CHAT_URL and PI_MAX_CHAT_MODEL unset to build without a model.
For Qwen, set both in the build environment. Use a trusted PI_MAX_CHAT_URL
ending in /chat/completions. PI_MAX_PROFILE_NAME optionally separates the local
directions folder for a test build. They are compiled into the app. Run
`mac/build.sh "/absolute/new/Pi-Max Rust Alpha.app"` with Xcode command line
tools, Rust and the locked dependencies cached. The script signs locally and
refuses existing destinations. Share only unconfigured builds. A configured
app contains the destination, model and profile name used at build time.

The packaging script uses the Rust host target in `CARGO_TARGET_DIR` (by
default `target` in this checkout). Packages sharing that directory wait
for one another through signing. Use separate target directories for
parallel builds. Avoid editing the sources while packaging.

The model build reads STRATA_API_KEY from
the existing ~/.config/opencode/strata-remote/serve-web.sh as plain data at
send time. It never runs the script. The current personal endpoint uses HTTP,
so only use it on a trusted connection with non-sensitive project information.

## Returning to a plan

When a project has a saved plan, the empty conversation shows the full
scrollable note on opening. It is a local record that may be stale.
View plan opens it for editing. Once conversation starts, the sidebar
shows a short preview with the same actions.

After a proposal copy check completes, **Add to plan** on that proposal
can record its command, time, exit status and reported counts once you
apply, discard or request a revision. Only checks of that proposal appear
there. A revision needs its own check. The draft omits output, source and
correction notes. You can include the original request even after discarding
a proposal. A check on a copy cannot establish that the working
project passes. Discarded proposals cannot be restored from a plan.

**Review session** at the top of Conversation drafts a plan after
you apply or discard a proposal or finish a local check. Each decision
identifies the file, the proposal number within that edit request and
only its own copy checks. Earlier drafts stay out of the summary. A
discarded proposal grants no write or retry permission.

You can include the original edit requests by decision, add Qwen’s
unverified explanations for applied edits and remember the latest write
for comparison. Requests can contain sensitive details. Logs, source,
correction notes and requests stay out of the default draft.
**Include earlier feedback** adds the correction notes for each revised
decision to the editable draft. This is separate from sending notes for
a correction. Review the text before saving, especially any pasted
details. Feedback alone does not establish whether a check passed. Edit the
draft to explain your decision and note what remains uncertain. Nothing
is saved until you choose Save plan or Replace plan.

Review session and Add to plan remember which receipts you reviewed
when you save. Later drafts offer only new receipts alongside your saved
notes. Two checks with identical results remain separate events. With no
new receipts, the editor shows the plan as saved. Removing a receipt
before saving keeps it out of later drafts. Canceling or failing to save
leaves those events available. Leaving the project clears this tracking
and the conversation. Only the saved plan and selected comparisons remain.

After a successful write, Add to plan opens a draft with the relative file
name, line counts and locations from the reviewed diff, the readback result
and the previous plan. **Write verified** shows the Mac’s local time when
Rust checked the written file against the approved proposal. It stays
with that edit even when saving the note or running tests later. It uses
the system clock and does not establish ordering across machines.
Removed lines refer to the original file and added
lines to the saved version. A span runs from the first to last affected line
and may include unchanged lines. Counts exclude context. No source lines or
fingerprint are needed for this summary. This records what happened
at apply time. It does not check whether the file has since changed. Include
original edit request is optional. **Include Qwen’s explanation** adds the
applied proposal’s account of the change, labeled unverified. This is also
available from the linked local check in that session. Review the draft
for private material or source before saving. Add what
remains to check before saving. The app does not save this draft automatically.

To check an applied file again after quitting, select **Remember this edit
for comparison** before saving the plan. This starts off. One optional
comparison per project stores the project directory device and inode,
plus the relative path and SHA-256 fingerprint of each approved file.
It stores no file contents. A fingerprint can reveal whether a known file matches. The
comparison fields stay local. The editable note itself may still name files
or contain private text, so review it before saving or sharing.

For an edit with a completed proposal check, a second optional checkbox
remembers the latest completed copy check for each suite on that proposal.
Each record contains the suite, exit outcome and a combined SHA-256
fingerprint. It saves no additional paths or contents. Earlier plans with
one check still open. Older builds may reject plans with multiple input
fingerprints. Before returning to an older build, remove the saved
comparison in **View plan** if you need that build to read the note.
After a file match, **Compare Swift inputs** and
**Compare Cargo inputs** read the corresponding input set separately.
Cargo compares one local read against each saved Cargo suite. Library and
project tests may have run on different inputs. Each result describes
the names and bytes at the time of that comparison. This is
a separate choice each time. A match can include a failed check. It says
nothing about dependencies, tools, excluded files, or test coverage.
No test is run. A local plan can be edited outside the app.

After returning, choose **Compare saved file** or **Compare saved files**.
Check the project and listed paths, then choose **Compare locally**.
Opening the plan does not read the files. For two files, Native reports
each result separately. **Unavailable** means Native could not safely
compare that file, for example because it is missing, linked or unreadable.
The other result remains visible. All listed files must match to enable
input comparison and linked checks. Comparing inputs also rechecks the
saved files. If a saved file changed or the comparison fails, the new
result replaces the earlier match. Use **Compare locally** to check
again. If only other inputs changed, the saved files still show a match
and the input result reports the difference. A match only describes those files
at the time of reading. It cannot prove who saved the fingerprints, that
tests passed or that the rest of the project is unchanged.

After a match for a Cargo input, **Review Cargo tests** opens a separate command review.
Native checks the same saved plan revision and all file fingerprints when
preparing the command, immediately before starting the check and after
Cargo exits. A changed plan or file before launch blocks the linked run.
A mismatch after exit is reported alongside Cargo's result. The saved
fingerprint does not restore an edit approval. **Cargo tests** in the
sidebar still checks the current project independently. To drop a
comparison, select **Remove saved comparison** and replace the plan.

After Cargo exits, Add to plan on the local check includes the time, command
and exit status, plus any reported test counts. Test project also includes
the earlier write summary and the file comparison. The draft omits the
test log and review diff. Include original edit request adds the goal if
you choose it.
Check the draft before saving. A successful exit does not prove the tests
covered a change or that the files are still the same.

Write a plan or choose Use as plan on a completed reply. Edit the text and
check the displayed local destination. Save plan keeps the note and any selected local comparison for the
project. Replace plan replaces it after a revision check. Cancel discards the
draft. If another save intervenes, choose Compare with saved plan. Your
draft stays editable beneath a read-only copy of the saved version. Combine
the parts you want manually and choose Replace plan to save. A further
change requires another comparison. The plan is plain text inside a private JSON record in the same app
profile as Direction. It grants no approval to edit files or run commands.

View plan shows the full note after reopening. For a new question, Include
saved plan adds the note to the reviewed request without requiring Direction
or sending a folder listing. The option starts off. As with Build from plan,
replies in that conversation include the selected plan again.

Build from plan includes that
record in the review sheet alongside Direction and the current root listing.
Send starts a new conversation. Ordinary Build and Maintain omit the plan.
Follow-ups in a conversation begun from the plan include it again.

## Showing project evidence

To answer a question using the current source, type it and choose **Ask
project**. Native prepares the same local preview as Build or Maintain.
Review the question and sources before **Allow and investigate**. Qwen
can search and read the approved files without editing them. Earlier chat
is excluded. Turn off **Include saved plan** to ask about current files.
If a lookup decision is malformed after successful reads, Native discards
the decision and can use the remaining budget to answer from those reads.
**Send** stays conversational and never requests a search.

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
sensitive names and remove anything unnecessary before sending.
A change on disk does not update that snapshot.
Reopen Project files to take a new one. The path and type checks share the
search reader's limitations under concurrent filesystem changes.

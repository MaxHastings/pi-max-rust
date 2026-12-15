// Test sources: Changes.swift
// Standalone executable. No app profile required.
import SwiftUI

@main
struct ChangeTranscriptTests {
    @MainActor static func main() {
        precondition(ThreadTitle.request("Build toward the objective.\n\nImmediate objective\nFix menu focus\n\nDetails", task: true) == "Fix menu focus")
        precondition(ThreadTitle.request("\n  Simple\tquestion\nMore", task: false) == "Simple question")
        precondition(ThreadTitle.request(" \n", task: false) == nil)
        let emoji = String(repeating: "📘", count: 70)
        precondition(ThreadTitle.request(emoji, task: false)?.utf8.count == 200)
        precondition(ThreadTitle.display(savedTitle: "  Receipts ", reviewObjective: "Fix menu", suggested: "Fix menu") == "Receipts")
        precondition(ThreadTitle.display(savedTitle: "   ", reviewObjective: "\n  Fix menu focus\nMore", suggested: "Later") == "Fix menu focus")
        precondition(ThreadTitle.display(savedTitle: nil, reviewObjective: "\n", suggested: "Saved conversation") == "Saved conversation")
        precondition(ThreadTitle.display(savedTitle: nil, reviewObjective: nil, suggested: nil) == nil)
        precondition(ThreadTitle.display(savedTitle: "", reviewObjective: nil, suggested: "First request") == "First request")
        let log = TaskCheck.decode(#"[{"swift":false,"command":"cargo test","status":"Failed","output":"log\n\"quoted\"","scratch":"copy","partial":true,"repair":"excerpt"}]"#)
        precondition(log.count == 1 && !log[0].swift && log[0].partial)
        precondition(log[0].output == "log\n\"quoted\"" && log[0].repair == "excerpt")
        precondition(TaskCheck.decode(nil).isEmpty && TaskCheck.decode("[{}]").isEmpty)
        let compiled = TaskCheck(swift: true, program: nil, command: "swiftc", status: "Compiled",
                                 output: "", scratch: "copy", partial: false, repair: "")
        precondition(TaskCheck.singleRepair([compiled]) == nil)
        precondition(TaskCheck.singleRepair([compiled] + log)?.repair == "excerpt")
        precondition(TaskCheck.singleRepair(log + log) == nil)
        let failed = ["failed":"true", "repairExcerpt":"type mismatch", "status":"exit 1", "output":"private log"]
        let manual = TaskCheck.manual(suite: "swift", record: "review", result: failed, command: "swiftc")
        precondition(manual.recheck == "swift" && log[0].recheck == nil)
        let project = TaskCheck.manual(suite: "project", record: "review", result: failed, command: "cargo test")
        let library = TaskCheck.manual(suite: "library", record: "review", result: failed, command: "cargo test")
        precondition(project.recheck == "cargo" && library.recheck == nil)
        for check in [manual, project] {
            let repair = check.repairPreview
            let saved = CheckRepair.saved(["repairSuite":repair.recheck!, "repairExcerpt":repair.excerpt])
            precondition(saved?.swift == check.swift && saved?.recheck == check.recheck && saved?.excerpt == check.repair)
        }
        precondition(CheckRepair.saved(["repairSuite":"swift"]) == nil)
        precondition(CheckRepair.saved(["repairSuite":"library", "repairExcerpt":"error"]) == nil)
        let rerun = TaskCheck.current([compiled], manual: [manual])
        precondition(rerun.count == 1 && TaskCheck.singleRepair(rerun)?.repair == "swiftc\nexit 1\ntype mismatch")
        precondition(TaskCheck.singleRepair(TaskCheck.current(log, manual: [manual])) == nil)
        precondition(TaskCheck.singleRepair(TaskCheck.current([manual], manual: [compiled])) == nil)
        let standalone = TaskCheck(swift: true, program: "Example.swift", command: "run", status: "Failed",
                                   output: "", scratch: "", partial: false, repair: "failed test", suite: "swift")
        precondition(standalone.recheck == nil)
        precondition(TaskCheck.singleRepair(TaskCheck.current([standalone], manual: [compiled]))?.repair == "failed test")
        for field in [["failed":"false"], ["repairExcerpt":""], ["repairExcerpt":String(repeating: "📘", count: 600)]] {
            let result = failed.merging(field) { _, new in new }
            precondition(TaskCheck.manual(suite: "swift", record: "review", result: result, command: "swiftc").repair.isEmpty)
        }
        precondition(TaskClock.remaining([:]) == nil)
        var progress = ["turnsLeft":"1", "secondsLeft":"61"]
        precondition(TaskClock.remaining(progress) == "1 turn left · 1:01")
        progress["turnsLeft"] = "0"
        precondition(TaskClock.remaining(progress) == "Final request in progress")
        progress["checking"] = "yes"
        precondition(TaskClock.remaining(progress) == "Final check · 1:01")
        progress["secondsLeft"] = "0"
        precondition(TaskClock.remaining(progress) == "Stopping check…")
        progress["checking"] = nil
        progress["turnsLeft"] = "4"
        precondition(TaskClock.remaining(progress) == "Final request in progress")
        progress["checkpoint"] = "paused"
        precondition(TaskClock.remaining(progress) == nil)
        let live = LiveDraft.decode(#"[{"path":"src/demo.rs","version":2,"added":1,"removed":1,"diff":"-old\n+new\n"}]"#)
        precondition(live.first?.version == 2 && live.first?.diff == "-old\n+new\n")
        precondition(LiveDraft.decode("[]").isEmpty && LiveDraft.decode("incomplete").isEmpty)
        let two = LiveDraft.decode(#"[{"path":"a.rs","version":1,"added":2,"removed":1,"diff":""},{"path":"b.rs","version":3,"added":0,"removed":4,"diff":""}]"#)
        precondition(two.count == 2 && LiveChanges.totals(two) == (added: 2, removed: 5))
        precondition(LiveChanges.totals([]) == (added: 0, removed: 0))
        precondition(LiveChanges.totals(live) == (added: 1, removed: 1))
        // The first draft is the latest, independent of its file-local version.
        let (a, b) = (two[0], two[1])
        let pin = LiveChanges.nextPin(opening: true, current: a)
        precondition(LiveChanges.visible([b, a], pinned: pin)?.path == a.path)
        let changed = LiveDraft(path: a.path, version: 9, added: 5, removed: 0, diff: "")
        precondition(LiveChanges.visible([b, changed], pinned: pin)?.version == 9)
        precondition(LiveChanges.visible([b], pinned: pin)?.path == b.path)
        precondition(LiveChanges.visible([], pinned: pin) == nil)
        let collapsed = LiveChanges.nextPin(opening: false, current: a)
        precondition(collapsed == nil && LiveChanges.visible([b, a], pinned: collapsed)?.path == b.path)
        precondition(AgentActivity.Step("Read A.swift").visibleWhenCollapsed(current: true))
        precondition(!AgentActivity.Step("Read A.swift").visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Swift on draft copy · Exited successfully").visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Staged A.swift").visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Check unavailable · Changed input").visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Cargo on draft copy · Failed or interrupted").warning)
        precondition(AgentActivity.Step("Cargo on draft copy · Exited successfully").icon == "testtube.2")
        precondition(AgentActivity.Step("Swift on draft copy · Exited successfully · Compilation only").icon == "testtube.2")
        precondition(AgentActivity.Step("Swift on draft copy · Failed or interrupted").warning)
        precondition(AgentActivity.Step("Check unavailable · Changed input").warning)
        let fence = "```swift\nlet literal = \"**text**\"\n```"
        let rendered = AssistantText.formatted("**Answer** · `count`\n\n" + fence + "\n[go](file:///local)")
        precondition(String(rendered.characters) == "Answer · count\n\n" + fence + "\n[go](file:///local)")
        precondition(rendered.runs.allSatisfy { $0.link == nil })
        for unfinished in ["", "**bold", "`path", "\n", "🦀\n```\nunclosed\n**"] {
            precondition(String(AssistantText.formatted(unfinished).characters) == unfinished)
        }
        let draft = AgentActivity.Step("Task 6 of 24 · Staged src/lib.rs · version 2")
        precondition(draft.draft && draft.detail == "Drafted src/lib.rs · version 2")
        let search = AgentActivity.Step("Request 2 of 11 · Search · Staged notes.md · 3 lines")
        precondition(!search.draft && search.detail == "Search · Staged notes.md · 3 lines")
        let read = AgentActivity.Step("Task 4 of 24 · Read mac/App.swift from line 32")
        precondition(!read.draft && read.icon == "doc.text" && read.readPath == nil)
        let reads = [
            "Task 1 of 40 · Read src/part · one.rs from line 96 · 35 lines · Result truncated",
            "Read src/part · one.rs from line 120 · 1 line · Already in context · 0 new lines",
            "Read src/part · two.rs from line 5 · 2 lines",
            "Qwen · Found a caller",
            "Read src/part · two.rs from line 7 · 2 lines",
            "Read src/part · two.rs from line 9 · No lines returned"
        ]
        for running in [false, true] {
            let steps = AgentActivity.steps(reads.joined(separator: "\n"), running: running)
            precondition(steps.count == 5 && steps[0].repeats == 2)
            precondition(steps[0].readPath == "src/part · one.rs")
            precondition(steps[0].ranges == ["96–130 partial", "120 repeated"])
            precondition(steps[1].ranges == ["5–6"] && steps[3].ranges == ["7–8"])
            precondition(steps[2].visibleWhenCollapsed(current: false))
            precondition(steps[4].ranges.isEmpty)
        }
        precondition(AgentActivity.Step("Removed draft · A.swift").visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Read x from line 9223372036854775807 · 2 lines").readPath == nil)
        precondition(!AgentActivity.Step("Edit rejected · Read the latest version.").draft)
        let retry = AgentActivity.Step("Task 3 of 40 · Invalid action discarded · Expected one JSON object · Retrying")
        precondition(retry.formatRetry && !retry.warning && retry.icon == "arrow.clockwise")
        let stopped = AgentActivity.Step("Invalid action discarded · Expected one JSON object")
        precondition(stopped.warning && !stopped.formatRetry && stopped.visibleWhenCollapsed(current: false))
        precondition(AgentActivity.Step("Edit rejected · Read the latest version.").warning)
        precondition(AgentActivity.Step("Task interrupted · Provider error").warning)
        let syntax = AgentActivity.Step("Task 3 of 24 · Staged lib.rs · version 1 · +4 −2 · Syntax error")
        precondition(syntax.warning && syntax.draft && syntax.detail.contains("+4 −2"))
        let trace = "Task 1 of 24 · Search · a.rs · 1 line\nTask 2 of 24 · Search · a.rs · 1 line\nRead b.rs\nSearch · a.rs · 1 line\n"
        let grouped = AgentActivity.steps(trace, running: true)
        precondition(grouped.count == 3 && grouped.map(\.repeats) == [2, 1, 1])
        let empty = "Search · No lines returned"
        let phrases = ["needle", "thread · 1", "🧵"]
        let distinct = AgentActivity.steps(trace, running: true, searches: phrases)
        precondition(distinct.count == 4 && distinct.flatMap(\.terms) == phrases)
        let consecutive = AgentActivity.steps(empty + "\n" + empty, running: true, searches: phrases)
        precondition(consecutive.count == 1 && consecutive[0].terms == Array(phrases.prefix(2)))
        let paths = String(repeating: " · src/handler.rs · 3 lines", count: 8)
        precondition(AgentActivity.Step(Substring("Search" + paths)).longSearch)
        precondition(!AgentActivity.Step(Substring("Edit rejected" + paths)).longSearch)
        let repeated = empty + " · Already in context · 0 new lines"
        let events = ["Task 1 of 24 · " + empty, repeated, empty, "Search · a.rs · 2 lines",
                      empty, "Staged b.rs · version 1", repeated, empty,
                      "Cargo on draft copy · Failed or interrupted", empty]
        for running in [true, false] {
            let rows = AgentActivity.steps(events.joined(separator: "\n"), running: running)
            precondition(rows.map(\.repeats) == [3, 1, 1, 1, 2, 1, 1])
            precondition(rows[1].detail == events[3] && rows[3].draft && rows[5].warning)
            precondition(rows.reduce(0) { $0 + $1.repeats } == events.count)
            let names = "Search · a · Already in context.swift · 1 line\nSearch · a · Already in context.rs · 1 line"
            precondition(AgentActivity.steps(names, running: running).count == 2)
        }
        let ended = AgentActivity.Step("Correction 1 of 3 · Drafting a change to the proposal")
        precondition(ended.detail == "Requested a change to the proposal" && ended.icon != "circle.dotted")
        let old = "@@ -1,1 +1,1 @@\n-old\n+new\n"
        let git = "diff --git a/🦀 b/🦀\n--- a/🦀\n+++ b/🦀\n@@ -3,2 +4,2 @@ func\n-🦀\r\n+new\n more\n"
        let rows = PatchLine.index(git)
        let at = { (needle: String) in rows[(git as NSString).range(of: needle).location] }
        precondition(rows.count == 4 && at("-🦀")?.old == 3 && at("+new")?.new == 4)
        precondition(at(" more")?.new == 5 && at(" more")?.old == 4)
        precondition(PatchLine.index("@@ -9223372036854775807 +1 @@\n-a\n+b").isEmpty)
        let second = "@@ -8,0 +9,1 @@\n+new file content\n\\ No newline at end of file\n"
        let navigation = PatchNavigation(PatchLine.index(git + second))
        let firstHeader = (git as NSString).range(of: "@@").location
        let secondHeader = git.utf16.count
        precondition(navigation.headers == [firstHeader, secondHeader])
        precondition(navigation.destination(from: firstHeader + 3, forward: true) == secondHeader)
        precondition(navigation.destination(from: secondHeader + 3, forward: false) == firstHeader)
        precondition(navigation.destination(from: secondHeader, forward: true) == firstHeader)
        precondition(navigation.destination(from: 0, forward: false) == secondHeader)
        precondition(PatchNavigation([:]).destination(from: 0, forward: true) == nil)
        let check = "Proposal check · Failed\n  1 failed\n+ Keep this receipt visible"
        let pair = "First file\n" + old + second + "Second file\n" + second + check
        let request = "Task · Fix the count 🦀\n\nProject direction\nStay fast\n\n"
        let receipt = """
        Task 1 of 40 · Investigating the selected files
        Task 2 of 40 · Search · App.swift · 2 lines
        Read App.swift from line 1 · 5 lines
        Qwen · Found the label
        Task 3 of 40 · Staged App.swift · version 1 · +1 −1 · Syntax error
        Swift on draft copy · Failed or interrupted
        Task 4 of 40 · Staged App.swift · version 2 · +1 −1
        Swift on draft copy · Exited successfully
        Task interrupted · Network error
        Unrecognized notice
        """
        let saved = request + receipt + "\n\n" + pair
        let history = SavedTurnTranscript.Work(saved)!
        precondition(history.request + history.log + history.outcome == saved)
        precondition(history.log == receipt && history.count == 10)
        precondition(history.notices.contains("Syntax error") && history.notices.contains("Failed or interrupted"))
        precondition(history.notices.contains("Exited successfully") && history.notices.contains("Network error"))
        precondition(history.notices.hasSuffix("Unrecognized notice") && !history.notices.contains("Found the label"))
        precondition(history.outcome.hasSuffix(pair))
        precondition(history.retries == 0)
        let retryLog = receipt + "\nTask 5 of 40 · Invalid action discarded · Bad JSON · Retrying"
        let retried = SavedTurnTranscript.Work(request + retryLog + "\n\n" + pair)!
        precondition(retried.retries == 1 && retried.count == history.count + 1)
        precondition(retried.log == retryLog && retried.notices == history.notices)
        precondition(retried.outcome == history.outcome)
        precondition(SavedTurnTranscript.Work(request + receipt) == nil)
        precondition(SavedTurnTranscript.Work("Chat · " + saved) == nil)
        precondition(SavedTurnTranscript.Work(request + receipt + "\n" + second + "\n\n" + pair) == nil)
        let parts = ChangeTranscript.parts(pair)
        precondition(parts.count == 5 && parts.map(\.text).joined() == pair)
        precondition(parts[1].text == old + second && parts[1].added == 2 && parts[1].removed == 1)
        precondition(parts[3].text == second && parts[4].text == check)
        let mixed = "@@ -1,2 +1,2 @@\n unchanged\n-🦀\n+🛠️"
        let edit = ChangeTranscript.parts(mixed)
        precondition(edit.count == 1 && edit[0].text == mixed && edit[0].removed == 1)
        for plain in ["", "plain", "@@ -1,2 +1,1 @@\n-old\n+new\n" + check,
                      "@@ -0,0 +0,0 @@\n", "@@ -1,1 +1,1 @@\n unchanged\n",
                      "@@ -1,999999999999999999999 +1,0 @@\n-old"] {
            let result = ChangeTranscript.parts(plain)
            precondition(result.map(\.text).joined() == plain)
            precondition(result.allSatisfy { $0.added == 0 && $0.removed == 0 })
        }
    }
}

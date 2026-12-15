import SwiftUI

// A local suggestion for the title field. Use a request that will be
// saved with the title, never an attached file or an assistant reply.
enum ThreadTitle {
    static func display(savedTitle: String?, reviewObjective: String?, suggested: String?) -> String? {
        if let savedTitle {
            let trimmed = savedTitle.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
        }
        return reviewObjective.flatMap { request($0, task: false) } ?? suggested
    }

    static func request(_ message: String, task: Bool) -> String? {
        let focus = task ? message.range(of: "\n\nImmediate objective\n") : nil
        let start = focus?.upperBound ?? message.startIndex
        let line = message[start...].drop(while: { $0.isWhitespace }).prefix(while: { !$0.isNewline })
        var title = ""
        for character in line.prefix(72) {
            let piece = character.isWhitespace ? " " : String(character)
            if title.utf8.count + piece.utf8.count > 200 { break }
            title += piece
        }
        return title.isEmpty ? nil : title
    }
}

// Only style code and bold spans. Keep URLs, HTML and the contents of
// code fences inert. Diffs, evidence and saved records stay verbatim.
struct AssistantText: View {
    let text: String

    static func formatted(_ text: String) -> AttributedString {
        var result = AttributedString()
        var fenced = false
        for (index, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if index > 0 { result.append(AttributedString("\n")) }
            if line.hasPrefix("```") || fenced {
                if line.hasPrefix("```") { fenced.toggle() }
                var code = AttributedString(String(line))
                code.font = .system(size: 13, design: .monospaced)
                result.append(code)
                continue
            }
            var start = line.startIndex
            for span in line.matches(of: #/`[^`]+`|\*\*[^*]+\*\*/#) {
                result.append(AttributedString(String(line[start..<span.range.lowerBound])))
                let code = span.output.first == "`"
                let length = code ? 1 : 2
                var run = AttributedString(String(span.output.dropFirst(length).dropLast(length)))
                run.font = code ? .system(size: 13, design: .monospaced) : .system(size: 14, weight: .semibold)
                if code { run.backgroundColor = .primary.opacity(0.07) }
                result.append(run)
                start = span.range.upperBound
            }
            result.append(AttributedString(String(line[start...])))
        }
        return result
    }

    var body: some View {
        Text(Self.formatted(text)).font(.system(size: 14))
    }
}

// Keep the trail in the same scroll view as the messages. A batch of
// lookups from the runtime has one line per operation, even within a turn.
struct AgentActivity: View {
    let text: String
    let running: Bool
    let searches: [String]
    @State private var showLookups: Bool?
    @State private var showRetries = false
    @State private var expandedSearches = Set<Int>()

    struct Step {
        let detail: String
        let icon: String
        let draft: Bool
        let warning: Bool
        let formatRetry: Bool
        func visibleWhenCollapsed(current: Bool) -> Bool {
            current || draft || warning || icon == "testtube.2" || icon == "text.bubble" || icon == "arrow.uturn.backward"
        }
        var readPath: String?
        var ranges: [String] = []
        var repeats = 1
        var terms: [String] = []
        var longSearch: Bool { icon == "magnifyingglass" && detail.count > 100 }

        var emptySearch: Bool {
            detail == "Search · No lines returned" ||
            detail == "Search · No lines returned · Already in context · 0 new lines"
        }

        init(_ line: Substring, running: Bool = false) {
            let status: String
            if let prefix = line.firstMatch(of: #/^(Task|Request|Draft|Correction) [0-9]+ of [0-9]+ · /#) {
                status = String(line[prefix.range.upperBound...])
            } else { status = String(line) }
            draft = status.hasPrefix("Staged ")
            formatRetry = status.hasPrefix("Invalid action discarded · ") && status.hasSuffix(" · Retrying")
            warning = !formatRetry && ["Edit rejected", "Invalid action", "Task interrupted", "Output limit", "Retrying interrupted",
                       "Cargo on draft copy · Failed", "Cargo check unavailable",
                       "Swift on draft copy · Failed", "Check unavailable", "Checks skipped"]
                .contains(where: status.hasPrefix) || (draft && status.hasSuffix(" · Syntax error"))
            if draft { detail = "Drafted " + status.dropFirst(7) }
            else if !running && status.hasPrefix("Drafting a change to ") {
                detail = "Requested a change to " + status.dropFirst("Drafting a change to ".count)
            } else if !running && status == "Investigating the selected files" {
                detail = "Started investigation"
            } else { detail = status }
            if formatRetry { icon = "arrow.clockwise" }
            else if warning { icon = "exclamationmark.triangle" }
            else if draft { icon = "pencil.line" }
            else if status.hasPrefix("Removed draft · ") { icon = "arrow.uturn.backward" }
            else if status.hasPrefix("Read ") {
                icon = "doc.text"
                // Only shorten complete, contiguous read receipts. Leave
                // older messages and empty results in their original form.
                if let match = status.wholeMatch(of: #/Read (.+) from line ([0-9]+) · ([0-9]+) lines?( · Result truncated)?( · Already in context · 0 new lines)?/#),
                   let first = Int(match.2), let count = Int(match.3),
                   first > 0, count > 0, count - 1 <= Int.max - first {
                    readPath = String(match.1)
                    let range = count == 1 ? String(first) : "\(first)–\(first + (count - 1))"
                    ranges = [range + (match.4 == nil ? "" : " partial") + (match.5 == nil ? "" : " repeated")]
                }
            }
            else if status.hasPrefix("Search") { icon = "magnifyingglass" }
            else if status.hasPrefix("Cargo on draft copy") || status.hasPrefix("Swift on draft copy") { icon = "testtube.2" }
            else if status.hasPrefix("Qwen · ") { icon = "text.bubble" }
            else { icon = running ? "circle.dotted" : "list.bullet" }
        }
    }

    static func steps(_ text: String, running: Bool, searches: [String] = []) -> [Step] {
        var result = [Step]()
        var terms = searches.makeIterator()
        for line in text.split(separator: "\n") {
            var step = Step(line, running: running)
            if step.detail.hasPrefix("Search · "), let term = terms.next(), !term.isEmpty {
                step.terms = [term]
            }
            if let path = step.readPath, let previous = result.last,
               let earlier = previous.readPath, earlier.utf8.elementsEqual(path.utf8) {
                result[result.count - 1].ranges += step.ranges
                result[result.count - 1].repeats += 1
            } else if let previous = result.last,
               step.icon == "magnifyingglass" || step.icon == "doc.text",
               (step.emptySearch && previous.emptySearch) ||
               (previous.terms.last == step.terms.last && previous.detail.utf8.elementsEqual(step.detail.utf8)) {
                result[result.count - 1].repeats += 1
                result[result.count - 1].terms += step.terms
            } else {
                result.append(step)
            }
        }
        return result
    }

    private func row(_ step: Step, at index: Int) -> some View {
        let pieces = step.detail.components(separatedBy: " · ")
        let label = step.readPath.map { "Read " + $0 }
            ?? step.terms.last.map { "Search “\($0)”" } ?? pieces.first ?? step.detail
        let detail = step.ranges.isEmpty ? pieces.dropFirst().joined(separator: " · ") : step.ranges.joined(separator: ", ")
        let finding = step.icon == "text.bubble"
        let color = step.warning ? Color.orange : step.draft ? Color.accentColor : Color.secondary
        let title = Text(verbatim: label).fontWeight(step.draft || finding ? .semibold : .regular)
            .foregroundColor(step.warning || step.draft || step.formatRetry ? color : .primary)
        let tail = Text(verbatim: detail.isEmpty ? "" : "  " + detail)
            .foregroundColor(step.icon == "text.bubble" ? .primary : .secondary)
        return HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: step.icon).frame(width: 16).foregroundStyle(color)
                .accessibilityHidden(true)
            Text("\(title)\(tail)")
                .lineLimit(step.longSearch && !expandedSearches.contains(index) ? 2 : nil)
                .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            if step.repeats > 1 && step.ranges.isEmpty {
                Text("×\(step.repeats)").monospacedDigit().foregroundStyle(.secondary)
                    .help(step.terms.isEmpty ? "Consecutive lookups with the same visible result." : step.terms.joined(separator: "\n"))
            }
            if step.longSearch {
                let open = expandedSearches.contains(index)
                Button {
                    if open { expandedSearches.remove(index) }
                    else { expandedSearches.insert(index) }
                } label: {
                    Image(systemName: open ? "chevron.up" : "chevron.down")
                        .frame(width: 22, height: 18).contentShape(Rectangle())
                }.buttonStyle(.plain).foregroundStyle(.secondary)
                    .accessibilityLabel(open ? "Collapse search results" : "Show all search results")
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
            .font(.system(size: finding || step.draft ? 13 : 12))
            .padding(.vertical, finding || step.draft ? 4 : 0)
    }

    var body: some View {
        let steps = Self.steps(text, running: running, searches: searches)
        let retries = steps.filter(\.formatRetry).count
        let expanded = steps.count <= 4 || (showLookups ?? running)
        VStack(alignment: .leading, spacing: 8) {
            if steps.count > 4 || retries > 0 {
                HStack(spacing: 14) {
                    if steps.count > 4 {
                        Button {
                            showLookups = !expanded
                        } label: {
                            Label("Activity · \(steps.reduce(0) { $0 + $1.repeats }) steps",
                                  systemImage: expanded ? "chevron.down" : "chevron.right")
                        }
                    }
                    if retries > 0 {
                        Button {
                            showRetries.toggle()
                        } label: {
                            Label(retries == 1 ? "1 retry" : "\(retries) retries", systemImage: "arrow.clockwise")
                                .underline(showRetries)
                        }.help(showRetries ? "Hide response format retries" : "Show response format retries in place")
                    }
                }.buttonStyle(.plain).foregroundStyle(.secondary).font(.callout)
            }
            ForEach(steps.indices, id: \.self) { index in
                let step = steps[index]
                let latest = running && index == steps.indices.last
                if step.formatRetry {
                    if showRetries { row(step, at: index) }
                    else if latest {
                        Label("Retrying response format…", systemImage: "arrow.clockwise")
                            .font(.callout).foregroundStyle(.secondary)
                    }
                } else if expanded || step.visibleWhenCollapsed(current: latest) {
                    row(step, at: index)
                }
            }
        }.font(.system(size: 13)).padding(.vertical, 3)
    }
}

// A repair preview needs a failure excerpt, never an old check receipt.
struct CheckRepair {
    let swift: Bool
    let recheck: String?
    let excerpt: String

    var tool: String { swift ? "Swift" : "Cargo" }

    static func saved(_ fields: [String: String]) -> Self? {
        guard let suite = fields["repairSuite"], suite == "cargo" || suite == "swift",
              let text = fields["repairExcerpt"], !text.isEmpty, text.utf8.count <= 2400 else { return nil }
        return Self(swift: suite == "swift", recheck: suite, excerpt: text)
    }
}

// Lives only in the open review. Saving a conversation keeps the summary.
struct TaskCheck: Decodable {
    let swift: Bool
    let program: String?
    let command: String
    let status: String
    let output: String
    let scratch: String
    let partial: Bool
    let repair: String
    var suite: String?
    var storage: String?

    // A fresh local preview can offer the same check. Don't silently
    // turn library tests into project tests or a program into a compile.
    var recheck: String? {
        guard !repair.isEmpty, program == nil else { return nil }
        if swift { return suite == "swift" ? "swift" : nil }
        return suite == "project" ? "cargo" : nil
    }

    var repairPreview: CheckRepair {
        CheckRepair(swift: swift, recheck: recheck, excerpt: repair)
    }

    // A manual run supersedes the earlier check for that tool, but
    // compilation alone cannot replace evidence from a standalone test.
    static func current(_ task: [TaskCheck], manual: [TaskCheck]) -> [TaskCheck] {
        task.filter { prior in
            prior.program != nil || !manual.contains { $0.swift == prior.swift }
        } + manual
    }

    static func manual(suite: String?, record: String, result: [String: String], command: String?) -> TaskCheck {
        let swift = suite == "swift"
        var repair = ""
        if result["failed"] == "true", let excerpt = result["repairExcerpt"], !excerpt.isEmpty {
            let attachment = [command, result["status"], excerpt].compactMap { $0 }.joined(separator: "\n")
            if attachment.utf8.count <= 2400 { repair = attachment }
        }
        return TaskCheck(swift: swift, program: nil, command: record, status: swift ? "Swift on a copy" : "Cargo on a copy",
                         output: result["output"] ?? "", scratch: result["scratch"] ?? "",
                         partial: result["partial"] == "true", repair: repair, suite: suite, storage: result["storage"])
    }

    // Only offer a direct repair when the user doesn't have to choose
    // which failure to attach. The request still needs a fresh preview.
    static func singleRepair(_ checks: [TaskCheck]) -> TaskCheck? {
        let failures = checks.filter { !$0.repair.isEmpty }
        return failures.count == 1 ? failures.first : nil
    }

    static func decode(_ raw: String?) -> [TaskCheck] {
        guard let raw else { return [] }
        return (try? JSONDecoder().decode([TaskCheck].self, from: Data(raw.utf8))) ?? []
    }
}

// The deadline limits new requests. A reply already in progress can
// still finish, even when the server takes longer than the task budget.
enum TaskClock {
    static func remaining(_ progress: [String: String]) -> String? {
        guard progress["checkpoint"] == nil,
              let turns = Int(progress["turnsLeft"] ?? ""), turns >= 0,
              let seconds = Int(progress["secondsLeft"] ?? ""), seconds >= 0 else { return nil }
        let time = String(format: "%d:%02d", seconds / 60, seconds % 60)
        if progress["checking"] == "yes" {
            if seconds == 0 { return "Stopping check…" }
            if turns == 0 { return "Final check · " + time }
        }
        if seconds == 0 || turns == 0 { return "Final request in progress" }
        return "\(turns) \(turns == 1 ? "turn" : "turns") left · \(time)"
    }
}

// Local, transient progress. The first item is the latest edited file.
// A final review has its own data and can only come from the task result.
struct LiveDraft: Decodable {
    let path: String
    let version: Int
    let added: Int
    let removed: Int
    let diff: String

    static func decode(_ value: String) -> [LiveDraft] {
        (try? JSONDecoder().decode([LiveDraft].self, from: Data(value.utf8))) ?? []
    }
}

struct LiveChanges: View {
    let drafts: [LiveDraft]
    @State private var expanded = false
    @State private var pinned: String?

    static func totals(_ drafts: [LiveDraft]) -> (added: Int, removed: Int) {
        drafts.reduce((added: 0, removed: 0)) { ($0.added + $1.added, $0.removed + $1.removed) }
    }

    static func visible(_ drafts: [LiveDraft], pinned: String?) -> LiveDraft? {
        drafts.first(where: { $0.path == pinned }) ?? drafts.first
    }

    static func nextPin(opening: Bool, current: LiveDraft) -> String? {
        opening ? current.path : nil
    }

    var body: some View {
        if let current = Self.visible(drafts, pinned: pinned) {
            let totals = Self.totals(drafts)
            VStack(alignment: .leading, spacing: 8) {
                Button {
                    pinned = Self.nextPin(opening: !expanded, current: current)
                    expanded.toggle()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: expanded ? "chevron.down" : "chevron.right").frame(width: 16)
                        Text(drafts.count == 1 ? "Draft · 1 file" : "Draft").foregroundStyle(.secondary).fixedSize()
                        Text(verbatim: current.path).lineLimit(1).truncationMode(.middle).help(current.path)
                        Text("v\(current.version)").monospacedDigit().foregroundStyle(.secondary)
                        Spacer(minLength: 4)
                        LineCounts(added: current.added, removed: current.removed)
                    }.font(.callout.weight(.medium)).contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .accessibilityLabel(expanded ? "Hide draft diff" : "Show draft diff")
                    .accessibilityValue("\(current.path), version \(current.version), \(current.added) added, \(current.removed) removed")
                if drafts.count > 1 {
                    HStack(spacing: 8) {
                        Text("All \(drafts.count) files").font(.callout.weight(.medium))
                        LineCounts(added: totals.added, removed: totals.removed)
                    }.accessibilityElement(children: .combine)
                        .accessibilityLabel("\(drafts.count) files changed, \(totals.added) lines added, \(totals.removed) lines removed")
                }
                if expanded {
                    HStack {
                        if let latest = drafts.first, current.path != latest.path {
                            Button {
                                pinned = nil
                            } label: {
                                Label("New edit · \(latest.path)", systemImage: "arrow.down.right")
                                    .lineLimit(1).truncationMode(.middle)
                            }.buttonStyle(.link).font(.callout)
                                .accessibilityLabel("Follow latest edit in \(latest.path)")
                                .help("Follow latest edit in \(latest.path)")
                        } else {
                            Text("In memory · Not applied").font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if drafts.count > 1 {
                            Menu(pinned == nil ? "Latest of \(drafts.count) files" : "Choose file") {
                                Button("Follow latest edit") { pinned = nil }
                                ForEach(drafts, id: \.path) { file in
                                    Button(file.path) { pinned = file.path }
                                }
                            }.fixedSize()
                        }
                    }
                    ChangeText(text: current.diff, diff: true)
                        .frame(height: 192).background(.primary.opacity(0.035), in: RoundedRectangle(cornerRadius: 6))
                }
            }.onChange(of: drafts.map(\.path)) { _, paths in
                if let pinned, !paths.contains(pinned) { self.pinned = nil }
            }
        }
    }
}

// A saved turn is still one verbatim string. Fold only the routine
// portion of a complete historical activity block. Nothing parsed here
// can supply a check result, a task or an action to the runtime.
struct SavedTurnTranscript: View {
    let text: String
    @State private var expanded = false

    struct Work {
        let request: String
        let log: String
        let outcome: String
        let notices: String
        let count: Int
        let retries: Int

        init?(_ text: String) {
            guard text.hasPrefix("Task · "),
                  let first = text.firstMatch(of: #/\n\nTask 1 of [0-9]+ · Investigating the selected files\n/#),
                  let end = text.range(of: "\n\n", range: first.range.upperBound..<text.endIndex) else { return nil }
            let start = text.index(first.range.lowerBound, offsetBy: 2)
            let block = text[start..<end.lowerBound]
            let lines = block.split(separator: "\n")
            guard lines.count > 5, lines.count < 512,
                  block.contains("\nTask 2 of "), !block.contains("\n@@ -") else { return nil }
            var retryCount = 0
            let important = lines.filter { line in
                let step = AgentActivity.Step(line)
                if step.formatRetry {
                    retryCount += 1
                    return false
                }
                if step.warning { return true }
                if step.draft || step.readPath != nil || step.detail.hasPrefix("Search · ") { return false }
                return !step.detail.hasPrefix("Reviewing the draft · ") &&
                    step.detail != "Started investigation" && !step.detail.hasPrefix("Qwen · ")
            }
            guard lines.count - important.count >= 5 else { return nil }
            request = String(text[..<start])
            log = String(block)
            outcome = String(text[end.lowerBound...])
            notices = important.joined(separator: "\n")
            count = lines.count
            retries = retryCount
        }
    }

    var body: some View {
        if let work = Work(text) {
            ChangeTranscript(text: work.request)
            let retries = work.retries == 1 ? " · 1 retry" : work.retries > 1 ? " · \(work.retries) retries" : ""
            DisclosureGroup("Saved activity · \(work.count) steps\(retries)", isExpanded: $expanded) {
                Text(verbatim: work.log).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if !expanded && !work.notices.isEmpty {
                Text(verbatim: work.notices).font(.callout).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ChangeTranscript(text: work.outcome)
        } else {
            ChangeTranscript(text: text)
        }
    }
}

// Presentation only. Neither a transcript nor a diff header establishes
// which files were written or which checks ran. Keep the full saved text.
struct ChangeTranscript: View {
    struct Part {
        let text: String
        var added = 0
        var removed = 0
    }

    let text: String

    static func parts(_ text: String) -> [Part] {
        guard text.contains("@@ -") else { return [Part(text: text)] }
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        var parts: [Part] = []
        var start = 0
        var index = 0
        func capture(_ end: Int, added: Int = 0, removed: Int = 0) {
            guard end > start else { return }
            let block = lines[start..<end].joined(separator: "\n") + (end < lines.count ? "\n" : "")
            if !block.isEmpty { parts.append(Part(text: block, added: added, removed: removed)) }
            start = end
        }
        while index < lines.count {
            let first = index
            var added = 0, removed = 0
            // Match complete unified hunks only. Never consume the next
            // heading or receipt based on indentation or a leading sign.
            while index < lines.count, lines[index].hasPrefix("@@ -"),
                  let header = lines[index].wholeMatch(of: #/@@ -[0-9]+,([0-9]+) \+[0-9]+,([0-9]+) @@/#),
                  var old = Int(header.1), var new = Int(header.2) {
                var end = index + 1
                var plus = 0, minus = 0
                while end < lines.count && (old > 0 || new > 0) {
                    switch lines[end].first {
                    case "+": new -= 1; plus += 1
                    case "-": old -= 1; minus += 1
                    case " ": old -= 1; new -= 1
                    default: old = -1
                    }
                    if old < 0 || new < 0 { break }
                    end += 1
                    if end < lines.count && lines[end] == "\\ No newline at end of file" { end += 1 }
                }
                guard old == 0, new == 0, plus + minus > 0 else { break }
                added += plus
                removed += minus
                index = end
            }
            if index == first {
                index += 1
            } else {
                capture(first)
                capture(index, added: added, removed: removed)
            }
        }
        capture(lines.count)
        return parts
    }

    var body: some View {
        let parts = Self.parts(text)
        VStack(alignment: .leading, spacing: 8) {
            ForEach(parts.indices, id: \.self) { index in
                let part = parts[index]
                if part.added + part.removed > 0 {
                    DisclosureGroup {
                        ChangeText(text: part.text, diff: true)
                            .frame(height: 224)
                    } label: {
                        HStack {
                            Label("View diff", systemImage: "arrow.left.arrow.right")
                            Text("+\(part.added)  −\(part.removed)").monospacedDigit()
                        }.font(.callout.bold())
                    }
                } else {
                    Text(verbatim: part.text.trimmingCharacters(in: .newlines)).lineSpacing(3).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

struct LineCounts: View {
    let added: Int
    let removed: Int
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 7) {
            Text("+\(added)").foregroundStyle(scheme == .dark ? Color.mint : Color(red: 0.04, green: 0.43, blue: 0.24))
            Text("−\(removed)").foregroundStyle(scheme == .dark ? Color(red: 1, green: 0.55, blue: 0.54) : Color(red: 0.75, green: 0.16, blue: 0.19))
        }.font(.system(size: 12, weight: .medium, design: .monospaced)).fixedSize()
            .accessibilityElement(children: .combine)
    }
}

// Decorations use UTF-16 offsets into the unaltered patch. Git can omit
// counts of one and append a function name after the closing @@.
struct PatchLine {
    let kind: Character
    var old: Int?
    var new: Int?

    static func index(_ patch: String) -> [Int: PatchLine] {
        var result: [Int: PatchLine] = [:]
        var offset = 0, old = 0, new = 0, left = 0, right = 0
        for line in patch.utf8.split(separator: 10, omittingEmptySubsequences: false) {
            let value = String(decoding: line, as: UTF8.self)
            defer { offset += value.utf16.count + 1 }
            if value.hasPrefix("@@ "),
               let header = value.prefixMatch(of: #/@@ -([0-9]+)(?:,([0-9]+))? \+([0-9]+)(?:,([0-9]+))? @@/#),
               let a = Int(header.1), let b = Int(header.2 ?? "1"),
               let c = Int(header.3), let d = Int(header.4 ?? "1"),
               a <= Int.max - b, c <= Int.max - d {
                (old, left, new, right) = (a, b, c, d)
                result[offset] = PatchLine(kind: "@")
            } else if left > 0 || right > 0 {
                switch value.first {
                case "+" where right > 0:
                    result[offset] = PatchLine(kind: "+", new: new)
                    new += 1
                    right -= 1
                case "-" where left > 0:
                    result[offset] = PatchLine(kind: "-", old: old)
                    old += 1
                    left -= 1
                case " " where left > 0 && right > 0:
                    result[offset] = PatchLine(kind: " ", old: old, new: new)
                    old += 1
                    new += 1
                    left -= 1
                    right -= 1
                case "\\": break
                default: left = 0; right = 0
                }
            }
        }
        return result
    }
}

// The viewport can move independently of the original text selection.
struct PatchNavigation {
    let headers: [Int]

    init(_ rows: [Int: PatchLine]) {
        headers = rows.compactMap { $0.value.kind == "@" ? $0.key : nil }.sorted()
    }

    func destination(from offset: Int, forward: Bool) -> Int? {
        guard !headers.isEmpty else { return nil }
        if forward { return headers.first { $0 > offset } ?? headers.first }
        guard let current = headers.lastIndex(where: { $0 <= offset }), current > 0 else { return headers.last }
        return headers[current - 1]
    }
}

// Draw gutters outside the text storage so selection and copy retain
// exactly the original diff, including whitespace and newline markers.
private final class PatchView: NSTextView {
    var rows: [Int: PatchLine] = [:] {
        didSet {
            navigation = PatchNavigation(rows)
            jump = nil
            let help = navigation.headers.count > 1 ? "Next change ⌘] · Previous change ⌘[" : nil
            toolTip = help
            setAccessibilityHelp(help)
        }
    }
    private var navigation = PatchNavigation([:])
    private var jump: (offset: Int, y: CGFloat, selection: NSRange)?

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if window?.firstResponder === self, navigation.headers.count > 1,
           event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command,
           let key = event.charactersIgnoringModifiers, key == "]" || key == "[" {
            moveToChange(forward: key == "]")
            return true
        }
        return super.performKeyEquivalent(with: event)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = super.menu(for: event)
        guard navigation.headers.count > 1, let result = menu?.copy() as? NSMenu else { return menu }
        result.addItem(.separator())
        for (title, key) in [("Previous Change", "["), ("Next Change", "]")] {
            let item = result.addItem(withTitle: title, action: #selector(jumpToChange(_:)), keyEquivalent: key)
            item.target = self
        }
        return result
    }

    @objc private func jumpToChange(_ sender: NSMenuItem) {
        moveToChange(forward: sender.keyEquivalent == "]")
    }

    private func moveToChange(forward: Bool) {
        guard let layout = layoutManager, let container = textContainer,
              let scroll = enclosingScrollView else { return }
        let clip = scroll.contentView
        let selection = selectedRange()
        let anchor: Int
        if let jump, jump.y == clip.bounds.minY, jump.selection == selection {
            anchor = jump.offset
        } else {
            let rect = visibleRect.offsetBy(dx: -textContainerOrigin.x, dy: -textContainerOrigin.y)
            let glyphs = layout.glyphRange(forBoundingRect: rect, in: container)
            let visible = layout.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            anchor = NSLocationInRange(selection.location, visible) ? selection.location : visible.location
        }
        guard let target = navigation.destination(from: anchor, forward: forward) else { return }
        let glyph = layout.glyphIndexForCharacter(at: target)
        let line = layout.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        var bounds = clip.bounds
        bounds.origin.y = line.minY
        clip.scroll(to: clip.constrainBoundsRect(bounds).origin)
        scroll.reflectScrolledClipView(clip)
        jump = (target, clip.bounds.minY, selection)
        needsDisplay = true
    }

    override func drawBackground(in rect: NSRect) {
        super.drawBackground(in: rect)
        guard let layout = layoutManager, let container = textContainer, !rows.isEmpty else { return }
        let origin = textContainerOrigin
        let range = layout.glyphRange(forBoundingRect: rect.offsetBy(dx: -origin.x, dy: -origin.y), in: container)
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular),
            .foregroundColor: NSColor.secondaryLabelColor
        ]
        layout.enumerateLineFragments(forGlyphRange: range) { [self] line, _, _, glyphs, _ in
            guard glyphs.length > 0 else { return }
            let offset = layout.characterIndexForGlyph(at: glyphs.location)
            guard let row = rows[offset] else { return }
            let y = origin.y + line.minY
            if jump?.offset == offset {
                NSColor.controlAccentColor.setFill()
                NSRect(x: 4, y: y, width: 3, height: line.height).fill()
            }
            let fill: NSColor?
            switch row.kind {
            case "+": fill = .systemGreen
            case "-": fill = .systemRed
            case "@": fill = .systemBlue
            default: fill = nil
            }
            if let fill {
                fill.withAlphaComponent(row.kind == "@" ? 0.09 : 0.14).setFill()
                NSRect(x: 0, y: y, width: bounds.width, height: line.height).fill()
            }
            for (x, number) in [(origin.x / 2 - 10, row.old), (origin.x - 10, row.new)] {
                guard let number else { continue }
                let label = String(number) as NSString
                let size = label.size(withAttributes: attrs)
                label.draw(at: NSPoint(x: x - size.width, y: y + (line.height - size.height) / 2), withAttributes: attrs)
            }
        }
    }
}

struct ChangeText: NSViewRepresentable {
    let text: String
    let diff: Bool

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        let view = PatchView(usingTextLayoutManager: false)
        view.drawsBackground = false
        view.isEditable = false
        view.isSelectable = true
        view.isRichText = false
        view.isHorizontallyResizable = true
        view.isVerticallyResizable = true
        view.autoresizingMask = [.width]
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        view.textContainer?.widthTracksTextView = false
        view.textContainer?.containerSize = view.maxSize
        view.textContainer?.lineFragmentPadding = 0
        view.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        view.textColor = .labelColor
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = 21
        view.defaultParagraphStyle = style
        scroll.documentView = view
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? PatchView else { return }
        let inset: CGFloat = diff ? 96 : 14
        guard view.textContainerInset.width != inset || !view.string.utf8.elementsEqual(text.utf8) else { return }
        view.setAccessibilityLabel(diff ? "Diff" : "Proposed file")
        view.textContainerInset = NSSize(width: inset, height: 9)
        view.rows = diff ? PatchLine.index(text) : [:]
        view.string = text
        view.setSelectedRange(NSRange(location: 0, length: 0))
        scroll.contentView.scroll(to: .zero)
        scroll.reflectScrolledClipView(scroll.contentView)
        view.needsDisplay = true
    }
}

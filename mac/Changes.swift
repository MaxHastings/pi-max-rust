import SwiftUI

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
    @State private var collapsed = false

    struct Step {
        let detail: String
        let icon: String
        let draft: Bool
        let warning: Bool

        init(_ line: Substring) {
            let status: String
            if let prefix = line.firstMatch(of: #/^(Task|Request) [0-9]+ of [0-9]+ · /#) {
                status = String(line[prefix.range.upperBound...])
            } else { status = String(line) }
            draft = status.hasPrefix("Staged ")
            warning = ["Edit rejected", "Invalid action", "Task interrupted", "Output limit", "Retrying interrupted"]
                .contains(where: status.hasPrefix) || (draft && status.hasSuffix(" · Syntax error"))
            detail = draft ? "Drafted " + status.dropFirst(7) : status
            if warning { icon = "exclamationmark.triangle" }
            else if draft { icon = "pencil.line" }
            else if status.hasPrefix("Read ") { icon = "doc.text" }
            else if status.hasPrefix("Search") { icon = "magnifyingglass" }
            else { icon = "circle.dotted" }
        }
    }

    private func row(_ step: Step) -> some View {
        let pieces = step.detail.components(separatedBy: " · ")
        let label = pieces.first ?? step.detail
        let detail = pieces.dropFirst().joined(separator: " · ")
        let color = step.warning ? Color.orange : step.draft ? Color.accentColor : Color.secondary
        let title = Text(verbatim: label).fontWeight(step.draft ? .semibold : .regular)
            .foregroundColor(step.warning || step.draft ? color : .primary)
        let tail = Text(verbatim: detail.isEmpty ? "" : "  " + detail).foregroundColor(.secondary)
        return HStack(alignment: .firstTextBaseline, spacing: 9) {
            Image(systemName: step.icon).frame(width: 16).foregroundStyle(color)
                .accessibilityHidden(true)
            Text("\(title)\(tail)")
                .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    var body: some View {
        let steps = text.split(separator: "\n").map(Step.init)
        VStack(alignment: .leading, spacing: 9) {
            if !running && steps.count > 4 {
                Button {
                    collapsed.toggle()
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: collapsed ? "chevron.right" : "chevron.down").frame(width: 16)
                        Text("Activity · \(steps.count) steps")
                    }
                }.buttonStyle(.plain).foregroundStyle(.secondary)
            }
            ForEach(steps.indices, id: \.self) { index in
                let step = steps[index]
                if !collapsed || step.warning || step.draft { row(step) }
            }
        }.font(.system(size: 13)).padding(.vertical, 3)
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

struct ChangeText: View {
    let text: String
    let diff: Bool

    private var styled: AttributedString {
        var result = AttributedString()
        for (index, line) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if index > 0 { result.append(AttributedString("\n")) }
            var row = AttributedString(String(line))
            switch line.first {
            case "+": row.backgroundColor = .green.opacity(0.17)
            case "-": row.backgroundColor = .red.opacity(0.17)
            case "@": row.backgroundColor = .accentColor.opacity(0.14)
            default: break
            }
            result.append(row)
        }
        return result
    }

    var body: some View {
        ScrollView([.vertical, .horizontal]) {
            Group {
                if diff && text.utf8.count < 256 * 1024 { Text(styled) }
                else { Text(verbatim: text) }
            }.font(.system(.body, design: .monospaced)).textSelection(.enabled)
                .fixedSize().padding()
        }.defaultScrollAnchor(.topLeading, for: .alignment).background(.background)
    }
}

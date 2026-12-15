import SwiftUI

// Project-wide, transient snapshots. No connection to the task transcript.
struct WorkingChanges: View {
    let root: String
    let close: () -> Void
    @Environment(\.colorScheme) private var scheme
    @State private var entries: [[String]]?
    @State private var selected = ""
    @State private var patch = ""
    @State private var problem = ""
    @State private var reading = false

    private func read(_ op: String, path: String = "", title: String = "") {
        guard !reading else { return }
        reading = true
        problem = ""
        patch = ""
        selected = title
        if op == "git_status" { entries = nil }
        let input = ["op": op, "root": root, "path": path]
        Task {
            let result = await Task.detached { call(input) }.value
            defer { reading = false }
            if let error = result["error"] {
                problem = error
            } else if let diff = result["diff"] {
                if diff.isEmpty { problem = "No difference now. Refresh to update the list." }
                else { patch = diff }
            } else if let data = result["entries"],
                      let rows = try? JSONDecoder().decode([[String]].self, from: Data(data.utf8)),
                      rows.allSatisfy({ $0.count == 2 && $0[0].count == 2 }) {
                entries = rows
            } else {
                problem = "Could not read Git status."
            }
        }
    }

    private func fileRow(_ name: String, code: String, staged: Bool) -> some View {
        let kind = staged ? "Staged" : "Unstaged"
        let status = ["A": "added", "M": "modified", "D": "deleted", "T": "type changed"][code] ?? code
        let title = kind + " · " + name
        let active = selected == title
        return Button {
            read(staged ? "git_staged" : "git_unstaged", path: name, title: title)
        } label: {
            HStack(spacing: 7) {
                Image(systemName: "doc").foregroundStyle(.secondary)
                Text(verbatim: name).lineLimit(1).truncationMode(.middle)
                Spacer(minLength: 2)
                Text(verbatim: code).font(.caption.monospaced().bold())
                    .foregroundStyle(code == "D" ? Color.red : code == "A" ? .green : .secondary)
            }.padding(.horizontal, 9).frame(height: 30)
                .background(active ? Color.primary.opacity(0.095) : .clear, in: RoundedRectangle(cornerRadius: 6))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(title).accessibilityValue(status)
            .accessibilityAddTraits(active ? .isSelected : [])
            .help(title + " · " + status + "\nRead the current Git diff for this file.")
    }

    private enum Row {
        case heading(String)
        case file(String, String, Bool)
        case name(String)
    }

    // A path can occur in both comparisons. Use one ordered list so
    // the rows of each group don't reuse the same lazy-stack indices.
    private func files(_ rows: [[String]]) -> some View {
        let groups = Dictionary(grouping: rows) { row in
            switch row[0] {
            case "??": return "Untracked"
            case "AA", "DD": return "Unmerged"
            default: return row[0].contains("U") ? "Unmerged" : "Tracked"
            }
        }
        var items = [Row]()
        let tracked = groups["Tracked"] ?? []
        for staged in [false, true] {
            let list = tracked.filter { (staged ? $0[0].first : $0[0].last) != " " }
            if list.isEmpty { continue }
            items.append(.heading((staged ? "Staged" : "Unstaged") + " · \(list.count)"))
            for row in list {
                items.append(.file(row[1], String(staged ? row[0].prefix(1) : row[0].suffix(1)), staged))
            }
        }
        for kind in ["Unmerged", "Untracked"] {
            if let group = groups[kind] {
                items.append(.heading(kind + " · names only"))
                items.append(contentsOf: group.map { .name($0[1]) })
            }
        }
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 1) {
                ForEach(items.indices, id: \.self) { i in
                    switch items[i] {
                    case .heading(let label):
                        Text(verbatim: label).font(.callout.bold()).foregroundStyle(.secondary).padding(8)
                    case .file(let name, let code, let staged):
                        fileRow(name, code: code, staged: staged)
                    case .name(let name):
                        Text(verbatim: name).textSelection(.enabled).padding(.horizontal, 9).padding(.vertical, 4)
                    }
                }
            }.padding(9)
        }.frame(width: 236).background(WorkspacePalette(scheme).sidebar)
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Button("Back to thread", systemImage: "chevron.left", action: close)
                    .keyboardShortcut(.cancelAction)
                Divider().frame(height: 16)
                Text("Git changes").font(.headline)
                Text(verbatim: URL(fileURLWithPath: root).lastPathComponent).foregroundStyle(.secondary)
                    .lineLimit(1).truncationMode(.middle).help(root)
                Spacer()
                if reading { ProgressView().controlSize(.small) }
                Button("Refresh changes", systemImage: "arrow.clockwise") { read("git_status") }
                    .labelStyle(.iconOnly).help("Refresh changes")
            }.buttonStyle(.plain).padding(.horizontal, 18).frame(height: 49)
            Divider()
            HStack(spacing: 0) {
                if let entries, !entries.isEmpty {
                    files(entries)
                    Divider()
                }
                VStack(spacing: 0) {
                    if !selected.isEmpty {
                        Text(verbatim: selected).lineLimit(2).truncationMode(.middle).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading).padding(14)
                        Divider()
                    }
                    if !problem.isEmpty {
                        Text(verbatim: problem).foregroundStyle(.red).textSelection(.enabled).padding()
                    } else if !patch.isEmpty {
                        ChangeText(text: patch, diff: true).id(selected)
                    } else if !reading, let entries {
                        ContentUnavailableView(entries.isEmpty ? "No Git changes" : "Select a file",
                            systemImage: entries.isEmpty ? "checkmark.circle" : "arrow.left.arrow.right",
                            description: Text(entries.isEmpty ? "Ignored files and submodules are excluded." : "Staged compares HEAD to the index. Unstaged compares the index to disk."))
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            }.frame(maxHeight: .infinity)
            Divider()
            Text("Local snapshot of the whole project · Includes other work · Nothing shared or saved")
                .font(.caption).foregroundStyle(.secondary).frame(height: 30)
        }.background(WorkspacePalette(scheme).canvas).disabled(reading)
            .onAppear { if entries == nil && problem.isEmpty { read("git_status") } }
    }
}

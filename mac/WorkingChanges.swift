import SwiftUI

// Project-wide, transient snapshots. No connection to the task transcript.
struct WorkingChanges: View {
    let root: String
    @Environment(\.dismiss) private var dismiss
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
                if diff.isEmpty { problem = "No difference now. Refresh changes to check the list." }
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

    private func comparison(_ code: Character, _ name: String, staged: Bool) -> some View {
        let kind = staged ? "Staged" : "Unstaged"
        let status = ["A": "added", "M": "modified", "D": "deleted", "T": "type changed"][String(code)] ?? String(code)
        let title = kind + " · " + name
        return Button {
            read(staged ? "git_staged" : "git_unstaged", path: name, title: title)
        } label: {
            Text(kind + " · " + status)
                .foregroundStyle(Color.accentColor)
                .padding(.horizontal, 6).padding(.vertical, 3)
                .background(selected == title ? Color.accentColor.opacity(0.15) : .clear, in: RoundedRectangle(cornerRadius: 4))
        }.buttonStyle(.plain).accessibilityLabel(title)
    }

    private func files(_ rows: [[String]]) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 5) {
                ForEach(rows.indices, id: \.self) { i in
                    let code = rows[i][0], path = rows[i][1]
                    Text(verbatim: path).font(.callout.monospaced()).textSelection(.enabled)
                    if code == "??" {
                        Text("Untracked · name only").foregroundStyle(.secondary)
                    } else if code.contains("U") || code == "AA" || code == "DD" {
                        Text("Unmerged · resolve in Git").foregroundStyle(.secondary)
                    } else {
                        if let first = code.first, first != " " { comparison(first, path, staged: true) }
                        if let last = code.last, last != " " { comparison(last, path, staged: false) }
                    }
                    Divider()
                }
            }
        }.frame(width: 238)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Working changes").font(.title2.bold())
                Spacer()
                if reading { ProgressView().controlSize(.small) }
                if entries != nil { Button("Refresh changes") { read("git_status") } }
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(verbatim: root).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
            if let entries {
                if entries.isEmpty {
                    Text("Git reported no changes outside ignored files and submodules.")
                } else {
                    Text("All work in this project · Choose a comparison to run git diff for that path now.").font(.callout)
                    HStack(spacing: 12) {
                        files(entries)
                        Divider()
                        VStack(alignment: .leading) {
                            if selected.isEmpty {
                                Text("Staged compares HEAD with the index. Unstaged compares the index with files on disk.")
                                    .foregroundStyle(.secondary)
                            } else {
                                Text(verbatim: selected).font(.headline).textSelection(.enabled)
                                if !patch.isEmpty { ChangeText(text: patch, diff: true).id(selected) }
                            }
                            Spacer(minLength: 0)
                        }.frame(maxWidth: .infinity, alignment: .leading)
                    }
                    Text("Local snapshot · Files can change. Close to discard.").font(.caption).foregroundStyle(.secondary)
                }
            } else {
                Text("Run git status locally across this checkout, including work from other threads and tools. Git can read private files and history. Untracked items show names only. Ignored files and submodules are excluded.")
                Text("Read-only sandbox · No uploads or saved results.").foregroundStyle(.secondary)
                Button("Read changes") { read("git_status") }.buttonStyle(.borderedProminent)
            }
            if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red).textSelection(.enabled) }
            Spacer(minLength: 0)
        }.padding(20).frame(width: 780, height: entries?.isEmpty == false ? 540 : 275)
            .disabled(reading).interactiveDismissDisabled(reading)
    }
}

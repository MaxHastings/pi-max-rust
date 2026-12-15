import SwiftUI

struct ProjectDirection: Codable, Equatable {
    var text: String
    var objectives: [String]
    var completed: [String]
    var focus: Int?

    init(from decoder: Decoder) throws {
        let fields = try decoder.container(keyedBy: CodingKeys.self)
        text = try fields.decode(String.self, forKey: .text)
        objectives = try fields.decodeIfPresent([String].self, forKey: .objectives) ?? []
        completed = try fields.decodeIfPresent([String].self, forKey: .completed) ?? []
        focus = try fields.decodeIfPresent(Int.self, forKey: .focus)
    }

    static func decode(_ text: String?) -> Self? {
        guard let text else { return nil }
        return try? JSONDecoder().decode(Self.self, from: Data(text.utf8))
    }

    var summary: String {
        if let focus, objectives.indices.contains(focus) { return objectives[focus] }
        return objectives.isEmpty ? "Objectives…" : "Let Pi choose · \(objectives.count) open"
    }

    mutating func remove(_ index: Int) {
        objectives.remove(at: index)
        if let focus {
            if focus == index { self.focus = nil }
            else if focus > index { self.focus = focus - 1 }
        }
    }
}

struct ObjectivesEditor: View {
    let root: String
    let record: Fields
    @State var draft: ProjectDirection
    let saved: (Fields) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var idea = ""
    @State private var source = ""
    @State private var preview: Fields?
    @State private var problem = ""
    private var changed: Bool { draft != ProjectDirection.decode(record["direction"]) || !idea.isEmpty }

    private func request(_ op: String) {
        var input = ["op":op, "root":root, "revision":record["revision"] ?? ""]
        if op == "save_objectives" {
            guard let bytes = try? JSONEncoder().encode(draft) else { return }
            input["direction"] = String(decoding: bytes, as: UTF8.self)
        } else if op == "undo_import" {
            input["beforeImport"] = record["beforeImport"]
        } else {
            input["profile"] = source
            input["sourceRevision"] = preview?["sourceRevision"]
            input["direction"] = preview?["direction"]
        }
        let result = call(input)
        if let error = result["error"] { problem = error; return }
        problem = ""
        if op == "preview_import" {
            preview = result
        } else {
            saved(result)
            dismiss()
        }
    }

    private func outline(_ direction: ProjectDirection) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: direction.text).textSelection(.enabled)
            ForEach(direction.objectives.indices, id: \.self) { i in
                Text(verbatim: (i == direction.focus ? "Current focus · " : "Open · ") + direction.objectives[i])
            }
            ForEach(direction.completed.indices, id: \.self) { i in
                Text(verbatim: "Completed · " + direction.completed[i]).foregroundStyle(.secondary)
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder private var editor: some View {
        Text("Current focus").font(.headline)
        Text("Build and Maintain use Direction and the focused objective, or all open objectives if Pi chooses. Completed items stay local.").foregroundStyle(.secondary)
        Button("Let Pi choose") { draft.focus = nil }.disabled(draft.focus == nil)
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                ForEach(draft.objectives.indices, id: \.self) { index in
                    HStack {
                        TextField("Objective", text: Binding(get: {
                            draft.objectives.indices.contains(index) ? draft.objectives[index] : ""
                        }, set: { value in
                            if draft.objectives.indices.contains(index) { draft.objectives[index] = value }
                        }), axis: .vertical).accessibilityLabel("Objective \(index + 1)")
                        Button(draft.focus == index ? "Focused" : "Focus") { draft.focus = index }
                            .disabled(draft.focus == index).accessibilityLabel("Focus objective \(index + 1)")
                        Button("Complete") {
                            draft.completed.append(draft.objectives[index])
                            draft.remove(index)
                        }.accessibilityLabel("Complete objective \(index + 1)")
                        Button("Remove") { draft.remove(index) }.accessibilityLabel("Remove objective \(index + 1)")
                    }
                }
                if !draft.completed.isEmpty {
                    Text("Completed").font(.headline)
                    ForEach(draft.completed.indices, id: \.self) { index in
                        HStack {
                            Text(verbatim: draft.completed[index])
                            Spacer()
                            Button("Reopen") { draft.objectives.append(draft.completed.remove(at: index)) }
                                .accessibilityLabel("Reopen objective \(index + 1)")
                        }
                    }
                }
            }.padding(4)
        }
        HStack {
            TextField("New objective", text: $idea, axis: .vertical).lineLimit(1...3).accessibilityLabel("New objective")
            Button("Add as written") { draft.objectives.append(idea); idea = "" }
                .disabled(idea.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        }
        Divider()
        if let before = ProjectDirection.decode(record["beforeImport"]) {
            Text("The next direction save ends undo. Restore the previous native direction below to reverse this import.")
            ScrollView { outline(before) }.frame(maxHeight: 80)
            Button("Undo import") { request("undo_import") }.disabled(changed)
        } else {
            Text("Import from Electron").font(.headline)
            Text("Choose a profile folder to preview this project’s direction only. Nothing is sent. Electron files, sessions and credentials stay untouched.").font(.callout)
            HStack {
                TextField("Electron profile folder", text: $source).accessibilityLabel("Electron profile folder")
                Button("Choose…") {
                    let panel = NSOpenPanel()
                    panel.canChooseDirectories = true
                    panel.canChooseFiles = false
                    if panel.runModal() == .OK, let folder = panel.url { source = folder.resolvingSymlinksInPath().path }
                }
                Button("Preview import") { request("preview_import") }.disabled(source.isEmpty)
            }.disabled(changed)
        }
        HStack {
            Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
            Spacer()
            Button("Save objectives") { request("save_objectives") }
                .buttonStyle(.borderedProminent).disabled(!changed || !idea.isEmpty)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Project objectives").font(.title2.bold())
            Text(verbatim: root).font(.caption).textSelection(.enabled)
            if let imported = ProjectDirection.decode(preview?["direction"]) {
                Text(verbatim: "From " + source).textSelection(.enabled)
                ScrollView {
                    Text("Current native direction").font(.headline)
                    outline(draft)
                    Divider()
                    Text("Incoming direction").font(.headline)
                    outline(imported)
                }
                Text("Import replaces Direction and objectives on this Mac. Native keeps the previous version for undo until your next direction save. No project files will change.")
                HStack {
                    Button("Back") { preview = nil; problem = "" }.keyboardShortcut(.cancelAction)
                    Spacer()
                    Button("Import into Native") { request("import_direction") }.buttonStyle(.borderedProminent)
                }
            } else {
                editor
            }
            if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red) }
        }.padding(22).frame(width: 700, height: 585).interactiveDismissDisabled()
    }
}

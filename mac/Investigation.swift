import SwiftUI

struct InvestigationDraft: Identifiable {
    let id = UUID()
    let text: String
    let task: Bool
    var output = ""
    var reuse: String?
    var planRevision: String?
}

struct InvestigationSheet: View {
    let root: String
    let task: Bool
    let reuse: String?
    let planRevision: String?
    @State var question: String
    @State var output: String
    let begin: (String, String, String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var folder = ""
    @State private var suffix = ""
    @State private var review: Fields = [:]
    @State private var files: [[String]] = []
    @State private var selection = -1
    @State private var reading = false
    @State private var adding = false
    @State private var error = ""

    private func read() {
        let input = ["op":"snapshot", "planRevision":planRevision ?? "", "root":root, "folder":folder, "suffix":suffix, "answer":question, "output":output,
                     "scope": review["scope"] ?? "", "purpose": task ? "task" : "question"]
        reading = true
        error = ""
        Task {
            let result = await Task.detached { call(input) }.value
            reading = false
            guard let raw = result["files"],
                  let items = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)),
                  !items.isEmpty, items.allSatisfy({ $0.count == 2 }) else {
                error = result["error"] ?? "Could not preview the snapshot."
                return
            }
            selection = -1
            files = items
            review = result
            adding = false
        }
    }

    private func forget() {
        _ = call(["op":"cancel"])
        review = [:]
        files = []
    }

    @ViewBuilder private var taskFields: some View {
        TextEditor(text: $question).font(.body).frame(height: output.isEmpty ? 86 : 50).accessibilityLabel("Task description")
        if !output.isEmpty {
            Text("Check output · remove private details. Each request can include this excerpt.").bold()
            TextEditor(text: $output).font(.callout.monospaced()).frame(height: 86).accessibilityLabel("Task check output")
        }
    }

    var body: some View {
        if let reuse {
            if let prompt = review["prompt"] {
                RequestReview(action: "Clarification", request: review, prompt: prompt,
                              cancel: forget, send: { begin(prompt, reuse, question, output) })
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Clarify task").font(.title2.bold())
                    Text(verbatim: root).textSelection(.enabled)
                    Text("Revise the goal using only the earlier task’s returned lines. Start a new task for fresh or additional source.")
                    taskFields
                    if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                    HStack {
                        Spacer()
                        Button("Cancel") { forget(); dismiss() }
                        Button("Review clarification") {
                            review = call(["op":"clarify_task", "scope":reuse, "answer":question, "output":output])
                            error = review["error"] ?? ""
                        }.buttonStyle(.borderedProminent)
                    }
                }.padding(22).frame(width: 710)
            }
        } else {
            investigation
        }
    }

    private var investigation: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(task ? "Create task" : "Investigate").font(.title2.bold())
            Text(verbatim: root).foregroundStyle(.secondary).textSelection(.enabled)
            if planRevision != nil {
                Text("Includes the saved plan as background on every lookup. Clarifications and edit requests omit the plan.").bold()
            }
            if !adding, let prompt = review["prompt"], let scope = review["scope"] {
                Text(verbatim: (review["model"] ?? "") + " · " + (review["url"] ?? "")).textSelection(.enabled)
                Text("Allow Qwen to search and read all listed files in this snapshot. File names, matching declarations, question, attached check output and requested lines can be sent automatically, including private data. Inspect the files first.").bold()
                Text("Up to 6 requests of 16,000 bytes each, including earlier results. No new requests after 90 seconds. No commands or changes. Only the task or question and the context reviewed here are included.")
                HStack(alignment: .top, spacing: 12) {
                    List(selection: $selection) {
                        Text("First request").tag(-1)
                        ForEach(files.indices, id: \.self) { index in
                            Text(verbatim: files[index][0]).tag(index)
                        }
                    }.frame(width: 215)
                    ScrollView {
                        Text(verbatim: files.indices.contains(selection) ? files[selection][1] : prompt)
                            .font(.callout.monospaced()).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.background(.background).id(selection)
                }
                HStack {
                    Button("Add folder…") {
                        folder = ""
                        suffix = ""
                        error = ""
                        adding = true
                    }.disabled(files.count >= 12)
                    Button("Start over", action: forget)
                    Spacer()
                    Button("Cancel") { forget(); dismiss() }
                    Button(task ? "Allow and propose" : "Allow and investigate") { begin(prompt, scope, question, output) }.buttonStyle(.borderedProminent)
                }
            } else {
                if task && !adding {
                    Text("Describe the outcome. Qwen will investigate and suggest one file to change. You review the edit separately.")
                    taskFields
                } else {
                    Text(task ? "Task" : "Question").bold()
                    ScrollView {
                        Text(verbatim: question).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                    }.frame(maxHeight: 95)
                }
                if adding {
                    Text("Keeping \(files.count) files as previously read. Review the combined scope before sharing.").bold()
                }
                Text("Choose one folder and file extension. Read locally takes an in-memory snapshot of matching text files directly in that folder. Use . for the project root.")
                Text("Across all folders, up to 12 files and 512 KiB total. Skips hidden files and links. No subfolders. Nothing goes to Qwen until you review and allow the scope.").foregroundStyle(.secondary)
                HStack {
                    TextField("Project folder", text: $folder).accessibilityLabel("Investigation folder")
                    TextField("Extension, e.g. rs", text: $suffix).accessibilityLabel("Investigation extension")
                }
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                Spacer()
                HStack {
                    if reading { ProgressView().controlSize(.small) }
                    Spacer()
                    Button("Cancel") { forget(); dismiss() }
                    if adding { Button("Back to review") { adding = false; error = "" } }
                    Button("Read locally", action: read).buttonStyle(.borderedProminent)
                        .disabled(folder.isEmpty || suffix.isEmpty || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }.padding(22).frame(width: 735, height: output.isEmpty ? 510 : 590).disabled(reading).interactiveDismissDisabled()
    }
}

struct LookupResult: Decodable {
    let path: String
    let first: Int
    let text: String
    let preview: String
    let recommended: Bool
}

struct InvestigationExcerpt: Identifiable {
    let id: String
    let result: LookupResult
    let question: String
}

struct ExcerptPicker: View {
    let excerpts: [InvestigationExcerpt]
    @State var selected: Set<String>
    @State private var current = 0
    let apply: (Set<String>) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Investigation excerpts").font(.title2.bold())
            Text("Earlier lookup results may be stale. Only the selected results go into the edit request and its corrections. File numbers belong to each investigation. No files are read here.")
            HStack(alignment: .top, spacing: 16) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 5) {
                        ForEach(excerpts.indices, id: \.self) { index in
                            let item = excerpts[index]
                            Button {
                                current = index
                            } label: {
                                HStack {
                                    Image(systemName: selected.contains(item.id) ? "checkmark.circle.fill" : "doc.text")
                                    VStack(alignment: .leading) {
                                        Text(verbatim: item.result.path).lineLimit(2)
                                        Text("From line \(item.result.first)").font(.caption)
                                    }
                                }
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(8)
                                .background(index == current ? Color.accentColor.opacity(0.16) : .clear, in: RoundedRectangle(cornerRadius: 7))
                            }.buttonStyle(.plain)
                            .accessibilityLabel("\(item.result.path) from line \(item.result.first)")
                        }
                    }
                }.frame(width: 212)
                if excerpts.indices.contains(current) {
                    let item = excerpts[current]
                    VStack(alignment: .leading, spacing: 9) {
                        Text(verbatim: item.result.path).bold().textSelection(.enabled)
                        Text(verbatim: item.question).font(.caption).foregroundStyle(.secondary).lineLimit(2)
                        Button(selected.contains(item.id) ? "Remove excerpt" : "Include excerpt") {
                            if selected.contains(item.id) { selected.remove(item.id) }
                            else { selected.insert(item.id) }
                        }
                        ScrollView {
                            Text(verbatim: item.result.preview).font(.callout.monospaced()).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.id(item.id)
                    }
                }
            }
            HStack {
                Text("\(selected.count) selected")
                Button("Clear selection") { selected.removeAll() }.disabled(selected.isEmpty)
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Update draft") {
                    apply(selected)
                    dismiss()
                }.buttonStyle(.borderedProminent)
            }
        }.padding(22).frame(width: 700, height: 525)
    }
}

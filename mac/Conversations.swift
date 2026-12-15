import SwiftUI

struct SavedTask: Codable {
    var goal: String
    var suggested: Bool?
    var isSuggestion: Bool { suggested == true }
    var reviewLabel: String { isSuggestion ? "Review saved suggestion…" : "Retry saved task…" }
    let paths: [String]
    let targets: [Int]?

    var inputSummary: String {
        paths.enumerated().map { index, name in
            guard let targets else { return name }
            return (targets.contains(index + 1) ? "Draft · " : "Read only · ") + name
        }.joined(separator: "\n")
    }

    static func decode(_ raw: String?) -> SavedTask? {
        guard let raw else { return nil }
        return try? JSONDecoder().decode(Self.self, from: Data(raw.utf8))
    }
}

private struct SearchLocation: Decodable {
    let kind: String
    let turn: Int?
}

private struct SearchHit: Decodable {
    let entry: Int
    let title: String
    var hits: [SearchLocation]?
}

private struct LocalConversation: Encodable {
    let title: String
    let turns: [String]
    let draft: String
    let retry: SavedTask?
    let retryTurn: Int?
}

struct LeaveProject: Identifiable {
    struct Thread: Identifiable {
        let id: String
        let number: Int
        let turns: [String]
        let draft: String
    }

    let id = UUID()
    let destination: String?
    let direction: String?
    let canSaveDirection: Bool
    let endsUndo: Bool
    let threads: [Thread]
}

struct SaveBeforeLeaving: View {
    let root: String
    let request: LeaveProject
    let saveDirection: () -> String?
    let leave: (Set<String>) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var keepDirection = false
    @State private var savedDirection = false
    @State private var selected: Set<String> = []
    @State private var titles: [String: String] = [:]
    @State private var history: Fields = [:]
    @State private var problem = ""
    @State private var date = Date.now.formatted(date: .abbreviated, time: .shortened)

    private var skipping: Bool {
        request.threads.count > selected.count || (request.direction != nil && !keepDirection && !savedDirection)
    }

    private func title(_ thread: LeaveProject.Thread) -> String {
        titles[thread.id] ?? "Thread \(thread.number) · \(date)"
    }

    private func save() {
        problem = ""
        if keepDirection && !savedDirection {
            if let error = saveDirection() { problem = error; return }
            savedDirection = true
        }
        if !selected.isEmpty {
            let entries = request.threads.filter { selected.contains($0.id) }.map {
                LocalConversation(title: title($0), turns: $0.turns, draft: $0.draft, retry: nil, retryTurn: nil)
            }
            guard let version = history["historyRevision"],
                  let data = try? JSONEncoder().encode(entries) else {
                problem = history["error"] ?? "Could not prepare the selected threads."
                return
            }
            let result = call(["op":"save_threads", "root":root, "historyRevision":version,
                               "selection":String(decoding: data, as: UTF8.self)])
            guard result["historyRevision"] != nil else {
                problem = result["error"] ?? "Could not verify the selected threads."
                return
            }
        }
        leave(selected)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(request.destination == nil ? "Save before quitting?" : "Save before switching projects?")
                .font(.title2.bold())
            Text(verbatim: root).font(.callout).foregroundStyle(.secondary).lineLimit(2).truncationMode(.middle).textSelection(.enabled)
            if let destination = request.destination {
                Text(verbatim: "Opening " + destination).lineLimit(2).truncationMode(.middle).textSelection(.enabled)
            }
            if !request.threads.isEmpty {
                Text("Selected threads save the text shown below, unencrypted on this Mac in Project conversations. Check for private text. Attachments, separate check excerpts, retry settings and permissions are excluded.")
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let direction = request.direction {
                        if savedDirection {
                            Label("Direction saved", systemImage: "checkmark.circle")
                        } else {
                            if !request.canSaveDirection {
                                Text("Direction is blank. Stay to edit it, or leave the saved version unchanged.")
                            } else {
                                let blank = direction.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                Toggle(blank ? "Clear saved Direction" : "Save Direction", isOn: $keepDirection)
                                if request.endsUndo { Text("Saving Direction ends Undo import.").font(.callout) }
                                if !blank { Text(verbatim: direction).textSelection(.enabled).font(.callout) }
                            }
                        }
                        Divider()
                    }
                    ForEach(request.threads) { thread in
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Toggle("Thread \(thread.number)", isOn: Binding(get: { selected.contains(thread.id) }, set: { on in
                                    if on { selected.insert(thread.id) } else { selected.remove(thread.id) }
                                })).fontWeight(.semibold)
                                if !thread.turns.isEmpty {
                                    Text(thread.turns.count == 1 ? "1 turn" : "\(thread.turns.count) turns").foregroundStyle(.secondary)
                                }
                                if !thread.draft.isEmpty { Text("Unsent draft").foregroundStyle(.secondary) }
                            }
                            if selected.contains(thread.id) {
                                TextField("Conversation title", text: Binding(get: { title(thread) }, set: { titles[thread.id] = $0 }))
                                    .accessibilityLabel("Title for thread \(thread.number)")
                            }
                            if !thread.draft.isEmpty {
                                Text(verbatim: thread.draft).font(.callout).textSelection(.enabled)
                            }
                            if !thread.turns.isEmpty {
                                DisclosureGroup("Review transcript") {
                                    ForEach(thread.turns.indices, id: \.self) { index in
                                        Text(verbatim: thread.turns[index]).textSelection(.enabled)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                        Divider()
                                    }
                                }.font(.callout)
                            }
                        }
                        Divider()
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red).textSelection(.enabled) }
            if skipping {
                Text("Unselected changes will close without saving.").fontWeight(.medium)
            }
            HStack {
                Button("Stay") { dismiss() }.keyboardShortcut(.cancelAction)
                Spacer()
                if selected.isEmpty && !keepDirection {
                    Button(request.destination == nil ? "Quit without saving" : "Switch without saving", role: .destructive) { leave([]) }
                } else {
                    Button(request.destination == nil ? "Save and quit" : "Save and switch", action: save)
                        .buttonStyle(.borderedProminent)
                }
            }
        }.padding(22).frame(width: 580, height: request.threads.isEmpty ? 330 : (request.threads.count == 1 && request.direction == nil ? 400 : 480))
            .onAppear {
                if !request.threads.isEmpty {
                    history = call(["op":"conversations", "root":root])
                }
            }
    }
}

struct ConversationLibrary: View {
    let root: String
    let current: [String]
    let retryTasks: [SavedTask?]
    let draft: String
    let active: Int
    let threads: [(id: String, number: Int, title: String)]
    let switchThread: (String) -> Void
    let openSaved: (String, Int) -> Void
    let restore: (String) -> Void
    let ask: (String, String) -> Void
    let startTask: (InvestigationSheet.Request) -> Void
    let didSave: (Set<Int>, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var titles: [String] = []
    @State private var revision = ""
    @State private var location = ""
    @State private var phrase = ""
    @State private var matches: [SearchHit]?
    @State private var entry: Int?
    @State private var title = ""
    @State private var turns: [String] = []
    @State private var navigation = UUID()
    @State private var landing: Int?
    @State private var selected: Set<Int> = []
    @State private var includeDraft = false
    @State private var question = ""
    @State private var edits: [Int: String] = [:]
    @State private var preview: Fields?
    @State private var task = false
    @State private var retryChoice: Int?
    @State private var savedTask: SavedTask?
    @State private var savedRetryTurn: Int?
    @State private var retrying = false
    private var retryCandidates: [Int] {
        guard entry == nil else { return [] }
        return selected.sorted().filter { retryTasks.indices.contains($0) && retryTasks[$0] != nil }
    }
    private var selectedRetry: Int? {
        guard let retryChoice, retryCandidates.contains(retryChoice) else { return nil }
        return retryChoice
    }
    @State private var error = ""
    @State private var saved = false

    private var context: Fields {
        ["historyRevision": revision, "entry": String(entry ?? -1),
         "indices": "[" + selected.sorted().map(String.init).joined(separator: ",") + "]"]
    }

    private func list() {
        let result = call(["op":"conversations", "root":root])
        guard let raw = result["titles"], let version = result["historyRevision"],
              let names = try? JSONDecoder().decode([String].self, from: Data(raw.utf8)) else {
            error = result["error"] ?? "Could not open conversations."
            return
        }
        revision = version
        location = result["location"] ?? ""
        titles = names
        phrase = ""
        matches = nil
    }

    private func search() {
        let result = call(["op":"conversations", "root":root,
                           "historyRevision":revision, "phrase":phrase])
        guard result["historyRevision"] == revision, let raw = result["matches"],
              let hits = try? JSONDecoder().decode([SearchHit].self, from: Data(raw.utf8)) else {
            error = result["error"] ?? "Could not search saved conversations."
            return
        }
        error = ""
        matches = hits
    }

    private func choose(_ index: Int?, turn: Int? = nil) {
        if let entry { edits[entry] = question }
        var retry: SavedTask?
        var retryTurn: Int?
        var rows = current
        var text = ""
        if let index {
            let result = call(["op":"open_conversation", "root":root,
                               "historyRevision":revision, "entry":String(index)])
            guard let raw = result["turns"], let loaded = try? JSONDecoder().decode([String].self, from: Data(raw.utf8)) else {
                error = result["error"] ?? "Could not open this conversation."
                return
            }
            retry = SavedTask.decode(result["retryTask"])
            retryTurn = result["retryTurn"].flatMap(Int.init)
            rows = loaded
            text = edits[index] ?? result["draft"] ?? ""
        }
        savedTask = retry
        savedRetryTurn = retryTurn
        turns = rows
        question = text
        // Navigating within the same snapshot must keep manual choices.
        if index == nil || entry != index { selected = [] }
        entry = index
        landing = turn
        navigation = UUID()
        includeDraft = false
        retryChoice = nil
        error = ""
        saved = false
    }

    private func save() {
        let indices = selected.sorted()
        let retry = selectedRetry
        let snapshot = LocalConversation(title: title, turns: indices.map { turns[$0] },
                                         draft: includeDraft ? draft : "", retry: retry.flatMap { retryTasks[$0] },
                                         retryTurn: indices.count > 1 ? retry.flatMap { indices.firstIndex(of: $0) } : nil)
        guard let bytes = try? JSONEncoder().encode(snapshot) else { return }
        let result = call(["op":"save_conversation", "root":root, "historyRevision":revision,
                           "selection":String(decoding: bytes, as: UTF8.self)])
        if let problem = result["error"] { error = problem; return }
        didSave(selected, includeDraft)
        title = ""
        selected = []
        includeDraft = false
        retryChoice = nil
        saved = true
        error = ""
        list()
    }

    private func prepare() {
        var input = context
        input["op"] = "ask_history"
        input["root"] = root
        input["answer"] = question
        let result = call(input)
        if let issue = result["error"] { error = issue; return }
        preview = result
    }

    private var picker: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Open threads").font(.headline)
                Button("New thread") { switchThread("new") }
                Button("Current thread \(active)") { choose(nil) }
                ForEach(threads, id: \.id) { thread in
                    Button { switchThread(thread.id) } label: {
                        Text(verbatim: thread.title).multilineTextAlignment(.leading).lineLimit(3)
                    }.buttonStyle(.plain).accessibilityLabel("Switch to thread \(thread.number)")
                }
                Text("Open threads stay in memory until you change projects or quit.").font(.caption).foregroundStyle(.secondary)
                Divider()
                Text("Saved on this Mac").font(.headline)
                TextField("Title, draft or turn", text: $phrase)
                    .onSubmit(search).accessibilityLabel("Search saved conversations")
                    .onChange(of: phrase) { matches = nil; landing = nil }
                HStack {
                    Button("Search", action: search)
                        .disabled(phrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    if !phrase.isEmpty { Button("Clear") { phrase = "" } }
                }
                if matches?.isEmpty == true {
                    Text("No matches").foregroundStyle(.secondary)
                }
                let entries = matches ?? titles.enumerated().map { SearchHit(entry: $0.offset, title: $0.element) }
                ForEach(entries.reversed(), id: \.entry) { hit in
                    VStack(alignment: .leading, spacing: 3) {
                        Button { choose(hit.entry) } label: {
                            Text(verbatim: hit.title).multilineTextAlignment(.leading)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.buttonStyle(.plain)
                            .foregroundStyle(entry == hit.entry ? Color.accentColor : Color.primary)
                            .accessibilityLabel("Open \(hit.title)")
                        if let locations = hit.hits {
                            let labels = locations.compactMap { item in
                                item.kind == "title" ? "Title" : item.kind == "draft" ? "Draft" : nil
                            }
                            if !labels.isEmpty {
                                Text(verbatim: labels.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary)
                            }
                            LazyVGrid(columns: [GridItem(.adaptive(minimum: 72), alignment: .leading)]) {
                                ForEach(locations.compactMap(\.turn), id: \.self) { turn in
                                    Button("Turn \(turn + 1)") { choose(hit.entry, turn: turn) }
                                        .controlSize(.small)
                                        .accessibilityLabel("Open \(hit.title) at turn \(turn + 1)")
                                }
                            }
                        }
                    }
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
        }.frame(width: 176)
    }

    private var rows: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(turns.indices, id: \.self) { i in
                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Toggle("Turn \(i + 1)", isOn: Binding(get: { selected.contains(i) }, set: { on in
                                    if on { selected.insert(i) } else { selected.remove(i) }
                                    retryChoice = nil
                                    saved = false
                                })).font(.headline)
                                if landing == i { Label("Search match", systemImage: "magnifyingglass").font(.caption) }
                            }
                            Text(verbatim: turns[i]).font(.callout).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Divider()
                        }.id(i)
                    }
                }.padding(12)
            }.background(.background)
            .onAppear {
                if let landing { proxy.scrollTo(landing, anchor: .top) }
            }.id(navigation)
        }
    }

    @ViewBuilder private var saveControls: some View {
        let candidates = retryCandidates
        if candidates.count == 1, let index = candidates.first, let retry = retryTasks[index] {
            Toggle(retry.isSuggestion ? "Remember suggestion and input paths for review" : "Remember task wording and input paths for retry",
                   isOn: Binding(get: { retryChoice == index }, set: { retryChoice = $0 ? index : nil }))
        } else if candidates.count > 1 {
            Picker("Remember for later", selection: $retryChoice) {
                Text("Transcript only").tag(Int?.none)
                ForEach(candidates, id: \.self) { index in
                    if let task = retryTasks[index] {
                        let kind = task.isSuggestion ? "Suggestion" : "Task"
                        let focus = task.goal.components(separatedBy: "\n\nImmediate objective\n").last ?? task.goal
                        let title = focus.prefix(while: { !$0.isNewline }).prefix(36)
                        Text(verbatim: "Turn \(index + 1) · \(kind) · \(title)").tag(Optional(index))
                    }
                }
            }
        }
        if let index = selectedRetry, let retry = retryTasks[index] {
            ScrollView {
                Text(verbatim: retry.goal + "\n\n" + retry.inputSummary)
                    .font(.callout).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            }.frame(height: 78).id(index)
        }
        if !draft.isEmpty {
            Toggle("Save this unsent draft too", isOn: $includeDraft)
            ScrollView { Text(verbatim: draft).textSelection(.enabled) }.frame(maxHeight: 52)
        }
        HStack {
            TextField("Conversation title", text: $title).accessibilityLabel("Conversation title")
            Button("Save selected locally", action: save)
                .disabled(revision.isEmpty || title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || (selected.isEmpty && !includeDraft))
        }
        if saved { Label("Saved on this Mac", systemImage: "checkmark.circle") }
    }

    private var continueControls: some View {
        VStack(alignment: .leading, spacing: 8) {
            if modelConfigured, let savedTask {
                HStack {
                    Button(savedTask.reviewLabel) { retrying = true }.disabled(!draft.isEmpty)
                    if let savedRetryTurn { Text("Turn \(savedRetryTurn + 1)").foregroundStyle(.secondary) }
                }
                Text("Review the original goal and file list. Saved turns and attachments are omitted.").font(.caption)
            }
            Text("Next question or task · starts with the saved draft, if any")
            TextEditor(text: $question).frame(height: 72).accessibilityLabel("Continue conversation")
            HStack {
                Button("Use text as draft") { restore(question) }
                    .disabled(!draft.isEmpty || question.isEmpty)
                Spacer()
                Group {
                    Button("Create task…") { task = true }
                    Button("Review question", action: prepare).buttonStyle(.borderedProminent)
                }.disabled(!modelConfigured || !draft.isEmpty || selected.isEmpty || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            if !draft.isEmpty { Text("Open as new thread to keep the current draft in its own thread.").foregroundStyle(.secondary) }
        }
    }

    var body: some View {
        if retrying, let savedTask, let entry {
            InvestigationSheet(saved: .init(task: savedTask, revision: revision, entry: entry),
                               root: root, task: true, reuse: nil, priorPlan: nil,
                               question: savedTask.goal, output: "", begin: startTask)
        } else if task {
            InvestigationSheet(history: context, root: root, task: true, reuse: nil, priorPlan: nil,
                               question: question, output: "", begin: startTask)
        } else if let preview, let prompt = preview["prompt"] {
            RequestReview(action: "Saved conversation", request: preview, prompt: prompt, cancel: {
                _ = call(["op":"cancel"])
                self.preview = nil
            }) { ask(question, prompt) }
        } else {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text("Project conversations").font(.title2.bold())
                    Spacer()
                    if let entry {
                        Button("Open as new thread") { openSaved(revision, entry) }
                            .help("Restore the saved turns and original saved draft. Nothing is sent. Keep your current thread open.")
                    } else if !turns.isEmpty {
                        Button(selected.count == turns.count ? "Clear selection" : "Select all turns") {
                            selected = selected.count == turns.count ? [] : Set(turns.indices)
                            retryChoice = nil
                            saved = false
                        }
                    }
                    Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
                }
                Text(verbatim: root).foregroundStyle(.secondary)
                HStack(alignment: .top, spacing: 14) {
                    picker
                    Divider()
                    VStack(alignment: .leading, spacing: 10) {
                        if let entry {
                            Text(verbatim: titles[entry]).font(.headline)
                            Text("Open the saved copy with its original draft, or select turns for a new request. No permissions carry over.")
                        } else {
                            Text("Choose what to keep. Selected text may contain code, paths and output. Saved unencrypted on this Mac. Nothing is sent.")
                            Text(verbatim: location).font(.caption).textSelection(.enabled)
                        }
                        rows
                        if entry == nil { saveControls } else { continueControls }
                    }
                }
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            }.padding(22).frame(width: 770, height: 558)
                .onAppear { if revision.isEmpty { turns = current; list() } }
                .interactiveDismissDisabled()
        }
    }
}

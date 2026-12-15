import SwiftUI

struct SavedTask: Codable {
    var goal: String
    var suggested: Bool?
    var isSuggestion: Bool { suggested == true }
    var reviewLabel: String {
        let action = isSuggestion ? "Review suggestion" : "Review retry"
        return "\(action) · read \(paths.count) local \(paths.count == 1 ? "file" : "files")"
    }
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

private struct RetryOptions: View {
    let retryTasks: [SavedTask?]
    let candidates: [Int]
    @Binding var retryChoice: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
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
            if let index = retryChoice, candidates.contains(index), let retry = retryTasks[index] {
                ScrollView {
                    Text(verbatim: retry.goal + "\n\n" + retry.inputSummary)
                        .font(.callout).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.frame(height: 78).id(index)
            }
        }
    }
}

struct LeaveProject: Identifiable {
    struct Thread: Identifiable {
        let id: String
        let number: Int
        let title: String?
        let turns: [String]
        let draft: String
        let retryTasks: [SavedTask?]

        var candidates: [Int] { retryTasks.indices.filter { retryTasks[$0] != nil } }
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
    @State private var checked: Set<String> = []

    private var singleThread: Bool { request.direction == nil && request.threads.count == 1 }
    private var selected: Set<String> {
        singleThread ? [request.threads[0].id] : checked
    }
    @State private var titles: [String: String] = [:]
    @State private var retryChoices: [String: Int] = [:]
    @State private var history: Fields = [:]
    @State private var problem = ""
    @State private var date = Date.now.formatted(date: .abbreviated, time: .shortened)

    private var skipping: Bool {
        request.threads.count > selected.count || (request.direction != nil && !keepDirection && !savedDirection)
    }

    private func title(_ thread: LeaveProject.Thread) -> String {
        titles[thread.id] ?? thread.title ?? "Thread \(thread.number) · \(date)"
    }

    private func save() {
        problem = ""
        if keepDirection && !savedDirection {
            if let error = saveDirection() { problem = error; return }
            savedDirection = true
        }
        if !selected.isEmpty {
            let entries = request.threads.filter { selected.contains($0.id) }.map { thread in
                let index = retryChoices[thread.id]
                return LocalConversation(title: title(thread), turns: thread.turns, draft: thread.draft,
                                         retry: index.flatMap { thread.retryTasks[$0] }, retryTurn: index)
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
                Text(singleThread
                     ? "Saving keeps the whole thread and its draft on this Mac, unencrypted. Check for private text. Permissions expire."
                     : "Selected conversations and drafts stay on this Mac, unencrypted. Check for private text. Permissions expire.")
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
                                if singleThread {
                                    Text("Thread \(thread.number)").fontWeight(.semibold)
                                } else {
                                    Toggle("Thread \(thread.number)", isOn: Binding(get: { checked.contains(thread.id) }, set: { on in
                                        if on { checked.insert(thread.id) }
                                        else {
                                            checked.remove(thread.id)
                                            retryChoices.removeValue(forKey: thread.id)
                                        }
                                    })).fontWeight(.semibold)
                                    if !checked.contains(thread.id), let name = thread.title {
                                        Text(verbatim: name).lineLimit(1).truncationMode(.tail)
                                    }
                                }
                                if !thread.turns.isEmpty {
                                    Text(thread.turns.count == 1 ? "1 turn" : "\(thread.turns.count) turns").foregroundStyle(.secondary)
                                }
                                if !thread.draft.isEmpty { Text("Unsent draft").foregroundStyle(.secondary) }
                            }
                            if selected.contains(thread.id) {
                                TextField("Conversation title", text: Binding(get: { title(thread) }, set: { titles[thread.id] = $0 }))
                                    .accessibilityLabel("Title for thread \(thread.number)")
                                if !thread.candidates.isEmpty {
                                    RetryOptions(retryTasks: thread.retryTasks, candidates: thread.candidates,
                                                 retryChoice: $retryChoices[thread.id])
                                }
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
                if checked.isEmpty && !keepDirection {
                    Button(request.destination == nil ? "Quit without saving" : "Switch without saving", role: .destructive) { leave([]) }
                }
                Button(request.destination == nil ? "Save and quit" : "Save and switch", action: save)
                    .buttonStyle(.borderedProminent)
                    .disabled(selected.isEmpty && !keepDirection)
            }
        }.padding(22).frame(width: 580, height: request.threads.isEmpty ? 330 : (singleThread ? 400 : 480))
            .onAppear {
                if !request.threads.isEmpty {
                    history = call(["op":"conversations", "root":root])
                }
            }
    }
}

struct SavedThreads: View {
    @Environment(\.isEnabled) private var enabled
    let root: String
    let titles: [String]
    let revision: String
    let open: (Int, Int?) -> Void
    let select: (Int) -> Void
    @State private var searching = false
    @State private var phrase = ""
    @State private var matches: [SearchHit]?
    @State private var error = ""
    @FocusState private var focused: Bool

    private var entries: [SearchHit] {
        matches ?? titles.enumerated().map { SearchHit(entry: $0.offset, title: $0.element) }
    }

    private func search() {
        matches = nil
        error = ""
        guard !phrase.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        let result = call(["op":"conversations", "root":root, "historyRevision":revision, "phrase":phrase])
        guard result["historyRevision"] == revision, let raw = result["matches"],
              let hits = try? JSONDecoder().decode([SearchHit].self, from: Data(raw.utf8)) else {
            error = result["error"] ?? "Could not search saved threads."
            return
        }
        matches = hits
    }

    var body: some View {
        HStack {
            Text("Saved").font(.callout.weight(.medium))
            if let matches { Text("\(matches.count) of \(titles.count)").font(.caption).monospacedDigit() }
            Spacer()
            Button(searching ? "Close search" : "Search saved threads", systemImage: searching ? "xmark" : "magnifyingglass") {
                searching.toggle()
                phrase = ""
                focused = searching
            }.labelStyle(.iconOnly).buttonStyle(.plain)
        }.foregroundStyle(.secondary).padding(.horizontal, 10).padding(.top, 18).padding(.bottom, 4)
        if searching {
            TextField("Search saved threads", text: $phrase)
                .focused($focused).onSubmit(search).padding(.horizontal, 6)
                .accessibilityLabel("Search saved conversations")
                .onChange(of: phrase) { matches = nil; error = "" }
                .task(id: enabled ? phrase : nil) {
                    guard enabled else { return }
                    try? await Task.sleep(for: .milliseconds(200))
                    if !Task.isCancelled { search() }
                }
            if !error.isEmpty { Text(verbatim: error).font(.callout).foregroundStyle(.red) }
            if matches?.isEmpty == true { Text("No matches").foregroundStyle(.secondary).padding(.horizontal, 10) }
        }
        ForEach(entries.reversed().prefix(searching ? entries.count : 4), id: \.entry) { hit in
            HStack(spacing: 0) {
                SidebarRow(hit.title, "clock") { open(hit.entry, nil) }
                    .accessibilityLabel("Open " + hit.title).help(hit.title)
                Menu {
                    Button("Choose turns for a question or task…") { select(hit.entry) }
                } label: {
                    Image(systemName: "ellipsis").frame(width: 21, height: 22)
                }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .accessibilityLabel("Options for " + hit.title)
            }
            if let locations = hit.hits {
                let labels = locations.compactMap { item in
                    item.kind == "title" ? "Title" : item.kind == "draft" ? "Draft" : nil
                }
                if !labels.isEmpty { Text(verbatim: labels.joined(separator: " · ")).font(.caption).foregroundStyle(.secondary).padding(.leading, 12) }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 65), alignment: .leading)]) {
                    ForEach(locations.compactMap(\.turn), id: \.self) { turn in
                        Button("Turn \(turn + 1)") { open(hit.entry, turn) }
                            .buttonStyle(.link).font(.caption)
                            .accessibilityLabel("Open \(hit.title) at turn \(turn + 1)")
                    }
                }.padding(.horizontal, 12)
            }
        }
        if !searching && titles.count > 4 {
            Button("Show all \(titles.count)") { searching = true }.buttonStyle(.link).padding(.leading, 10)
        }
    }
}

enum ThreadSelection {
    case save
    case history(Int)
}

struct ConversationSelection: View {
    let root: String
    let mode: ThreadSelection
    let revision: String
    let location: String
    let current: [String]
    let suggestions: [String?]
    let retryTasks: [SavedTask?]
    let draft: String
    let close: () -> Void
    let restore: (String) -> Void
    let ask: (String, String) -> Void
    let startTask: (InvestigationSheet.Request) -> Void
    let didSave: (Set<Int>, Bool, String) -> Void
    let originalTitle: String?
    @State private var customTitle: String?
    private var title: String {
        if let customTitle { return customTitle }
        if let originalTitle, entry != nil || selected.count == turns.count { return originalTitle }
        for index in suggestions.indices where selected.contains(index) {
            if let suggestion = suggestions[index] { return suggestion }
        }
        return selected.isEmpty ? "Unsent draft" : "Saved turns"
    }
    @State private var turns: [String] = []
    @State private var selected: Set<Int> = []
    @State private var includeDraft = false
    @State private var question = ""
    @State private var preview: Fields?
    @State private var task = false
    @State private var retryChoice: Int?
    @State private var error = ""
    @State private var choosing = false
    @State private var loaded = false
    private var entry: Int? {
        if case let .history(index) = mode { return index }
        return nil
    }
    private var retryCandidates: [Int] {
        selected.sorted().filter { retryTasks.indices.contains($0) && retryTasks[$0] != nil }
    }
    private var selectedRetry: Int? {
        guard let retryChoice, retryCandidates.contains(retryChoice) else { return nil }
        return retryChoice
    }
    private var context: Fields {
        ["historyRevision": revision, "entry": String(entry ?? -1),
         "indices": "[" + selected.sorted().map(String.init).joined(separator: ",") + "]"]
    }

    private func load() {
        guard !loaded else { return }
        loaded = true
        if let entry {
            let result = call(["op":"open_conversation", "root":root,
                               "historyRevision":revision, "entry":String(entry)])
            guard let raw = result["turns"], let rows = try? JSONDecoder().decode([String].self, from: Data(raw.utf8)) else {
                error = result["error"] ?? "Could not open this conversation."
                return
            }
            turns = rows
            question = result["draft"] ?? ""
            choosing = true
        } else {
            turns = current
            selected = Set(current.indices)
            includeDraft = turns.isEmpty && !draft.isEmpty
        }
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
        didSave(selected, includeDraft, title)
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

    private var count: String {
        selected.isEmpty ? "No turns selected" : selected.count == 1 ? "1 turn selected" : "\(selected.count) turns selected"
    }

    private var rows: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(count).font(.callout).foregroundStyle(.secondary).monospacedDigit()
                Spacer()
                if choosing {
                    Button(selected.count == turns.count ? "Clear selection" : "Select all turns") {
                        selected = selected.count == turns.count ? [] : Set(turns.indices)
                        retryChoice = nil
                    }.buttonStyle(.link)
                } else {
                    Button("Choose turns") { choosing = true }.buttonStyle(.link)
                }
            }
            if choosing {
                ForEach(turns.indices, id: \.self) { i in
                    let picked = selected.contains(i)
                    HStack(alignment: .top, spacing: 10) {
                        Toggle("Turn \(i + 1)", isOn: Binding(get: { picked }, set: { on in
                            if on { selected.insert(i) } else { selected.remove(i) }
                            retryChoice = nil
                        })).labelsHidden().accessibilityLabel("Turn \(i + 1)")
                        DisclosureGroup {
                            Text(verbatim: turns[i]).font(.callout).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
                        } label: {
                            Text(verbatim: String(turns[i].drop(while: { $0.isWhitespace }).prefix(180).prefix(while: { !$0.isNewline })))
                                .fontWeight(.medium).lineLimit(2)
                        }
                    }.padding(11).background(picked ? Color.accentColor.opacity(0.11) : .primary.opacity(0.04),
                                            in: RoundedRectangle(cornerRadius: 8))
                }
            }
        }
    }

    private var continueControls: some View {
        VStack(alignment: .leading, spacing: 8) {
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
            if !draft.isEmpty { Text("Start a new thread first to keep the current draft.").foregroundStyle(.secondary) }
        }
    }

    private var saveDisabled: Bool {
        revision.isEmpty || title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
            (selected.isEmpty && !includeDraft)
    }

    private var selection: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text(entry == nil ? "Save thread" : "Use saved turns").font(.title2.bold())
                Spacer()
                Button("Cancel", action: close).keyboardShortcut(.cancelAction)
                if entry == nil {
                    Button("Save on this Mac", action: save).buttonStyle(.borderedProminent).disabled(saveDisabled)
                }
            }
            if entry == nil {
                TextField("Conversation title", text: Binding(get: { title }, set: { customTitle = $0 }))
                    .accessibilityLabel("Conversation title")
                    .font(.title3).textFieldStyle(.roundedBorder)
                Text("Selected turns can include code, file paths and output. Saved locally without encryption. Nothing is sent.")
                    .font(.callout).foregroundStyle(.secondary)
            } else {
                Text(verbatim: title).font(.headline).lineLimit(2)
                Text("Choose the history to include. You’ll review the request before sending.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    if !turns.isEmpty { rows }
                    if entry == nil {
                        if !draft.isEmpty {
                            Toggle("Include the unsent draft", isOn: $includeDraft)
                            if includeDraft { Text(verbatim: draft).textSelection(.enabled).font(.callout) }
                        }
                        if !retryCandidates.isEmpty {
                            DisclosureGroup("Retry options") {
                                RetryOptions(retryTasks: retryTasks, candidates: retryCandidates, retryChoice: $retryChoice)
                                    .padding(.vertical, 8)
                            }
                        }
                        DisclosureGroup("Storage location") {
                            Text(verbatim: location).font(.caption).textSelection(.enabled)
                        }.font(.callout).foregroundStyle(.secondary)
                    }
                }.padding(.horizontal, 2)
            }
            if entry != nil { continueControls }
        }.padding(24).frame(maxWidth: 680)
            .onAppear(perform: load)
    }

    var body: some View {
        if task {
            ScrollView {
                InvestigationSheet(history: context, root: root, task: true, reuse: nil, priorPlan: nil,
                                   question: question, output: "", close: { task = false }, begin: startTask)
            }
        } else if let preview, let prompt = preview["prompt"] {
            RequestReview(action: "Saved conversation", request: preview, prompt: prompt, cancel: {
                _ = call(["op":"cancel"])
                self.preview = nil
            }) { ask(question, prompt) }
        } else {
            selection
        }
    }
}

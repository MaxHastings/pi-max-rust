import SwiftUI

enum Discovery: String {
    case build = "Build"
    case maintain = "Maintain"
}

struct InvestigationDraft: Identifiable {
    let id = UUID()
    let text: String
    let task: Bool
    var output = ""
    var reuse: String?
    var planRevision: String?
    var iterative = false
    var discovery: Discovery?
    var priorObjective: String?
    var fromSuggestion = false
    var previewSameFiles = false
    var previewProject = false
    var recentWrite: String?
    var saved: InvestigationSheet.Saved?
    var fixingTask = false
}

struct SnapshotPreview: View {
    let files: [[String]]
    let prompt: String
    var goal: String?
    var drafts: [String] = []
    var excerpt = ""
    @State private var selection = -1
    @State private var inspecting = false

    var body: some View {
        if let goal {
            HStack {
                Text(inspecting ? "Request and source files" : excerpt.isEmpty ? "Your request" : "Check excerpt to share").font(.headline)
                Spacer()
                Button(inspecting ? (excerpt.isEmpty ? "Show goal" : "Show excerpt") : "Inspect request and files") { inspecting.toggle() }
            }
            if inspecting {
                inputs
            } else {
                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        if !excerpt.isEmpty {
                            Text(verbatim: excerpt).font(.callout.monospaced())
                            Divider()
                        }
                        if !drafts.isEmpty {
                            Text(verbatim: "Current drafts · " + drafts.joined(separator: ", ")).font(.callout.bold())
                        }
                        Text(verbatim: goal).font(.body).lineSpacing(3)
                    }.padding(12).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.background(.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 10))
            }
        } else {
            inputs
        }
    }

    private var inputs: some View {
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
    }
}

private struct DraftTargets: View {
    let files: [[String]]
    @Binding var review: Fields
    @Environment(\.dismiss) private var dismiss
    @State var chosen: Set<Int>
    @State private var problem = ""
    @State private var filter = ""

    private func restrict() {
        let targets = chosen.sorted().map(String.init).joined(separator: ",")
        let operation = review["targetNumbers"] == nil ? "restrict_draft" : "replace_targets"
        let result = call(["op":operation, "scope":review["draftScope"] ?? "",
                           "prompt":review["prompt"] ?? "", "targets":"[" + targets + "]"])
        guard result["targetNames"] != nil, result["draftScope"] != nil, result["prompt"] != nil else {
            problem = result["error"] ?? "Could not narrow this request."
            return
        }
        review.merge(result) { _, new in new }
        dismiss()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Choose editable files").font(.title2.bold())
            Text("Qwen can read all shared files. Only the files you check here can be changed in a draft. Saving still needs your approval.")
            if let file = review["newSource"] {
                Text(verbatim: "Reserved new file included · " + file).bold()
            }
            if review["resuming"] == "yes" { Text("Include every file with a draft you are continuing.") }
            let indices = 0..<min(files.count, Int(review["sourceCount"] ?? "") ?? 0)
            let visible = indices.filter { filter.isEmpty || files[$0][0].localizedCaseInsensitiveContains(filter) }
            HStack {
                TextField("Filter paths", text: $filter).accessibilityLabel("Filter editable paths")
                if !filter.isEmpty { Button("Show all") { filter = "" } }
                Text("\(chosen.count) selected")
                let hidden = chosen.subtracting(visible.map { $0 + 1 }).count
                if hidden > 0 { Text("\(hidden) outside filter").bold() }
            }
            ScrollView {
                VStack(alignment: .leading) {
                    if visible.isEmpty { Text("No matching paths.") }
                    ForEach(visible, id: \.self) { i in
                        Toggle(isOn: Binding(get: { chosen.contains(i + 1) }, set: { on in
                            if on { chosen.insert(i + 1) } else { chosen.remove(i + 1) }
                        })) { Text(verbatim: files[i][0]) }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red) }
            HStack {
                Button("Back") { dismiss() }.keyboardShortcut(.cancelAction)
                Spacer()
                Button("Review limited request", action: restrict)
                    .disabled(chosen.isEmpty && review["newSource"] == nil).buttonStyle(.borderedProminent)
            }
        }.padding(22).frame(width: 580, height: 420)
    }
}

struct InvestigationSheet: View {
    struct Replacement {
        let review: String
        let paired: Bool
        let originals: [String]
        let newSource: String
        let savedPaths: [String]?
        let previewCheck: String?
        let back: (String) -> Void
    }

    struct Saved {
        let task: SavedTask
        let source: Fields
        // Only a failed, unattached live request remembers its edit
        // preference. Saved tasks always start with a fresh choice.
        var previewPair: Bool?

        init(task: SavedTask, revision: String, entry: Int) {
            self.task = task
            source = ["retryRevision": revision, "entry": String(entry)]
        }

        init(task: SavedTask, live: String) {
            self.task = task
            source = ["liveRetry": live]
        }
    }
    var saved: Saved? = nil
    var fixingTask = false
    var history: Fields? = nil
    var replacement: Replacement? = nil
    let root: String
    @Environment(\.cargoProject) private var cargoProject
    let task: Bool
    let reuse: String?
    let priorPlan: String?
    @State private var includePlan = true
    private var planRevision: String? { includePlan ? priorPlan : nil }
    @State var question: String
    @State var output: String
    @State var iterative = false
    var discovery: Discovery?
    var fromSuggestion = false
    var namesOnly: (focus: String, open: () -> Void)?
    var previewSameFiles = false
    var previewProject = false
    var recentWrite: String?
    var close: (() -> Void)?
    struct Request {
        let prompt: String
        let scope: String
        let question: String
        let output: String
        let planRevision: String?
        let retryInterrupted: Bool
        let previewPair: Bool?
        let testGrant: String
        let nameSource: Bool
    }
    let begin: (Request) -> Void
    @State private var retryInterrupted = false
    @State private var creationScope: String?
    private var namingSource: Bool {
        creationScope != nil && creationScope == review["draftScope"] && creationScope == review["creationScope"]
    }
    @State private var choosingTargets = false
    @State private var testPreview: Fields = [:]
    @State private var showingTestInputs = false
    @State private var showingLimits = false
    private var tests: Fields {
        guard let scope = review["draftScope"], scope == testPreview["draftScope"] else { return [:] }
        return testPreview
    }

    private var editablePaths: [String] {
        review["targetNames"]?.components(separatedBy: "\n") ?? files.compactMap(\.first)
    }
    private var hasRust: Bool {
        cargoProject && editablePaths.contains { $0.hasSuffix(".rs") && isCargoInput($0) }
    }
    private var hasSwift: Bool { editablePaths.contains { $0.hasSuffix(".swift") } }
    private var defaultChecks: String { hasRust ? (hasSwift ? "both" : "cargo") : "swift" }

    private func previewTests(_ enabled: Bool, checks: String? = nil, run: Bool = false) {
        testPreview = [:]
        error = ""
        showingTestInputs = false
        guard enabled, let scope = review["draftScope"] else { return }
        let selected = checks ?? defaultChecks
        reading = true
        Task {
            let result = await Task.detached { call(["op":"task_test_preview", "scope":scope, "checks":selected + (run ? "+run" : "")]) }.value
            reading = false
            if let problem = result["error"] { error = problem }
            else { testPreview = result; testPreview["selected"] = selected }
        }
    }

    @ViewBuilder private var testOptions: some View {
        if review["iterative"] == "yes" && (hasRust || hasSwift) {
            HStack(spacing: 3) {
                Toggle("Check and fix", isOn: Binding(get: { tests["testGrant"] != nil }, set: { previewTests($0) }))
                    .help("Preview local inputs. Only Start & check permits execution and sharing failure output.")
                if hasRust && hasSwift {
                    Menu {
                        Button("Cargo and Swift") { previewTests(true, checks: "both") }
                        Button("Cargo only") { previewTests(true, checks: "cargo") }
                        Button("Swift only") { previewTests(true, checks: "swift") }
                    } label: {
                        Image(systemName: "chevron.down").frame(width: 18, height: 18)
                    }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .accessibilityLabel("Choose checks")
                    .help("Preview Cargo, Swift or both.")
                }
            }
        }
    }

    @ViewBuilder private var testDetails: some View {
        if let command = tests["command"] {
            VStack(alignment: .leading, spacing: 4) {
                HStack {
                    Text(verbatim: command).font(.callout.monospaced().weight(.medium))
                    Spacer()
                    Button(showingTestInputs ? "Back to request" : "Inspect inputs") {
                        showingTestInputs.toggle()
                    }
                }
                if let file = tests["testProgram"] {
                    Toggle(isOn: Binding(get: { tests["runProgram"] == "yes" }, set: {
                        previewTests(true, checks: tests["selected"], run: $0)
                    })) {
                        let sources = tests["testSources"]
                        let label = sources.map { $0.count <= 64 ? "with " + $0 : "with the listed test sources" }
                        Text(verbatim: "Run \(file) " + (label ?? "against Swift drafts"))
                            .fixedSize(horizontal: false, vertical: true)
                            .help(sources.map { "Link only " + $0 + ". Other edits compile only." } ?? "Link drafts except app entry files.")
                    }
                }
                if namingSource || review["newSource"] != nil {
                    Text("Checks can compile the new code. Cargo or a Swift test can run it on a copy.").bold()
                }
                Text("Checks skip the whole draft if a file is unsupported. Up to \(tests["rounds"] ?? "0") rounds, including automatic checks near the limit. Keeps up to \(tests["runs"] ?? "0") source copies and local test output. Only use trusted projects. Until the last round, Qwen can receive 2,160 bytes per failed command, including data outside the read list. Only Apply changes your project.")
                    .fixedSize(horizontal: false, vertical: true)
            }.font(.callout)
        }
    }

    private func start(_ prompt: String, _ scope: String, retry: Bool = false) {
        let plainTask = review["iterative"] == "yes" && review["newSource"] == nil &&
            output.isEmpty && planRevision == nil && !carry && !fixingTask &&
            history == nil && replacement == nil
        begin(Request(prompt: prompt, scope: scope, question: question, output: output,
                      planRevision: planRevision, retryInterrupted: retry,
                      previewPair: plainTask ? review["allowRelated"] == "yes" : nil,
                      testGrant: tests["testGrant"] ?? "", nameSource: namingSource))
    }

    @Environment(\.dismiss) private var dismiss
    @State private var folder = ""
    @State private var suffix = ""
    @State private var review: Fields = [:]
    @State private var files: [[String]] = []
    @State private var reading = false
    @State private var carry = false
    @State private var priorNames = ""
    @State private var restricted = false
    @State private var choosingNewFiles = false
    private var previousScope: String? { choosingNewFiles ? nil : reuse }
    @State private var adding = false
    @State var related = false
    @State var newSource = ""
    @State var continuing = false
    @State private var error = ""

    @State private var catalog: Fields = [:]
    @State private var choices: [[String]] = []
    @State private var pathFilter = ""
    @State private var selected = Set<String>()
    @State private var suggesting = false
    @State private var opened = false
    @State private var projectSources = false
    @State private var chosenPaths: Set<String>?
    @State private var askForPaths = false
    @State private var matchedFrom: Int?

    private func listNames(local: Bool, expanding id: String? = nil) {
        let automatic = local && projectSources && previewProject && chosenPaths == nil && id == nil
        let input = ["op":id == nil ? "list_sources" : "expand_sources", "catalog":id ?? "", "replaceReview":replacement?.review ?? "", "local":local ? "yes" : "no", "matchTask":automatic ? "yes" : "no", "planRevision":planRevision ?? "", "root":root, "folder":folder, "suffix":suffix, "answer":question]
        error = ""
        reading = true
        Task {
            let result = await Task.detached { call(input) }.value
            reading = false
            if let problem = result["error"] {
                if id != nil { forget() }
                projectSources = false
                error = problem
            } else {
                if automatic && result["prompt"] != nil {
                    askForPaths = true
                    projectSources = false
                } else if local {
                    guard let raw = result["choices"],
                          let rows = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)),
                          !rows.isEmpty, rows.allSatisfy({ $0.count == 3 && Int($0[2]) != nil }) else {
                        forget()
                        error = "Unable to list files."
                        return
                    }
                    choices = rows
                    if projectSources {
                        if let chosenPaths {
                            selected = Set(rows.filter { chosenPaths.contains($0[1]) }.map { $0[0] })
                        } else if automatic && result["narrow"] != "yes" {
                            matchedFrom = result["matchedFrom"].flatMap(Int.init)
                            selected = Set(rows.map { $0[0] })
                            catalog = result
                            read()
                            return
                        }
                    }
                    if continuing, let replacement, previousScope == nil {
                        selected = Set(rows.filter { replacement.originals.contains($0[1]) }.map { $0[0] })
                    }
                }
                let reason = catalog["reason"]
                catalog = result
                if id != nil { catalog["reason"] = reason }
            }
        }
    }

    private func suggest(_ prompt: String, _ id: String) {
        suggesting = true
        Task {
            let reply = await Task.detached { call(["op":"send", "scope":id, "prompt":prompt]) }.value
            suggesting = false
            guard let raw = reply["choices"],
                  let rows = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)),
                  !rows.isEmpty, rows.allSatisfy({ $0.count == 2 }) else {
                forget()
                error = reply["error"] ?? "Unable to suggest files."
                return
            }
            choices = rows
            selected = Set(rows.map { $0[0] })
            catalog["reason"] = reply["reason"]
            if askForPaths { read() }
        }
    }

    private var selectionBytes: Int {
        choices.reduce(0) { total, row in
            total + (selected.contains(row[0]) && row.count == 3 ? Int(row[2]) ?? 0 : 0)
        }
    }

    @ViewBuilder private func sourceNames(_ id: String) -> some View {
        let maxFiles = Int(catalog["maxFiles"] ?? "") ?? 0
        let maxBytes = Int(catalog["maxBytes"] ?? "") ?? 0
        let local = catalog["prompt"] == nil
        let visible = choices.indices.filter { !local || pathFilter.isEmpty || choices[$0][1].localizedCaseInsensitiveContains(pathFilter) }
        let matches = Set(visible.map { choices[$0][0] })
        let hidden = selected.subtracting(matches).count
        let overLimit = local && (selected.count > maxFiles || selectionBytes > maxBytes)
        VStack(alignment: .leading, spacing: 12) {
            if suggesting {
                ProgressView("Choosing files from names and sizes…")
                Text("No source files have been requested. Stopping cannot recall the request already sent.")
                Button("Stop") { _ = call(["op":"stop"]) }
            } else if choices.isEmpty, let prompt = catalog["prompt"] {
                Text("Review source names").font(.title2.bold())
                Text(verbatim: (catalog["model"] ?? "") + " · " + (catalog["url"] ?? "")).textSelection(.enabled)
                Text(planRevision == nil
                    ? "One request with the goal, relative names and sizes. No attached files, check output or plan."
                    : "One request with the goal, relative names, sizes and saved plan. Check for private information. No attached files or check output.").bold()
                if askForPaths {
                    Text("This project exceeds the local preview limit. Let Qwen choose up to 12 of these files from their names. Native will preview its selection locally before you decide whether to share contents.")
                }
                ScrollView {
                    Text(verbatim: prompt).font(.callout.monospaced()).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            } else {
                if local {
                    if projectSources {
                        Text(title).font(.title2.bold())
                        TextEditor(text: $question).font(.body).frame(height: 100)
                            .accessibilityLabel(discovery.map { $0 == .build ? "Build focus" : "Maintenance focus" } ?? (task ? "Task description" : "Project question"))
                            .padding(6).background(.background, in: RoundedRectangle(cornerRadius: 8))
                        if discovery != nil {
                            Text("Qwen can recommend a task or report no finding. No edits or commands.")
                        } else if task {
                            Toggle("Allow edits across files", isOn: $related)
                        } else {
                            Text("Read-only question. No edits or commands.")
                        }
                        if priorPlan != nil {
                            Toggle("Include the saved plan", isOn: $includePlan)
                        }
                        Divider()
                        Text(verbatim: root).lineLimit(1).truncationMode(.middle).foregroundStyle(.secondary)
                        if catalog["narrow"] == "yes" {
                            HStack {
                                Text("Too many paths for one request. Name a feature or folder above, or filter below.")
                                Button("Match task") {
                                    forget()
                                    projectSources = true
                                    listNames(local: true)
                                }.disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            }
                        } else {
                            Text("Preview selected files locally. Nothing is shared until you approve the next screen.")
                        }
                    } else {
                        Text("Choose a source scope").font(.title2.bold())
                    }
                    if continuing, let replacement, previousScope == nil {
                        Text(verbatim: "Include existing draft files. Other inputs are read-only.\n" + replacement.originals.filter { $0 != replacement.newSource }.joined(separator: "\n"))
                    } else if catalog["reason"] != nil {
                        Text("Your selections are still checked. Add or remove files before reading locally. Only names, sizes and the reviewed request have been sent.")
                    } else if !projectSources {
                        Text("Nothing sent. Select only files Qwen may search. Review their contents locally before deciding what to share.")
                    }
                    HStack {
                        TextField("Filter paths", text: $pathFilter).accessibilityLabel("Filter paths")
                        if !pathFilter.isEmpty {
                            Button("Show all") { pathFilter = "" }
                        }
                        Button(pathFilter.isEmpty ? "Select all" : "Only matches") { selected = matches }
                            .disabled(matches.isEmpty)
                        if !pathFilter.isEmpty {
                            Button("Add matches") { selected.formUnion(matches) }.disabled(matches.isEmpty || matches.isSubset(of: selected))
                        }
                        Button("Clear selection") { selected.removeAll() }.disabled(selected.isEmpty)
                    }
                    HStack {
                        Text("\(visible.count) shown")
                        if hidden > 0 {
                            Text("\(hidden) selected outside this filter").bold().foregroundStyle(.orange)
                        }
                        Spacer()
                        Text("\(selected.count) of \(choices.count) files · \(selectionBytes) bytes")
                    }
                    Text("Select up to \(maxFiles) files and \(maxBytes) bytes. Exclude secrets and unrelated work.")
                        .foregroundStyle(overLimit ? Color.red : Color.secondary)
                } else {
                    Text("Suggested files").font(.title2.bold())
                    ScrollView { Text(verbatim: catalog["reason"] ?? "").textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }.frame(maxHeight: 100)
                    Text("Select files to read locally. Review the snapshot before sharing any contents.")
                }
                ScrollView {
                    LazyVStack(alignment: .leading) {
                        if visible.isEmpty { Text("No matching paths.").foregroundStyle(.secondary) }
                        ForEach(visible, id: \.self) { i in
                            let row = choices[i]
                            Toggle(isOn: Binding(get: { selected.contains(row[0]) }, set: { include in
                                if include { selected.insert(row[0]) } else { selected.remove(row[0]) }
                            })) {
                                Text(verbatim: row[1])
                                if row.count == 3 { Text("\(row[2]) bytes").foregroundStyle(.secondary) }
                            }
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if !suggesting {
                HStack {
                    Button(projectSources ? "More options…" : "Back") {
                        projectSources = false
                        forget()
                    }
                    if !local && !choices.isEmpty {
                        Button("Choose from full list…") { listNames(local: true, expanding: id) }
                    }
                    Spacer()
                    leaveReview
                    if choices.isEmpty, let prompt = catalog["prompt"] {
                        Button(askForPaths ? "Send names and preview selection" : planRevision == nil ? "Send names and goal" : "Send names, goal and plan") { suggest(prompt, id) }.buttonStyle(.borderedProminent)
                    } else {
                        Button(projectSources ? (selected.count == 1 ? "Preview 1 file locally" : "Preview \(selected.count) files locally") : "Read selected locally") { read() }
                            .disabled(selected.isEmpty || overLimit || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .buttonStyle(.borderedProminent)
                    }
                }
            }
        }.padding(22).frame(width: 735, height: projectSources ? 595 : 510).disabled(reading).interactiveDismissDisabled()
    }

    private func read() { read(savedPaths: nil) }

    private func read(savedPaths: [String]?, previewCheck: String? = nil) {
        if projectSources || askForPaths {
            chosenPaths = Set(choices.filter { selected.contains($0[0]) }.map { $0[1] })
        }
        let fresh = savedPaths != nil ? "saved" : catalog["scope"] == nil ? "originals" : "selected"
        let resume = continuing ? (previousScope == nil ? fresh : "yes") : "no"
        var input = ["op":"snapshot", "continueDraft":resume, "iterative":iterative ? "yes" : "no", "replaceReview":replacement?.review ?? "", "related":related ? "yes" : "no", "carry":carry ? (previousScope ?? "") : "", "refresh": files.isEmpty ? (previousScope ?? "") : "", "planRevision":planRevision ?? "", "root":root, "folder":folder, "suffix":suffix, "answer":question, "output":output,
                     "catalog":catalog["scope"] ?? "", "approved":"[" + selected.sorted().joined(separator: ",") + "]",
                     "scope": review["scope"] ?? "", "purpose": discovery != nil ? "discovery" : task ? "task" : "question"]
        if let savedPaths {
            guard let encoded = try? JSONEncoder().encode(savedPaths) else { return }
            input["retryPaths"] = String(decoding: encoded, as: UTF8.self)
        }
        if let history {
            input.merge(history) { current, _ in current }
            input["iterative"] = "yes"
        }
        if let saved {
            guard let paths = try? JSONEncoder().encode(saved.task.paths) else { return }
            input.merge(saved.source) { _, value in value }
            input["retryPaths"] = String(decoding: paths, as: UTF8.self)
            input["iterative"] = discovery == nil ? "yes" : "no"
        }
        if input["iterative"] == "yes" {
            input["newSource"] = newSource
            if related { input["draftSet"] = "yes" }
        }
        input["recentWrite"] = recentWrite
        let request = input
        reading = true
        error = ""
        Task {
            let result = await Task.detached { call(request) }.value
            reading = false
            clearCatalog()
            guard let raw = result["files"],
                  let items = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)),
                  !items.isEmpty, items.allSatisfy({ $0.count == 2 }) else {
                error = result["error"] ?? "Could not preview the snapshot."
                return
            }
            retryInterrupted = false
            files = items
            review = result
            adding = false
            if let previewCheck, result["iterative"] == "yes" {
                previewTests(true, checks: previewCheck)
            }
        }
    }

    private func clearCatalog() {
        projectSources = false
        askForPaths = false
        catalog = [:]
        choices = []
        pathFilter = ""
        selected = []
    }

    private func forget() {
        matchedFrom = nil
        clearCatalog()
        _ = call(["op":replacement == nil ? "cancel" : "back"])
        review = [:]
        files = []
    }

    private func cancel() {
        forget()
        if let close { close() } else { dismiss() }
    }

    @ViewBuilder private var leaveReview: some View {
        if let replacement {
            Button("Back to change") { forget(); replacement.back(output) }
                .keyboardShortcut(.cancelAction)
        } else {
            Button("Cancel", action: cancel)
        }
    }

    private var startingPoint: some View {
        Picker("Starting point", selection: $continuing) {
            Text("Use unapproved drafts").tag(true)
            Text("Restart from disk").tag(false)
        }.pickerStyle(.segmented).onChange(of: continuing) {
            if continuing {
                iterative = true
                carry = false
                newSource = replacement?.newSource ?? ""
                if previousScope == nil { related = replacement?.paired == true }
                else if replacement?.paired == true { related = true }
            }
        }
    }

    @ViewBuilder private var taskFields: some View {
        HStack {
            if continuing {
                Text(replacement?.paired == true ? "Continue all drafts" : "Continue this draft").bold()
                if restricted { Text("Same editable files") }
            } else if restricted && previousScope != nil {
                Text("Iterative task · Same editable files").bold()
            } else if saved != nil {
                Text("New iterative task").bold()
            } else if history != nil {
                Text("Iterative task with selected saved turns").bold()
            } else {
                Toggle("Work iteratively", isOn: $iterative)
                    .help("Let Qwen search, draft, inspect and revise in memory until ready for review.")
            }
            if !continuing || (previousScope != nil && replacement?.paired != true) {
                Toggle("Allow edits across files", isOn: $related)
            }
        }
        if continuing {
            if !newSource.isEmpty { Text(verbatim: "New file · " + newSource) }
        } else if iterative || history != nil || saved != nil {
            TextField("Optional path for one new source file", text: $newSource)
                .accessibilityLabel("New source path")
                .help("Choose an unused source name in an existing project subfolder. Rust requires src, tests, examples or benches.")
        }
        TextEditor(text: $question).font(.body).frame(height: fromSuggestion ? 148 : output.isEmpty ? 100 : 64).accessibilityLabel("Task description")
        if fixingTask || !output.isEmpty {
            Text("Optional check output · remove private details. Each request can include this excerpt.").bold()
            TextEditor(text: $output).font(.callout.monospaced()).frame(height: 86).accessibilityLabel("Task check output")
        }
    }

    var body: some View {
        content.onAppear {
            guard !opened else { return }
            opened = true
            if previewSameFiles, let saved {
                related = saved.previewPair ?? false
                read()
            } else if previewSameFiles && continuing && previousScope == nil, let replacement {
                related = replacement.paired || replacement.savedPaths != nil
                read(savedPaths: replacement.savedPaths, previewCheck: replacement.previewCheck)
            } else if previewSameFiles, let scope = previousScope {
                let prior = call(["op":"task_files", "scope":scope])
                if let problem = prior["error"] { error = problem; return }
                related = fromSuggestion || replacement?.paired == true || prior["allowRelated"] == "yes"
                read(savedPaths: nil, previewCheck: replacement?.previewCheck)
            } else if (!task || discovery != nil || iterative) && saved == nil && (replacement == nil || previewProject) &&
                        history == nil && reuse == nil && output.isEmpty && !fixingTask {
                // The composer describes the local preview. Manual selection
                // always lists names only until the engineer chooses files.
                related = task && discovery == nil
                projectSources = true
                listNames(local: true)
            }
        }
    }

    @ViewBuilder private var content: some View {
        if reading && files.isEmpty {
            ProgressView("Preparing local preview…")
                .padding(40).frame(width: 480).interactiveDismissDisabled()
        } else if let id = catalog["scope"] {
            sourceNames(id)
        } else if let reuse = previousScope, files.isEmpty {
            if let prompt = review["prompt"] {
                RequestReview(action: planRevision == nil ? "Clarification" : "Clarification with plan", request: review, prompt: prompt,
                              cancel: forget, send: { start(prompt, reuse) })
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Text(fromSuggestion ? "Review suggested task" : replacement == nil ? "Clarify task" : "Reconsider task").font(.title2.bold())
                    Text(verbatim: root).textSelection(.enabled)
                    if fromSuggestion {
                        Text("Edit the objective and review current files. Previous permissions have expired. No command or write will run.")
                    } else if replacement != nil {
                        startingPoint
                        Text(continuing ? "Review the task and current drafts before sharing. No command runs and nothing is applied." :
                             "Earlier drafts stay out. Qwen can choose another target within the new grant.")
                    } else {
                        Text("Review clarification uses only earlier results. For new lookups, read the current files below and review a fresh snapshot before sharing.")
                    }
                    if priorPlan != nil {
                        Toggle("Include the same saved plan in each request", isOn: $includePlan)
                    }
                    taskFields
                    ScrollView {
                        Text(verbatim: priorNames).font(.callout.monospaced()).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.frame(height: 100)
                    if !continuing {
                        Toggle("Include earlier excerpts from unchanged files in the new investigation", isOn: $carry)
                    }
                    if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                    HStack {
                        Button("Read same files locally", action: read)
                            .buttonStyle(.borderedProminent)
                            .disabled((priorNames.isEmpty && (!continuing || newSource.isEmpty)) || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        if replacement != nil {
                            Button("Choose different files…") {
                                carry = false
                                continuing = false
                                choosingNewFiles = true
                                error = ""
                            }
                        }
                        if reading { ProgressView().controlSize(.small) }
                        Spacer()
                        leaveReview
                        if replacement == nil && !continuing && !fromSuggestion {
                            Button("Review clarification") {
                                review = call(["op":"clarify_task", "root":root, "planRevision":planRevision ?? "", "scope":reuse, "answer":question, "output":output])
                                error = review["error"] ?? ""
                            }.buttonStyle(.borderedProminent)
                        }
                    }
                }.padding(22).frame(width: 710).disabled(reading).interactiveDismissDisabled()
                    .onAppear {
                        let result = call(["op":"task_files", "scope":reuse])
                        restricted = result["restricted"] == "yes"
                        if restricted { iterative = true }
                        priorNames = result["names"] ?? ""
                        if let problem = result["error"] { error = problem }
                    }
            }
        } else {
            investigation
        }
    }

    private var folderFields: some View {
        HStack {
            TextField("Project folder", text: $folder).accessibilityLabel("Investigation folder")
            TextField("Extension, e.g. rs", text: $suffix).accessibilityLabel("Investigation extension")
        }
    }

    private var reviewFiles: some View {
        Button("Review source files…") { listNames(local: true) }.buttonStyle(.borderedProminent)
            .disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    private var title: String {
        if fixingTask { return "Request a fix" }
        if let discovery { return "\(discovery.rawValue) · Read-only investigation" }
        if let saved { return saved.task.isSuggestion ? "Review suggested task" : "Retry task" }
        if continuing { return output.isEmpty ? "Continue from drafts" : "Review fix" }
        if replacement != nil { return "Reconsider task" }
        if task && review["iterative"] == "yes" { return "Review task" }
        return task ? "Create task" : "Ask project"
    }

    private var previewGoal: String? {
        guard history == nil, !carry, planRevision == nil, replacement == nil || continuing else { return nil }
        guard output.isEmpty || (continuing && replacement != nil) else { return nil }
        return question
    }

    private var simplePreview: Bool {
        !adding && review["prompt"] != nil && previewGoal != nil &&
            !fixingTask && (saved == nil || previewSameFiles) &&
            review["targetNames"] == nil && review["newSource"] == nil &&
            (review["iterative"] == "yes" || review["draftScope"] == nil)
    }

    private var reviewHeight: CGFloat {
        if simplePreview {
            if !output.isEmpty { return tests.isEmpty ? 540 : 640 }
            let base: CGFloat = tests.isEmpty ? 425 : 510
            return base + (continuing ? 55 : 0) + (namingSource ? 46 : 0) + (tests["testProgram"] == nil ? 0 : 35)
        }
        if review["iterative"] == "yes" { return 655 }
        return output.isEmpty && !fixingTask && review["draftScope"] == nil ? 510 : 590
    }

    private var investigation: some View {
        VStack(alignment: .leading, spacing: simplePreview ? 7 : 12) {
            HStack(spacing: 12) {
                Text(title).font(.title2.bold())
                if simplePreview {
                    Spacer()
                    Text(verbatim: root).foregroundStyle(.secondary).lineLimit(1)
                        .truncationMode(.middle).help(root).textSelection(.enabled)
                }
            }
                .sheet(isPresented: $choosingTargets) {
                    let raw = review["targetNumbers"] ?? "[]"
                    if let numbers = try? JSONDecoder().decode([Int].self, from: Data(raw.utf8)) {
                        DraftTargets(files: files, review: $review, chosen: Set(numbers))
                    } else {
                        Text("Unable to restore the selection. Start over to review the files again.").padding()
                        Button("Back") { choosingTargets = false }.padding()
                    }
                }
            if !simplePreview { Text(verbatim: root).foregroundStyle(.secondary).textSelection(.enabled) }
            if priorPlan != nil && review["prompt"] == nil {
                Toggle("Include this saved plan in file suggestions and lookups", isOn: $includePlan)
            } else if planRevision != nil {
                Text("Includes the saved plan on every lookup and any authorized edit draft.").bold()
            }
            if !adding, let base = review["prompt"], let scope = review["scope"] {
                let prompt = base + (namingSource ? review["creationRule"] ?? "" : "") + (tests["rule"] ?? "")
                Text(verbatim: (review["model"] ?? "") + " · " + (review["url"] ?? ""))
                    .font(.callout).textSelection(.enabled)
                if history != nil { Text("Selected historical turns are included in each request.").bold() }
                let count = Int(review["sourceCount"] ?? "") ?? files.count
                let requests = review["requests"] ?? "0"
                let budget = (Int(review["investigationBytes"] ?? "") ?? 0).formatted()
                let working = review["iterative"] == "yes"
                let available = count + (review["newSource"] == nil && !namingSource ? 0 : 1)
                let eligible = review["targetNames"]?.split(separator: "\n").count ?? available
                let limit = min(eligible, Int(review["draftLimit"] ?? "") ?? 1)
                let targets = limit > 1 ? "up to \(limit) files" : "one file"
                let reading = matchedFrom.map { "\(count) of \($0) files" } ?? (count == 1 ? "1 file" : "\(count) files")
                if matchedFrom != nil {
                    Text("Selected locally by matching paths and nearby files. Use Change request to adjust.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                if simplePreview {
                    Label(working ? "Read \(reading) and draft \(targets) in memory" : "Read \(reading) to \(task ? "suggest a task" : "answer your question")",
                          systemImage: working ? "pencil.line" : "magnifyingglass")
                        .font(.headline).padding(.top, 5)
                    Text("Shares your request, file names, matches, declarations and source lines with Qwen." + (tests.isEmpty ? " No commands or writes." : ""))
                } else {
                    Text("Qwen can read \(reading). Your request, attachments, names, matching words, declarations and requested lines may be sent automatically. Check for private data.").fontWeight(.medium)
                }
                if working {
                    if let locations = review["retryReads"] {
                        Text("Includes recent read locations from the previous attempt")
                            .font(.callout).foregroundStyle(.secondary).help(locations)
                    }
                    if let recent = review["recentChange"] {
                        Text(verbatim: "Last change in this thread · " + recent.replacingOccurrences(of: "\n", with: ", "))
                            .font(.callout).foregroundStyle(.secondary).lineLimit(2).help(recent)
                    }
                    let seconds = Int(review["seconds"] ?? "") ?? 0
                    let duration = seconds.isMultiple(of: 60) ? "\(seconds / 60) min" : "\(seconds) sec"
                    let repairs = review["actionRepairs"] ?? "0"
                    if !simplePreview { Text("Draft \(targets) in memory." + (tests.isEmpty ? " No commands or writes." : "")).bold() }
                    DisclosureGroup("Up to \(requests) requests · \(budget) bytes each · \(duration)", isExpanded: $showingLimits) {
                        Text("Qwen can retry up to \(repairs) times in a row for invalid actions and twice per task for cut-off replies. After a cutoff, draft replies can use up to 6,000 tokens until the next edit. Requests may repeat results, guidance, the last three Qwen notes, drafts, diffs and parser feedback.")
                    }.font(.callout)
                    if let names = review["targetNames"] {
                        HStack {
                            Text("Only these files may change in the draft").bold()
                            if review["targetNumbers"] != nil {
                                Button("Change editable files…") { choosingTargets = true }
                            }
                        }
                        ScrollView {
                            Text(verbatim: names).font(.callout.monospaced()).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.frame(maxHeight: 56)
                    } else if !simplePreview {
                        HStack {
                            Text("Any listed file can be a draft target.").bold()
                            Button("Choose editable files…") { choosingTargets = true }
                        }
                    }
                    if let path = review["newSource"] {
                        Text(verbatim: "One draft may create " + path + " · no file is created until Apply.").bold()
                    }
                    if continuing && review["resuming"] == "yes" {
                        Text("Start uses these drafts and retires this proposal. If interrupted, you can retry but can’t apply the old version.")
                            .font(.callout).fixedSize(horizontal: false, vertical: true)
                    } else if review["resuming"] == "yes" {
                        Text("Starting with unapproved drafts. Inspect the originals, draft contents and first request below. Only a new review can approve a change.").bold()
                    } else if replacement != nil {
                        Text("Starting retires the old proposal. If no new draft arrives, you can retry the old one but cannot apply it.").bold()
                    }
                } else {
                    let reads = discovery == nil ? "Requests repeat earlier results." : "Up to four lookups per request, with earlier results."
                    Text("Up to \(requests) requests in 90 seconds, \(budget) bytes each. " + reads + (simplePreview ? "" : " No commands or writes.")).font(.callout)
                    if review["draftScope"] != nil {
                        let limit = review["allowRelated"] == "yes"
                            ? "Draft up to two files, with up to 5 extra requests each. Review and approve both together before writing."
                            : "Draft one file in up to 5 extra requests. Review the diff before writing."
                        let outcome = replacement == nil ? "Allow and propose stops at a suggestion." : "Sending retires the old proposal. If no new draft arrives, you can retry the old one but cannot apply it."
                        Text("An invalid proposal format can use one remaining investigation request to try again with existing evidence. " + limit + " Draft requests are limited to 16,000 bytes each and start within 180 seconds of starting the task. Qwen can group up to four lookups per draft request across these snapshots. Drafts can include complete Rust functions and target lines read during this investigation. Native rechecks each target locally and may send its full snapshot, drafts and validation errors. " + outcome).font(.callout)
                    }
                }
                if let carried = review["carried"] {
                    Text(verbatim: carried).font(.callout.bold())
                }
                HStack {
                    Toggle("Retry once", isOn: $retryInterrupted)
                        .help("If the stream breaks or the server reports an internal error, Qwen may receive that same request twice. One retry total across investigation and drafts.")
                    if let scope = review["creationScope"], scope == review["draftScope"] {
                        Toggle("Allow one new file", isOn: Binding(get: { namingSource }, set: { creationScope = $0 ? scope : nil }))
                    }
                    Spacer()
                    testOptions
                    if simplePreview && working {
                        Button("Limit edits…") { choosingTargets = true }
                            .help("Choose editable files. By default Qwen may draft changes to any listed source.")
                    }
                }.font(.callout)
                if namingSource, let types = review["creationTypes"] {
                    Text("Qwen can check names and draft one file beside a listed source in a subfolder, with the same extension (\(types)). Only Apply creates it.")
                        .font(.callout).fixedSize(horizontal: false, vertical: true)
                }
                testDetails
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red).textSelection(.enabled) }
                if showingTestInputs, let inputs = tests["inputs"] {
                    ScrollView {
                        if tests["selected"] != "swift" {
                            Text("Cargo can execute build scripts, dependencies and tests offline with Xcode, stable Rust and cached packages.")
                        }
                        if tests["selected"] != "cargo" {
                            Text("Swift compiles the module and proposed tests. Xcode and macro helpers share the outer sandbox.")
                            if tests["runProgram"] == "yes" {
                                Text("Native runs the named test in a separate sandbox, including edits to the test. Files marked compile only are excluded from linking.")
                            } else {
                                Text("No Swift linking or test execution.")
                            }
                        }
                        Text("The listed tools run only on matching drafts. Build files are temporary. Stopping can leave files and helpers behind.")
                        Text(verbatim: inputs).font(.callout.monospaced())
                            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                    }
                } else {
                    SnapshotPreview(files: files, prompt: prompt, goal: previewGoal,
                                    drafts: continuing ? replacement?.originals ?? [] : [], excerpt: output)
                        .id(review["draftScope"])
                }
                HStack {
                    if replacement == nil && saved == nil && review["resuming"] == nil && review["canAdd"] == "yes" {
                        Button("Add folder…") {
                            folder = ""
                            suffix = ""
                            error = ""
                            adding = true
                        }
                    }
                    Button(reuse == nil ? "Change request…" : "Back to task") {
                        forget()
                        if chosenPaths != nil && replacement == nil && saved == nil && reuse == nil {
                            projectSources = true
                            listNames(local: true)
                        }
                    }
                    Spacer()
                    leaveReview
                    if working, let draft = review["draftScope"] {
                        let startTitle = output.isEmpty ? "Start from drafts" : "Start fix"
                        Button(!tests.isEmpty ? "Start & check" : replacement == nil ? "Start task" : continuing ? startTitle : "Start from disk") {
                            start(prompt, draft, retry: retryInterrupted)
                        }.buttonStyle(.borderedProminent)
                    } else if let draft = review["draftScope"] {
                        let label = review["allowRelated"] == "yes" ? "Allow coordinated draft" : "Allow and draft edit"
                        Button(replacement == nil ? label : "Replace proposal and investigate") { start(prompt, draft, retry: retryInterrupted) }
                    }
                    if !working && replacement == nil {
                        Button(task ? "Allow and propose" : "Allow and investigate") { start(prompt, scope, retry: retryInterrupted) }.buttonStyle(.borderedProminent)
                    }
                }
            } else if let saved {
                if fixingTask { Text("Edit the original task to describe what still needs work.") }
                if discovery != nil {
                    Text("Review the focus and the suggestion to skip. Qwen can inspect the current files for an alternative. No edits or commands.")
                    TextEditor(text: $question).font(.body).frame(height: 155).accessibilityLabel("Alternative focus")
                } else {
                    taskFields
                }
                Text("Review the original paths. Read the current files locally before choosing what to send. No earlier permissions carry over.")
                ScrollView {
                    Text(verbatim: saved.task.inputSummary).font(.callout.monospaced())
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.background(.background)
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                HStack {
                    leaveReview
                    Spacer()
                    if reading { ProgressView().controlSize(.small) }
                    Button("Read saved paths locally", action: read)
                        .disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        .buttonStyle(.borderedProminent)
                }
            } else if replacement != nil {
                if reuse == nil { startingPoint }
                if continuing, let replacement {
                    Text("Qwen can revise only these drafts. Additional files are read-only. No earlier permissions carry over.")
                    Text(verbatim: replacement.originals.joined(separator: "\n")).font(.callout.monospaced()).textSelection(.enabled)
                } else {
                    Text("Choose a fresh set of project files. Qwen will start from disk with the request and any check output below. Earlier lookups and drafts stay out.")
                }
                taskFields
                if !continuing {
                    Text("Review names from the project root or a folder within it. Leave the extension blank for common source types.")
                    folderFields
                }
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                HStack {
                    leaveReview
                    if choosingNewFiles {
                        Button("Use original list") { choosingNewFiles = false; error = "" }
                    }
                    Spacer()
                    if reading { ProgressView().controlSize(.small) }
                    if continuing {
                        Button("Include other sources…") { folder = ""; suffix = ""; listNames(local: true) }
                        Button("Review draft files locally", action: read)
                            .disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .buttonStyle(.borderedProminent)
                    } else {
                        reviewFiles
                    }
                }
            } else {
                if let discovery, !adding {
                    Text("Choose files for a read-only review. Qwen can suggest a task or report no finding. No edits or commands.")
                    TextEditor(text: $question).font(.body).frame(height: 142).accessibilityLabel(discovery == .build ? "Build focus" : "Maintenance focus")
                } else if task && !adding {
                    Text("Describe the outcome. After reviewing the source scope, choose a suggestion or a draft you can check before applying.")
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
                if !adding {
                    Text("Review source files locally or ask Qwen to suggest files from names and sizes. Leave both filters blank to search from the project root, up to 32 folders deep.")
                }
                folderFields
                if adding || !folder.isEmpty || !suffix.isEmpty {
                    Text("For a direct read, enter a folder and extension. Use . for the project root. Read locally skips subfolders.")
                }
                Text("Hidden files and links are skipped. Direct reads and suggestions allow 12 files and 512 KiB total.").foregroundStyle(.secondary)
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                Spacer()
                HStack {
                    if !adding {
                        Group {
                            reviewFiles
                            Button(planRevision == nil ? "List source names" : "List names with plan") { listNames(local: false) }
                        }.disabled(question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                    if let namesOnly, !adding {
                        Button("Direction and names only…", action: namesOnly.open)
                            .disabled(question != namesOnly.focus)
                            .help("Preview a suggestion using the saved direction and top-level names. Restore the original focus to use this option.")
                    }
                    if reading { ProgressView().controlSize(.small) }
                    Spacer()
                    Button("Cancel", action: cancel)
                    if adding { Button("Back to review") { adding = false; error = "" } }
                    if adding || !folder.isEmpty || !suffix.isEmpty {
                        Button("Read locally", action: read)
                            .disabled(folder.isEmpty || suffix.isEmpty || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }
            }
        }.padding(.horizontal, 22).padding(.vertical, simplePreview ? 14 : 22).frame(width: 735)
            .containerRelativeFrame(.vertical) { height, _ in
                // The conversation follows the bottom of a new request.
                // Keep the grant visible alongside Start in short windows.
                guard simplePreview else { return reviewHeight }
                let minimum: CGFloat = tests.isEmpty ? 370 : 445
                let options: CGFloat = (showingLimits ? 70 : 0) + (tests["testProgram"] == nil ? 0 : 28)
                return min(reviewHeight, max(minimum + options, height - 2))
            }.disabled(reading).interactiveDismissDisabled()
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

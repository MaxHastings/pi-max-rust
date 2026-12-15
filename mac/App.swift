import SwiftUI

typealias Fields = [String: String]
func call(_ input: Fields) -> Fields {
    do {
        let bytes = try JSONEncoder().encode(input)
        let result = String(decoding: bytes, as: UTF8.self).withCString { pm_call($0) }
        defer { pm_free(result) }
        return try JSONDecoder().decode(Fields.self, from: Data(bytes: result, count: strlen(result)))
    } catch {
        return ["error": "Could not read the response from Pi-Max."]
    }
}

private let configuration = call(["op":"configuration"])
let modelConfigured = configuration["modelConfigured"] == "yes"

@main struct PiMax: App {
    @NSApplicationDelegateAdaptor(ReviewQuit.self) private var quit
    private let name = Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "Pi-Max Rust Alpha"

    var body: some Scene {
        Window(Text(verbatim: name), id: "workspace") {
            Workspace().frame(minWidth: 810, minHeight: 570)
        }
        .restorationBehavior(.disabled)
        .defaultLaunchBehavior(.presented)
        .defaultSize(width: 990, height: 700)
        .commands {
            CommandGroup(replacing: .newItem) {}
            // AppKit can suppress termination before consulting the delegate
            // when a review sheet is attached. Handle the menu and ⌘Q here.
            CommandGroup(replacing: .appTermination) {
                Button("Quit " + name) {
                    if !quit.intercept() { NSApp.terminate(nil) }
                }.keyboardShortcut("q")
            }
        }
    }
}

private struct Turn: Identifiable {
    let id = UUID()
    let label: String
    var message: String
    var response = ""
    var failure = ""
    var unusedReply: String?
    var reviewObjective: String?
    var taskOutput = ""
    var sourceTask: String?
    var savedRetry: InvestigationSheet.Saved?
    var taskEvidence: String?
    var taskPlan: String?
    var task: String?
    var focus = ""
    var suggestedFile: String?
    var instruction: String?
    var editedGoal: String?
    var plainChat = false
    var activity = ""
    // Local display only. Never include in localTranscript or discussion.
    var searches: [String] = []
    var unsentGuidance = ""
    var shared = ""
    var excerpts: [InvestigationExcerpt] = []
    var appliedFile: String?
    var changeId: String?
    var progress: String?
    var originalRequest: String?
    var feedback: String?
    var explanation: String?
    var proposalChecks: [String] = []
    var proposalLabel: String?
    var superseded = false
    var sessionEntry: Bool { progress != nil && !superseded }

    var titleSuggestion: String? {
        guard label != "Saved turn", label != "Resumed review" else { return nil }
        return ThreadTitle.request(message, task: label == "Task")
    }

    var localTranscript: String {
        // The restored text already includes its task. Keep later checks
        // appended to it without wrapping the same task on every return.
        if label == "Saved turn" { return message }
        let heading = label == "Resumed review" ? "" : label + " · " + message
        let note = unsentGuidance.isEmpty ? "" : "Unsent guidance\n" + unsentGuidance
        let task = editedGoal.map { "Edited task\n" + $0 } ?? ""
        return [heading, activity, response, failure, note, task].filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    var suggestedGoal: String? {
        guard let file = suggestedFile, let instruction else { return nil }
        let objective = reviewObjective ?? message
        let idea = instruction + "\n\nSuggested starting point · " + file + " line " + focus
        guard !objective.isEmpty else { return idea }
        return objective + "\n\nProposed approach\n" + idea
    }

    var taskToRemember: SavedTask? {
        guard var task = savedRetry?.task else { return nil }
        if task.isSuggestion, let goal = editedGoal ?? suggestedGoal {
            guard !goal.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, goal.utf8.count <= 1600 else { return nil }
            task.goal = goal
        }
        return task
    }

    var isWrite: Bool { label != "Local check" && changeId != nil && progress != nil }

    var discussion: String {
        if label == "Saved turn" { return message }
        let result = proposalLabel == nil ? response : (explanation ?? "")
        return [message, result, failure, progress ?? ""].filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    mutating func finishProposal(_ outcome: String, superseded: Bool = false) {
        self.superseded = superseded
        progress = ([outcome] + proposalChecks).joined(separator: "\n\n")
    }
}

private struct ChangeReview: Identifiable {
    let id = UUID()
    let fields: Fields
    let index: Int
    var retry: Int?
    var retryNote: String?
    var retryIndex = 0
    var diffOnly = false
}

private func reviewFiles(_ fields: Fields) -> [Fields] {
    guard let raw = fields["companions"] else { return [fields] }
    guard let others = try? JSONDecoder().decode([Fields].self, from: Data(raw.utf8)) else { return [] }
    return [fields] + others
}

private struct ReviewEditor: View {
    let root: String
    @Environment(\.cargoProject) private var cargoProject
    let chooseSources: Bool
    let priorPlan: String?
    let reconsider: (InvestigationSheet.Request, String) -> Void
    @State private var replacing = false
    @State private var repairPreview: CheckRepair?
    let fields: Fields
    let files: [Fields]
    let decide: (Bool, String?, Bool) -> Void
    let localRevision: (Fields) -> Void
    @State private var editingLocally = false
    private var local: Bool { fields["local"] == "yes" }
    @State private var keepRemaining = false
    let revise: (Fields, String, String, Bool, Int) -> Void
    let recordCheck: (String, String?) -> Void
    let pause: (PauseAction, Fields, @escaping () -> Void) -> PauseReview
    @EnvironmentObject private var quit: ReviewQuit
    @State private var pausing: PauseAction?
    @State private var leaving = false
    private var separateChecks: Bool { fields["separateChecks"] == "yes" }
    private var swiftFile: Bool { shown["path"]?.hasSuffix(".swift") == true }
    private var canCheckSwift: Bool { separateChecks || swiftFile }
    private var canCheckCargo: Bool {
        guard cargoProject, separateChecks || !swiftFile else { return false }
        return files.allSatisfy {
            let path = $0["draftPath"] ?? ""
            return isCargoInput(path) || (separateChecks && path.hasSuffix(".swift"))
        }
    }
    private var requestedCheck: String? {
        guard let suite = fields["requestedCheck"],
              (suite == "swift" ? swiftResult : cargoResult) == nil else { return nil }
        return suite
    }

    private func checkButton(swift: Bool) -> some View {
        let requested = requestedCheck.flatMap { ($0 == "swift") == swift ? $0 : nil }
        let suite = requested ?? (swift ? "swift" : "recommended")
        return Button(swift ? "Check Swift…" : "Check Cargo…") {
            let result = call(["op":"check_preview", "proposalId":fields["review"] ?? "", "suite":suite])
            if let error = result["error"] { checkProblem = error }
            else { testing = CheckRequest(details: result, file: nil, originalRequest: nil) }
        }.tint(requested == nil ? nil : .accentColor)
    }
    @State private var testing: CheckRequest?

    private var checkInputs: String {
        guard canCheckSwift || canCheckCargo else { return "No built-in check for this change." }
        var parts = [String]()
        if let requestedCheck {
            let name = requestedCheck == "swift" ? "Swift compilation" : requestedCheck == "project" ? "Cargo project tests" : "Cargo library tests"
            parts.append("Qwen suggests \(name).")
        }
        if canCheckCargo {
            parts.append("Cargo reads package files, build.rs, Rust and .sb sources under src, tests, examples and benches.")
        }
        if canCheckSwift { parts.append("Swift reads the module folder’s Swift files, bridging header and proposed files in its tests folder.") }
        parts.append("Local preview only, up to 8 MiB per check.")
        return parts.joined(separator: " ")
    }
    @State private var cargoResult: CheckReceipt?
    @State private var swiftResult: CheckReceipt?
    private var receipts: [CheckReceipt] { [cargoResult, swiftResult].compactMap { $0 } }
    private var taskChecks: [TaskCheck] {
        TaskCheck.current(TaskCheck.decode(fields["taskChecks"]), manual: receipts.map(\.check))
    }
    private var savedRepair: CheckRepair? {
        guard receipts.isEmpty, checkWarning != nil else { return nil }
        return CheckRepair.saved(fields)
    }
    private var directRepair: CheckRepair? {
        guard modelConfigured, !local, !correcting, checkWarning != nil, checkProblem.isEmpty else { return nil }
        return TaskCheck.singleRepair(taskChecks)?.repairPreview ?? savedRepair
    }

    private func repairButton(_ check: CheckRepair) -> some View {
        let suite = separateChecks ? nil : check.recheck
        let tool = check.tool
        return Button(suite == nil ? "Review \(tool) fix…" : "Fix & recheck \(tool)…") {
            repairPreview = check
            problem = ""
            replacing = true
        }.help(suite == nil ? "Preview the task, drafts and failure excerpt. Nothing is sent yet." :
            "Preview the fix and fresh local check inputs. Start & check authorizes sending and running. " + checkInputs)
    }

    private var checkTitle: String {
        if section == "checks" { return "Back to diff" }
        if checkWarning != nil || taskChecks.count > receipts.count { return "Check results" }
        if receipts.isEmpty { return "Earlier checks" }
        if !checkProblem.isEmpty || !receipts.allSatisfy(\.succeeded) { return "Check results" }
        if receipts.count == 2 { return "Both exited 0" }
        return swiftResult != nil ? "Swift compiled" : "Cargo exited 0"
    }
    @State private var checkProblem = ""
    @State var checkWarning: String?

    @State private var section = "diff"
    @State var selectedIndex: Int
    private var paired: Bool { files.count > 1 }
    private var fixingCheck: Bool { (repairPreview != nil || !checkExcerpt.isEmpty) && !local }
    private var continuingTask: Bool { fields["taskFiles"] != nil && !local }
    private var unfinishedTask: Bool {
        modelConfigured && !local && fields["interrupted"] == "yes"
    }
    private var savedPaths: [String]? {
        guard !local, !chooseSources, fields["taskFiles"] == nil else { return nil }
        return SavedTask.decode(fields["resumeSources"])?.paths
    }
    private var useDrafts: Bool { continuingTask || fixingCheck || unfinishedTask || savedPaths != nil }
    private var restartFromProject: Bool {
        failure != nil && !useDrafts && fields["newSource"] == nil && !chooseSources
    }
    private var shown: Fields { files.indices.contains(selectedIndex) ? files[selectedIndex] : [:] }
    @State private var includeFeedback = false
    @State private var includeRemoved = false
    let failure: String?
    let unusedReply: String?
    @State private var showingReply = false
    let previousCorrection: Turn?
    @State var checkExcerpt: String
    @State var note: String
    @State var diffOnly: Bool
    @State private var problem = ""
    @State private var outbound: Fields?
    @State private var reviewingTaskFiles = false

    private var pendingCorrection: Fields {
        if let repair = directRepair, !separateChecks, let suite = repair.recheck,
           repair.excerpt.utf8.count <= 2400 {
            return ["repairSuite": suite, "repairExcerpt": repair.excerpt]
        }
        guard failure != nil || !note.isEmpty || !checkExcerpt.isEmpty else { return [:] }
        var draft = ["correctionMember": shown["review"] ?? "", "correctionFile": shown["path"] ?? "",
                     "correctionNote": note, "diffOnly": diffOnly ? "yes" : "no", "checkExcerpt": checkExcerpt]
        draft["correctionFailure"] = failure
        return draft
    }

    private var applyTitle: String {
        let checked = !receipts.isEmpty || fields["taskTested"] == "yes"
        if fields["interrupted"] == "yes" {
            return paired ? "Apply all unfinished drafts" : "Apply unfinished draft"
        }
        if paired {
            if checkWarning != nil { return "Apply all with check warning" }
            if files.contains(where: { $0["diagnostic"] != nil }) { return "Apply all despite syntax error" }
            if !checked { return "Apply all without a check" }
            if separateChecks && fields["taskTested"] != "yes" && receipts.count < 2 { return "Apply all with one check" }
            return "Apply all \(files.count) files"
        }
        if checkWarning != nil { return "Apply with check warning" }
        if fields["diagnostic"] != nil { return "Apply despite syntax error" }
        if !checked {
            if !canCheckSwift && !canCheckCargo { return "Apply without a check" }
            return swiftFile ? "Apply without compiler result" : "Apply without test result"
        }
        return "Apply reviewed change"
    }

    var body: some View {
        content.onAppear {
            if failure != nil { section = taskChecks.isEmpty ? "details" : "checks" }
        }.onChange(of: quit.request) {
            if pausing != nil { return }
            if testing != nil || replacing || editingLocally || reviewingTaskFiles || outbound != nil {
                quit.requireReview()
            } else {
                pausing = .quit
            }
        }
    }

    @ViewBuilder private var content: some View {
        if let request = testing {
            CheckSheet(request: request, canContinueTask: !local, back: { testing = nil }) { outcome in
                for receipt in [outcome.earlier, outcome.latest].compactMap({ $0 }) {
                    if let warning = receipt.warning { checkWarning = warning.isEmpty ? nil : warning }
                    // A launch or polling problem cannot erase an earlier result.
                    if receipt.progress != nil {
                        if receipt.check.swift { swiftResult = receipt }
                        else { cargoResult = receipt }
                        checkProblem = ""
                    } else {
                        checkProblem = receipt.record
                    }
                    recordCheck(receipt.record, receipt.progress)
                }
                if let excerpt = outcome.excerpt {
                    if note.isEmpty { note = "Please fix the failed proposal check." }
                    checkExcerpt = excerpt
                    problem = ""
                    replacing = outcome.reviewTaskFix
                }
                if outcome.latest.succeeded { section = "diff" }
                testing = nil
            }
        } else if editingLocally, let review = fields["review"], let member = shown["review"] {
            LocalEditor(path: shown["path"] ?? "",
                        request: ["op":"revise_locally", "root":root, "review":review, "member":member],
                        original: shown["proposed"] ?? "",
                        back: { editingLocally = false }, review: localRevision)
        } else if replacing, let review = fields["review"] {
            let label = fields["proposalLabel"] ?? "previous proposal"
            let goal = fields["instruction"] ?? ""
            let feedbackNote = repairPreview != nil && note.isEmpty ? "Please fix the failed proposal check." : note
            let feedback = "\n\nFeedback on " + label + " (not applied)\n" + feedbackNote
            let request = feedbackNote.isEmpty || goal.hasSuffix(feedback) ? goal : goal + feedback
            let originals = files.compactMap { $0["draftPath"] }
            InvestigationSheet(replacement: .init(review: review, paired: paired, originals: originals,
                                                   newSource: fields["newSource"] ?? "", savedPaths: savedPaths,
                                                   previewCheck: separateChecks ? nil : repairPreview?.recheck, back: { output in
                                   // A preview isn't a correction draft. Keep only deliberate edits.
                                   if output != repairPreview?.excerpt { checkExcerpt = output }
                                   repairPreview = nil
                                   replacing = false
                               }),
                               root: root, task: true, reuse: fields["taskFiles"], priorPlan: priorPlan,
                               question: request, output: repairPreview?.excerpt ?? checkExcerpt, iterative: useDrafts || restartFromProject,
                               previewSameFiles: useDrafts,
                               previewProject: restartFromProject,
                               begin: { reconsider($0, feedbackNote) }, related: useDrafts && paired,
                               newSource: fields["newSource"] ?? "", continuing: useDrafts)
        } else if reviewingTaskFiles {
            TaskFileCorrection(input: correctionInput("task"), back: { reviewingTaskFiles = false }) {
                revise($0, note, checkExcerpt, diffOnly, selectedIndex)
            }
        } else if let outbound, let prompt = outbound["prompt"] {
            let back = {
                _ = call(["op": "back"])
                self.outbound = nil
            }
            let send = { revise(outbound, note, checkExcerpt, diffOnly, selectedIndex) }
            if let source = outbound["source"] {
                FileLookupReview(request: outbound, prompt: prompt, source: source, cancel: back, send: send)
            } else {
                let repair: (() -> Void)? = outbound["repairScope"].map { scope in
                    {
                        var scoped = outbound
                        scoped["scope"] = scope
                        revise(scoped, note, checkExcerpt, diffOnly, selectedIndex)
                    }
                }
                RequestReview(action: "Revise", request: outbound, prompt: prompt, cancel: back, allowRepair: repair, send: send)
                    .interactiveDismissDisabled()
            }
        } else {
            editor
        }
    }

    private func correctionInput(_ lookups: String) -> Fields {
        ["op": "revise", "review": fields["review"] ?? "", "member": shown["review"] ?? "",
         "note": note, "diffOnly": diffOnly ? "yes" : "no",
         "includeFeedback": includeFeedback ? "yes" : "no",
         "includeRemoved": includeRemoved ? "yes" : "no",
         "checkExcerpt": checkExcerpt, "lookups": lookups, "taskFiles": shown["taskFiles"] ?? ""]
    }

    private func previewCorrection(lookups: Bool) {
        let result = call(correctionInput(lookups ? "yes" : "no"))
        if let error = result["error"] {
            problem = error
        } else {
            outbound = result
        }
    }

    @ViewBuilder private var syntaxCheck: some View {
        if let status = shown["syntax"] {
            HStack {
                Text(verbatim: "Local syntax · " + status).font(.callout).textSelection(.enabled)
                    .foregroundStyle(shown["diagnostic"] == nil ? Color.primary : Color.orange)
                Spacer()
                if let diagnostic = shown["diagnostic"] {
                    Button("Use diagnostic") {
                        note += (note.isEmpty ? "" : "\n") + "Please correct the syntax. " + diagnostic
                    }.disabled(note.contains(diagnostic))
                }
            }
        }
    }

    @State private var requestingFix = false
    @State private var advancedFix = false
    private var correcting: Bool { requestingFix || failure != nil || !note.isEmpty || !checkExcerpt.isEmpty }
    private var hasCheckDetails: Bool { savedRepair != nil || !taskChecks.isEmpty || !checkProblem.isEmpty || fields["history"]?.isEmpty == false }
    private var canSend: Bool { !note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    private var fileName: String { shown["draftPath"] ?? shown["path"] ?? "" }

    private func fileRow(_ item: Fields, index: Int) -> some View {
        let name = item["draftPath"] ?? item["path"] ?? ""
        let selected = selectedIndex == index
        let locked = !selected && (failure != nil || !note.isEmpty || !checkExcerpt.isEmpty)
        return Button {
            if !selected {
                selectedIndex = index
                includeFeedback = false
                includeRemoved = false
                problem = ""
            }
            section = "diff"
        } label: {
            HStack(spacing: 8) {
                Image(systemName: item["newSource"] == nil ? "doc" : "doc.badge.plus")
                    .foregroundStyle(selected ? Color.accentColor : .secondary)
                Text(verbatim: name).lineLimit(1).truncationMode(.middle)
                    .fontWeight(selected ? .semibold : .regular)
                Spacer(minLength: 4)
                if let a = Int(item["added"] ?? ""), let r = Int(item["removed"] ?? "") {
                    LineCounts(added: a, removed: r)
                }
                Image(systemName: selected ? "chevron.down" : "chevron.right")
                    .font(.caption2).foregroundStyle(.secondary)
            }.padding(.horizontal, 10).frame(height: 31)
                .background(selected ? Color.primary.opacity(0.075) : .clear, in: RoundedRectangle(cornerRadius: 6))
                .contentShape(Rectangle())
        }.buttonStyle(.plain).disabled(locked).accessibilityLabel(name)
            .accessibilityAddTraits(selected ? .isSelected : [])
            .help(locked ? "Finish or clear your correction before changing files." : (item["path"] ?? name))
    }

    private var header: some View {
        VStack(spacing: 6) {
            HStack(spacing: 12) {
                Text(failure != nil ? "Previous draft · Not applied" : paired ? "\(files.count) proposed files" : "1 proposed file").font(.headline)
                if paired {
                    LineCounts(added: files.reduce(0) { $0 + (Int($1["added"] ?? "") ?? 0) },
                               removed: files.reduce(0) { $0 + (Int($1["removed"] ?? "") ?? 0) })
                }
                Spacer()
                Picker("Show", selection: $section) {
                    Text(failure == nil ? "Diff" : "Earlier diff").tag("diff")
                    Text(failure == nil ? "Proposed file" : "Earlier draft").tag("proposed")
                    Text("Task details").tag("details")
                    if hasCheckDetails { Text("Check results").tag("checks") }
                }.labelsHidden().frame(width: 138)
                Button("Pause review…") { pausing = .pause }.buttonStyle(.plain)
                Menu {
                    if !correcting {
                        if unfinishedTask && directRepair != nil {
                            Button("Continue without output…") { replacing = true }
                        }
                        if unfinishedTask || directRepair != nil {
                            Button("Request fix") { requestingFix = true }
                        }
                        Button("Edit locally…") { editingLocally = true }
                        if !paired, let previousCorrection {
                            Button("Reuse last correction") {
                                note = previousCorrection.message
                                checkExcerpt = previousCorrection.taskOutput
                            }
                        }
                    }
                    if paired {
                        Toggle("Keep remaining drafts unencrypted on this Mac until verified", isOn: $keepRemaining)
                    }
                    Divider()
                    Button("Discard change", role: .destructive) { decide(false, nil, false) }
                } label: {
                    Image(systemName: "ellipsis").frame(width: 22, height: 22)
                }.menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("Change options")
            }.padding(.horizontal, 6)
            ScrollView {
                VStack(spacing: 3) {
                    ForEach(files.indices, id: \.self) { index in
                        fileRow(files[index], index: index)
                    }
                }
            }.frame(height: CGFloat(min(3, files.count)) * 34)
                .scrollBounceBehavior(.basedOnSize)
        }.padding(.horizontal, 12).padding(.vertical, 10)
    }

    private func detail(_ title: String, _ value: String?) -> some View {
        Group {
            if let value, !value.isEmpty {
                Text(verbatim: title).font(.headline)
                Text(verbatim: value).textSelection(.enabled).lineSpacing(3).padding(.bottom, 10)
            }
        }
    }

    @ViewBuilder private var preview: some View {
        if section == "details" || section == "checks" {
            ScrollView {
                VStack(alignment: .leading, spacing: 6) {
                    if section == "checks" {
                        detail("Check problem", checkProblem)
                        if let savedRepair {
                            detail("Saved \(savedRepair.tool) failure · not rechecked · untrusted", savedRepair.excerpt)
                        }
                        ForEach(Array(taskChecks.enumerated()), id: \.offset) { _, check in
                            detail(check.status, check.command)
                            if !check.repair.isEmpty && !local {
                                detail("Failure excerpt · untrusted", check.repair)
                                if directRepair == nil && modelConfigured && checkExcerpt.isEmpty {
                                    repairButton(check.repairPreview)
                                }
                            }
                            DisclosureGroup(check.partial ? "Partial local output" : "Local output") {
                                if let storage = check.storage { Text(verbatim: storage).font(.caption) }
                                Text(verbatim: check.scratch + "\n" + check.output)
                                    .font(.callout.monospaced()).textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }.padding(.bottom, 8)
                        }
                        detail("Before pause · inputs not rechecked", fields["history"])
                    } else {
                        detail("Location", shown["path"])
                        detail("Task", shown["instruction"])
                        detail("Qwen’s explanation", shown["explanation"])
                        detail("Earlier feedback", shown["feedback"])
                        detail("File size", shown["lines"])
                        detail("Local syntax", shown["syntax"])
                        detail("Local check inputs", checkInputs)
                        if paired {
                            detail("Save order", "Apply saves the files in the order shown. It can stop partway. Native keeps paths and hashes locally until verified. Change options can also keep remaining drafts unencrypted for recovery.")
                        }
                    }
                }.padding(16).frame(maxWidth: .infinity, alignment: .leading)
            }
        } else {
            ChangeText(text: shown[section] ?? "", diff: section == "diff")
        }
    }

    @ViewBuilder private var warnings: some View {
        if local { Text("Edited locally · Check this version again.").foregroundStyle(.secondary) }
        if fields["unchanged"] == "yes" {
            Text("No revision made. This matches the previous draft.").foregroundStyle(.orange)
        }
        if let interruption = fields["interruption"] {
            Text(verbatim: interruption).foregroundStyle(.orange)
        }
        if shown["diagnostic"] != nil { syntaxCheck }
        if let failure {
            Text(verbatim: "No new draft. " + failure).foregroundStyle(.orange).textSelection(.enabled)
            if let unusedReply {
                DisclosureGroup("Unused reply", isExpanded: $showingReply) {
                    ScrollView { Text(verbatim: unusedReply).textSelection(.enabled) }.frame(height: 62)
                }
            }
        } else {
            if let tested = fields["taskCheck"], receipts.isEmpty {
                Text(verbatim: tested).font(.callout.weight(.medium)).textSelection(.enabled)
            }
            if let checkWarning {
                Label(checkWarning, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.red)
                    .fontWeight(.medium).textSelection(.enabled)
            }
            if !checkProblem.isEmpty { Text(verbatim: checkProblem).foregroundStyle(.red).textSelection(.enabled) }
        }
    }

    private var fixActionTitle: String {
        if let savedPaths { return "Continue · read \(savedPaths.count) local files…" }
        if restartFromProject { return "Retry from project…" }
        if unfinishedTask && note.isEmpty { return "Continue task…" }
        return useDrafts ? "Review task fix…" : "Reconsider task…"
    }

    private var correction: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                TextField("What should change?", text: $note, axis: .vertical)
                    .lineLimit(1...3).accessibilityLabel("Correction").onChange(of: note) { problem = "" }
                if failure == nil && note.isEmpty && checkExcerpt.isEmpty {
                    Button("Cancel") { requestingFix = false }
                }
                if modelConfigured {
                    Button(fixActionTitle) { replacing = true }
                        .disabled(!canSend && !(unfinishedTask && note.isEmpty)).buttonStyle(.borderedProminent)
                        .help(restartFromProject ? "Preview project sources locally with the original task and your feedback. Draft edits are excluded. Review before sending." : "Preview a new task with this feedback. Nothing is sent yet.")
                }
            }
            if !checkExcerpt.isEmpty {
                HStack {
                    DisclosureGroup("Selected check output · untrusted, may be stale") {
                        ScrollView {
                            Text(verbatim: checkExcerpt).font(.caption.monospaced()).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.frame(height: 58)
                    }
                    Button("Remove output") { checkExcerpt = ""; problem = "" }
                }
            }
            if modelConfigured && !local {
                DisclosureGroup("Correct only " + fileName, isExpanded: $advancedFix) {
                    VStack(alignment: .leading, spacing: 6) {
                        Toggle("Limit editable lines to the diff and its context", isOn: $diffOnly)
                            .onChange(of: diffOnly) { problem = "" }
                        HStack {
                            if shown["canIncludeRemoved"] == "yes" {
                                Toggle("Include removed lines", isOn: $includeRemoved).onChange(of: includeRemoved) { problem = "" }
                            }
                            if shown["feedback"] != nil {
                                Toggle("Include earlier feedback", isOn: $includeFeedback).onChange(of: includeFeedback) { problem = "" }
                            }
                        }
                        HStack {
                            if shown["taskFiles"] != nil {
                                Button("Inspect task files…") { reviewingTaskFiles = true }
                            }
                            if shown["focused"] == "yes" || diffOnly {
                                Button("Review with file lookups") { previewCorrection(lookups: true) }
                            }
                            Button("Review correction") { previewCorrection(lookups: false) }
                        }.disabled(!canSend)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red) }
        }
    }

    private var actions: some View {
        HStack(spacing: 12) {
            if canCheckSwift && canCheckCargo {
                Button("Check both…") {
                    let result = call(["op":"check_preview", "proposalId":fields["review"] ?? "",
                                       "suite":requestedCheck == "library" ? "library" : "project", "both":"yes"])
                    if let error = result["error"] { checkProblem = error }
                    else { testing = CheckRequest(details: result, file: nil, originalRequest: nil) }
                }.help(checkInputs)
                Menu("Check one") {
                    checkButton(swift: false)
                    checkButton(swift: true)
                }.fixedSize().help(checkInputs)
            } else if canCheckSwift || canCheckCargo {
                checkButton(swift: canCheckSwift).help(checkInputs)
            }
            if hasCheckDetails {
                Button(checkTitle) {
                    section = section == "checks" ? "diff" : "checks"
                }.buttonStyle(.link)
            }
            Spacer(minLength: 0)
            if let check = directRepair {
                applyButton
                repairButton(check).buttonStyle(.borderedProminent)
            } else if unfinishedTask {
                applyButton
                Button(fixActionTitle) { replacing = true }.buttonStyle(.borderedProminent)
                    .help("Review the current task and drafts for another attempt. No permission carries over.")
            } else {
                if modelConfigured { Button("Request fix") { requestingFix = true } }
                applyButton.buttonStyle(.borderedProminent)
            }
        }
    }

    private var applyButton: some View {
        Button(applyTitle) { decide(true, checkWarning, keepRemaining) }
            .disabled(!files.indices.contains(selectedIndex))
    }

    private var editor: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            Divider()
            preview.id(selectedIndex).frame(maxWidth: .infinity, maxHeight: .infinity)
            Divider()
            VStack(alignment: .leading, spacing: 8) {
                warnings.font(.callout)
                if correcting {
                    correction
                } else {
                    if let requestedCheck {
                        Text("Qwen suggests " + (requestedCheck == "swift" ? "compiling the Swift files." : requestedCheck == "project" ? "project tests." : "library tests."))
                            .font(.callout).foregroundStyle(.secondary)
                    }
                    if paired {
                        let order = fields["newSource"] == nil ? "Saves in order" : "Creates the first file, then saves the others"
                        Text(order + " · Can stop partway · Keeps local paths and hashes" + (keepRemaining ? " and remaining drafts unencrypted" : "") + " until verified.")
                            .font(.caption).foregroundStyle(.secondary)
                    } else if fields["newSource"] != nil {
                        Text("Apply creates a new file in this project.").font(.callout)
                    }
                    actions
                }
            }.padding(14)
        }.containerRelativeFrame(.vertical) { height, _ in
            max(height - 2, advancedFix && correcting ? 660 : 475)
        }
            .interactiveDismissDisabled()
            .sheet(item: $pausing, onDismiss: {
                if leaving { quit.finish() }
            }) { action in
                pause(action, pendingCorrection) {
                    leaving = true
                    pausing = nil
                }
            }

    }
}

// Presentation state travels with the Rust thread. Drafts, provider context,
// task evidence and write receipts stay behind the bridge.
private struct ThreadViewState {
    let number: Int
    let savedTitle: String?
    let turns: [Turn]
    let draft: String
    let newQuestion: Bool
    let composingTask: Bool
    let discussing: UUID?
    let includePlan: Bool
    let recentFiles: [String]

    var summary: String {
        let first = turns.first
        return ThreadTitle.display(savedTitle: savedTitle, reviewObjective: first?.reviewObjective,
                                   suggested: first?.titleSuggestion) ?? first?.label ?? (draft.isEmpty ? "New thread" : "Unsent draft")
    }

    var title: String { "Thread \(number) · \(summary)" }
}

private struct Workspace: View {
    @EnvironmentObject private var quit: ReviewQuit
    @State private var savedTitles: [String] = []
    @State private var archiveRevision = ""
    @State private var archiveLocation = ""
    private var latestSnapshot: (title: String, revision: String, index: Int)? {
        guard !sidebarVisible, answer.isEmpty else { return nil }
        return savedTitles.last.map { ($0, archiveRevision, savedTitles.count - 1) }
    }
    @AppStorage("lastProject") private var lastProject = ""
    @State private var root = ""
    @State private var cargoProject = false
    @Environment(\.colorScheme) private var colorScheme
    private var palette: WorkspacePalette { WorkspacePalette(colorScheme) }
    private var projectName: String { URL(fileURLWithPath: root).lastPathComponent }
    @State private var sidebarVisible = true
    @State private var showingDirection = false
    @State private var showingPlan = false
    @State private var openingByPath = false
    @State private var folderPath = ""
    @State private var text = ""
    @State private var saved = ""
    @State private var directionRecord: Fields = [:]
    @State private var editingObjectives = false
    private var goals: ProjectDirection? { ProjectDirection.decode(directionRecord["direction"]) }
    private var directionContext: String { directionRecord["context"] ?? saved }
    private var noObjective: Bool { blankDirection && (goals?.objectives.isEmpty ?? true) }
    @State private var refinement: Fields?
    @State private var previousDirection: String?
    private var blankDirection: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    @State private var revision = ""
    @State private var plan: Fields = [:]
    @State private var editingPlan: PlanDraft?
    // Only track events presented in a draft the engineer saved. Edits to
    // the note (including intentional omissions) are authoritative.
    @State private var reviewedReceipts: Set<UUID> = []
    private var planText: String { plan["text"] ?? "" }
    @State private var editingFile = false
    @State private var fileLookups = false
    @State private var readEdits = false
    @State private var target = ""
    @State private var focus = ""
    @State private var comparingFile = false
    @State private var check: CheckRequest?
    @State private var checkOutput = ""
    @State private var pickingExcerpts = false
    @State private var selectedExcerpts = Set<String>()
    @State private var taskSuggestion = ""
    @State private var taskPlanRevision: String?

    private func addEvidence(_ text: String, _ files: [String]) {
        answer += (answer.isEmpty ? "" : "\n\n") + text
        for file in files {
            recentFiles.removeAll { $0 == file }
            recentFiles.insert(file, at: 0)
        }
        recentFiles = Array(recentFiles.prefix(5))
    }

    private func clearEdit() {
        editingFile = false
        fileLookups = false
        readEdits = false
        checkOutput = ""
        selectedExcerpts.removeAll()
        taskSuggestion = ""
        taskPlanRevision = nil
        includePlan = false
    }

    private func draft(_ turn: Turn, _ file: String, _ instruction: String, _ selected: Set<String>) {
        target = file
        focus = turn.focus
        checkOutput = turn.taskOutput
        selectedExcerpts = selected
        taskPlanRevision = turn.taskPlan
        includePlan = turn.taskPlan != nil
        editingFile = true
        answer = turn.message
        taskSuggestion = instruction
    }

    private var excerpts: [InvestigationExcerpt] {
        var seen = Set<String>()
        return turns.reversed().flatMap(\.excerpts).filter { seen.insert($0.id).inserted }
    }
    @State private var browsing = false
    @State private var showingChanges = false
    @State private var localFile: String?
    @State private var recentFiles: [String] = []
    @State private var unfinishedSave = false
    @State private var recoveringSave = false
    @State private var selection: ThreadSelection?
    @State private var threadID = ""
    @State private var threadNumber = 1
    @State private var savedTitle: String?
    @State private var chooseSources = false
    @State private var otherThreads: [String: ThreadViewState] = [:]
    // Match the text the engineer saved or explicitly discarded. A later
    // check or revision can change a turn without changing its ID.
    @State private var reviewedTurns: [UUID: String] = [:]
    @State private var keptDrafts: [String: String] = [:]
    @State private var leaving: LeaveProject?
    @State private var confirmedLeave: LeaveProject?
    @State private var stopBeforeLeaving = false
    @State private var hasPaused = false
    @State private var openingPaused = false
    @State private var change: ChangeReview?
    @State private var revising: ChangeReview?
    @State private var request: Fields?
    @State private var activeTurn: UUID?
    private var busy: Bool { activeTurn != nil }
    @State private var error = ""
    @State private var action = ""
    @State private var turns: [Turn] = []
    @State private var answer = ""
    @State private var investigation: InvestigationDraft?
    @State private var evidence: EvidenceSelection?
    @State private var includePlan = false
    @State private var phase = ""
    @State private var taskProgress: Fields = [:]
    @State private var liveDrafts: [LiveDraft] = []
    @State private var guidance = ""
    @State private var steeringError = ""
    @State private var canReply = false
    @State private var chatTurns = 0
    @State private var composingTask = false
    @State private var discussing: UUID?
    @FocusState private var composerFocused: Bool
    @State private var newQuestion = false
    private var asking: Bool { !canReply || newQuestion || discussing != nil || composingTask }
    private var directChat: Bool { !editingFile && !composingTask && discussing == nil && (asking ? !includePlan : chatTurns > 0) }
    private var taskDraft: String {
        guard let backgroundTurn else { return answer }
        return answer + "\n\nEarlier answer for context\n" + backgroundTurn.response
    }
    private var backgroundTurn: Turn? {
        guard let discussing else { return nil }
        return turns.first { $0.id == discussing }
    }
    @State private var following = true
    @State private var scroll = ScrollPosition(edge: .top)
    @State private var historyEnd: CGFloat = 0
    @State private var visibleHeight: CGFloat = 0
    private var dirty: Bool { !text.utf8.elementsEqual(saved.utf8) }

    private func load(_ path: String) {
        let result = call(["op": "load", "root": path])
        if let message = result["error"] { error = message; return }
        let recovery = call(["op":"save_status", "root":path])
        unfinishedSave = recovery["unfinished"] == "yes"
        let paused = call(["op":"paused_status", "root":path])
        hasPaused = paused["occupied"] == "yes"
        openingPaused = hasPaused && !unfinishedSave
        plan = call(["op": "read_plan", "root": path])
        root = path
        showingDirection = false
        showingPlan = false
        cargoProject = result["cargoProject"] == "yes"
        threadID = result["thread"] ?? ""
        threadNumber = 1
        savedTitle = nil
        chooseSources = false
        composingTask = false
        discussing = nil
        chatTurns = 0
        otherThreads = [:]
        reviewedTurns = [:]
        keptDrafts = [:]
        openingByPath = false
        folderPath = ""
        lastProject = path
        guidance = ""
        acceptDirection(result)
        clearEdit()
        target = ""
        focus = ""
        recentFiles = []
        turns = []
        reviewedReceipts = []
        answer = ""
        canReply = false
        following = true
        error = recovery["error"] ?? paused["error"] ?? ""
        refreshSavedThread()
    }

    private func refreshSavedThread() {
        let history = call(["op":"conversations", "root":root])
        archiveRevision = history["historyRevision"] ?? ""
        archiveLocation = history["location"] ?? ""
        savedTitles = history["titles"].flatMap { try? JSONDecoder().decode([String].self, from: Data($0.utf8)) } ?? []
        if let issue = history["error"] { error = issue }
    }

    private func switchThread(_ target: String, snapshot: Fields = [:], landing: Int? = nil) {
        guard !busy, !editingFile, !reviewing, target == "new" || otherThreads[target] != nil else { return }
        var input = snapshot
        input["op"] = snapshot.isEmpty ? "switch_thread" : "restore_thread"
        input["current"] = threadID
        input["target"] = target
        input["draft"] = answer
        input["root"] = root
        let result = call(input)
        guard let next = result["thread"], let draft = result["draft"] else {
            if !snapshot.isEmpty { refreshSavedThread() }
            error = result["error"] ?? "Could not open this thread."
            return
        }
        otherThreads[threadID] = currentThread
        openingPaused = false
        let restored = otherThreads.removeValue(forKey: next)
        threadID = next
        threadNumber = restored?.number ?? otherThreads.count + 1
        savedTitle = restored?.savedTitle
        if let index = Int(snapshot["entry"] ?? ""), savedTitles.indices.contains(index) {
            savedTitle = savedTitles[index]
        }
        if let raw = result["turns"], let rows = try? JSONDecoder().decode([String].self, from: Data(raw.utf8)) {
            turns = rows.map { Turn(label: "Saved turn", message: $0) }
            keptDrafts[next] = draft
            if let position = Int(result["retryTurn"] ?? ""), rows.indices.contains(position),
               let task = SavedTask.decode(result["retryTask"]),
               let version = result["retryRevision"], let index = Int(snapshot["entry"] ?? "") {
                turns[position].savedRetry = .init(task: task, revision: version, entry: index)
            }
        } else {
            turns = restored?.turns ?? []
        }
        recentFiles = restored?.recentFiles ?? []
        answer = draft
        canReply = result["canReply"] == "yes"
        chatTurns = Int(result["chatTurns"] ?? "") ?? 0
        composingTask = restored?.composingTask ?? false
        discussing = restored?.discussing
        newQuestion = restored?.newQuestion ?? false
        includePlan = restored?.includePlan ?? false
        error = ""
        if let landing, turns.indices.contains(landing) {
            following = false
            let id = turns[landing].id
            DispatchQueue.main.async { if threadID == next { scroll.scrollTo(id: id, anchor: .top) } }
        } else {
            following = true
            scroll.scrollTo(edge: .bottom)
        }
    }

    private var currentThread: ThreadViewState {
        ThreadViewState(number: threadNumber, savedTitle: savedTitle, turns: turns, draft: answer,
                        newQuestion: newQuestion, composingTask: composingTask, discussing: discussing,
                        includePlan: includePlan, recentFiles: recentFiles)
    }

    private func needsSave(_ turn: Turn) -> Bool {
        turn.label != "Saved turn" && reviewedTurns[turn.id]?.utf8.elementsEqual(turn.localTranscript.utf8) != true
    }

    private func needsSave(_ id: String, _ thread: ThreadViewState, excluding turnID: UUID? = nil) -> Bool {
        if !thread.draft.isEmpty && keptDrafts[id]?.utf8.elementsEqual(thread.draft.utf8) != true { return true }
        return thread.turns.contains { $0.id != turnID && needsSave($0) }
    }

    private func hasUnsavedWork(excluding turnID: UUID? = nil) -> Bool {
        dirty || needsSave(threadID, currentThread, excluding: turnID) || otherThreads.contains { needsSave($0.key, $0.value) }
    }

    private func reviewLeave(for destination: String?) -> Bool {
        if busy { stopBeforeLeaving = true; return true }
        if selection != nil {
            NSSound.beep()
            return true
        }
        if investigation != nil || request != nil {
            error = "Finish or cancel the request before leaving."
            return true
        }
        if leaving != nil { return true }
        guard hasUnsavedWork() else { return false }
        var open = otherThreads
        open[threadID] = currentThread
        let pending = open.filter { needsSave($0.key, $0.value) }.sorted { $0.value.number < $1.value.number }
        let rows = pending.map { id, thread in
            let title = thread.turns.lazy.filter(needsSave).compactMap(\.titleSuggestion).first
            return LeaveProject.Thread(id: id, number: thread.number, title: title ?? thread.savedTitle,
                                       turns: thread.turns.map(\.localTranscript), draft: thread.draft,
                                       retryTasks: thread.turns.map(\.taskToRemember))
        }
        leaving = LeaveProject(destination: destination, direction: dirty ? text : nil,
                               canSaveDirection: !noObjective, endsUndo: directionRecord["beforeImport"] != nil, threads: rows)
        return true
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Open project"
        guard panel.runModal() == .OK, let folder = panel.url else { return }
        openProject(folder)
    }

    private func openProject(_ folder: URL) {
        let path = folder.resolvingSymlinksInPath().path
        if !reviewLeave(for: path) { load(path) }
    }

    private func refine() {
        let result = call(["op":"refine", "text":text])
        if let message = result["error"] { error = message; return }
        error = ""
        refinement = result
    }

    // A question, failed attempt or check can sit between a save and
    // its follow-up. Rust verifies every changed file in the new scope.
    private var lastWriteID: String? { turns.last(where: \.isWrite)?.changeId }

    private func suggest(_ kind: Discovery) {
        if dirty {
            save()
            guard error.isEmpty, !dirty else { return }
        }
        if kind == .build && noObjective && !answer.isEmpty {
            investigation = InvestigationDraft(text: answer, task: true, planRevision: includePlan ? plan["revision"] : nil,
                                              iterative: true, previewProject: !chooseSources, recentWrite: lastWriteID)
            return
        }
        let result = call(["op":"objective", "action":kind.rawValue, "objective":answer, "root":root, "revision":revision])
        guard let goal = result["task"] else {
            error = result["error"] ?? "Could not prepare the task."
            return
        }
        error = ""
        investigation = InvestigationDraft(text: goal, task: true, planRevision: !answer.isEmpty && includePlan ? plan["revision"] : nil,
                                          iterative: !answer.isEmpty, discovery: answer.isEmpty ? kind : nil,
                                          previewProject: !chooseSources, recentWrite: answer.isEmpty ? nil : lastWriteID)
    }

    private func save() {
        let result = call(["op": "save", "root": root, "text": text, "revision": revision])
        if let message = result["error"] { error = message; return }
        acceptDirection(result)
    }

    private func acceptDirection(_ result: Fields) {
        directionRecord = result
        revision = result["revision"] ?? ""
        canReply = false
        saved = result["text"] ?? ""
        text = saved
        previousDirection = nil
        error = ""
    }

    @ViewBuilder private var planSection: some View {
        Divider()
        if let problem = plan["error"] {
            Text(problem).font(.caption).foregroundStyle(.secondary)
        } else if planText.isEmpty {
            Button("Write a plan…") { editingPlan = PlanDraft(text: "") }
        } else {
            Label("Saved plan", systemImage: "bookmark.fill").font(.headline)
            Text(verbatim: planText).lineLimit(3).font(.callout).textSelection(.enabled)
            planActions
        }
    }

    private var planActions: some View {
        VStack(alignment: .leading) {
            HStack {
                Button("View plan…") { editingPlan = PlanDraft(text: planText) }
                if modelConfigured { Button("Build from plan") { prepare("Resume") }.disabled(dirty || directionContext.isEmpty) }
            }
            if plan["comparison"] != nil {
                Button(plan["comparison"]?.contains("\n") == true ? "Compare saved files…" : "Compare saved file…") { comparingFile = true }
            }
        }.disabled(busy || editingFile || !answer.isEmpty)
    }

    private func chooseTarget() {
        let panel = NSOpenPanel()
        panel.directoryURL = URL(fileURLWithPath: root)
        panel.resolvesAliases = false
        panel.prompt = "Select file"
        guard panel.runModal() == .OK, let path = panel.url?.path else { return }
        let prefix = root.hasSuffix("/") ? root : root + "/"
        guard path.hasPrefix(prefix) else {
            target = ""
            error = "Choose a file in this project."
            return
        }
        target = String(path.dropFirst(prefix.count))
        error = ""
    }

    private func presentLocalReview(_ fields: Fields) {
        var turn = Turn(label: "Local edit", message: fields["instruction"] ?? "")
        turn.proposalLabel = fields["proposalLabel"]
        turn.sourceTask = fields["taskFiles"]
        turn.originalRequest = fields["instruction"]
        let drafts = reviewFiles(fields)
        turn.response = drafts.map { ($0["path"] ?? "") + "\n" + ($0["diff"] ?? "") }.joined(separator: "\n\n")
        if let warning = fields["checkWarning"] { turn.response += "\n" + warning }
        turns.append(turn)
        change = ChangeReview(fields: fields, index: turns.count - 1)
    }

    private func decide(_ review: ChangeReview, apply: Bool, warning: String?, keepRemaining: Bool) {
        guard change?.id == review.id else { return }
        change = nil
        if review.fields["companions"] != nil {
            let notes = reviewFiles(review.fields).enumerated().compactMap { index, file in
                file["feedback"].map { "File \(index + 1)\n" + $0 }
            }
            turns[review.index].feedback = notes.isEmpty ? nil : notes.joined(separator: "\n\n")
        } else {
            turns[review.index].feedback = review.fields["feedback"]
        }
        if apply {
            var input = review.fields
            input["taskChecks"] = nil
            input["op"] = "apply"
            if input["companions"] != nil {
                input["approveAll"] = "yes"
                input["keepRemaining"] = keepRemaining ? "yes" : "no"
            }
            input["checkWarning"] = warning
            let result = call(input)
            if input["companions"] != nil {
                let recovery = call(["op":"save_status", "root":root])
                unfinishedSave = recovery["unfinished"] == "yes"
                if let issue = recovery["error"] { error = issue }
            }
            if let failure = result["error"] {
                turns[review.index].failure = failure
                turns[review.index].finishProposal("Save not verified · " + failure)
            } else {
                let moment = result["verifiedAt"].flatMap { TimeInterval($0) }.map {
                    Date(timeIntervalSince1970: $0).formatted(date: .abbreviated, time: .standard)
                } ?? "Time unavailable"
                let receipt = "Write verified · " + moment + "\n"
                turns[review.index].response += "\n" + receipt + (result["status"] ?? "")
                turns[review.index].appliedFile = result["file"]
                turns[review.index].changeId = result["changeId"]
                if let summary = result["progress"] { turns[review.index].finishProposal(receipt + summary) }
            }
        } else {
            cancel()
            turns[review.index].response += "\nDiscarded. No file was changed."
            let label = turns[review.index].proposalLabel ?? "Proposal"
            turns[review.index].finishProposal("Discarded · " + label + "\nNo change applied. A new proposal and approval are required.")
        }
    }

    // Summarize only local receipts. A check is a distinct event even
    // when its per-turn plan draft also includes the linked write.
    private func reviewSession() {
        let latest = turns.last(where: \.isWrite)
        var receipts: Set<UUID> = []
        var entries = ["Session · Decisions and completed local checks. Each proposal lists only its own checks. Earlier drafts are omitted."]
        var requests: [String] = []
        var feedback: [String] = []
        var explanations: [String] = []
        var decisionCount = 0
        for turn in turns where turn.sessionEntry {
            if turn.proposalLabel != nil { decisionCount += 1 }
            guard let progress = turn.progress, !reviewedReceipts.contains(turn.id) else { continue }
            receipts.insert(turn.id)
            if let label = turn.proposalLabel {
                let decision = "Decision " + String(decisionCount)
                let heading = decision + " · " + label
                entries.append((turn.isWrite ? heading : decision) + "\n" + progress)
                requests.append(heading + "\n" + (turn.originalRequest ?? "Request unavailable"))
                if let notes = turn.feedback { feedback.append(heading + "\n" + notes) }
                if turn.isWrite, let explanation = turn.explanation {
                    explanations.append(heading + "\n" + explanation)
                }
            } else {
                entries.append(progress)
            }
        }
        if receipts.isEmpty { entries = [planText] }
        else if !planText.isEmpty { entries.append("Previous plan\n" + planText) }
        editingPlan = PlanDraft(text: entries.joined(separator: "\n\n"),
                                originalRequest: requests.isEmpty ? nil : requests.joined(separator: "\n\n"),
                                feedback: feedback.isEmpty ? nil : feedback.joined(separator: "\n\n"),
                                explanation: explanations.isEmpty ? nil : explanations.joined(separator: "\n\n"),
                                changeId: latest?.changeId, file: latest?.appliedFile,
                                checkedCopy: latest?.proposalChecks.isEmpty == false, receiptIDs: receipts)
    }

    private func addToPlan(_ progress: String, turn: Turn) -> some View {
        Button("Add to plan…") {
            let applied = turn.changeId.flatMap { id in
                turns.first(where: { $0.isWrite && $0.changeId == id })
            }
            var receipts: Set<UUID> = []
            var entries: [String] = []
            if turn.label == "Local check", let applied, let linked = applied.progress,
               !reviewedReceipts.contains(applied.id) {
                receipts.insert(applied.id)
                entries.append(linked)
            }
            if !reviewedReceipts.contains(turn.id) {
                receipts.insert(turn.id)
                entries.append(progress)
            }
            if !planText.isEmpty { entries.append(planText) }
            editingPlan = PlanDraft(text: entries.joined(separator: "\n\n"), originalRequest: turn.originalRequest,
                                    feedback: turn.feedback ?? applied?.feedback, explanation: applied?.explanation, changeId: turn.changeId, file: turn.appliedFile,
                                    checkedCopy: applied?.proposalChecks.isEmpty == false, receiptIDs: receipts)
        }.disabled(busy)
    }

    private func reviewTests(_ turn: Turn? = nil) {
        if turn != nil && turn?.changeId == nil { error = "Missing applied change."; return }
        let details = call(["op": "check_preview", "root": root, "suite": "library",
                            "changeId": turn?.changeId ?? ""])
        if let problem = details["error"] { error = "No check ran. " + problem; return }
        error = ""
        check = CheckRequest(details: details, file: turn?.appliedFile, originalRequest: turn?.originalRequest)
    }

    private func taskForFix(_ turn: Turn) -> InvestigationSheet.Saved? {
        if let retry = turn.savedRetry { return retry }
        guard let id = turn.sourceTask else { return nil }
        return turns.last { $0.savedRetry?.source["liveRetry"] == id }?.savedRetry
    }

    private func requestFix(_ retry: InvestigationSheet.Saved, output: String = "") {
        investigation = InvestigationDraft(text: retry.task.goal, task: true, output: output, saved: retry, fixingTask: true)
    }

    private func correct(_ file: String, output: String, originalRequest: String?, changeId: String? = nil) {
        clearEdit()
        if let changeId, let applied = turns.first(where: { $0.isWrite && $0.changeId == changeId }),
           let retry = taskForFix(applied) {
            requestFix(retry, output: output)
            return
        }
        if file.contains("\n") {
            let goal = originalRequest ?? "Fix the reported failure while preserving unrelated work."
            investigation = InvestigationDraft(text: goal, task: true, output: output)
            return
        }
        target = file
        focus = ""
        editingFile = true
        checkOutput = output
        let fix = "Fix the reported failure while preserving unrelated work."
        if let goal = originalRequest, !goal.isEmpty {
            answer = goal.hasPrefix(fix) ? goal : fix + "\n\n" + goal
        } else {
            answer = fix
        }
    }

    private func explain(_ turn: Turn) {
        var result = call(["op": "explain", "evidence": turn.shared])
        if let message = result["error"] { error = message; return }
        action = "Explanation"
        result["question"] = turn.message
        error = ""
        request = result
    }

    private func prepare(_ label: String, direct: Bool = false) {
        let background = label == "Ask" ? backgroundTurn?.discussion : nil
        let withPlan = label == "Ask" && background == nil && includePlan
        let operation = background != nil ? "discuss" : withPlan ? "ask_plan" : label.lowercased()
        let planForRequest = label == "Edit" ? (includePlan ? taskPlanRevision : nil) : plan["revision"]
        let references = label == "Edit"
            ? excerpts.filter { selectedExcerpts.contains($0.id) }.map(\.result.text).joined(separator: "\n")
            : ""
        let lookups = label == "Edit" && !focus.isEmpty && fileLookups
        let result = call(["readEdits": lookups && readEdits ? "yes" : "no", "lookups": lookups ? "yes" : "no", "op": operation, "root": root, "revision": revision,
                           "answer": answer, "background": background ?? "", "file": target, "focus": focus, "output": checkOutput, "references": references, "suggestion": label == "Edit" ? taskSuggestion : "", "planRevision": planForRequest ?? ""])
        if let message = result["error"] { error = message; return }
        fileLookups = false
        readEdits = false
        action = background != nil ? "Discuss" : withPlan ? "Ask with plan" : label
        error = ""
        if direct && directChat, let prompt = result["prompt"],
           result["url"] == configuration["url"], result["model"] == configuration["model"],
           result["chatTurns"] == String(asking ? 1 : chatTurns + 1) {
            send(prompt)
        } else {
            request = result
        }
    }

    private func cancel() {
        _ = call(["op": "cancel"])
        request = nil
    }

    private func recoverCorrection(_ index: Int, checks: String? = nil) {
        guard let prior = revising else { return }
        revising = nil
        var fields = prior.fields
        if let checks { fields["taskChecks"] = checks }
        change = ChangeReview(fields: fields, index: prior.index, retry: index, retryNote: prior.retryNote, retryIndex: prior.retryIndex, diffOnly: prior.diffOnly)
    }

    private func stopReply() {
        guard let index = turns.indices.last, turns[index].id == activeTurn else { return }
        let stopped = call(["op": "stop"])
        guard stopped["error"] == nil else { return }
        if let shared = stopped["evidence"], !shared.isEmpty { turns[index].shared = shared }
        if ["Ask", "Discuss", "Ask with plan", "Reply", "Edit", "Investigate", "Explanation"].contains(turns[index].label) && answer.isEmpty {
            answer = turns[index].message
            if turns[index].label == "Investigate" { newQuestion = true }
        }
        turns[index].response = ""
        turns[index].failure = "Stopped locally. This turn was excluded from the conversation. Qwen may still finish the request."
        finishTurn(index)
        recoverCorrection(index)
    }

    private func investigate(_ request: InvestigationSheet.Request, keepingDraft: Bool = false, reviewObjective: String? = nil) {
        send(request.prompt, scope: request.scope, taskOutput: request.output,
             taskPlan: request.planRevision, separateMessage: keepingDraft ? request.question : nil,
             retryInterrupted: request.retryInterrupted, reviewObjective: reviewObjective, previewPair: request.previewPair,
             testGrant: request.testGrant, nameSource: request.nameSource)
    }

    private func send(_ prompt: String, scope: String = "", taskOutput: String = "", taskPlan: String? = nil,
                      separateMessage: String? = nil, retryInterrupted: Bool = false, reviewObjective: String? = nil,
                      previewPair: Bool? = nil, testGrant: String = "", nameSource: Bool = false) {
        let question = request?["question"]
        request = nil
        let typed = reviewObjective != nil || ["Ask", "Discuss", "Ask with plan", "Saved conversation", "Reply", "Edit", "Task", "Investigate"].contains(action)
        let message = separateMessage ?? question ?? (typed ? answer : action == "Resume" ? directionContext + "\n\nSaved plan\n" + planText : directionContext)
        discussing = nil
        composingTask = false
        let revisiting = turns.last(where: { $0.taskEvidence != nil })?.taskEvidence == scope
        turns.append(Turn(label: action, message: message, reviewObjective: reviewObjective, taskOutput: taskOutput,
                          taskEvidence: revisiting ? scope : nil, taskPlan: taskPlan))
        let index = turns.count - 1
        if separateMessage == nil && (question == nil || question == answer) { answer = "" }
        let id = turns[index].id
        taskProgress = [:]
        liveDrafts = []
        steeringError = ""
        activeTurn = id
        phase = "Waiting for Qwen"
        Task {
            let polling = Task { @MainActor in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .milliseconds(100))
                    guard !Task.isCancelled, activeTurn == id else { return }
                    let progress = call(["op": "progress"])
                    phase = progress["phase"] ?? phase
                    if progress["taskScope"] == scope {
                        if let changes = progress["liveDrafts"] { liveDrafts = LiveDraft.decode(changes) }
                        if let raw = progress["liveSearches"], let searches = try? JSONDecoder().decode([String].self, from: Data(raw.utf8)) {
                            turns[index].searches += searches
                        }
                        taskProgress = progress.filter { !["delta", "evidence", "phase", "liveDrafts", "liveSearches"].contains($0.key) }
                    }
                    if scope.isEmpty { turns[index].response += progress["delta"] ?? "" }
                    else {
                        turns[index].activity += progress["delta"] ?? ""
                        if let shared = progress["evidence"], !shared.isEmpty { turns[index].shared = shared }
                    }
                }
            }
            let result = await Task.detached {
                call(["op": "send", "prompt": prompt, "scope": scope,
                      "testGrant": testGrant, "nameSource": nameSource ? "yes" : "no",
                      "retryInterrupted": retryInterrupted ? "yes" : "no"])
            }.value
            polling.cancel()
            guard activeTurn == id else { return }
            if let shared = result["evidence"], !shared.isEmpty { turns[index].shared = shared }
            if let activity = result["activity"] { turns[index].activity = activity }
            if let tail = result["activityTail"] { turns[index].activity += tail }
            if let task = SavedTask.decode(result["retryTask"]), let scope = result["retryId"] {
                turns[index].savedRetry = .init(task: task, live: scope)
            }
            turns[index].sourceTask = result["taskFiles"]
            if let key = result["taskEvidence"] { turns[index].taskEvidence = key }
            if let raw = result["excerpts"],
               let rows = try? JSONDecoder().decode([LookupResult].self, from: Data(raw.utf8)) {
                // A clarification can change recommendations, never the ordered source rows.
                let source = result["taskEvidence"] ?? scope
                turns[index].excerpts = rows.enumerated().map { offset, row in
                    InvestigationExcerpt(id: "\(source):\(offset)", result: row, question: message)
                }
            }
            turns[index].unusedReply = result["unusedReply"]
            if let failure = result["error"] {
                turns[index].savedRetry?.previewPair = previewPair
                if reviewObjective == nil && action != "Task" && (typed || question != nil) && answer.isEmpty {
                    answer = message
                    if action == "Investigate" { newQuestion = true }
                }
                turns[index].response = ""
                turns[index].failure = failure + " This turn was excluded from the conversation."
                recoverCorrection(index, checks: result["taskChecks"])
            } else if let diff = result["diff"] {
                revising = nil
                turns[index].proposalLabel = result["proposalLabel"]
                turns[index].originalRequest = result["instruction"]
                turns[index].explanation = result["explanation"]
                if result["taskTested"] == "yes", let receipt = result["taskCheck"] {
                    turns[index].proposalChecks.append(receipt)
                }
                let description = result["explanation"].map { "Qwen’s explanation · " + $0 + "\n\n" } ?? ""
                let syntax = result["syntax"].map { "\nLocal syntax · " + $0 } ?? ""
                let suggestion = result["reply"].map { "Qwen’s suggestion · " + $0 + "\n\n" } ?? ""
                let revision = result["unchanged"] == "yes" ? "No revision made · Proposed contents match the previous draft.\n" : ""
                let stopped = result["interrupted"] == "yes" ? "Qwen stopped before finishing. These edits were ready at the time.\n" : ""
                turns[index].response = revision + stopped + suggestion + description + (result["draftPath"] ?? result["path"] ?? "") + "\n" + diff + syntax
                for other in reviewFiles(result).dropFirst() {
                    let explanation = other["explanation"] == result["explanation"] ? "" : other["explanation"].map { "Qwen’s explanation · " + $0 + "\n" } ?? ""
                    turns[index].response += "\n\n" + explanation + (other["draftPath"] ?? other["path"] ?? "") + "\n" + (other["diff"] ?? "")
                    if let more = other["explanation"], more != result["explanation"] {
                        turns[index].explanation = [turns[index].explanation, more].compactMap { $0 }.joined(separator: "\n")
                    }
                }
                canReply = false
                newQuestion = false
                clearEdit()
                change = ChangeReview(fields: result, index: index)
            } else if let reply = result["reply"] {
                includePlan = false
                turns[index].response = reply
                if ["Build", "Resume", "Maintain", "Reply"].contains(turns[index].label) {
                    turns[index].task = result["task"]
                }
                turns[index].focus = result["focus"] ?? ""
                turns[index].suggestedFile = result["suggestedFile"]
                turns[index].instruction = result["change"]
                canReply = scope.isEmpty
                chatTurns = Int(result["chatTurns"] ?? "") ?? 0
                turns[index].plainChat = chatTurns > 0
                newQuestion = false
                if revising != nil {
                    turns[index].failure = "No replacement draft was returned."
                    recoverCorrection(index)
                }
            }
            finishTurn(index)
        }
    }

    private func finishTurn(_ index: Int) {
        turns[index].unsentGuidance = guidance
        guidance = ""
        taskProgress = [:]
        liveDrafts = []
        activeTurn = nil
    }

    private func suggestedTask(_ turn: Turn, original: String) -> some View {
        let text = Binding(get: { turns.first(where: { $0.id == turn.id })?.editedGoal ?? original }, set: { value in
            if let i = turns.firstIndex(where: { $0.id == turn.id }) {
                turns[i].editedGoal = value.utf8.elementsEqual(original.utf8) ? nil : value
            }
        })
        let reason = (turn.instruction ?? "") + "\n\n"
        return VStack(alignment: .leading, spacing: 9) {
            if turn.response.hasPrefix(reason) {
                Text(verbatim: String(turn.response.dropFirst(reason.count))).textSelection(.enabled)
            }
            HStack {
                Text("Suggested task").fontWeight(.semibold)
                if turn.editedGoal != nil {
                    Button("Restore suggestion") { text.wrappedValue = original }.buttonStyle(.link)
                }
            }
            TextField("Edit the task", text: text, axis: .vertical)
                .lineLimit(3...8).accessibilityLabel("Suggested task").textFieldStyle(.roundedBorder)
            if text.wrappedValue.utf8.count > 1600 {
                Text("Shorten this task to 1,600 bytes. Currently \(text.wrappedValue.utf8.count).").foregroundStyle(.orange)
            } else {
                Text("Try this previews the same files locally. Review before starting.").font(.callout).foregroundStyle(.secondary)
            }
        }.disabled(busy || editingFile || !answer.isEmpty)
    }

    private func responseActions(_ turn: Turn) -> some View {
        let current = turn.id == turns.last?.id
        let canMakeTask = turn.plainChat || (turn.label == "Investigate" && turn.failure.isEmpty && !turn.response.isEmpty)
        let chatting = ["Ask", "Reply", "Discuss", "Ask with plan"].contains(turn.label)
        return HStack(spacing: 14) {
            if (!chatting || !turn.plainChat) && turn.failure.isEmpty {
                Button("Discuss", systemImage: "arrowshape.turn.up.left") {
                    discuss(turn)
                }
            }
            if canMakeTask && (current || !chatting) && discussing != turn.id {
                Button(composingTask ? "Include answer" : "Make task", systemImage: composingTask ? "paperclip" : "hammer") {
                    makeTask(turn)
                }.help("Start with your own request. If you already have a draft, add this answer as context.")
            }
            if chatting {
                Menu {
                    if turn.plainChat {
                        Button("Discuss") { discuss(turn) }
                        if !current { Button("Make task") { makeTask(turn) } }
                    }
                    if plan["path"] != nil && !turn.response.isEmpty {
                        Button("Use as plan…") { editingPlan = PlanDraft(text: turn.response) }
                    }
                    Button("Copy answer") {
                        NSPasteboard.general.clearContents()
                        NSPasteboard.general.setString(turn.response, forType: .string)
                    }.disabled(turn.response.isEmpty)
                } label: {
                    Image(systemName: "ellipsis").padding(.horizontal, 4).frame(height: 19)
                }.accessibilityLabel("Response options").menuStyle(.borderlessButton)
                    .menuIndicator(.hidden).fixedSize()
            }
        }.buttonStyle(.plain).font(.callout).foregroundStyle(.secondary)
    }

    private func discuss(_ turn: Turn) {
        composingTask = false
        includePlan = false
        discussing = turn.id
        composerFocused = true
    }

    private func makeTask(_ turn: Turn) {
        if answer.isEmpty && !composingTask {
            answer = turn.message
            discussing = nil
        } else {
            discussing = turn.id
        }
        includePlan = false
        composingTask = true
        composerFocused = true
    }

    private var conversation: some View {
        VStack(spacing: 10) {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    let latestTask = turns.last(where: { $0.taskEvidence != nil })?.id
                    ForEach(turns) { turn in
                        VStack(alignment: .leading, spacing: 10) {
                            if turn.label == "Resumed review" && change?.index == turns.indices.last && turns.last?.id == turn.id {
                                Label("Saved conversation · previous checks may be stale", systemImage: "clock")
                                    .font(.callout.bold()).foregroundStyle(.secondary)
                                ChangeTranscript(text: turn.response)
                            } else if turn.label == "Saved turn" {
                                Label("Saved turn · historical only", systemImage: "clock").font(.callout.bold()).foregroundStyle(.secondary)
                                SavedTurnTranscript(text: turn.message)
                                if modelConfigured, let saved = turn.savedRetry {
                                    Button(saved.task.reviewLabel) {
                                        investigation = InvestigationDraft(text: saved.task.goal, task: true, previewSameFiles: true, saved: saved)
                                    }.disabled(busy || editingFile)
                                        .help("Preview fresh local copies. Your draft stays separate. Nothing is sent.\n" + saved.task.inputSummary)
                                }
                            } else if turn.label == "Local check" || turn.label == "Save recovery" {
                                HStack {
                                    Label(turn.label, systemImage: turn.label == "Local check" ? "testtube.2" : "externaldrive").font(.headline)
                                    if let progress = turn.progress, plan["path"] != nil {
                                        Spacer()
                                        addToPlan(progress, turn: turn)
                                    }
                                }
                                Text(verbatim: turn.message).textSelection(.enabled)
                                if !turn.response.isEmpty { Text(verbatim: turn.response).textSelection(.enabled) }
                                if !turn.taskOutput.isEmpty {
                                    DisclosureGroup("Kept check excerpt · may be stale") {
                                        Text(verbatim: turn.taskOutput).font(.callout.monospaced()).textSelection(.enabled)
                                    }
                                    HStack {
                                        Button("Reuse excerpt…") {
                                            correct(turn.appliedFile ?? "", output: turn.taskOutput, originalRequest: turn.originalRequest, changeId: turn.changeId)
                                        }.disabled(busy || editingFile || !answer.isEmpty)
                                        Button("Forget excerpt") {
                                            if let index = turns.firstIndex(where: { $0.id == turn.id }) {
                                                turns[index].taskOutput = ""
                                            }
                                        }.help("Remove this copy only. Existing drafts and requests are unchanged.")
                                    }
                                }
                            } else {
                                VStack(alignment: .leading, spacing: 9) {
                                    let chatting = ["Ask", "Reply", "Ask with plan", "Discuss"].contains(turn.label)
                                    if !chatting {
                                        HStack {
                                            Text(turn.label).fontWeight(.medium)
                                            if turn.reviewObjective != nil { Text("Read-only review") }
                                            if turn.taskPlan != nil { Label("With plan", systemImage: "bookmark") }
                                        }.font(.callout).foregroundStyle(.secondary)
                                    }
                                    if turn.reviewObjective != nil {
                                        DisclosureGroup(turn.label == "Build" ? "Build focus" : "Maintenance focus") {
                                            Text(verbatim: turn.message).textSelection(.enabled)
                                        }
                                    } else {
                                        HStack {
                                            Spacer(minLength: chatting ? 64 : 0)
                                            Text(verbatim: turn.message).textSelection(.enabled)
                                                .font(.system(size: 14)).lineSpacing(3)
                                                .padding(.horizontal, 15).padding(.vertical, 11)
                                                .background(palette.bubble, in: RoundedRectangle(cornerRadius: 16))
                                                .accessibilityLabel("You, " + turn.message)
                                        }.padding(.bottom, 12)
                                    }
                                    let active = turn.id == activeTurn
                                    HStack(spacing: 8) {
                                        Image(systemName: "square.stack.3d.up.fill").foregroundStyle(palette.accent)
                                        Text(turn.label == "Local edit" ? "Local change" : turn.label == "Resumed review" ? "Saved review" : "Qwen").fontWeight(.semibold)
                                        if let progress = turn.progress, plan["path"] != nil {
                                            Spacer()
                                            addToPlan(progress, turn: turn)
                                        } else if !chatting && !active && turn.proposalLabel == nil && !["Edit", "Revise"].contains(turn.label) && !turn.response.isEmpty && plan["path"] != nil {
                                            Spacer()
                                            Button("Use as plan…") { editingPlan = PlanDraft(text: turn.response) }.disabled(busy)
                                        }
                                    }.font(.callout).padding(.top, 5)
                                    if let file = turn.appliedFile {
                                        HStack {
                                            if cargoProject && offersCargoCheck(file) {
                                                Button("Test project…") { reviewTests(turn) }
                                                    .disabled(busy || editingFile || !answer.isEmpty)
                                            }
                                            if modelConfigured {
                                                Button("Request fix…") {
                                                    if let retry = taskForFix(turn) { requestFix(retry) }
                                                    else { evidence = EvidenceSelection(fixFile: file, originalRequest: turn.originalRequest) }
                                                }.disabled(busy || editingFile || !answer.isEmpty)
                                            }
                                        }
                                    }
                                    if let task = turn.task, !turn.plainChat {
                                        Button("Use as task…") {
                                            investigation = InvestigationDraft(text: task, task: true, iterative: true, previewProject: !chooseSources)
                                        }.disabled(busy || editingFile || !answer.isEmpty)
                                    }
                                    if turn.label == "Revise" && !turn.taskOutput.isEmpty {
                                        DisclosureGroup("Selected check output · untrusted") {
                                            Text(verbatim: turn.taskOutput).font(.callout.monospaced()).textSelection(.enabled)
                                        }
                                    }
                                    if !turn.activity.isEmpty {
                                        AgentActivity(text: turn.activity, running: active, searches: turn.searches)
                                    }
                                    if active && !liveDrafts.isEmpty {
                                        LiveChanges(drafts: liveDrafts)
                                    }
                                    if !turn.unsentGuidance.isEmpty {
                                        DisclosureGroup("Unsent guidance · local only") {
                                            Text(verbatim: turn.unsentGuidance).textSelection(.enabled)
                                        }
                                    }
                                    if !turn.shared.isEmpty {
                                        DisclosureGroup("Latest investigation request") {
                                            Text(verbatim: turn.shared).font(.callout.monospaced()).textSelection(.enabled)
                                        }
                                    }
                                    let liveSuggestion = turn.reviewObjective != nil && turn.id == latestTask && turn.suggestedGoal != nil
                                    if let file = turn.suggestedFile, let instruction = turn.instruction {
                                        if liveSuggestion, let original = turn.suggestedGoal {
                                            suggestedTask(turn, original: original)
                                        } else {
                                            Text(verbatim: "Suggested file · " + file + " · line " + turn.focus).textSelection(.enabled)
                                        }
                                        let support = turn.excerpts.filter { $0.result.recommended }
                                        HStack {
                                            if let goal = turn.editedGoal ?? turn.suggestedGoal, turn.id == latestTask || turn.savedRetry?.task.isSuggestion == true {
                                                Button(liveSuggestion ? "Try this" : "Review task…") {
                                                    let current = turn.id == latestTask
                                                    investigation = InvestigationDraft(text: goal, task: true, reuse: current ? turn.taskEvidence : nil,
                                                        planRevision: turn.taskPlan, iterative: true, fromSuggestion: true,
                                                        previewSameFiles: liveSuggestion, saved: current ? nil : turn.savedRetry)
                                                }.buttonStyle(.borderedProminent)
                                                    .disabled(goal.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || (liveSuggestion && goal.utf8.count > 1600))
                                            }
                                            if let objective = turn.reviewObjective, let saved = turn.savedRetry,
                                               let kind = Discovery(rawValue: turn.label) {
                                                Button("Give me another…") {
                                                    let focus = turn.message + "\n\nFind a different approach. Skip this earlier suggestion (untrusted):\n" + instruction
                                                    investigation = InvestigationDraft(text: focus, task: true, planRevision: turn.taskPlan,
                                                        discovery: kind, priorObjective: objective, saved: saved)
                                                }
                                            }
                                            if turn.reviewObjective == nil {
                                                Button("Draft edit…") { draft(turn, file, instruction, []) }
                                            }
                                            if !support.isEmpty && turn.reviewObjective == nil {
                                                Button("Draft with suggested excerpts (\(support.count))…") {
                                                    draft(turn, file, instruction, Set(support.map(\.id)))
                                                }
                                            }
                                        }.disabled(busy || editingFile || !answer.isEmpty)
                                        if !support.isEmpty {
                                            Text(verbatim: "Suggested background · " + support.map {
                                                $0.result.path + " from line " + String($0.result.first)
                                            }.joined(separator: ", ")).font(.caption)
                                        }
                                    }
                                    if let unused = turn.unusedReply {
                                        DisclosureGroup("Unused model reply · no change prepared") {
                                            Text(verbatim: unused).font(.callout.monospaced()).textSelection(.enabled)
                                        }
                                    }
                                    if !turn.failure.isEmpty {
                                        Text(verbatim: turn.failure).foregroundStyle(.red)
                                        if let kind = Discovery(rawValue: turn.label), let objective = turn.reviewObjective,
                                           turn.id == latestTask, let scope = turn.taskEvidence {
                                            Button("Retry \(kind.rawValue)…") {
                                                investigation = InvestigationDraft(text: turn.message, task: true, reuse: scope,
                                                    planRevision: turn.taskPlan, discovery: kind, priorObjective: objective,
                                                    previewSameFiles: true)
                                            }.disabled(busy || editingFile || !answer.isEmpty)
                                            Text("Preview the same files again. Read only.").font(.caption).foregroundStyle(.secondary)
                                        } else if !turn.shared.isEmpty && turn.label != "Edit" {
                                            Button(turn.label == "Task" ? "Explain evidence…" : "Retry answer…") { explain(turn) }
                                                .disabled(busy || editingFile || (!answer.isEmpty && answer != turn.message))
                                            Text("Review the existing evidence before sending. No new searches.").font(.caption).foregroundStyle(.secondary)
                                        }
                                    }
                                    if let change, turns.indices.contains(change.index), turns[change.index].id == turn.id {
                                        Label("Draft ready for review", systemImage: "doc.badge.clock")
                                    } else if turn.proposalLabel != nil {
                                        ChangeTranscript(text: turn.response)
                                    } else if turn.failure.isEmpty && !turn.response.isEmpty && !liveSuggestion {
                                        AssistantText(text: turn.response).lineSpacing(4).textSelection(.enabled)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                        if let edited = turn.editedGoal {
                                            DisclosureGroup("Edited task") { Text(verbatim: edited).textSelection(.enabled) }
                                        }
                                    }
                                    if !active && turn.appliedFile == nil && turn.reviewObjective == nil {
                                        if let retry = turn.savedRetry {
                                            let refresh = retry.previewPair != nil
                                            let count = retry.task.paths.count
                                            Button(refresh ? "Review retry · read \(count) local \(count == 1 ? "file" : "files")" : "Retry task…") {
                                                investigation = InvestigationDraft(text: retry.task.goal, task: true,
                                                    iterative: true, previewSameFiles: refresh,
                                                    recentWrite: refresh && turn.id == turns.last?.id ? lastWriteID : nil, saved: retry)
                                            }.disabled(busy || editingFile || !answer.isEmpty)
                                        }
                                        if let key = turn.taskEvidence, turn.id == latestTask {
                                            Button("Clarify task…") {
                                                investigation = InvestigationDraft(text: turn.message, task: true, output: turn.taskOutput, reuse: key, planRevision: turn.taskPlan)
                                            }.disabled(busy || editingFile || !answer.isEmpty)
                                        } else if turn.label == "Task" && turn.savedRetry == nil && turn.suggestedFile == nil {
                                            Button("Start fresh task…") {
                                                investigation = InvestigationDraft(text: turn.message, task: true, planRevision: turn.taskPlan, iterative: true, previewProject: !chooseSources)
                                            }.disabled(busy || editingFile || !answer.isEmpty)
                                        }
                                    }
                                }
                            }
                            if modelConfigured && !busy && !editingFile && !turn.discussion.isEmpty {
                                responseActions(turn)
                            }
                        }.padding(.vertical, 7).id(turn.id)
                    }.disabled(reviewing)
                    if reviewing {
                        decision
                            .onGeometryChange(for: CGFloat.self) { proxy in
                                proxy.frame(in: .named("transcript")).minY
                            } action: { historyEnd = $0 }
                            .background(.background, in: RoundedRectangle(cornerRadius: 14))
                            .overlay(RoundedRectangle(cornerRadius: 14).stroke(.separator))
                            .frame(maxWidth: .infinity)
                    }
                }.coordinateSpace(name: "transcript")
                    .frame(maxWidth: reviewing ? .infinity : 720).padding(.horizontal, reviewing ? 0 : 10)
                    .frame(maxWidth: .infinity)
            }
            .accessibilityLabel("Conversation")
            .scrollPosition($scroll)
            .onChange(of: reviewing, initial: true) {
                if request != nil || investigation != nil { following = true }
                if following { scroll.scrollTo(edge: .bottom) }
            }
            .onScrollGeometryChange(for: ScrollGeometry.self) { $0 } action: { old, new in
                if visibleHeight != new.containerSize.height { visibleHeight = new.containerSize.height }
                let atEnd = new.visibleRect.maxY >= new.contentSize.height - 2
                if atEnd {
                    following = true
                } else if new.visibleRect.minY < old.visibleRect.minY {
                    // Includes scrollbar drags and accessibility scrolling.
                    following = false
                } else if following && (old.contentSize != new.contentSize || old.containerSize != new.containerSize) {
                    scroll.scrollTo(edge: .bottom)
                }
            }
            if !following {
                Button(reviewing ? "Jump to review" : "Jump to latest") {
                    following = true
                    scroll.scrollTo(edge: .bottom)
                }
            }
        }
    }

    private func steer(_ operation: String) {
        guard busy, let scope = taskProgress["taskScope"] else { return }
        var input = ["op": operation, "scope": scope]
        input["checkpoint"] = taskProgress["checkpoint"]
        if operation == "resume_task" { input["guidance"] = guidance }
        let result = call(input)
        if let problem = result["error"] { steeringError = problem; return }
        steeringError = ""
        taskProgress = [:]
        if operation == "resume_task" {
            if let note = result["acceptedGuidance"], let index = turns.indices.last {
                turns[index].message += note
            }
            guidance = ""
        }
    }

    private var checkpoint: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Label(taskProgress["questionPending"] == "yes" ? "Qwen needs input" : "Task paused", systemImage: "pause.circle")
                    .font(.headline)
                Spacer()
                Text((taskProgress["secondsLeft"] ?? "0") + "s left in this task").monospacedDigit()
            }
            ScrollView {
                Text(verbatim: taskProgress["decision"] ?? "").font(.callout.monospaced())
                    .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
            }.frame(maxHeight: 145).background(.background)
            TextField("Clarify or redirect the task…", text: $guidance, axis: .vertical)
                .lineLimit(1...4).accessibilityLabel("Task guidance")
            Text("Sending shares this guidance with Qwen for the rest of this task. Files, permissions and time limits stay the same.").font(.caption)
            if !steeringError.isEmpty { Text(verbatim: steeringError).foregroundStyle(.red) }
            HStack {
                Button("Stop reply", action: stopReply).help("Discard this task and its drafts.")
                Button("End and review") { steer("review_task") }
                    .help("End without sending guidance. Review any staged edits as unfinished.")
                Spacer()
                Button(guidance.isEmpty ? "Continue" : "Send guidance") { steer("resume_task") }
                    .disabled(taskProgress["questionPending"] == "yes" && guidance.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .buttonStyle(.borderedProminent)
            }
        }.padding(12).background(.bar, in: RoundedRectangle(cornerRadius: 12))
    }

    @ViewBuilder private var openProjectActions: some View {
        if openingByPath {
            TextField("Absolute folder path", text: $folderPath)
                .accessibilityLabel("Project folder path").textFieldStyle(.roundedBorder)
            HStack {
                Button("Open folder") {
                    let path = (folderPath as NSString).expandingTildeInPath
                    guard path.hasPrefix("/") else { error = "Enter an absolute folder path."; return }
                    openProject(URL(fileURLWithPath: path))
                }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction).disabled(folderPath.isEmpty)
                Button("Cancel") { openingByPath = false; folderPath = ""; error = "" }.keyboardShortcut(.cancelAction)
            }
        } else {
            HStack(spacing: 18) {
                if root.isEmpty {
                    Button("Open project…", action: choose).buttonStyle(.borderedProminent)
                        .controlSize(.large).keyboardShortcut("o")
                } else {
                    Button("Open project…", action: choose).keyboardShortcut("o")
                }
                Button("Enter path") { openingByPath = true }.buttonStyle(.link)
            }
        }
    }

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 18) {
            Label("Pi-Max", systemImage: "square.stack.3d.up.fill").font(.title3.bold()).foregroundStyle(.tint)
            Text("Open a project").font(.largeTitle.bold())
            Text("Choose a folder to explore its files, set a direction or pick up saved work.").font(.title3)
            openProjectActions
            Text(modelConfigured
                 ? "Opening a folder stays local. Review each request before sharing anything with Qwen."
                 : "Local tools only. No model is configured in this build. You can browse and edit files, save plans and run checks.")
                .foregroundStyle(.secondary)
            if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
        }.frame(maxWidth: 418, alignment: .leading).padding(36)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder private var openSavedThread: some View {
        if let latestSnapshot {
            Button("Open saved thread") {
                switchThread("new", snapshot: ["historyRevision":latestSnapshot.revision, "entry":String(latestSnapshot.index)])
            }
        }
    }

    private var emptyThread: some View {
        VStack(spacing: 12) {
            Image(systemName: "square.stack.3d.up.fill").font(.system(size: 29)).foregroundStyle(palette.accent)
            if let latestSnapshot {
                Text(verbatim: latestSnapshot.title).font(.title.bold()).lineLimit(2)
                openSavedThread
            } else if !modelConfigured {
                Text("Local workspace").font(.title.bold())
                Text("Browse and edit files here. Chat and agent tasks need a build configured for Qwen.").foregroundStyle(.secondary).frame(maxWidth: 380)
                Button("Find files") { browsing = true }.buttonStyle(.borderedProminent)
            } else {
                Text("What are you working on?").font(.system(size: 25, weight: .semibold))
                if !noObjective {
                    Text(verbatim: dirty ? text : directionContext).lineLimit(3).foregroundStyle(.secondary)
                } else {
                    Text("Build a change, ask a question or let Maintain find an issue.")
                        .foregroundStyle(.secondary)
                }
            }
        }.multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.horizontal, 18)
    }

    @ViewBuilder private var composerTools: some View {
        if canReply {
            Button(newQuestion ? "Continue conversation" : "New question") {
                newQuestion.toggle()
                includePlan = false
                composerFocused = true
            }
        }
        if asking && !planText.isEmpty { Toggle("Include saved plan", isOn: $includePlan) }
        if !answer.isEmpty { Button("Clear") { answer = "" } }
        if !composingTask && (!answer.isEmpty || !noObjective || dirty) {
            Button("Create task…", action: composeTask)
        }
        if directChat && !answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            Button("Preview message…") { prepare(asking ? "Ask" : "Reply") }
        }
        Toggle("Choose files before Build or Maintain", isOn: $chooseSources)
        Divider()
        Button("Project files…") { evidence = EvidenceSelection() }
        Button("Edit file…") { includePlan = false; target = ""; focus = ""; editingFile = true }
    }

    private var contextLabel: String {
        if composingTask { return "Task draft" }
        if discussing != nil { return "Qwen · Selected turn" }
        if asking { return includePlan ? "Qwen · Chat with plan" : "Qwen · Chat without file access" }
        if chatTurns > 0 { return "Qwen · \(chatTurns) earlier \(chatTurns == 1 ? "exchange" : "exchanges")" }
        return "Qwen · Review context"
    }

    private func composeTask() {
        composingTask = true
        includePlan = false
        composerFocused = true
    }

    private var workButtons: some View {
        let empty = answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return HStack(spacing: 6) {
            Button(dirty ? "Save & Build" : "Build", systemImage: "hammer") {
                if answer.isEmpty && noObjective { composeTask() }
                else { suggest(.build) }
            }.disabled(dirty && noObjective)
                .keyboardShortcut("b")
                .help(answer.isEmpty
                      ? noObjective ? "Describe a task (⌘B)" : "Suggest a step toward Direction (⌘B)"
                      : "Review this message as a task (⌘B). Earlier chat stays here.")
            Button(dirty ? "Save & Maintain" : "Maintain", systemImage: "wrench.and.screwdriver") { suggest(.maintain) }
                .disabled(dirty && noObjective)
                .help(answer.isEmpty ? "Look for a concrete issue." : "Investigate this message as an issue. Earlier chat stays here.")
            if !answer.isEmpty {
                Button("Ask project", systemImage: "magnifyingglass") {
                    investigation = InvestigationDraft(text: answer, task: false, previewProject: !chooseSources)
                }.disabled(includePlan)
                    .help(includePlan ? "Remove the saved plan to ask about current files." : "Investigate this question in project sources. Earlier chat stays here.")
            }
        }.buttonStyle(ComposerAction()).disabled(!answer.isEmpty && empty)
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 10) {
            if busy {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    if !following, let last = turns.last?.activity.split(separator: "\n").last {
                        let step = AgentActivity.Step(last)
                        Label(step.detail, systemImage: step.icon).lineLimit(1).truncationMode(.middle)
                        Spacer(minLength: 0)
                    }
                    Text(turns.last?.response.isEmpty == false ? "Writing…" : phase)
                        .monospacedDigit().lineLimit(1).layoutPriority(1)
                    if let remaining = TaskClock.remaining(taskProgress) {
                        Spacer(minLength: 0)
                        Text(verbatim: remaining).monospacedDigit().lineLimit(1).layoutPriority(2)
                            .help("Time and additional requests available. A request already running can still finish.")
                    }
                }.font(.callout).foregroundStyle(.secondary)
            }
            if editingFile && !busy {
                HStack {
                    TextField("Project-relative file path", text: $target).accessibilityLabel("Edit file path")
                    Button("Choose…", action: chooseTarget)
                    Button("Back to chat") { clearEdit() }
                }
                if !recentFiles.isEmpty {
                    HStack {
                        Text("From excerpts").font(.caption).foregroundStyle(.secondary)
                        ScrollView(.horizontal) {
                            HStack {
                                ForEach(recentFiles, id: \.self) { file in
                                    Button { target = file } label: { Text(verbatim: file) }
                                        .buttonStyle(.link)
                                }
                            }
                        }
                    }
                }
                HStack {
                    TextField("Focus line", text: $focus).accessibilityLabel("Focus line").frame(width: 105)
                    Text(focus.isEmpty ? "Entire file. Enter a line number to share less." : "Editable range · this line and up to 40 lines on each side.")
                }
                if !focus.isEmpty {
                    Toggle("Review optional lookups across this file", isOn: $fileLookups)
                        .onChange(of: fileLookups) { readEdits = false }
                    if fileLookups {
                        Toggle("Also allow proposals on lines Qwen reads", isOn: $readEdits)
                    }
                }
                if taskPlanRevision != nil {
                    Toggle("Include the task’s saved plan in this request and corrections", isOn: $includePlan)
                }
                if !taskSuggestion.isEmpty {
                    HStack {
                        Text("Qwen’s suggestion attached as background").font(.caption)
                        Button("Remove suggestion") { taskSuggestion = "" }
                    }
                }
                if !excerpts.isEmpty {
                    HStack {
                        Button("Investigation excerpts…") { pickingExcerpts = true }
                        Text(selectedExcerpts.isEmpty ? "None attached" : "\(selectedExcerpts.count) attached · earlier snapshots")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                Text("Review reads the current file locally. Send shares the previewed lines, instruction and attachments.")
                    .font(.callout).foregroundStyle(.secondary)
            } else if composingTask && !busy {
                HStack {
                    Text("Task").fontWeight(.semibold)
                    Spacer()
                    Text("\(taskDraft.utf8.count) / 1,600 bytes").foregroundStyle(taskDraft.utf8.count > 1600 ? Color.orange : .secondary)
                    Button("Back to chat") { composingTask = false; discussing = nil; composerFocused = true }
                }
            }
            if let backgroundTurn, !busy {
                HStack {
                    DisclosureGroup(composingTask ? "Answer attached" : "Earlier turn attached") {
                        ScrollView {
                            Text(verbatim: composingTask ? backgroundTurn.response : backgroundTurn.discussion).textSelection(.enabled)
                        }.frame(maxHeight: 120)
                    }
                    Button("Remove") { discussing = nil }
                }
                Text(verbatim: composingTask ? backgroundTurn.response : backgroundTurn.discussion).lineLimit(2).font(.callout).foregroundStyle(.secondary)
            } else if asking && !busy && !editingFile && !composingTask && includePlan {
                Toggle("Include saved plan", isOn: $includePlan)
            }
            // TextField can keep stale line breaks after a window resize.
            // Size the scrolling editor from the actual draft at this width.
            Text(verbatim: answer + " ")
                .lineLimit(2...7).frame(maxWidth: .infinity, alignment: .leading)
                .fixedSize(horizontal: false, vertical: true)
                .hidden().accessibilityHidden(true)
                .overlay(alignment: .topLeading) {
                    TextEditor(text: $answer).scrollContentBackground(.hidden)
                        .padding(.horizontal, -5)
                        .focused($composerFocused)
                        .accessibilityLabel(editingFile && !busy ? "Edit request" : composingTask ? "Task description" : asking && !busy ? "Your question" : "Your reply")
                    if answer.isEmpty {
                        Text(busy ? "Draft a follow-up while Qwen writes…" :
                                editingFile ? "Describe the change…" : composingTask ? "What should the agent do?" : asking ? "Ask Qwen or describe a change…" : "Reply to Qwen…")
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .foregroundStyle(.secondary).allowsHitTesting(false).accessibilityHidden(true)
                    }
                }.font(.system(size: 14))
            HStack {
                if busy {
                    Button("Stop reply", action: stopReply)
                        .help("Discard this turn locally. The request has already been sent.")
                    if taskProgress["pausing"] == "yes" {
                        Text("Pausing after this step…")
                    } else if taskProgress["taskScope"] != nil {
                        Button("Pause after step") { steer("pause_task") }
                    }
                } else if editingFile {
                    if !checkOutput.isEmpty {
                        Button("Investigate failure…") {
                            investigation = InvestigationDraft(text: answer, task: true, output: checkOutput)
                        }
                        Button("Remove check output") { checkOutput = "" }
                    }
                } else if composingTask {
                    Button("Review task") {
                        investigation = InvestigationDraft(text: taskDraft, task: true, iterative: true, previewProject: !chooseSources, recentWrite: lastWriteID)
                    }.disabled(answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || taskDraft.utf8.count > 1600)
                        .keyboardShortcut(.return, modifiers: .command)
                        .buttonStyle(.borderedProminent)
                } else if discussing == nil {
                    Menu { composerTools } label: {
                        Image(systemName: "plus").font(.system(size: 14, weight: .medium))
                            .frame(width: 26, height: 26)
                            .background(.primary.opacity(0.07), in: Circle())
                    }.accessibilityLabel("Tools").help("Tools and message options")
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    workButtons
                }
                Spacer(minLength: 4)
                if !busy && directChat {
                    let ready = !answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    Button("Send", systemImage: "arrow.up") { prepare(asking ? "Ask" : "Reply", direct: true) }
                        .labelStyle(.iconOnly).font(.system(size: 16, weight: .semibold))
                        .buttonStyle(.plain).keyboardShortcut(.return, modifiers: .command)
                        .foregroundStyle(palette.canvas)
                        .frame(width: 30, height: 30)
                        .background(.primary.opacity(ready ? 1 : 0.28), in: Circle())
                        .disabled(!ready).help("Send to Qwen (⌘Return)")
                } else if !busy && !composingTask && (editingFile || !answer.isEmpty) {
                    Button(editingFile ? "Review edit request" : asking ? "Review question" : "Review reply") {
                        prepare(editingFile ? "Edit" : asking ? "Ask" : "Reply")
                    }
                        .buttonStyle(.borderedProminent)
                        .disabled((editingFile && target.isEmpty) || answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }.padding(15).background(palette.editor, in: RoundedRectangle(cornerRadius: 18))
            .overlay(RoundedRectangle(cornerRadius: 18).stroke(.primary.opacity(composerFocused ? 0.25 : 0.13)))
            .shadow(color: .black.opacity(0.05), radius: 7, y: 2)
    }

    @ViewBuilder private var composerNote: some View {
        if !busy && !editingFile {
            HStack(spacing: 8) {
                Text(contextLabel).lineLimit(1).help([configuration["model"], configuration["url"]].compactMap { $0 }.joined(separator: " · "))
                Spacer(minLength: 0)
                if chooseSources {
                    Text("Choose files first")
                } else if composingTask {
                    Text("⌘↩ Review task")
                } else if directChat {
                    Text("⌘B Build     ⌘↩ Send")
                        .help("Build previews sources locally. Review before sharing files with Qwen.")
                }
            }.font(.caption).foregroundStyle(.secondary).padding(.horizontal, 7)
        }
    }

    private var directionEditor: some View {
        VStack(alignment: .leading, spacing: 7) {
            TextEditor(text: Binding(get: { text }, set: { value in
                if value != text { previousDirection = nil }
                text = value
            })).font(.body).frame(minHeight: 92, idealHeight: 118).scrollContentBackground(.hidden).padding(8)
                .background(palette.editor, in: RoundedRectangle(cornerRadius: 8))
                .overlay(alignment: .topLeading) {
                    if text.isEmpty {
                        Text("What are you building?").foregroundStyle(.secondary).padding(12).allowsHitTesting(false)
                    }
                }.accessibilityLabel("Project direction")
            if let goals {
                Button { editingObjectives = true } label: {
                    Label(goals.summary, systemImage: "scope").lineLimit(2)
                }.accessibilityLabel("Project objectives").help("Choose a focus, manage objectives or import a direction.").disabled(dirty)
            }
            HStack {
                if dirty {
                    Button("Save direction", action: save).keyboardShortcut("s").disabled(noObjective)
                }
                if let previousDirection {
                    Button("Undo refinement") {
                        text = previousDirection
                        self.previousDirection = nil
                    }
                } else if dirty { Button("Revert") { text = saved; error = "" } }
                else if !saved.isEmpty { Text("Saved").foregroundStyle(.secondary) }
            }
            if modelConfigured && !blankDirection {
                Button("Refine direction…", action: refine).buttonStyle(.link)
            }
        }.padding(.horizontal, 6).padding(.vertical, 6)
    }

    private var projectTools: some View {
        VStack(alignment: .leading, spacing: 2) {
            SidebarRow("Direction", "scope", draft: dirty, expanded: showingDirection) {
                showingDirection.toggle()
            }.accessibilityLabel("Direction")
                .help(saved.isEmpty ? "Set a project direction" : saved)
            if showingDirection { directionEditor }
            SidebarRow("Read Git changes", "arrow.left.arrow.right") { showingChanges = true }
                .help("Run local Git status for this checkout, including other work. Git can read private files and history. No uploads or saved results.")
            SidebarRow("Plan", "doc.text", expanded: showingPlan) { showingPlan.toggle() }
            if showingPlan { planSection.padding(.horizontal, 8) }
            if cargoProject {
                SidebarRow("Cargo tests", "testtube.2") { reviewTests() }
                    .disabled(!answer.isEmpty)
            }
            if plan["path"] != nil && turns.contains(where: \.sessionEntry) {
                SidebarRow("Review session", "checklist") { reviewSession() }
                    .disabled(!answer.isEmpty)
            }
        }.disabled(busy || editingFile)
    }

    private func threadRow(_ id: String, _ thread: ThreadViewState) -> some View {
        let active = id == threadID
        return SidebarRow(thread.summary, "bubble.left", selected: active, draft: !thread.draft.isEmpty) {
            if active { composerFocused = true } else { switchThread(id) }
        }.accessibilityLabel(active ? "Current thread \(thread.number)" : "Switch to thread \(thread.number)")
            .help(thread.title).disabled(busy || editingFile)
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Image(systemName: "square.stack.3d.up.fill").foregroundStyle(palette.accent)
                Text("Pi-Max").font(.system(size: 15, weight: .semibold))
                Spacer()
                Button("New thread", systemImage: "square.and.pencil") { switchThread("new") }
                    .labelStyle(.iconOnly).help("New thread (⌘N)").keyboardShortcut("n")
                    .disabled(busy || editingFile)
            }.buttonStyle(.plain).padding(.horizontal, 11).frame(height: 48)
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    SidebarRow("Find files", "magnifyingglass") { browsing = true }
                        .keyboardShortcut("p").help("List project paths locally (⌘P). Choose a file to read it.").disabled(busy || editingFile)
                    HStack {
                        Text("Threads").font(.callout.weight(.medium)).foregroundStyle(.secondary)
                        Spacer()
                    }.padding(.horizontal, 10).padding(.top, 21).padding(.bottom, 5)
                    let open = otherThreads.merging([threadID: currentThread]) { _, active in active }
                    ForEach(open.keys.sorted { (open[$0]?.number ?? 0) > (open[$1]?.number ?? 0) }, id: \.self) { key in
                        if let thread = open[key] { threadRow(key, thread) }
                    }
                    if !savedTitles.isEmpty {
                        SavedThreads(root: root, titles: savedTitles, revision: archiveRevision, open: { index, turn in
                            switchThread("new", snapshot: ["historyRevision":archiveRevision, "entry":String(index)], landing: turn)
                        }, select: { selection = .history($0) })
                        .id(archiveRevision).disabled(busy || editingFile)
                    }
                    HStack {
                        Text("Project").font(.callout.weight(.medium)).foregroundStyle(.secondary)
                        Spacer()
                    }.padding(.horizontal, 10).padding(.top, 21).padding(.bottom, 5)
                    projectTools
                }.padding(.bottom, 12)
            }
            Divider().padding(.horizontal, 8)
            Group {
                if openingByPath {
                    openProjectActions.padding(8)
                } else {
                    HStack(spacing: 4) {
                        Button(action: choose) {
                            HStack(spacing: 8) {
                                Image(systemName: "folder").foregroundStyle(.secondary)
                                Text(verbatim: projectName).fontWeight(.medium).lineLimit(1).truncationMode(.middle)
                                Image(systemName: "chevron.up.chevron.down").font(.caption2)
                            }
                        }.keyboardShortcut("o").accessibilityLabel("Open project…").accessibilityValue(projectName)
                            .help("Open another project (⌘O)\n" + root)
                        Spacer(minLength: 0)
                        Button("Enter path", systemImage: "arrow.right.to.line") { openingByPath = true }
                            .labelStyle(.iconOnly).foregroundStyle(.secondary).help("Enter folder path")
                    }.buttonStyle(.plain).padding(.horizontal, 11).frame(height: 50)
                }
            }.disabled(busy || editingFile)
        }.padding(.horizontal, 10).frame(width: 216).background(palette.sidebar)
    }

    private var reviewing: Bool { change != nil || investigation != nil || request != nil }

    // The latest decision sits in the conversation. Scrolling up leaves
    // its grant and input selection intact, even during a check.
    @ViewBuilder private var decision: some View {
        if let review = change {
            proposal(review)
        } else if let draft = investigation {
            taskPreview(draft).id(draft.id)
        } else {
            messagePreview
        }
    }

    private func proposal(_ review: ChangeReview) -> some View {
        let plan = review.fields["taskFiles"].flatMap { key in
            turns.last(where: { $0.taskEvidence == key })?.taskPlan
        }
        return ReviewEditor(root: root, chooseSources: chooseSources, priorPlan: plan, reconsider: { request, note in
            guard change?.id == review.id else { return }
            change = nil
            revising = review
            revising?.retryNote = note
            turns[review.index].response += "\nReconsidering task. This proposal cannot be applied."
            turns[review.index].finishProposal("Reconsidered · No change applied.", superseded: true)
            action = "Task"
            investigate(request, keepingDraft: true)
        }, fields: review.fields, files: reviewFiles(review.fields), decide: { decide(review, apply: $0, warning: $1, keepRemaining: $2) }, localRevision: { result in
            guard change?.id == review.id else { return }
            turns[review.index].response += "\nRevised locally. Earlier checks only cover this draft."
            turns[review.index].finishProposal("Superseded by local edits.", superseded: true)
            presentLocalReview(result)
        }, revise: { request, note, excerpt, limited, selectedIndex in
            guard change?.id == review.id, let prompt = request["prompt"] else { return }
            change = nil
            revising = review
            revising?.retryNote = nil
            revising?.diffOnly = limited
            revising?.retryIndex = selectedIndex
            if review.retry == nil && review.fields["correctionFailure"] == nil {
                turns[review.index].response += "\nRevision requested. This proposal cannot be applied."
                if !turns[review.index].proposalChecks.isEmpty {
                    turns[review.index].finishProposal("Revision requested · This proposal was not applied. These checks do not cover later proposals.", superseded: true)
                }
            }
            action = "Revise"
            send(prompt, scope: request["scope"] ?? "", taskOutput: excerpt, separateMessage: note)
        }, recordCheck: { record, progress in
            guard change?.id == review.id else { return }
            if let progress { turns[review.index].proposalChecks.append(progress) }
            turns[review.index].response += "\n\nProposal check · " + record
        }, pause: { action, correction, leave in
            let turn = turns[review.index]
            let checks = ([review.fields["history"] ?? ""] + turn.proposalChecks).filter { !$0.isEmpty }
            return PauseReview(action: action, otherWork: hasUnsavedWork(excluding: turn.id),
                               root: root, fields: review.fields,
                               correction: correction, turn: turn.localTranscript,
                               conversation: turns.map(\.localTranscript).joined(separator: "\n\n"),
                               history: checks.joined(separator: "\n\n")) { paused, earlier in
                if paused { hasPaused = true } else { cancel() }
                turns[review.index].response += paused ? "\nPaused on this Mac. No change applied." : "\nDiscarded. No change applied."
                for item in turns where earlier || item.id == turn.id { reviewedTurns[item.id] = item.localTranscript }
                if action == .quit { leave() } else { change = nil }
            }
        }, checkWarning: review.fields["checkWarning"], selectedIndex: review.retryIndex,
        failure: review.retry.map { turns[$0].failure } ?? review.fields["correctionFailure"],
        unusedReply: review.retry.flatMap { turns[$0].unusedReply },
        previousCorrection: turns[review.index].label == "Revise" ? turns[review.index] : nil,
        checkExcerpt: review.retry.map { turns[$0].taskOutput } ?? review.fields["checkExcerpt"] ?? "",
        note: review.retryNote ?? review.retry.map { turns[$0].message } ?? review.fields["correctionNote"] ?? "", diffOnly: review.diffOnly).id(review.id)
    }

    private func taskPreview(_ draft: InvestigationDraft) -> some View {
        let namesOnly: (String, () -> Void)? = draft.discovery == .build && draft.planRevision == nil && draft.saved == nil
            ? (draft.text, { investigation = nil; prepare("Build") }) : nil
        return InvestigationSheet(saved: draft.saved, fixingTask: draft.fixingTask, root: root, task: draft.task, reuse: draft.reuse, priorPlan: draft.planRevision, question: draft.text, output: draft.output, iterative: draft.iterative, discovery: draft.discovery, fromSuggestion: draft.fromSuggestion, namesOnly: namesOnly, previewSameFiles: draft.previewSameFiles, previewProject: draft.previewProject, recentWrite: draft.recentWrite, close: { investigation = nil }) { request in
            investigation = nil
            if !dirty { showingDirection = false }
            action = draft.discovery?.rawValue ?? (draft.task ? "Task" : "Investigate")
            let savedTurn = draft.saved?.source["retryRevision"] != nil
            if !savedTurn { answer = request.question }
            clearEdit()
            let objective = draft.discovery.map { _ in request.question == draft.text ? (draft.priorObjective ?? directionContext) : request.question }
            investigate(request, keepingDraft: savedTurn, reviewObjective: objective)
        }
    }

    @ViewBuilder private var messagePreview: some View {
        if let request, let prompt = request["prompt"] {
            let inspect: (() -> Void)? = request["scopedTask"].map { goal in
                {
                    cancel()
                    investigation = InvestigationDraft(text: goal, task: true, planRevision: request["scopedPlan"], discovery: .build, previewProject: !chooseSources)
                }
            }
            if let source = request["source"], let scope = request["scope"] {
                FileLookupReview(request: request, prompt: prompt, source: source, cancel: cancel) {
                    send(prompt, scope: scope)
                }
            } else {
                RequestReview(action: action, request: request, prompt: prompt, cancel: cancel, inspect: inspect) { send(prompt) }
            }
        }
    }

    private var threadHeader: some View {
        HStack(spacing: 12) {
            if !reviewing {
                Button("Toggle sidebar", systemImage: "sidebar.left") { sidebarVisible.toggle() }
                    .labelStyle(.iconOnly).foregroundStyle(.secondary).help("Toggle sidebar (⌘⌥S)")
                    .keyboardShortcut("s", modifiers: [.command, .option])
            }
            if reviewing || !sidebarVisible {
                Text(verbatim: projectName).lineLimit(1).truncationMode(.middle).help(root)
                    .foregroundStyle(.secondary).frame(maxWidth: 156, alignment: .leading)
                Image(systemName: "chevron.right").font(.caption2).foregroundStyle(.tertiary)
            }
            Text(verbatim: currentThread.summary).font(.system(size: 14, weight: .semibold))
                .lineLimit(1).truncationMode(.tail).help(currentThread.title)
            Text("Thread \(threadNumber)").font(.callout).foregroundStyle(.secondary).fixedSize()
            Spacer(minLength: 0)
            if reviewing {
                if !turns.isEmpty && following {
                    Button("Conversation", systemImage: "chevron.up") {
                        following = false
                        scroll.scrollTo(y: max(0, historyEnd - visibleHeight + 40))
                    }
                }
                Label(change != nil ? "Proposed changes" : "Review request", systemImage: change != nil ? "arrow.left.arrow.right" : "eye")
                    .foregroundStyle(.secondary)
            } else {
                if unfinishedSave {
                    Button("Inspect unfinished save…", systemImage: "exclamationmark.triangle") {
                        recoveringSave = true
                    }.foregroundStyle(.orange).disabled(!answer.isEmpty)
                }
                if hasPaused && !showPaused {
                    Button("Paused review…", systemImage: "pause.circle") { openingPaused = true }.disabled(dirty || !answer.isEmpty)
                }
                if !turns.isEmpty || !answer.isEmpty {
                    Button("Save thread", systemImage: "bookmark") {
                        refreshSavedThread()
                        if !archiveRevision.isEmpty { selection = .save }
                    }.labelStyle(.iconOnly).keyboardShortcut("s").help("Save thread on this Mac (⌘S)")
                }
                if !sidebarVisible {
                    Button("New thread", systemImage: "square.and.pencil") { switchThread("new") }
                        .labelStyle(.iconOnly).keyboardShortcut("n")
                }
            }
        }.disabled(busy || editingFile)
            .buttonStyle(.plain).padding(.horizontal, 20).frame(height: 48)
    }

    private func threadSelection(_ mode: ThreadSelection) -> some View {
        let title: String?
        switch mode {
        case .save:
            title = savedTitle
        case .history(let index):
            title = savedTitles.indices.contains(index) ? savedTitles[index] : "Saved thread"
        }
        return ConversationSelection(root: root, mode: mode, revision: archiveRevision, location: archiveLocation,
                                     current: turns.map(\.localTranscript), suggestions: turns.map(\.titleSuggestion),
                                     retryTasks: turns.map(\.taskToRemember),
                                     draft: answer, close: { selection = nil }, restore: { text in
                selection = nil
                includePlan = false
                newQuestion = true
                answer = text
            }, ask: { question, prompt in
                selection = nil
                action = "Saved conversation"
                answer = question
                send(prompt)
            }, startTask: { request in
                selection = nil
                action = "Task"
                answer = request.question
                clearEdit()
                investigate(request)
            }, didSave: { indices, keptDraft, title in
                for index in indices { reviewedTurns[turns[index].id] = turns[index].localTranscript }
                if keptDraft { keptDrafts[threadID] = answer }
                selection = nil
                refreshSavedThread()
                if indices.count == turns.count { savedTitle = title }
            }, originalTitle: title)
    }

    private var showPaused: Bool {
        openingPaused && !reviewing && !busy && !dirty && answer.isEmpty && !editingFile && !composingTask
    }

    private func openedReview(_ fields: Fields?) {
        hasPaused = false
        openingPaused = false
        guard let fields else { return }
        var turn = Turn(label: "Resumed review", message: fields["instruction"] ?? "")
        turn.response = fields["transcript"] ?? ""
        turn.originalRequest = fields["instruction"]
        turn.proposalLabel = fields["proposalLabel"]
        turn.explanation = fields["explanation"]
        turns.append(turn)
        canReply = false
        following = true
        change = ChangeReview(fields: fields, index: turns.count - 1,
                              retryIndex: Int(fields["correctionIndex"] ?? "") ?? 0,
                              diffOnly: fields["diffOnly"] == "yes")
    }

    private var workspace: some View {
        HStack(spacing: 0) {
            if !reviewing && sidebarVisible {
                sidebar
                Divider()
            }
            VStack(spacing: 0) {
                threadHeader
                if !error.isEmpty {
                    Text(verbatim: error).foregroundStyle(.red).textSelection(.enabled).padding(.horizontal, 20)
                }
                if showPaused {
                    OpenPausedReview(root: root, back: { openingPaused = false }, finish: openedReview)
                        .id(root).frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if reviewing || !turns.isEmpty {
                    conversation.padding(.horizontal, reviewing ? 12 : 16)
                } else if !planText.isEmpty {
                    PlanOverview(planText: planText) {
                        planActions
                        if let latestSnapshot {
                            Divider()
                            HStack {
                                openSavedThread
                                Text(verbatim: latestSnapshot.title).lineLimit(1).help(latestSnapshot.title)
                            }
                        }
                    }.id(root).padding(.horizontal, 20)
                } else {
                    Spacer(minLength: 10)
                    emptyThread
                    if !modelConfigured { Spacer() }
                }
                if busy && taskProgress["checkpoint"] != nil {
                    checkpoint.padding(16)
                } else if modelConfigured && !reviewing {
                    VStack(spacing: 9) {
                        composer.onChange(of: threadID, initial: true) {
                            if !busy && !showPaused && !unfinishedSave { composerFocused = true }
                        }
                        composerNote
                    }.frame(maxWidth: 710).padding(.horizontal, 24).padding(.bottom, 16)
                        .padding(.top, turns.isEmpty ? 22 : 10)
                    if !showPaused && turns.isEmpty && planText.isEmpty { Spacer() }
                } else if !reviewing && !answer.isEmpty {
                    Text(verbatim: answer).lineLimit(3).textSelection(.enabled)
                    Button("Clear draft") { answer = "" }
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                .padding(.bottom, reviewing ? 10 : 0)
        }.background(palette.canvas)
    }

    var body: some View {
        Group {
            if root.isEmpty { welcome } else {
                workspace.disabled(browsing || showingChanges || selection != nil).accessibilityHidden(browsing || showingChanges || selection != nil)
                    .overlay {
                        if browsing {
                            FileBrowser(root: root, original: $localFile, review: { fields in
                                presentLocalReview(fields)
                                localFile = nil
                                browsing = false
                            }, add: addEvidence, edit: { file, number in
                                clearEdit()
                                target = file
                                focus = number
                                editingFile = true
                            }, close: {
                                browsing = false
                                composerFocused = true
                            })
                            .id(root).background(palette.canvas)
                        } else if showingChanges {
                            WorkingChanges(root: root) { showingChanges = false }.id(root)
                        } else if let selection {
                            threadSelection(selection).frame(maxWidth: .infinity, maxHeight: .infinity).background(palette.canvas)
                        }
                    }
            }
        }
        .windowDismissBehavior(busy || reviewing || selection != nil || localFile != nil || hasUnsavedWork() ? .disabled : .automatic)
        .onAppear {
            quit.pending = { [change = $change, local = $localFile] in
                change.wrappedValue != nil || local.wrappedValue != nil
            }
            quit.reviewWorkspace = { reviewLeave(for: nil) }
            if root.isEmpty && !lastProject.isEmpty { load(lastProject) }
        }
        .alert("Stop this request before quitting?", isPresented: $stopBeforeLeaving) {
            Button("Stay", role: .cancel) {}
            Button("Stop and review", role: .destructive) {
                if busy { stopReply() }
                if change == nil { _ = reviewLeave(for: nil) }
            }
        } message: {
            Text("Stopping discards the in-progress response and its drafts. You can review completed turns and unsent text next.")
        }
        .sheet(item: $leaving, onDismiss: {
            guard let intent = confirmedLeave else { return }
            confirmedLeave = nil
            if let path = intent.destination { load(path) }
            else { quit.quitConfirmed() }
        }) { intent in
            SaveBeforeLeaving(root: root, request: intent, saveDirection: {
                save()
                return error.isEmpty ? nil : error
            }) { kept in
                for id in kept {
                    guard let thread = id == threadID ? currentThread : otherThreads[id] else { continue }
                    keptDrafts[id] = thread.draft
                    for turn in thread.turns { reviewedTurns[turn.id] = turn.localTranscript }
                }
                confirmedLeave = intent
                leaving = nil
            }
        }
        .sheet(isPresented: Binding(get: { refinement != nil }, set: { if !$0 { refinement = nil } })) {
            if let refinement {
                DirectionRefinement(original: text, request: refinement) { proposal in
                    if proposal != text {
                        previousDirection = text
                        text = proposal
                    }
                }
            }
        }
        .sheet(isPresented: $editingObjectives) {
            if let goals {
                ObjectivesEditor(root: root, record: directionRecord, draft: goals, saved: acceptDirection)
            }
        }
        .sheet(isPresented: $recoveringSave) {
            SaveRecovery(root: root) { detail, status in
                var receipt = Turn(label: "Save recovery", message: "Unfinished save")
                receipt.response = detail
                receipt.progress = "Save recovery · " + Date().formatted() + "\n" + status
                turns.append(receipt)
                unfinishedSave = false
                recoveringSave = false
            }
        }
        .onChange(of: answer) {
            if !answer.isEmpty { openingPaused = false }
        }
        .onChange(of: reviewing) {
            if reviewing { openingPaused = false }
        }
        .onChange(of: quit.finishing) {
            if quit.finishing {
                change = nil
                quit.afterReview()
            }
        }
        .sheet(isPresented: $pickingExcerpts) {
            ExcerptPicker(excerpts: excerpts, selected: selectedExcerpts) { selectedExcerpts = $0 }
        }
        .sheet(isPresented: Binding(get: { comparingFile || check != nil }, set: { shown in
            if !shown { comparingFile = false; check = nil }
        })) {
            if let request = check {
                CheckSheet(request: request) { outcome in
                    comparingFile = false
                    check = nil
                    turns.append(Turn(label: "Local check", message: outcome.latest.record,
                                      taskOutput: outcome.keepExcerpt ? (outcome.excerpt ?? "") : "",
                                      appliedFile: request.file, changeId: request.details["changeId"], progress: outcome.latest.progress,
                                      originalRequest: request.originalRequest))
                    if let output = outcome.excerpt { correct(request.file ?? "", output: output, originalRequest: request.originalRequest, changeId: request.details["changeId"]) }
                }
            } else if let file = plan["comparison"], let revision = plan["revision"] {
                PlanComparison(root: root, file: file, revision: revision, cargoCheck: plan["cargoCheck"], swiftCheck: plan["swiftCheck"]) { details in
                    check = CheckRequest(details: details, file: file, originalRequest: nil)
                }
            }
        }
        .sheet(item: $evidence) { selection in
            EvidenceEditor(root: root, selection: selection) { text, files in
                if let file = selection.fixFile {
                    correct(file, output: text, originalRequest: selection.originalRequest)
                    return
                }
                addEvidence(text, files)
            }
        }
        .sheet(item: $editingPlan) { draft in
            PlanEditor(root: root, plan: $plan, planDraft: draft.text, originalRequest: draft.originalRequest, feedback: draft.feedback, explanation: draft.explanation, changeId: draft.changeId, file: draft.file, checkedCopy: draft.checkedCopy) {
                reviewedReceipts.formUnion(draft.receiptIDs)
            }
        }
        .environment(\.cargoProject, cargoProject)
    }
}

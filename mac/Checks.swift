import SwiftUI

struct CheckRequest {
    let details: Fields
    let file: String?
    let originalRequest: String?
}

struct CheckOutcome {
    let record: String
    let excerpt: String?
    let reviewTaskFix: Bool
    let progress: String?
    let keepExcerpt: Bool
    // No completion leaves prior warnings in place. A completed check
    // returns the full set of remaining failures, possibly empty.
    let warning: String?
}

struct ProposalCheck: View {
    let review: String
    let swiftFile: Bool
    let canContinueTask: Bool
    let finish: (CheckOutcome) -> Void
    @State private var details: Fields?
    @State private var error = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        if let details {
            CheckSheet(request: CheckRequest(details: details, file: nil, originalRequest: nil),
                       canContinueTask: canContinueTask, finish: finish)
        } else {
            VStack(alignment: .leading, spacing: 15) {
                Text(swiftFile ? "Type-check the Swift proposal" : "Test this proposal before applying").font(.title2.bold())
                Text(swiftFile ? "Read visible .swift files in the proposed file’s folder and up to one .h file as a bridging header. One flat module, up to 512 entries and 8 MiB. No subfolders, hidden files or links. This does not build or run the app." : "For a trusted Cargo package, read Cargo.toml, Cargo.lock, optional build.rs and visible .rs and .sb files under src, tests, examples and benches into memory. Up to 512 entries and 8 MiB. Hidden files and target are skipped. Links are unsupported.")
                Text("Review the list before creating a copy or running tests. No files are changed or sent to Qwen.")
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                HStack {
                    Spacer()
                    Button("Cancel") { dismiss() }
                    Button(swiftFile ? "Read Swift inputs" : "Read Cargo inputs") {
                        let result = call(["op":"check_preview", "proposalId":review, "suite":swiftFile ? "swift" : "recommended"])
                        if let problem = result["error"] { error = problem } else { details = result }
                    }.buttonStyle(.borderedProminent)
                }
            }.padding(24).frame(width: 520)
        }
    }
}

struct CheckSheet: View {
    let request: CheckRequest
    var canContinueTask = false
    let finish: (CheckOutcome) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var result: Fields = [:]
    @State private var excerpt = ""
    @State private var remainingLines: [Substring] = []

    @State private var forward = false

    private func prepare(_ output: String, fromStart: Bool) {
        forward = fromStart
        remainingLines = output.split(separator: "\n", omittingEmptySubsequences: false)
        if remainingLines.last == "" { remainingLines.removeLast() }
        extendExcerpt()
    }

    private func extendExcerpt() {
        if forward {
            let lines = remainingLines.prefix(16)
            excerpt += (excerpt.isEmpty ? "" : "\n") + lines.joined(separator: "\n")
            remainingLines.removeFirst(lines.count)
        } else {
            let lines = remainingLines.suffix(16)
            excerpt = lines.joined(separator: "\n") + (excerpt.isEmpty ? "" : "\n") + excerpt
            remainingLines.removeLast(lines.count)
        }
    }

    @State private var keepExcerpt = false
    @State private var stop = false
    @State private var completed: Date?

    @State private var selection: Fields?
    private var details: Fields { selection ?? request.details }
    private var swiftCheck: Bool { details["suite"] == "swift" }
    private var proposal: Bool { details["proposalId"] != nil }
    private var suite: Binding<String> {
        Binding(get: { details["suite"] ?? "library" }, set: { choice in
            var input = request.details
            input["op"] = "check_preview"
            input["suite"] = choice
            let preview = call(input)
            if let error = preview["error"] {
                result = ["status": "No check ran. " + error]
            } else {
                selection = preview
            }
        })
    }

    private var attachment: String {
        proposal ? [details["command"], result["status"], excerpt].compactMap { $0 }.joined(separator: "\n") : excerpt
    }

    private func close(attach: Bool = false, reviewTaskFix: Bool = false) {
        let status = [result["status"], result["summary"], result["link"]].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n")
        // Only a confirmed command exit has a bounded status independent of
        // project output. Setup and polling errors can contain private paths.
        let progress: String?
        if let completed, let command = details["command"] {
            let label = proposal ? "Proposal copy check" : "Local check"
            progress = label + " · \(completed.formatted())\n\(command)\n\(status)\nThis records the run only. Coverage and current files are unverified."
        } else {
            progress = nil
        }
        let record = completed == nil ? status : (details["command"] ?? "") + "\n" + status
        finish(CheckOutcome(record: record, excerpt: attach ? attachment : nil,
                            reviewTaskFix: reviewTaskFix, progress: progress,
                            keepExcerpt: keepExcerpt && attach, warning: result["checkWarning"]))
    }

    private func start() {
        var input = details
        input["op"] = "check_start"
        let started = call(input)
        guard started["launch"] == "started" else {
            let status = started["launch"] == "refused"
                ? "No check ran."
                : "Launch unconfirmed. The check may be running."
            result = ["status": status + " " + (started["error"] ?? "")]
            return
        }
        running = true
        Task {
            while running {
                try? await Task.sleep(for: .milliseconds(350))
                let update = call(["op": stop ? "check_stop" : "check_poll"])
                stop = false
                if let error = update["error"] {
                    result = ["status": "Check started, then status was lost. It may still be running. " + error]
                    running = false
                    return
                }
                result = update
                running = update["done"] != "true"
                if !running { completed = .now }
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(swiftCheck ? "Type-check a proposal copy" : proposal ? "Test a proposal copy" : "Local Cargo tests").font(.title2.bold())
            if result.isEmpty && !running && !swiftCheck {
                Picker("Tests", selection: suite) {
                    Text("Library only").tag("library")
                    Text("Project tests").tag("project")
                }.pickerStyle(.segmented)
                Text(details["suite"] == "project"
                    ? "Cargo selects the default packages and test targets. This may run integration tests and documentation tests."
                    : "Only library unit tests. Integration and documentation tests are excluded.")
                    .foregroundStyle(.secondary)
            }
            Text(verbatim: details["root"] ?? "").textSelection(.enabled)
            Text(verbatim: details["command"] ?? "").font(.body.monospaced()).textSelection(.enabled)
            Divider()
            if result.isEmpty && !running {
                if let file = details["linkedFile"], !file.isEmpty {
                    let source = details["planRevision"] == "" ? "Applied edit" : "Saved fingerprint"
                    Text(verbatim: source + " · " + file + " matched at preview. Native compares it again before launch and after Cargo exits.")
                }
                if let inputs = details["inputs"], let file = details["candidateFile"] {
                    Text(verbatim: "Copy the listed inputs with proposed changes to\n" + file).bold()
                    ScrollView {
                        Text(verbatim: inputs).font(.callout.monospaced()).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.frame(minHeight: 72).background(.background)
                    Text(swiftCheck ? "Use trusted inputs only. Xcode tools and macro helpers run together inside one sandbox, with no nested plugin sandbox. They can read this copy, system tools and Xcode. Network and writes to the copy or working project are blocked. No app launch or tests." : "Run only trusted code. The proposal, build scripts, dependencies and tests can execute. The sandbox can read the copy, system tools, Xcode, stable Rust and cached packages. Network and writes to the copy or working project are blocked.")
                    Text("The source copy and build files remain in private temporary storage, even on failure. No automatic cleanup. Nothing goes to Qwen.").bold()
                } else {
                    Text("Only run trusted projects. Cargo can execute build scripts, dependencies and tests from the current project, including changes since review.").bold()
                    Text("The macOS sandbox allows reading the whole project including hidden files, system tools, Xcode, stable Rust and cached crates.io packages. It blocks network access and project writes.")
                    Text(verbatim: [details["toolchain"], details["registry"]].compactMap { $0 }.joined(separator: "\n"))
                        .font(.caption).textSelection(.enabled)
                    Text("Each run leaves a private temporary folder with build files that may contain source or other project data and use substantial space. No automatic cleanup. Nothing goes to Qwen.")
                }
                Text("Stopping a check or quitting may leave helper processes running.").foregroundStyle(.secondary)
                Spacer()
                HStack {
                    Spacer()
                    Button("Cancel") { _ = call(["op": "check_cancel"]); dismiss() }
                    Button(swiftCheck ? "Keep copy and type-check" : proposal ? "Keep copy and run tests" : details["suite"] == "project" ? "Run project tests" : "Run library tests", action: start).buttonStyle(.borderedProminent)
                }
            } else {
                HStack {
                    if running { ProgressView().controlSize(.small) }
                    Text(verbatim: result["status"] ?? "Starting…").bold()
                }
                if let summary = result["summary"], !summary.isEmpty {
                    Text(verbatim: summary).textSelection(.enabled)
                }
                if let link = result["link"], !link.isEmpty {
                    Text(verbatim: link).font(.callout.bold()).textSelection(.enabled)
                }
                if let folder = result["scratch"] {
                    Text(verbatim: "Build folder · " + folder).font(.caption).textSelection(.enabled)
                }
                Text(result["partial"] == "true" ? "Partial output · untrusted" : "Local output · untrusted").foregroundStyle(.secondary)
                ScrollView {
                    Text(verbatim: result["output"] ?? "").font(.callout.monospaced()).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }.defaultScrollAnchor(swiftCheck ? .top : .bottom).background(.background)
                if !excerpt.isEmpty {
                    HStack {
                        Text("Known project and build paths are shortened in this draft. Check for other private data before sharing.")
                        if !remainingLines.isEmpty {
                            Button(forward ? "Add later lines" : "Add earlier lines") { extendExcerpt() }
                                .help("Include up to 16 more lines from the local output.")
                        }
                    }
                    if !proposal { Toggle("Keep this excerpt for retries until project switch or quit", isOn: $keepExcerpt) }
                    TextEditor(text: $excerpt).font(.callout.monospaced()).frame(height: 106).accessibilityLabel("Check excerpt")
                }
                HStack {
                    Spacer()
                    if running {
                        Button(swiftCheck ? "Stop check" : "Stop Cargo") { stop = true }.disabled(stop)
                    } else {
                        Button("Close") { close() }
                        if modelConfigured, result["failed"] == "true", let output = result["excerptSource"], !output.isEmpty {
                            if excerpt.isEmpty {
                                if let diagnostic = result["firstDiagnostic"], !diagnostic.isEmpty {
                                    Text("First error available").foregroundStyle(.secondary)
                                    Button("Use log ending…") { prepare(output, fromStart: false) }
                                    Button("Prepare correction…") { prepare(diagnostic, fromStart: true) }
                                } else {
                                    Button("Prepare correction…") { prepare(output, fromStart: swiftCheck) }
                                }
                            } else {
                                let empty = excerpt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                Button(canContinueTask ? "Attach only" : "Use excerpt") { close(attach: true) }
                                    .disabled(empty)
                                    .help("Return with the excerpt attached. Nothing is sent.")
                                if canContinueTask {
                                    let bytes = attachment.utf8.count
                                    Text("\(bytes) of 2,400 bytes")
                                        .font(.caption).foregroundStyle(bytes > 2400 ? Color.red : Color.secondary)
                                        .help("Includes the command and status. Trim the excerpt to fit.")
                                    Button("Review task fix…") { close(attach: true, reviewTaskFix: true) }
                                        .buttonStyle(.borderedProminent)
                                        .disabled(empty || bytes > 2400)
                                        .help("Review the task with this excerpt and the unapproved drafts. Nothing is sent yet.")
                                }
                            }
                        }
                    }
                }
            }
        }.frame(width: 660, height: proposal ? 600 : 560).padding(24).interactiveDismissDisabled()
    }
}

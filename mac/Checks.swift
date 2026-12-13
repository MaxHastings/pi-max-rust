import SwiftUI

struct CheckRequest {
    let details: Fields
    let file: String?
    let appliedProgress: String?
    let originalRequest: String?
}

struct ProposalCheck: View {
    let review: String
    let finish: (String, String?, String?) -> Void
    @State private var details: Fields?
    @State private var error = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        if let details {
            CheckSheet(request: CheckRequest(details: details, file: nil, appliedProgress: nil, originalRequest: nil)) { record, excerpt, progress, _ in
                finish(record, excerpt, progress)
            }
        } else {
            VStack(alignment: .leading, spacing: 15) {
                Text("Test this proposal before applying").font(.title2.bold())
                Text("For a trusted Cargo package, read Cargo.toml, Cargo.lock, optional build.rs and visible .rs and .sb files under src, tests, examples and benches into memory. Up to 512 entries and 8 MiB. Hidden files and target are skipped. Links are unsupported.")
                Text("Review the list before creating a copy or running tests. No files are changed or sent to Qwen.")
                if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
                HStack {
                    Spacer()
                    Button("Cancel") { dismiss() }
                    Button("Read Cargo inputs") {
                        let result = call(["op":"check_preview", "proposalId":review, "suite":"library"])
                        if let problem = result["error"] { error = problem } else { details = result }
                    }.buttonStyle(.borderedProminent)
                }
            }.padding(24).frame(width: 520)
        }
    }
}

struct CheckSheet: View {
    let request: CheckRequest
    let finish: (String, String?, String?, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var result: Fields = [:]
    @State private var excerpt = ""
    @State private var earlierLines: [Substring] = []

    private func prependOutput() {
        let lines = earlierLines.suffix(16)
        let prefix = lines.joined(separator: "\n")
        excerpt = excerpt.isEmpty ? prefix : prefix + "\n" + excerpt
        earlierLines.removeLast(lines.count)
    }

    @State private var keepExcerpt = false
    @State private var stop = false
    @State private var completed: Date?

    @State private var selection: Fields?
    private var details: Fields { selection ?? request.details }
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

    private func close(output: String? = nil) {
        let status = [result["status"], result["summary"], result["link"]].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: "\n")
        // Only a confirmed Cargo exit has a bounded status independent of
        // project output. Setup and polling errors can contain private paths.
        let progress: String?
        if let completed, let command = details["command"] {
            let applied = request.appliedProgress.map { $0 + "\n\n" } ?? ""
            let label = proposal ? "Proposal copy check" : "Local check"
            progress = applied + label + " · \(completed.formatted())\n\(command)\n\(status)\nThis records the run only. Coverage and current files are unverified."
        } else {
            progress = nil
        }
        let record = completed == nil ? status : (details["command"] ?? "") + "\n" + status
        finish(record, output, progress, keepExcerpt && output != nil)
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
            Text(proposal ? "Test a proposal copy" : "Local Cargo tests").font(.title2.bold())
            if result.isEmpty && !running {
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
                    Text(verbatim: "Copy the listed inputs with the proposed version of " + file).bold()
                    ScrollView {
                        Text(verbatim: inputs).font(.callout.monospaced()).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.frame(minHeight: 72).background(.background)
                    Text("Run only trusted code. The proposal, build scripts, dependencies and tests can execute. The sandbox can read the copy, system tools, Xcode, stable Rust and cached packages. Network and writes to the copy or working project are blocked.")
                    Text("The source copy and build files remain in private temporary storage, even on failure. No automatic cleanup. Nothing goes to Qwen.").bold()
                } else {
                    Text("Only run trusted projects. Cargo can execute build scripts, dependencies and tests from the current project, including changes since review.").bold()
                    Text("The macOS sandbox allows reading the whole project including hidden files, system tools, Xcode, stable Rust and cached crates.io packages. It blocks network access and project writes.")
                    Text(verbatim: [details["toolchain"], details["registry"]].compactMap { $0 }.joined(separator: "\n"))
                        .font(.caption).textSelection(.enabled)
                    Text("Each run leaves a private temporary folder with build files that may contain source or other project data and use substantial space. No automatic cleanup. Nothing goes to Qwen.")
                }
                Text("Stopping Cargo or quitting may leave helper processes running.").foregroundStyle(.secondary)
                Spacer()
                HStack {
                    Spacer()
                    Button("Cancel") { _ = call(["op": "check_cancel"]); dismiss() }
                    Button(proposal ? "Keep copy and run tests" : details["suite"] == "project" ? "Run project tests" : "Run library tests", action: start).buttonStyle(.borderedProminent)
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
                }.defaultScrollAnchor(.bottom).background(.background)
                if !excerpt.isEmpty {
                    HStack {
                        Text("Remove private paths and unrelated output. Review the request before sending.")
                        if !earlierLines.isEmpty {
                            Button("Add earlier lines") { prependOutput() }
                                .help("Prepend up to 16 earlier lines of local output to this draft.")
                        }
                    }
                    if !proposal { Toggle("Keep this excerpt for retries until project switch or quit", isOn: $keepExcerpt) }
                    TextEditor(text: $excerpt).font(.callout.monospaced()).frame(height: 106).accessibilityLabel("Check excerpt")
                }
                HStack {
                    Spacer()
                    if running {
                        Button("Stop Cargo") { stop = true }.disabled(stop)
                    } else {
                        Button("Close") { close() }
                        if result["failed"] == "true", let output = result["output"], !output.isEmpty {
                            if excerpt.isEmpty {
                                Button("Prepare correction…") {
                                    earlierLines = output.split(separator: "\n", omittingEmptySubsequences: false)
                                    if earlierLines.last == "" { earlierLines.removeLast() }
                                    prependOutput()
                                }
                            } else {
                                Button("Use excerpt") { close(output: excerpt) }
                                    .disabled(excerpt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            }
                        }
                    }
                }
            }
        }.frame(width: 660, height: proposal ? 600 : 560).padding(24).interactiveDismissDisabled()
    }
}

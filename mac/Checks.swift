import SwiftUI

struct CheckRequest: Identifiable {
    let id = UUID()
    let details: Fields
    let file: String?
    let originalRequest: String?
}

struct CheckReceipt {
    let record: String
    let swift: Bool
    let progress: String?
    // Kept only in the current review. Never add the log to the transcript,
    // paused review, or model context when returning to the diff.
    let output: String
    let succeeded: Bool
    // No completion leaves prior warnings in place. A completed check
    // returns the full set of remaining failures, possibly empty.
    let warning: String?
}

struct CheckOutcome {
    let earlier: CheckReceipt?
    let latest: CheckReceipt
    let excerpt: String?
    let reviewTaskFix: Bool
    let keepExcerpt: Bool
}

struct CheckSheet: View {
    let request: CheckRequest
    var canContinueTask = false
    var back: (() -> Void)?
    let finish: (CheckOutcome) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var current: Fields = [:]
    @State private var cargo: Fields?
    @State private var firstReceipt: CheckReceipt?
    @State private var viewingCargo = false
    private var result: Fields { viewingCargo ? cargo ?? current : current }
    private var suggestedExcerpt: String {
        guard modelConfigured, proposal, canContinueTask, !running, result["failed"] == "true" else { return "" }
        return result["repairExcerpt"] ?? ""
    }
    private var customizedExcerpt: Bool { !excerpt.isEmpty && excerpt != suggestedExcerpt }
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
    private var preview: Fields { selection ?? request.details }
    private var paired: Bool { preview["both"] == "yes" }
    private var swiftDetails: Fields? {
        guard let raw = preview["swiftCheck"] else { return nil }
        return try? JSONDecoder().decode(Fields.self, from: Data(raw.utf8))
    }
    private var latestDetails: Fields { cargo == nil ? preview : swiftDetails ?? [:] }
    private var details: Fields { viewingCargo ? preview : latestDetails }
    private var swiftCheck: Bool { details["suite"] == "swift" }
    private var proposal: Bool { details["proposalId"] != nil }
    private var suite: Binding<String> {
        Binding(get: { details["suite"] ?? "library" }, set: { choice in
            var input = request.details
            input["op"] = "check_preview"
            input["suite"] = choice
            let preview = call(input)
            if let error = preview["error"] {
                current = ["status": "No check ran. " + error]
            } else {
                selection = preview
            }
        })
    }

    private var attachment: String {
        proposal ? [details["command"], result["status"], excerpt].compactMap { $0 }.joined(separator: "\n") : excerpt
    }

    private func receipt(_ result: Fields, _ details: Fields, _ completed: Date?) -> CheckReceipt {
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
        let label = result["partial"] == "true" ? "Partial output" : "Local output"
        let log = [result["scratch"], result["output"]].compactMap { $0 }.joined(separator: "\n")
        return CheckReceipt(record: record, swift: details["suite"] == "swift",
                            progress: progress, output: label + " · untrusted\n" + log,
                            succeeded: completed != nil && result["done"] == "true" && result["failed"] == "false",
                            warning: result["checkWarning"])
    }

    private func close(attach: Bool = false, reviewTaskFix: Bool = false) {
        finish(CheckOutcome(earlier: firstReceipt, latest: receipt(current, latestDetails, completed),
                            excerpt: attach ? attachment : nil, reviewTaskFix: reviewTaskFix,
                            keepExcerpt: keepExcerpt && attach))
    }

    private func start() {
        var input = details
        input["op"] = "check_start"
        let started = call(input)
        guard started["launch"] == "started" else {
            let status = started["launch"] == "refused"
                ? "No check ran."
                : "Launch unconfirmed. The check may be running."
            current = ["status": status + " " + (started["error"] ?? "")]
            return
        }
        running = true
        Task {
            while running {
                try? await Task.sleep(for: .milliseconds(350))
                let update = call(["op": stop ? "check_stop" : "check_poll"])
                stop = false
                if let error = update["error"] {
                    current = ["status": "Check started, then status was lost. It may still be running. " + error]
                    running = false
                    return
                }
                if update["swiftStarted"] == "yes" {
                    firstReceipt = receipt(update, preview, .now)
                    cargo = update
                    current = ["status":"Starting Swift type check…"]
                    continue
                }
                current = update
                running = update["done"] != "true"
                if !running {
                    completed = .now
                    if paired && cargo == nil {
                        current["link"] = (update["link"] ?? "") + "\nSwift skipped. Review the checks again."
                    }
                    // A clean exit can go straight back to the proposed
                    // files. Stay on the evidence if either check failed,
                    // was skipped or an earlier failure is still unresolved.
                    if proposal && update["failed"] == "false" && update["checkWarning"] == ""
                        && (!paired || firstReceipt?.succeeded == true) {
                        close()
                        return
                    }
                    viewingCargo = cargo?["failed"] == "true" && update["failed"] != "true"
                    excerpt = suggestedExcerpt
                }
            }
        }
    }

    private func inputs(_ check: Fields) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: check["candidateFile"] ?? "").fontWeight(.semibold)
            ScrollView {
                Text(verbatim: check["inputs"] ?? "").font(.callout.monospaced()).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.background(.background)
        }
    }

    private var startLabel: String {
        if paired { return "Keep copies and run both" }
        if swiftCheck { return "Keep copy and type-check" }
        if proposal { return "Keep copy and run tests" }
        return details["suite"] == "project" ? "Run project tests" : "Run library tests"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(paired ? "Check Rust and Swift drafts" : swiftCheck ? "Type-check a proposal copy" : proposal ? "Test a proposal copy" : "Local Cargo tests").font(.title2.bold())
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
            if let cargo {
                Text(verbatim: "Cargo · " + (cargo["status"] ?? "") + "\nSwift · " + (current["status"] ?? "")).fontWeight(.medium)
                if !running {
                    Picker("Output", selection: $viewingCargo) {
                        Text("Cargo output").tag(true)
                        Text("Swift output").tag(false)
                    }.pickerStyle(.segmented).disabled(customizedExcerpt)
                        .onChange(of: viewingCargo) {
                            remainingLines = []
                            excerpt = suggestedExcerpt
                        }
                }
            } else {
                Text(verbatim: details["root"] ?? "").textSelection(.enabled)
            }
            Text(verbatim: details["command"] ?? "").font(.body.monospaced()).textSelection(.enabled)
            Divider()
            if result.isEmpty && !running {
                if let file = details["linkedFile"], !file.isEmpty {
                    let source = details["planRevision"] == "" ? "Applied edit" : "Saved fingerprint"
                    Text(verbatim: source + " · " + file + " matched at preview. Native compares it again before launch and after Cargo exits.")
                }
                if paired {
                    if let swiftDetails {
                        Text(verbatim: swiftDetails["command"] ?? "").font(.body.monospaced()).textSelection(.enabled)
                        Text("Run Cargo once, then type-check Swift once, even if tests fail. Separate copies with the listed inputs. No linking or app launch.").fontWeight(.medium)
                        HStack(alignment: .top) {
                            inputs(details)
                            inputs(swiftDetails)
                        }.frame(minHeight: 72)
                        Text("Only run trusted code. Build scripts, dependencies, tests and Xcode macro helpers can execute. Each sandbox can read its copy, system tools and Xcode. Cargo also reads stable Rust and cached packages. Swift runs without a nested plugin sandbox. Network and writes to either copy or the project are blocked.")
                        Text("Both copies and build files stay in private temporary storage, even on failure. Nothing goes to Qwen.").bold()
                    } else {
                        Text("Missing Swift inputs. Cancel and review both checks again.").foregroundStyle(.red)
                    }
                } else if let inputs = details["inputs"], let file = details["candidateFile"] {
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
                    Button("Cancel") {
                        _ = call(["op": "check_cancel"])
                        if let back { back() } else { dismiss() }
                    }
                    Button(startLabel, action: start).buttonStyle(.borderedProminent)
                        .disabled(paired && swiftDetails == nil)
                }
            } else {
                HStack {
                    if running { ProgressView().controlSize(.small) }
                    if cargo == nil { Text(verbatim: result["status"] ?? "Starting…").bold() }
                }
                if let problem = result["swiftSkipped"] { Text(verbatim: problem).foregroundStyle(.orange) }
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
                        if !suggestedExcerpt.isEmpty && !customizedExcerpt {
                            Button("Choose other lines") { excerpt = ""; remainingLines = [] }
                        }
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
                        Button(paired ? "Stop checks" : swiftCheck ? "Stop check" : "Stop Cargo") { stop = true }.disabled(stop)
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
                                        .help("Preview the same files locally with the task, excerpt and drafts. Nothing is sent yet.")
                                }
                            }
                        }
                    }
                }
            }
        }.frame(width: 660, height: proposal ? 600 : 560).padding(24).interactiveDismissDisabled()
    }
}

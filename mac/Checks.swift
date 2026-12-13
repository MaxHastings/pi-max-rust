import SwiftUI

struct CheckRequest {
    let details: Fields
    let file: String?
    let appliedProgress: String?
    let originalRequest: String?
}

struct CheckSheet: View {
    let request: CheckRequest
    let finish: (String, String?, String?, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var result: Fields = [:]
    @State private var excerpt = ""
    @State private var keepExcerpt = false
    @State private var stop = false
    @State private var completed: Date?

    @State private var selection: Fields?
    private var details: Fields { selection ?? request.details }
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
            progress = applied + "Local check · \(completed.formatted())\n\(command)\n\(status)\nThis records the run only. Coverage and current files are unverified."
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
            Text("Local Cargo tests").font(.title2.bold())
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
                Text("Only run trusted projects. Cargo can execute build scripts, dependencies and tests from the current project, including changes since review.").bold()
                Text("The macOS sandbox allows reading the whole project including hidden files, system tools, Xcode, stable Rust and cached crates.io packages. It blocks network access and project writes.")
                Text(verbatim: [details["toolchain"], details["registry"]].compactMap { $0 }.joined(separator: "\n"))
                    .font(.caption).textSelection(.enabled)
                Text("Each run leaves a private temporary folder with build files that may contain source or other project data and use substantial space. No automatic cleanup. Nothing goes to Qwen.")
                Text("Stopping Cargo or quitting may leave helper processes running.").foregroundStyle(.secondary)
                Spacer()
                HStack {
                    Spacer()
                    Button("Cancel") { _ = call(["op": "cancel"]); dismiss() }
                    Button(details["suite"] == "project" ? "Run project tests" : "Run library tests", action: start).buttonStyle(.borderedProminent)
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
                    Text("Last 16 lines. Remove private paths and unrelated output. Review the full edit request before sending.")
                    Toggle("Keep this excerpt for retries until project switch or quit", isOn: $keepExcerpt)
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
                                    excerpt = output.split(separator: "\n", omittingEmptySubsequences: false).suffix(16).joined(separator: "\n")
                                }
                            } else {
                                Button("Use excerpt") { close(output: excerpt) }
                                    .disabled(excerpt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            }
                        }
                    }
                }
            }
        }.frame(width: 660, height: 560).padding(24).interactiveDismissDisabled()
    }
}

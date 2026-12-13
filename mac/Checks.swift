import SwiftUI

struct CheckRequest: Identifiable {
    let id = UUID()
    let details: Fields
    let file: String?
    let appliedProgress: String?
}

struct CheckSheet: View {
    let request: CheckRequest
    let finish: (String, String?, String?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var result: Fields = [:]
    @State private var excerpt = ""
    @State private var stop = false
    @State private var completed: Date?

    private func close(output: String? = nil) {
        let status = result["status"] ?? ""
        // Only a confirmed Cargo exit has a bounded status independent of
        // project output. Setup and polling errors can contain private paths.
        let progress: String?
        if let completed, let command = request.details["command"] {
            let applied = request.appliedProgress.map { $0 + "\n\n" } ?? ""
            progress = applied + "Local check · \(completed.formatted())\n\(command)\n\(status)\nThis records the run only. Coverage and current files are unverified."
        } else {
            progress = nil
        }
        finish(status, output, progress)
    }

    private func start() {
        var input = request.details
        input["op"] = "check_start"
        let started = call(input)
        if let error = started["error"] {
            result = ["status": error]
            return
        }
        running = true
        Task {
            while running {
                try? await Task.sleep(for: .milliseconds(350))
                let update = call(["op": stop ? "check_stop" : "check_poll"])
                stop = false
                if let error = update["error"] {
                    result = ["status": error]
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
            Text("Local library tests").font(.title2.bold())
            Text(verbatim: request.details["root"] ?? "").textSelection(.enabled)
            Text(verbatim: request.details["command"] ?? "").font(.body.monospaced()).textSelection(.enabled)
            Divider()
            if result.isEmpty && !running {
                Text("Only run trusted projects. Cargo can execute build scripts, dependencies and tests from the current project, including changes since review.").bold()
                Text("The macOS sandbox allows reading the whole project including hidden files, system tools, Xcode, stable Rust and cached crates.io packages. It blocks network access and project writes.")
                Text(verbatim: [request.details["toolchain"], request.details["registry"]].compactMap { $0 }.joined(separator: "\n"))
                    .font(.caption).textSelection(.enabled)
                Text("Each run leaves a private temporary folder with build files that may contain source or other project data and use substantial space. No automatic cleanup. Nothing goes to Qwen.")
                Text("Stopping Cargo or quitting may leave helper processes running.").foregroundStyle(.secondary)
                Spacer()
                HStack {
                    Spacer()
                    Button("Cancel") { _ = call(["op": "cancel"]); dismiss() }
                    Button("Run library tests", action: start).buttonStyle(.borderedProminent)
                }
            } else {
                HStack {
                    if running { ProgressView().controlSize(.small) }
                    Text(verbatim: result["status"] ?? "Starting…").bold()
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
        }.frame(width: 660, height: 490).padding(24).interactiveDismissDisabled()
    }
}

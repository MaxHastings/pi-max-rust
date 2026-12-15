import SwiftUI

struct PlanDraft: Identifiable {
    let id = UUID()
    let text: String
    var originalRequest: String?
    var feedback: String?
    var explanation: String?
    var changeId: String?
    var file: String?
    var checkedCopy = false
    var receiptIDs: Set<UUID> = []
}

struct PlanEditor: View {
    let root: String
    @Binding var plan: Fields
    @State var planDraft: String
    var originalRequest: String?
    var feedback: String?
    var explanation: String?
    var changeId: String?
    var file: String?
    var checkedCopy = false
    let saved: () -> Void
    @State private var rememberInputs = false
    @State private var remember = false
    @State private var forget = false
    @State private var planError = ""
    private enum Mode { case editing, stale, comparing }
    @State private var mode = Mode.editing
    @Environment(\.dismiss) private var dismiss
    private var planText: String { plan["text"] ?? "" }

    private func comparePlan() {
        let latest = call(["op": "read_plan", "root": root])
        if let message = latest["error"] { planError = message; return }
        rememberInputs = false
        remember = false
        forget = false
        plan = latest
        planError = ""
        mode = .comparing
    }

    private func savePlan() {
        let comparison = remember ? (changeId ?? "keep") : (forget ? "none" : "keep")
        let result = call(["op": "save_plan", "comparison": comparison, "rememberInputs": remember && rememberInputs ? "yes" : "no", "root": root, "text": planDraft,
                           "revision": plan["revision"] ?? ""])
        if let message = result["error"] {
            planError = message
            if result["conflict"] == "stale" { mode = .stale }
            return
        }
        plan = result
        saved()
        dismiss()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Project plan").font(.title2.bold())
            Text("Save locally on this Mac. Remove anything private. Nothing is sent or approved.")
            if mode == .comparing {
                Text("Saved version").font(.headline)
                ScrollView {
                    Text(verbatim: planText.isEmpty ? "No saved plan" : planText)
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.padding(8).frame(height: 110).background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
                Text("Your draft").font(.headline)
            }
            if let file, let changeId, !changeId.isEmpty {
                Toggle("Remember this edit for comparison", isOn: $remember)
                    .onChange(of: remember) { rememberInputs = false }
                if checkedCopy && remember {
                    Toggle("Remember the latest copy check for each suite", isOn: $rememberInputs)
                    Text("Saves each suite, exit outcome and combined input fingerprint. No additional reads.").font(.callout)
                }
                Text(verbatim: file + " · Saves the listed paths, project identity and SHA-256 fingerprints locally. No file contents attached.").font(.callout).textSelection(.enabled)
            }
            if let previous = plan["comparison"] {
                if remember {
                    Text(verbatim: "Replaces the saved comparison for " + previous)
                } else {
                    Toggle(isOn: $forget) { Text(verbatim: "Remove saved comparison for " + previous) }
                }
            }
            HStack {
                if let originalRequest {
                    Button("Include original edit request") {
                        planDraft += "\nRequested change\n" + originalRequest
                    }.disabled(planDraft.contains(originalRequest))
                }
                if let feedback {
                    Button("Include earlier feedback") {
                        planDraft += "\n\nEarlier feedback on proposals (may be stale)\n" + feedback
                    }.disabled(planDraft.contains(feedback))
                }
                if let explanation {
                    Button("Include Qwen’s explanation") {
                        planDraft += "\n\nQwen’s explanation (unverified)\n" + explanation
                    }.disabled(planDraft.contains(explanation))
                }
            }
            TextEditor(text: $planDraft).font(.body).padding(10)
                .background(.background, in: RoundedRectangle(cornerRadius: 8))
                .accessibilityLabel("Plan text")
            Text(verbatim: plan["path"] ?? "").textSelection(.enabled)
                .foregroundStyle(.secondary).font(.caption)
            if !planError.isEmpty { Text(planError).foregroundStyle(.red) }
            HStack {
                if !planText.isEmpty && mode != .stale { Text("Replaces the saved version.").foregroundStyle(.secondary) }
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                if mode == .stale {
                    Button("Compare with saved plan", action: comparePlan).buttonStyle(.borderedProminent)
                } else {
                    Button(planText.isEmpty ? "Save plan" : "Replace plan", action: savePlan)
                        .buttonStyle(.borderedProminent)
                        .disabled((planDraft == planText && !remember && !forget) || planDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }.padding(24).frame(width: 625, height: mode == .comparing ? 645 : (checkedCopy ? 600 : 520))
    }

}

struct PlanOverview<Actions: View>: View {
    let planText: String
    @ViewBuilder let actions: () -> Actions

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Label("Saved plan", systemImage: "bookmark.fill").font(.headline)
            Text("Local note · Files and checks may have changed since you saved it.")
                .font(.callout).foregroundStyle(.secondary)
            ScrollView {
                Text(verbatim: planText).lineSpacing(4).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            actions()
            Text("Build from plan includes this note for review. Build and Maintain leave it out.")
                .font(.caption).foregroundStyle(.secondary)
        }.padding(16).background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
    }
}

extension EnvironmentValues {
    @Entry var cargoProject: Bool = false
}

// Match the paths copied into a Cargo check. Rust still validates every
// actual input at preview and launch.
func isCargoInput(_ path: String) -> Bool {
    if ["Cargo.toml", "Cargo.lock", "build.rs"].contains(path) { return true }
    return (path.hasSuffix(".rs") || path.hasSuffix(".sb")) &&
        ["src/", "tests/", "examples/", "benches/"].contains(where: path.hasPrefix)
}

func offersCargoCheck(_ files: String) -> Bool {
    files.components(separatedBy: "\n").contains(where: isCargoInput)
}

struct PlanComparison: View {
    let root: String
    @Environment(\.cargoProject) private var cargoProject
    let file: String
    let revision: String
    let cargoCheck: String?
    let swiftCheck: String?
    let reviewTests: (Fields) -> Void
    @State private var observations: Fields = [:]
    @State private var matched = false
    @Environment(\.dismiss) private var dismiss
    @State private var result = ""

    private func check(_ summary: String, swift: Bool) -> some View {
        let kind = swift ? "swift" : "cargo"
        return VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: summary).bold().textSelection(.enabled)
            Text(swift
                 ? "Visible Swift files, up to one bridging header and any proposed files in the tests subfolder."
                 : "Cargo.toml, Cargo.lock, optional build.rs and visible .rs and .sb files under src, tests, examples and benches.")
                .font(.callout)
            Button(swift ? "Compare Swift inputs" : "Compare Cargo inputs") {
                let reply = call(["op":"compare_inputs", "root":root, "file":file, "revision":revision, "kind":kind])
                if let status = reply["status"], reply["error"] == nil {
                    observations[kind] = status
                } else {
                    matched = false
                    observations = [:]
                    result = reply["error"] ?? "Comparison unavailable. Compare locally to try again."
                }
            }
            if let status = observations[kind] {
                Text(verbatim: status).font(.callout).textSelection(.enabled)
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(file.contains("\n") ? "Compare saved files" : "Compare saved file").font(.title2.bold())
            Text(verbatim: root).foregroundStyle(.secondary).textSelection(.enabled)
            Text(verbatim: file).font(.body.monospaced()).textSelection(.enabled)
            Text("Read the listed files locally and compare their contents with the saved fingerprints. Nothing is sent, written or run.")
            if !result.isEmpty {
                Text(verbatim: result).bold().textSelection(.enabled)
                Text("The comparison covers only the listed files at the time of reading. It does not verify the plan or test the project.").foregroundStyle(.secondary)
            }
            if matched, cargoCheck != nil || swiftCheck != nil {
                Divider()
                Text("Saved copy checks · historical").font(.headline)
                Text("Each comparison reads up to 512 entries and 8 MiB locally. Tools and dependencies are excluded. A match can include a failed check.")
                    .font(.callout).foregroundStyle(.secondary)
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        if let cargoCheck { check(cargoCheck, swift: false) }
                        if let swiftCheck { check(swiftCheck, swift: true) }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(maxHeight: 260)
            }
            HStack {
                Spacer()
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
                if matched && cargoProject && offersCargoCheck(file) {
                    Button("Review Cargo tests…") {
                        let preview = call(["op":"check_preview", "root":root, "suite":"library",
                                            "changeId":"", "linkedFile":file, "planRevision":revision])
                        if let error = preview["error"] {
                            matched = false
                            result = "No check ran. " + error
                        } else {
                            reviewTests(preview)
                        }
                    }
                }
                Button("Compare locally") {
                    observations = [:]
                    let reply = call(["op":"compare_plan", "root":root, "file":file, "revision":revision])
                    matched = reply["matches"] == "true"
                    result = reply["status"] ?? reply["error"] ?? "Comparison unavailable."
                }.buttonStyle(.borderedProminent)
            }
        }.padding(24).frame(width: 565)
    }
}

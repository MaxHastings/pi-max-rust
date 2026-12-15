import SwiftUI

// The workspace owns one review, including while its sheets are changing.
// A quit request may open a preview, but cannot authorize storage itself.
@MainActor
final class ReviewQuit: NSObject, NSApplicationDelegate, ObservableObject {
    var pending: () -> Bool = { false }
    var reviewWorkspace: () -> Bool = { false }
    private var confirmed = false
    @Published private(set) var request = 0
    @Published private(set) var finishing = false

    func intercept() -> Bool {
        if confirmed { return false }
        if pending() {
            request += 1
            return true
        }
        // A different editor or check may still own its own unsaved work.
        if NSApp.windows.contains(where: { $0.isVisible && $0.sheetParent != nil }) {
            NSSound.beep()
            return true
        }
        return reviewWorkspace()
    }

    func quitConfirmed() {
        DispatchQueue.main.async {
            self.confirmed = true
            NSApp.terminate(nil)
            self.confirmed = false
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        intercept() ? .terminateCancel : .terminateNow
    }

    // AppKit can refuse termination until both sheets have closed.
    func finish() { finishing = true }

    func afterReview() {
        guard finishing else { return }
        finishing = false
        DispatchQueue.main.async { NSApp.terminate(nil) }
    }

    func requireReview() {
        let alert = NSAlert()
        alert.messageText = "Return to the proposal before quitting"
        alert.informativeText = "Close the check or request first so you can decide what to keep."
        alert.runModal()
    }
}

enum PauseAction: Identifiable {
    case pause, quit
    var id: Self { self }
}

private struct CorrectionPreview: View {
    let fields: Fields

    var body: some View {
        if let repair = CheckRepair.saved(fields) {
            VStack(alignment: .leading, spacing: 6) {
                Text("\(repair.tool) failure · may be stale").bold()
                Text(verbatim: repair.excerpt).font(.caption.monospaced())
                Divider()
            }.textSelection(.enabled)
        } else if let file = fields["correctionFile"] {
            VStack(alignment: .leading, spacing: 6) {
                Text(verbatim: "Correction · " + file).bold()
                if let reason = fields["correctionFailure"] {
                    Text("Previous proposal retired. A new correction is required.").foregroundStyle(.orange)
                    Text(verbatim: reason)
                }
                if fields["diffOnly"] == "yes" {
                    Text("Limited to the diff and its context").foregroundStyle(.secondary)
                }
                Text(verbatim: fields["correctionNote"] ?? "")
                if let excerpt = fields["checkExcerpt"], !excerpt.isEmpty {
                    Text("Selected check output · may be stale").bold()
                    Text(verbatim: excerpt).font(.caption.monospaced())
                }
                Divider()
            }.font(.callout).textSelection(.enabled)
        }
    }
}

struct PauseReview: View {
    let action: PauseAction
    let otherWork: Bool
    let root: String
    let fields: Fields
    let correction: Fields
    let turn: String
    let conversation: String
    let history: String
    let finish: (Bool, Bool) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var status: Fields = [:]
    @State private var includeEarlier = false
    @State private var keepExcerpt = false
    @State private var keepSources = true
    @State private var error = ""

    private var transcript: String { includeEarlier ? conversation : turn }
    private var occupied: Bool { status["occupied"] == "yes" }

    private var selectedCorrection: Fields {
        var selected = correction
        if !keepExcerpt {
            selected["checkExcerpt"] = nil
            selected["repairSuite"] = nil
            selected["repairExcerpt"] = nil
        }
        selected["keepExcerpt"] = keepExcerpt ? "yes" : "no"
        return selected
    }

    private var saveTitle: String {
        if action == .quit && !otherWork { return occupied ? "Replace paused review and quit" : "Save and quit" }
        return occupied ? "Replace paused review" : "Save and pause"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(action == .quit ? "Save this review on this Mac before quitting?" : "Pause this review on this Mac?").font(.title2.bold())
            Text("Keep the full proposed file contents, file identities and hashes, request, feedback, explanations, check summaries and the text below in a local, unencrypted file. This may include private source. No project changes or model requests.")
            Text(verbatim: status["location"] ?? "").font(.caption).textSelection(.enabled)
            if let task = SavedTask.decode(fields["resumeSources"]) {
                Toggle("Save the task’s \(task.paths.count) source paths and edit limits for next time", isOn: $keepSources)
                    .help("No additional file contents are saved. Continuing requires a fresh preview and Start.")
            }
            if conversation != turn {
                Toggle("Include earlier conversation turns", isOn: $includeEarlier)
            }
            if let repair = CheckRepair.saved(correction) {
                Toggle("Keep the \(repair.tool) failure excerpt for Fix & recheck", isOn: $keepExcerpt)
            } else if let excerpt = correction["checkExcerpt"], !excerpt.isEmpty {
                Toggle("Also keep selected check output on this Mac", isOn: $keepExcerpt)
            }
            ScrollView {
                CorrectionPreview(fields: selectedCorrection)
                Text(verbatim: transcript).font(.callout).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.padding(8).background(.background)
            Text("Reopening requires the same original files. Earlier file access, model context and approvals expire. Sending a correction requires a fresh review.").font(.callout)
            if occupied { Text("This replaces the other paused review for this project.").foregroundStyle(.orange) }
            if action == .quit && otherWork {
                Text("Pausing or discarding closes this proposal now. You can then choose what other work to keep before quitting.")
                    .fontWeight(.medium)
            }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                if action == .quit {
                    Button(otherWork ? "Discard proposal now" : "Quit without saving", role: .destructive) { finish(false, false) }
                }
                Spacer()
                Button(action == .quit ? "Keep reviewing" : "Back") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(saveTitle) {
                    var input = ["op":"pause_review", "root":root, "review":fields["review"] ?? "",
                                 "revision":status["revision"] ?? "", "replace":occupied ? "yes" : "no",
                                 "transcript":transcript, "history":history]
                    if keepSources { input["keepSources"] = fields["resumeSources"] }
                    let result = call(input.merging(selectedCorrection) { original, _ in original })
                    if let issue = result["error"] { error = issue }
                    else { finish(true, includeEarlier) }
                }.disabled(status["revision"] == nil)
            }
        }.padding(22).frame(width: 590, height: 520)
        .onAppear {
            status = call(["op":"paused_status", "root":root])
            error = status["error"] ?? ""
        }
    }
}

struct OpenPausedReview: View {
    let root: String
    let back: () -> Void
    let finish: (Fields?) -> Void
    @State private var saved: Fields = [:]
    @State private var error = ""
    @State private var forgetting = false
    @State private var expanded = false

    private func inspect(details: Bool) {
        let result = call(["op":"inspect_paused", "root":root, "summary":details ? "no" : "yes"])
        if let issue = result["error"] { error = issue; return }
        saved = result
        expanded = details
        error = ""
    }

    private func decide(_ op: String) {
        let result = call(["op":op, "root":root, "files":saved["files"] ?? "", "revision":saved["revision"] ?? ""])
        if let issue = result["error"] { error = issue }
        else { finish(op == "resume_paused" ? result : nil) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label("Paused review", systemImage: "pause.circle").font(.title3.bold())
                Spacer()
                Button("Not now", action: back).buttonStyle(.plain).foregroundStyle(.secondary)
            }
            if let status = saved["status"] { Text(verbatim: status).fontWeight(.medium) }
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text(verbatim: saved["files"] ?? "").font(.body.monospaced()).textSelection(.enabled)
                    if expanded {
                        CorrectionPreview(fields: saved)
                        Text(verbatim: saved["transcript"] ?? "").font(.callout).textSelection(.enabled)
                    }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.frame(minHeight: 44, maxHeight: expanded ? .infinity : 62)
            Text("Resume checks these files locally and moves the saved copy into this window. Pause again to keep it. Earlier checks are historical. Nothing is sent or applied.")
                .foregroundStyle(.secondary).font(.callout).fixedSize(horizontal: false, vertical: true)
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                Button(expanded ? "Hide details" : "Saved conversation") { inspect(details: !expanded) }.buttonStyle(.link)
                if expanded { Button("Forget…", role: .destructive) { forgetting = true } }
                Spacer()
                Button("Resume review") { decide("resume_paused") }
                    .disabled(saved["revision"] == nil).buttonStyle(.borderedProminent)
            }
        }.frame(maxWidth: 610).padding(24)
        .onAppear { inspect(details: false) }
        .alert("Forget this paused review and its saved conversation?", isPresented: $forgetting) {
            Button("Cancel", role: .cancel) {}
            Button("Forget paused review", role: .destructive) { decide("forget_paused") }
        }
    }
}

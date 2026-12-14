import SwiftUI

struct PauseReview: View {
    let root: String
    let fields: Fields
    let turn: String
    let conversation: String
    let history: String
    let finish: () -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var status: Fields = [:]
    @State private var includeEarlier = false
    @State private var error = ""

    private var transcript: String { includeEarlier ? conversation : turn }
    private var occupied: Bool { status["occupied"] == "yes" }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Pause this review on this Mac?").font(.title2.bold())
            Text("Keep the full proposed file contents, file identities and hashes, request, feedback, explanations, check summaries and the text below in a local, unencrypted file. This may include private source. No project changes or model requests.")
            Text(verbatim: status["location"] ?? "").font(.caption).textSelection(.enabled)
            if conversation != turn {
                Toggle("Include earlier conversation turns", isOn: $includeEarlier)
            }
            ScrollView {
                Text(verbatim: transcript).font(.callout).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.padding(8).background(.background)
            Text("Reopening requires the same original files. Earlier file access, model context and approvals expire. Unsaved correction drafts are excluded.").font(.callout)
            if occupied { Text("This replaces the other paused review for this project.").foregroundStyle(.orange) }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                Spacer()
                Button("Back") { dismiss() }.keyboardShortcut(.cancelAction)
                Button(occupied ? "Replace paused review" : "Save and pause") {
                    let result = call(["op":"pause_review", "root":root, "review":fields["review"] ?? "",
                                       "revision":status["revision"] ?? "", "replace":occupied ? "yes" : "no",
                                       "transcript":transcript, "history":history])
                    if let issue = result["error"] { error = issue }
                    else { finish() }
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
    let finish: (Fields?) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var saved: Fields = [:]
    @State private var error = ""
    @State private var forgetting = false

    private func decide(_ op: String) {
        let result = call(["op":op, "root":root, "files":saved["files"] ?? "", "revision":saved["revision"] ?? ""])
        if let issue = result["error"] { error = issue }
        else { finish(op == "resume_paused" ? result : nil) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Paused review").font(.title2.bold())
            Text(verbatim: saved["files"] ?? "").font(.headline.monospaced()).textSelection(.enabled)
            ScrollView {
                Text(verbatim: saved["transcript"] ?? "").font(.callout).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.padding(8).background(.background)
            Text("Move to review reads the listed project files locally and checks their identity and contents. On success the saved copy is cleared. Pause again before leaving to keep it.")
            Text("Earlier checks are historical. Nothing is sent, executed or applied.").font(.callout.bold())
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                Button("Forget…") { forgetting = true }.disabled(saved["revision"] == nil)
                Spacer()
                Button("Back") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Move to review") { decide("resume_paused") }
                    .disabled(saved["revision"] == nil).buttonStyle(.borderedProminent)
            }
        }.padding(22).frame(width: 600, height: 515)
        .onAppear {
            saved = call(["op":"inspect_paused", "root":root])
            error = saved["error"] ?? ""
        }
        .alert("Forget this paused review and its saved conversation?", isPresented: $forgetting) {
            Button("Cancel", role: .cancel) {}
            Button("Forget paused review", role: .destructive) { decide("forget_paused") }
        }
    }
}

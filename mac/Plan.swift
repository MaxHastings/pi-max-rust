import SwiftUI

struct PlanDraft: Identifiable {
    let id = UUID()
    let text: String
    var originalRequest: String?
}

struct PlanEditor: View {
    let root: String
    @Binding var plan: Fields
    @State var planDraft: String
    var originalRequest: String?
    @State private var planError = ""
    private enum Mode { case editing, stale, comparing }
    @State private var mode = Mode.editing
    @Environment(\.dismiss) private var dismiss
    private var planText: String { plan["text"] ?? "" }

    private func comparePlan() {
        let latest = call(["op": "read_plan", "root": root])
        if let message = latest["error"] { planError = message; return }
        plan = latest
        planError = ""
        mode = .comparing
    }

    private func savePlan() {
        let result = call(["op": "save_plan", "root": root, "text": planDraft,
                           "revision": plan["revision"] ?? ""])
        if let message = result["error"] {
            planError = message
            if result["conflict"] == "stale" { mode = .stale }
            return
        }
        plan = result
        dismiss()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Project plan").font(.title2.bold())
            Text("Saving keeps only your draft on this Mac. Remove anything private. Nothing is sent or approved.")
            if mode == .comparing {
                Text("Saved version").font(.headline)
                ScrollView {
                    Text(verbatim: planText.isEmpty ? "No saved plan" : planText)
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }.padding(8).frame(height: 110).background(.quaternary, in: RoundedRectangle(cornerRadius: 8))
                Text("Your draft").font(.headline)
            }
            if let originalRequest {
                Button("Include original edit request") {
                    planDraft += "\nRequested change\n" + originalRequest
                }.disabled(planDraft.contains(originalRequest))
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
                        .disabled(planDraft == planText || planDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }.padding(24).frame(width: 625, height: mode == .comparing ? 560 : 475)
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

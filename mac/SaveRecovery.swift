import SwiftUI

struct SaveRecovery: View {
    let root: String
    let finish: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var saved: Fields = [:]
    @State private var report: Fields = [:]
    @State private var error = ""
    @State private var clearing = false
    @State private var showFile = false

    private func request(_ op: String) {
        var input = saved
        input["op"] = op
        input["root"] = root
        if op == "finish_save" {
            input.merge(report) { _, value in value }
            input["approveRemaining"] = "yes"
        }
        let result = call(input)
        if let problem = result["error"] {
            error = problem
            report = [:]
        } else if op == "compare_save" {
            report = result
            error = ""
            showFile = false
        } else if let status = result["status"] {
            let detail = [report["summary"], report["warning"], report["diff"], status]
                .compactMap { $0 }.joined(separator: "\n\n")
            finish(detail, status)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Unfinished two-file save").font(.title2.bold())
            Text(verbatim: saved["files"] ?? "").font(.body.monospaced()).textSelection(.enabled)
            Text("Compare reads only these files locally. It does not run commands, contact the model or change either file.")
            if let summary = report["summary"] {
                Text(verbatim: summary).fontWeight(.medium).textSelection(.enabled)
                if let warning = report["warning"] { Text(verbatim: warning).foregroundStyle(.red) }
                if let remaining = report["remaining"] {
                    Text(verbatim: "Remaining change · " + remaining).font(.headline)
                    Picker("Show", selection: $showFile) {
                        Text("Changes").tag(false)
                        Text("Proposed file").tag(true)
                    }.pickerStyle(.segmented).frame(width: 300)
                    ScrollView([.horizontal, .vertical]) {
                        Text(verbatim: report[showFile ? "proposed" : "diff"] ?? "")
                            .font(.callout.monospaced()).textSelection(.enabled).padding()
                    }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).background(.background)
                    Text("Apply rechecks both files and writes only the remaining change. No tests will run.")
                } else {
                    Text("Nothing can be applied from this record. Inspect any differences before continuing. Clearing the record leaves both project files as they are.")
                }
            } else {
                Text(saved["draft"] == "yes" ? "The second draft was kept. You can review it if the first save matches and the second original is intact." : "Only filenames and fingerprints were kept. No draft is available to apply.")
            }
            Spacer(minLength: 0)
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                Button("Clear record…") { clearing = true }.disabled(saved["revision"] == nil)
                Spacer()
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Compare both locally") { request("compare_save") }.disabled(saved["revision"] == nil)
                if report["remaining"] != nil {
                    Button("Apply remaining change") { request("finish_save") }.buttonStyle(.borderedProminent)
                }
            }
        }.padding(22).frame(width: 700, height: 565)
        .onAppear {
            saved = call(["op":"inspect_save", "root":root])
            error = saved["error"] ?? ""
        }
        .alert("Clear this recovery record and any remaining draft?", isPresented: $clearing) {
            Button("Cancel", role: .cancel) {}
            Button("Clear recovery record", role: .destructive) { request("clear_save") }
        } message: {
            Text("The project files will stay as they are.")
        }
    }
}

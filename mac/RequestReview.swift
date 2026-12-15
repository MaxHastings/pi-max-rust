import SwiftUI

struct RequestReview: View {
    let action: String
    let request: Fields
    let prompt: String
    let cancel: () -> Void
    var inspect: (() -> Void)? = nil
    var allowRepair: (() -> Void)? = nil
    let send: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Review \(action) request").font(.title2.bold())
            Text(verbatim: (request["model"] ?? "") + "\n" + (request["url"] ?? "")).textSelection(.enabled)
            Text(allowRepair == nil ? "One request over HTTP with your saved Strata credential. Check for sensitive information." : "Send once, or allow up to 3 HTTP requests with your saved Strata credential. After an invalid edit or output limit, Native may resend this request, drafts and local diagnostics. No new requests after 90 seconds. No lookups, commands or writes.")
            Group {
                switch action {
                case "Refine direction": Text("Includes only the direction in your editor. No folder listing, project files, saved plan or conversation. Review and edit the result before saving.")
                case "Revise": Text("Review the editable source and correction. This resends the instruction and attached context. Sending retires the current proposal. Review the combined diff against your original file before approving.")
                case "Edit": Text("Sends the instruction, numbered source and any selected plan, suggestion, output or excerpts shown below. A proposal starts a new conversation. Writing requires separate approval.")
                case "Ask with plan": Text("Starts a new conversation with your question and saved plan. No prior turns, Direction or automatic folder listing.")
                case "Clarification with plan": Text("Sends the saved plan, revised goal, any attached output and earlier lookup excerpts. Evidence may be stale. No new searches or changes.")
                case "Clarification": Text("Sends the revised goal, any attached output and earlier lookup excerpts. These may be stale. No new lookups, project reads or changes.")
                case "Explanation": Text("Resends the investigation question and evidence in this preview for one answer. No new lookups, file reads, or access to the original snapshot.")
                case "Ask": Text("Starts a separate conversation with only the question and material in your draft. No automatic folder listing, Direction, plan or earlier messages.")
                case "Saved conversation": Text("Includes only your question and the historical turns shown below. No current files, plan, Direction or other messages. Replies can include this context again.")
                case "Reply": Text("Resends this thread, including your new reply. No new project reads.")
                case "Discuss": Text("Includes this question and the selected turn, which may contain earlier diffs or unsent notes. Check the text below. Replies can include it again.")
                case "Resume": Text("Starts a new thread with Direction, top-level names and your saved plan. No other messages.")
                default: Text("Starts a new thread with Direction and top-level names only. No saved plan or earlier messages.")
                }
            }.font(.callout)
            ScrollView {
                Text(verbatim: prompt).font(.system(.body, design: .monospaced)).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading).padding()
            }.background(.background)
            if inspect != nil {
                Text("Inspect sources opens a read-only investigation without sending this request.").font(.callout)
            }
            HStack {
                if let inspect { Button("Inspect sources…", action: inspect) }
                Spacer()
                Button(action == "Revise" ? "Back to change" : action.hasPrefix("Clarification") ? "Back" : "Cancel", action: cancel).keyboardShortcut(.cancelAction)
                if let allowRepair {
                    Button("Send once", action: send)
                    Button("Allow repairs", action: allowRepair).buttonStyle(.borderedProminent)
                } else {
                    Button("Send", action: send).buttonStyle(.borderedProminent)
                }
            }
        }.padding(24).frame(width: 710, height: 510)
    }
}

struct FileLookupReview: View {
    let request: Fields
    let prompt: String
    let source: String
    let cancel: () -> Void
    let send: () -> Void
    @State private var showFile = false
    private var correction: Bool { request["revision"] == "yes" }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(correction ? "Review correction with file lookups" : "Review edit with file lookups").font(.title2.bold())
            Text(verbatim: (request["model"] ?? "") + "\n" + (request["url"] ?? "")).textSelection(.enabled)
            Text(verbatim: request["file"] ?? "").font(.headline).textSelection(.enabled)
            Text("Qwen may request any lines from this entire file, including private data. Check the snapshot before sharing.").bold()
            if correction {
                Text("Lookups are read-only. Only editable source in the first request can change. Sending retires the previous proposal. A new diff needs fresh approval.").bold()
            } else if request["readEdits"] == "yes" {
                Text("Proposals may also change lines returned by reads. Search hits alone do not expand the focus. Corrections can include these read lines. Review the entire diff before approving a write.").bold()
            } else {
                Text("Only the original focused range can be changed, with separate approval.").bold()
            }
            Text("Up to 3 lookups and 4 HTTP requests with your Strata credential. Each request may repeat the first prompt and lookup results, up to 16,000 bytes. No new requests after 90 seconds. No commands.")
            Picker("Review", selection: $showFile) {
                Text("First request").tag(false)
                Text("Entire file").tag(true)
            }.pickerStyle(.segmented)
            ScrollView {
                Text(verbatim: showFile ? source : prompt).font(.callout.monospaced()).textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }.background(.background).id(showFile)
            HStack {
                Spacer()
                Button(correction ? "Back to change" : "Cancel", action: cancel).keyboardShortcut(.cancelAction)
                Button("Allow file lookups and send", action: send).buttonStyle(.borderedProminent)
            }
        }.padding(22).frame(width: 740, height: 570).interactiveDismissDisabled()
    }
}

struct TaskFileCorrection: View {
    let input: Fields
    let back: () -> Void
    let send: (Fields) -> Void
    @State private var names = ""
    @State private var problem = ""
    @State private var reading = false
    @State private var preview: Fields = [:]
    @State private var files: [[String]] = []

    private func read() {
        reading = true
        let request = input
        Task {
            let result = await Task.detached { call(request) }.value
            reading = false
            guard let raw = result["files"], result["scope"] != nil, result["prompt"] != nil,
                  let rows = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)),
                  !rows.isEmpty, rows.allSatisfy({ $0.count == 2 }) else {
                _ = call(["op": "back"])
                problem = result["error"] ?? "Could not preview task files."
                return
            }
            files = rows
            preview = result
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Correct with task files").font(.title2.bold())
            if let prompt = preview["prompt"] {
                Text(verbatim: (preview["model"] ?? "") + " · " + (preview["url"] ?? "")).textSelection(.enabled)
                Text("Qwen can search and read any lines from these original files, including private data. Review the snapshots before sharing.").bold()
                let requests = preview["requests"] ?? "0"
                let budget = (Int(preview["investigationBytes"] ?? "") ?? 0).formatted()
                Text("Up to \(requests) requests in 90 seconds with your Strata credential, \(budget) bytes each. Requests may group up to four lookups and repeat the correction, results, failed drafts and validation errors.")
                Text("Only the editable lines in the first request can change. Sending retires this proposal. Review the new diff before approving. No commands or writes.")
                SnapshotPreview(files: files, prompt: prompt)
            } else {
                Text("Read the original task files again to check that they still match. No new files will be included. You can review their contents before sending anything.")
                ScrollView {
                    Text(verbatim: names).font(.callout.monospaced()).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }.background(.background)
                if !problem.isEmpty { Text(verbatim: problem).foregroundStyle(.red) }
            }
            HStack {
                Button("Back to change") {
                    _ = call(["op": "back"])
                    back()
                }.keyboardShortcut(.cancelAction)
                Spacer()
                if reading { ProgressView().controlSize(.small) }
                if files.isEmpty {
                    Button("Read task files locally", action: read).disabled(names.isEmpty)
                } else {
                    Button("Allow task lookups and send") { send(preview) }.buttonStyle(.borderedProminent)
                }
            }
        }.padding(22).frame(width: 760, height: 600).disabled(reading).interactiveDismissDisabled()
            .onAppear {
                let result = call(["op": "task_files", "scope": input["taskFiles"] ?? ""])
                names = result["names"] ?? ""
                problem = result["error"] ?? ""
            }
    }
}

struct DirectionRefinement: View {
    let original: String
    let request: Fields
    let apply: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var running = false
    @State private var problem = ""
    @State private var question: String?
    @State private var draft = ""

    private func send() {
        guard let prompt = request["prompt"], !running else { return }
        running = true
        Task {
            let result = await Task.detached {
                call(["op":"send", "scope":"direction", "prompt":prompt])
            }.value
            guard running else { return }
            running = false
            if let text = result["direction"] {
                draft = text
                question = result["question"] ?? ""
            } else {
                problem = result["error"] ?? "Could not read the draft."
            }
        }
    }

    var body: some View {
        Group {
            if running {
                VStack(spacing: 16) {
                    ProgressView("Refining direction…")
                    Button("Stop refinement") {
                        if call(["op":"stop"])["error"] == nil {
                            running = false
                            problem = "Stopped locally. Qwen may still finish the request."
                        }
                    }
                }.frame(width: 710, height: 510)
            } else if !problem.isEmpty {
                VStack(spacing: 16) {
                    Text(verbatim: problem).textSelection(.enabled)
                    Button("Keep original") { dismiss() }.keyboardShortcut(.cancelAction)
                }.padding().frame(width: 520)
            } else if question == nil {
                RequestReview(action: "Refine direction", request: request, prompt: request["prompt"] ?? "",
                    cancel: {
                        _ = call(["op":"cancel"])
                        dismiss()
                    }, send: send)
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Review direction").font(.title2.bold())
                    Text("Original").font(.headline)
                    ScrollView {
                        Text(verbatim: original).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.frame(maxHeight: 100)
                    if let question, !question.isEmpty {
                        Text("Decision to consider").font(.headline)
                        ScrollView {
                            Text(verbatim: question).textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }.frame(maxHeight: 100)
                    }
                    Text("Edit the draft to reflect your decisions. You can undo it before saving.")
                    TextEditor(text: $draft).font(.body).accessibilityLabel("Refined direction")
                    HStack {
                        Spacer()
                        Button("Keep original") { dismiss() }.keyboardShortcut(.cancelAction)
                        Button("Use draft") { apply(draft); dismiss() }.buttonStyle(.borderedProminent)
                            .disabled(draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }
                }.padding(24).frame(width: 710, height: 510)
            }
        }.interactiveDismissDisabled()
    }
}

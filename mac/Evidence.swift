import SwiftUI

private enum Source: String, CaseIterable {
    case folder, outline, find, lines

    var label: String {
        switch self {
        case .folder: "Folder names"
        case .outline: "Outline"
        case .find: "Find text"
        case .lines: "Line range"
        }
    }

    var help: String {
        switch self {
        case .folder: "List one folder without opening files. Skips links, hidden entries and target. Leave blank for the project root."
        case .outline: "Read one Markdown or Rust file under 1 MiB for headings or declaration names."
        case .find: "Read one text file under 1 MiB. Show up to 10 lines containing this exact text, matching case."
        case .lines: "Read one text file under 1 MiB. Show 1 to 10 consecutive lines, numbered from 1."
        }
    }
}

struct EvidenceEditor: View {
    let root: String
    @Binding var answer: String
    @Environment(\.dismiss) private var dismiss
    @State private var source = Source.folder
    @State private var file = ""
    @State private var folder = ""
    @State private var query = ""
    @State private var preview = ""
    @State private var error = ""
    private var needsQuery: Bool { source == .find || source == .lines }

    private func reset() {
        preview = ""
        error = ""
    }

    private func read() {
        let result = call(["op": source.rawValue, "root": root, "query": query,
                           "file": source == .folder ? folder : file])
        preview = result["text"] ?? ""
        error = result["error"] ?? ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Project files").font(.title2.bold())
            Picker("Preview", selection: $source) {
                ForEach(Source.allCases, id: \.self) { mode in
                    Text(mode.label).tag(mode)
                }
            }.pickerStyle(.segmented).labelsHidden()
                .onChange(of: source) { query = ""; reset() }
            Text(source.help)
            HStack {
                if source == .folder {
                    TextField("Project folder, e.g. src", text: $folder)
                        .accessibilityLabel("Folder path").onChange(of: folder) { reset() }
                } else {
                    TextField("Project-relative file path", text: $file)
                        .accessibilityLabel("File path").onChange(of: file) { reset() }
                }
                if needsQuery {
                    TextField(source == .find ? "Text to find" : "Lines, e.g. 12-18", text: $query)
                        .accessibilityLabel("Selection").onChange(of: query) { reset() }
                }
                Button(source == .folder ? "List names" : "Read locally", action: read)
                    .disabled((source != .folder && file.isEmpty) || (needsQuery && query.isEmpty))
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            ScrollView {
                Text(verbatim: preview).font(.system(.body, design: .monospaced))
                    .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
            }.background(.background)
            Text("Check for private information. Add only what you want to your editable reply. Nothing leaves this Mac until you review the request and choose Send.")
                .foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Add to reply") {
                    answer += (answer.isEmpty ? "" : "\n\n") + preview
                    dismiss()
                }.disabled(preview.isEmpty).buttonStyle(.borderedProminent)
            }
        }.padding(24).frame(width: 690, height: 510)
    }
}

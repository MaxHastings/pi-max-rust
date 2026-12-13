import SwiftUI

private enum Source: String, CaseIterable {
    case folder, locate, outline, find, lines

    var label: String {
        switch self {
        case .folder: "Folder names"
        case .locate: "Find in folder"
        case .outline: "Outline"
        case .find: "Find text"
        case .lines: "Line range"
        }
    }

    var help: String {
        switch self {
        case .folder: "List one folder without opening files. Skips links, hidden entries and target. Leave blank for the project root."
        case .locate: "Search files under 1 MiB in this folder and its subfolders. Skips links, hidden entries and target. Type . for the whole project. Only paths and line numbers appear."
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
    @State private var suffix = ""
    @State private var matchCase = false
    @State private var searching = false
    @State private var locations: [String] = []
    @State private var selectedLine = ""
    @State private var preview = ""
    @State private var error = ""
    private var needsQuery: Bool { source == .find || source == .lines || source == .locate }

    private func reset() {
        preview = ""
        locations = []
        error = ""
    }

    private var usesFolder: Bool { source == .folder || source == .locate }
    private var readLabel: String {
        switch source {
        case .folder: "List names"
        case .locate: "Search locally"
        default: "Read locally"
        }
    }

    private func read() {
        let input = ["op": source.rawValue, "root": root, "query": query,
                     "file": usesFolder ? folder : file, "suffix": suffix, "matchCase": String(matchCase)]
        reset()
        searching = true
        Task {
            let result = await Task.detached { call(input) }.value
            searching = false
            error = result["error"] ?? ""
            if let hits = result["locations"] {
                locations = hits.components(separatedBy: "\n")
                preview = "Local matches (locations only):\n" + hits
            } else {
                preview = result["text"] ?? ""
            }
        }
    }

    private func select(_ location: String) {
        guard let split = location.lastIndex(of: ":") else { return }
        file = String(location[..<split])
        selectedLine = String(location[location.index(after: split)...])
        source = .lines
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Project files").font(.title2.bold())
            Picker("Preview", selection: $source) {
                ForEach(Source.allCases, id: \.self) { mode in
                    Text(mode.label).tag(mode)
                }
            }.pickerStyle(.segmented).labelsHidden()
                .onChange(of: source) { query = selectedLine; selectedLine = ""; reset() }
            Text(source.help)
            HStack {
                if usesFolder {
                    TextField("Project folder, e.g. src", text: $folder)
                        .accessibilityLabel("Folder path").onChange(of: folder) { reset() }
                } else {
                    TextField("Project-relative file path", text: $file)
                        .accessibilityLabel("File path").onChange(of: file) { reset() }
                }
                if source == .locate {
                    TextField("Extension, e.g. rs", text: $suffix)
                        .accessibilityLabel("Extension").onChange(of: suffix) { reset() }
                }
                if needsQuery {
                    TextField(source == .lines ? "Lines, e.g. 12-18" : "Text to find", text: $query)
                        .accessibilityLabel("Selection").onChange(of: query) { reset() }
                }
                Button(readLabel, action: read)
                    .disabled((!usesFolder && file.isEmpty) || (needsQuery && query.isEmpty)
                              || (source == .locate && (folder.isEmpty || suffix.isEmpty)))
            }
            if source == .locate {
                Toggle("Match case", isOn: $matchCase)
                    .onChange(of: matchCase) { reset() }
                    .help("When off, A–Z and a–z match. The extension always matches exactly.")
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            if searching { ProgressView("Reading locally…") }
            if !locations.isEmpty {
                Text("Choose a location to set a line range, or add just the locations to your draft.")
                    .font(.callout)
            }
            ScrollView {
                if locations.isEmpty {
                    Text(verbatim: preview).font(.system(.body, design: .monospaced))
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
                } else {
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(locations, id: \.self) { hit in
                            Button { select(hit) } label: { Text(verbatim: hit) }
                                .buttonStyle(.link).font(.system(.body, design: .monospaced))
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading).padding()
                }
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
        }.padding(24).frame(width: 705, height: 510).disabled(searching)
            .interactiveDismissDisabled(searching)
    }
}

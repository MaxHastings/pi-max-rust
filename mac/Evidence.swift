import SwiftUI

private enum Source: String, CaseIterable {
    case folder, locate, outline, find, lines, tail

    var label: String {
        switch self {
        case .folder: "Folder names"
        case .locate: "Find in folder"
        case .outline: "Outline"
        case .find: "Find text"
        case .lines: "Line range"
        case .tail: "Last 10 lines"
        }
    }

    var help: String {
        switch self {
        case .folder: "List one folder without opening files. Skips links, hidden entries and target. Leave blank for the project root."
        case .locate: "Search files under 1 MiB in this folder and its subfolders. Skips links, hidden entries and target. Type . for the whole project. Choose a match to read nearby lines locally, then Line range to adjust."
        case .outline: "Read one Markdown or Rust file under 1 MiB for headings or declaration names."
        case .find: "Read one text file under 1 MiB. Show up to 10 lines containing this exact text, matching case."
        case .tail: "Read the last ten lines of a project text file under 1 MiB. Use Line range for earlier details or a smaller selection."
        case .lines: "Read one text file under 1 MiB. Show 1 to 10 consecutive lines, numbered from 1."
        }
    }
}

struct EvidenceSelection: Identifiable {
    let id = UUID()
    var fixFile: String?
    var originalRequest: String?
    var suffix = ""
    var query = ""
}

private struct Excerpt: Hashable {
    let text: String
    let file: String?
}

struct EvidenceEditor: View {
    let root: String
    let fixing: Bool
    let add: (String, [String]) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var source = Source.folder
    @State private var file = ""
    @State private var folder = ""
    @State private var query = ""
    @State private var suffix = ""
    @State private var matchCase = false
    @State private var searching = false
    @State private var locations: [String] = []
    @State private var selected = ""
    @State private var excerpts: [Excerpt] = []
    @State private var showingExcerpts = false
    @State private var preview = ""
    @State private var error = ""
    private var needsQuery: Bool { source == .find || source == .lines || source == .locate }

    init(root: String, selection: EvidenceSelection, add: @escaping (String, [String]) -> Void) {
        self.root = root
        self.add = add
        fixing = selection.fixFile != nil
        _source = State(initialValue: fixing ? .tail : selection.query.isEmpty ? .folder : .locate)
        _query = State(initialValue: selection.query)
        _suffix = State(initialValue: selection.suffix)
    }

    private func reset() {
        preview = ""
        selected = ""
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

    private func read(_ hit: String = "") {
        let input = ["op": hit.isEmpty ? source.rawValue : "context", "location": hit, "root": root, "query": query,
                     "file": usesFolder ? folder : file, "suffix": suffix, "matchCase": String(matchCase)]
        if hit.isEmpty { locations = [] }
        selected = hit
        preview = ""
        error = ""
        searching = true
        Task {
            let result = await Task.detached { call(input) }.value
            searching = false
            error = result["error"] ?? ""
            if let hits = result["locations"] {
                locations = hits.components(separatedBy: "\n")
            } else {
                preview = result["text"] ?? ""
            }
        }
    }

    private var previewPane: some View {
        ScrollView {
            Text(verbatim: preview).font(.system(.callout, design: .monospaced))
                .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding(12)
        }.background(.background).id(preview)
    }

    private var results: some View {
        HStack(spacing: 10) {
            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(locations, id: \.self) { hit in
                        Button { read(hit) } label: {
                            Text(verbatim: hit).font(.system(.callout, design: .monospaced))
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(6).contentShape(Rectangle())
                                .background(selected == hit ? Color.accentColor.opacity(0.16) : .clear,
                                            in: RoundedRectangle(cornerRadius: 5))
                        }.buttonStyle(.plain).help("Read this match and up to four lines on either side locally")
                    }
                }.padding(6)
            }.frame(width: 240).background(.background)
            if selected.isEmpty {
                VStack(spacing: 10) {
                    Image(systemName: "text.magnifyingglass").font(.title)
                    Text("Choose a match to read it locally with up to four lines on each side.")
                    Button("Use locations only") {
                        preview = "Local matches (locations only):\n" + locations.joined(separator: "\n")
                        locations = []
                    }
                }.padding().frame(maxWidth: .infinity, maxHeight: .infinity).background(.background)
            } else {
                previewPane
            }
        }
    }

    private var keptExcerpts: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(excerpts, id: \.self) { item in
                    Button("Remove excerpt") {
                        excerpts.removeAll { $0 == item }
                        error = ""
                    }
                    Text(verbatim: item.text).font(.system(.callout, design: .monospaced))
                        .textSelection(.enabled)
                    Divider()
                }
            }.frame(maxWidth: .infinity, alignment: .leading).padding()
        }.frame(width: 520, height: 300)
            .onChange(of: excerpts) { if excerpts.isEmpty { showingExcerpts = false } }
    }

    // Only keep paths from local file previews. Never infer a target from
    // the draft, a model citation or a directory listing.
    private var current: Excerpt {
        if let split = selected.lastIndex(of: ":") {
            return Excerpt(text: preview, file: String(selected[..<split]))
        }
        return Excerpt(text: preview, file: usesFolder ? nil : file)
    }

    private var actions: some View {
        HStack {
            if !excerpts.isEmpty {
                Button("Review kept (\(excerpts.count))") { showingExcerpts = true }
                    .popover(isPresented: $showingExcerpts) { keptExcerpts }
            }
            if !preview.isEmpty {
                Button(excerpts.contains(current) ? "Kept" : "Keep excerpt") {
                    let total = excerpts.reduce(preview.utf16.count) { $0 + $1.text.utf16.count + 2 }
                    guard total <= 16_000 else {
                        error = "Excerpts exceed the request limit. Remove an excerpt or select fewer lines."
                        return
                    }
                    error = ""
                    excerpts.append(current)
                }.disabled(excerpts.contains(current))
            }
            Spacer()
            Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
            Button(excerpts.isEmpty ? (fixing ? "Use for correction" : "Add to reply") : "Add kept only") {
                let items = excerpts.isEmpty ? [current] : excerpts
                add(items.map(\.text).joined(separator: "\n\n"), items.compactMap(\.file))
                dismiss()
            }.disabled(excerpts.isEmpty && preview.isEmpty).buttonStyle(.borderedProminent)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(fixing ? "Select check output" : "Project files").font(.title2.bold())
            if fixing {
                Text("Choose an existing project log. Check for private data. Pi-Max cannot confirm when or how it was produced.")
            }
            Picker("Preview", selection: $source) {
                ForEach(Source.allCases, id: \.self) { mode in
                    Text(mode.label).tag(mode)
                }
            }.pickerStyle(.segmented).labelsHidden()
                .onChange(of: source) {
                    if source == .lines, let split = selected.lastIndex(of: ":") {
                        file = String(selected[..<split])
                        query = String(selected[selected.index(after: split)...])
                    } else {
                        query = ""
                    }
                    reset()
                }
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
                Button(readLabel) { read() }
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
            if locations.isEmpty { previewPane } else { results }
            Text(excerpts.isEmpty
                ? "Keep excerpts to combine them, or add the current preview to your draft. Nothing is sent."
                : "Only kept excerpts go into your draft. Review them for private information before sending.")
                .foregroundStyle(.secondary).font(.callout)
            actions
        }.padding(20).frame(width: 780, height: 530).disabled(searching)
            .interactiveDismissDisabled(searching)
    }
}

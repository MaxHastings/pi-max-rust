import SwiftUI

struct FileBrowser: View {
    let root: String
    @Binding var original: String?
    let review: (Fields) -> Void
    @EnvironmentObject private var quit: ReviewQuit
    let add: (String, [String]) -> Void
    let edit: (String, String) -> Void
    let close: () -> Void
    @FocusState private var filtering: Bool
    @State private var browser = ""
    @State private var folder = ""
    @State private var query = ""
    @State private var results: [[String]] = []
    @State private var count = ""
    @State private var index = ""
    @State private var page: Fields = [:]
    @State private var line = ""
    @State private var find = ""
    @State private var error = ""
    @State private var reading = false
    @State private var matched: String?
    @State private var submitted: String?

    private func list() {
        guard !reading else { return }
        let input = ["op":"browse_list", "root":root, "folder":folder, "query":query]
        reading = true
        browser = ""
        matched = nil
        submitted = nil
        count = ""
        error = ""
        page = [:]
        index = ""
        results = []
        Task {
            let response = await Task.detached { call(input) }.value
            reading = false
            browser = response["browser"] ?? ""
            if browser.isEmpty || input["query"] == query { update(response) }
        }
    }

    private func update(_ response: Fields) {
        matched = query
        error = response["error"] ?? ""
        count = response["count"] ?? ""
        if let raw = response["matches"],
           let rows = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)) {
            results = rows.filter { $0.count == 2 }
        }
        if submitted == query, let first = results.first { show("1", opening: first[0]) }
        submitted = nil
    }

    private func show(_ number: String, opening: String? = nil, term: String = "") {
        if let opening {
            page = [:]
            index = opening
            find = ""
        }
        let input = ["op":opening == nil ? "browse_page" : "browse_open",
                     "root":root, "browser":browser, "index":index, "line":number, "find":term]
        let response = call(input)
        if let problem = response["error"] { error = problem; return }
        page = response
        line = response["line"] ?? ""
        error = ""
    }

    private var paths: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("Filter by path or words", text: $query)
                .accessibilityLabel("Search project paths").focused($filtering)
                .onSubmit {
                    if reading || matched != query { submitted = query }
                    else if let first = results.first { show("1", opening: first[0]) }
                }
                .onChange(of: query) {
                    matched = nil
                    results = []
                    count = ""
                    if submitted != query { submitted = nil }
                }
                .task(id: [browser, query]) {
                    guard !browser.isEmpty, matched != query else { return }
                    let input = ["op":"browse_search", "root":root, "browser":browser, "query":query]
                    do { try await Task.sleep(for: .milliseconds(55)) } catch { return }
                    let response = await Task.detached { call(input) }.value
                    if !Task.isCancelled && input["browser"] == browser && input["query"] == query { update(response) }
                }
            if reading {
                ProgressView("Listing paths…").controlSize(.small)
            } else if !count.isEmpty {
                Text(count == "0" ? "No matching files" : "Showing \(results.count) of \(count) paths")
                    .font(.caption).foregroundStyle(.secondary)
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(results, id: \.self) { row in
                        Button { show("1", opening: row[0]) } label: {
                            Text(verbatim: row[1]).font(.callout.monospaced())
                                .multilineTextAlignment(.leading)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(6).contentShape(Rectangle())
                                .background(row[0] == index ? Color.accentColor.opacity(0.16) : .clear,
                                            in: RoundedRectangle(cornerRadius: 5))
                        }.buttonStyle(.plain).accessibilityLabel("Open " + row[1])
                    }
                }
            }.id(query)
        }.frame(width: 245)
    }

    @ViewBuilder private var document: some View {
        if let file = page["file"], let focus = page["line"], let body = page["text"] {
            VStack(alignment: .leading, spacing: 10) {
                Text(verbatim: file).font(.headline).textSelection(.enabled)
                HStack {
                    TextField("Exact text", text: $find).accessibilityLabel("Find in file")
                        .onSubmit { if !find.isEmpty { show(focus, term: find) } }
                    Button("Find next") { show(focus, term: find) }.disabled(find.isEmpty)
                    Divider().frame(height: 18)
                    TextField("Line", text: $line).accessibilityLabel("Go to line")
                        .frame(width: 65).onSubmit { show(line) }
                    Button("Go") { show(line) }
                }
                ScrollView([.horizontal, .vertical]) {
                    Text(verbatim: body).font(.callout.monospaced()).fixedSize().textSelection(.enabled).padding(10)
                }.defaultScrollAnchor(.topLeading, for: .alignment)
                    .id(index + "/" + focus).frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(.background)
                HStack {
                    Text(page["position"] ?? "").foregroundStyle(.secondary)
                    Spacer()
                    Button("Previous lines") { show(page["previous"] ?? "") }.disabled(page["previous"] == nil)
                    Button("Next lines") { show(page["next"] ?? "") }.disabled(page["next"] == nil)
                }
                HStack {
                    if modelConfigured, let excerpt = page["excerpt"] {
                        Button("Add nearby lines to draft") { add(excerpt, [file]); close() }
                            .disabled(excerpt.utf16.count > 16_000)
                            .help("Add the marked line and up to four lines on each side. Nothing is sent.")
                    }
                    Spacer()
                    Button("Edit locally…") {
                        let result = call(["op":"browse_edit", "root":root, "browser":browser, "index":index])
                        error = result["error"] ?? ""
                        original = result["original"]
                    }
                    if modelConfigured {
                        Button("Ask to edit line " + focus) { edit(file, focus); close() }
                            .help("Prepare an edit request. Review reads the file again.")
                    }
                }
            }
        } else {
            ContentUnavailableView("Open a file locally", systemImage: "doc.text.magnifyingglass",
                description: Text("Select a path or press Return to open the first match."))
        }
    }

    var body: some View {
        VStack {
            if let original, let file = page["file"] {
                LocalEditor(path: file,
                            request: ["op":"browse_review", "root":root, "browser":browser, "index":index],
                            original: original, back: { self.original = nil }, review: review)
            } else {
                browserPane
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity)
        .onAppear {
            filtering = true
            list()
        }
        .onChange(of: quit.request) {
            if original != nil { quit.requireReview() }
        }.onDisappear {
            original = nil
            if !browser.isEmpty { _ = call(["op":"browse_close", "browser":browser, "root":root]) }
        }
    }

    private var browserPane: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("Find files").font(.title2.bold())
                Text(verbatim: URL(fileURLWithPath: root).lastPathComponent)
                    .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(root)
                Spacer()
                TextField("Optional subfolder", text: $folder)
                    .accessibilityLabel("Browse folder").frame(width: 155).onSubmit(list)
                Button("Refresh paths", action: list).disabled(reading)
                Button("Close", action: close).keyboardShortcut(.cancelAction).disabled(reading)
            }
            HStack(spacing: 14) {
                paths
                Divider()
                document
            }
            if !error.isEmpty {
                Text(verbatim: error).foregroundStyle(.red).textSelection(.enabled)
            } else {
                Text("Local snapshot · Choose a path to read its contents. Nothing is sent.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }.padding(20)
    }
}

// The editor has no write or provider controls. Rust returns a new
// proposal tied to the same original file for another review.
struct LocalEditor: View {
    let path: String
    let request: Fields
    let original: String
    let back: () -> Void
    let review: (Fields) -> Void
    @State private var text = ""
    @State private var error = ""

    private func preview() {
        var input = request
        input["text"] = text
        let response = call(input)
        guard response["review"] != nil else {
            error = response["error"] ?? "Could not prepare the revision."
            return
        }
        review(response)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Edit locally").font(.title2.bold())
            Text(verbatim: path).font(.callout.monospaced()).textSelection(.enabled)
            Text(request["op"] == "browse_review"
                 ? "Review compares your draft with the original file. Nothing is sent or written until you choose a separate action."
                 : "Edit the whole draft here. Review starts a new proposal and retires earlier checks. Nothing is sent or written.")
            TextEditor(text: $text).font(.body.monospaced()).accessibilityLabel("Local draft")
                .autocorrectionDisabled().onChange(of: text) { error = "" }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red) }
            HStack {
                Button("Cancel local edit", action: back)
                Spacer()
                Text("\(text.utf8.count) bytes").foregroundStyle(.secondary)
                Button("Review my changes", action: preview)
                    .disabled(text.utf8.elementsEqual(original.utf8)).buttonStyle(.borderedProminent)
            }
        }.padding(22).frame(maxWidth: .infinity, maxHeight: .infinity)
            .interactiveDismissDisabled()
            .onAppear { text = original }
    }
}

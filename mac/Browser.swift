import SwiftUI

struct FileBrowser: View {
    let root: String
    @Binding var original: String?
    let review: (Fields) -> Void
    @EnvironmentObject private var quit: ReviewQuit
    let add: (String, [String]) -> Void
    let edit: (String, String) -> Void
    @Environment(\.dismiss) private var dismiss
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

    private func list() {
        guard !reading else { return }
        let input = ["op":"browse_list", "root":root, "folder":folder, "query":query]
        reading = true
        error = ""
        page = [:]
        index = ""
        results = []
        Task {
            let response = await Task.detached { call(input) }.value
            reading = false
            browser = response["browser"] ?? ""
            update(response)
            filtering = true
        }
    }

    private func update(_ response: Fields) {
        error = response["error"] ?? ""
        count = response["count"] ?? ""
        if let raw = response["matches"],
           let rows = try? JSONDecoder().decode([[String]].self, from: Data(raw.utf8)) {
            results = rows.filter { $0.count == 2 }
        }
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
                .onSubmit { if let first = results.first { show("1", opening: first[0]) } }
                .onChange(of: query) { results = []; count = "" }
                .task(id: query) {
                    guard !browser.isEmpty else { return }
                    let input = ["op":"browse_search", "root":root, "browser":browser, "query":query]
                    do { try await Task.sleep(for: .milliseconds(90)) } catch { return }
                    let response = await Task.detached { call(input) }.value
                    if !Task.isCancelled && input["browser"] == browser { update(response) }
                }
            Text("Showing \(results.count) of \(count) paths").font(.caption).foregroundStyle(.secondary)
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
                        Button("Add nearby lines to draft") { add(excerpt, [file]); dismiss() }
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
                        Button("Ask to edit line " + focus) { edit(file, focus); dismiss() }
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
        Group {
            if let original, let file = page["file"] {
                LocalEditor(path: file,
                            request: ["op":"browse_review", "root":root, "browser":browser, "index":index],
                            original: original, back: { self.original = nil }, review: review)
            } else {
                browserPane
            }
        }.onChange(of: quit.request) {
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
                Spacer()
                Button("Close") { dismiss() }.keyboardShortcut(.cancelAction)
            }
            Text(verbatim: root).foregroundStyle(.secondary).textSelection(.enabled)
            if browser.isEmpty {
                Text("List names and sizes locally in this folder and its subfolders. Skip hidden files, links, common build folders, empty files and files over 512 KiB. Choose a path to read its contents.")
                HStack {
                    TextField("Optional subfolder", text: $folder).accessibilityLabel("Browse folder").onSubmit(list)
                    Button("List project paths", action: list).keyboardShortcut(.defaultAction).buttonStyle(.borderedProminent)
                }
                if reading { ProgressView("Listing paths…") }
                Spacer()
            } else {
                HStack {
                    Text("Local snapshot · Files may change on disk. Nothing is sent.").font(.callout)
                    Spacer()
                    Button("Refresh paths", action: list)
                }
                HStack(spacing: 14) {
                    paths
                    Divider()
                    document
                }
            }
            if !error.isEmpty { Text(verbatim: error).foregroundStyle(.red).textSelection(.enabled) }
        }.padding(20).frame(width: 860, height: browser.isEmpty ? 245 : 590)
            .disabled(reading).interactiveDismissDisabled(reading)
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
        }.padding(22).frame(width: 820, height: 595)
            .interactiveDismissDisabled()
            .onAppear { text = original }
    }
}

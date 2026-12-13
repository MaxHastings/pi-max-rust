import SwiftUI


private typealias Fields = [String: String]
private func call(_ input: Fields) -> Fields {
    do {
        let bytes = try JSONEncoder().encode(input)
        let result = String(decoding: bytes, as: UTF8.self).withCString { pm_call($0) }
        defer { pm_free(result) }
        return try JSONDecoder().decode(Fields.self, from: Data(bytes: result, count: strlen(result)))
    } catch {
        return ["error": "Could not read the response from Pi-Max."]
    }
}

@main struct PiMax: App {
    var body: some Scene {
        Window("Pi-Max Rust Alpha", id: "workspace") {
            Workspace().frame(minWidth: 810, minHeight: 570)
        }
        .defaultSize(width: 990, height: 700)
        .commands { CommandGroup(replacing: .newItem) {} }
    }
}

private struct Workspace: View {
    @AppStorage("lastProject") private var lastProject = ""
    @State private var root = ""
    @State private var text = ""
    @State private var saved = ""
    @State private var revision = ""
    @State private var request: Fields?
    @State private var busy = false
    @State private var error = ""
    @State private var action = ""
    @State private var replies: [String] = []
    private var dirty: Bool { text != saved }

    private func load(_ path: String) {
        let result = call(["op": "load", "root": path])
        if let message = result["error"] { error = message; return }
        root = path
        lastProject = path
        saved = result["text"] ?? ""
        text = saved
        revision = result["revision"] ?? ""
        replies = []
        error = ""
    }

    private func choose() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = false
        panel.prompt = "Open project"
        if panel.runModal() == .OK, let folder = panel.url {
            load(folder.resolvingSymlinksInPath().path)
        }
    }

    private func save() {
        let result = call(["op": "save", "root": root, "text": text, "revision": revision])
        if let message = result["error"] { error = message; return }
        revision = result["revision"] ?? ""
        saved = result["text"] ?? ""
        text = saved
        error = ""
    }

    private func prepare(_ label: String) {
        let result = call(["op": label.lowercased(), "root": root, "revision": revision])
        if let message = result["error"] { error = message; return }
        action = label
        error = ""
        request = result
    }

    private func cancel() {
        _ = call(["op": "cancel"])
        request = nil
    }

    private func send(_ prompt: String) {
        request = nil
        busy = true
        Task {
            let result = await Task.detached {
                call(["op": "send", "prompt": prompt])
            }.value
            busy = false
            if let message = result["error"] { error = message; return }
            if let reply = result["reply"] { replies.insert(action + " · Qwen\n\n" + reply, at: 0) }
        }
    }

    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 15) {
                Label("Pi-Max", systemImage: "square.stack.3d.up.fill").font(.title.bold())
                Button("Open project…", action: choose).keyboardShortcut("o").disabled(dirty)
                if !root.isEmpty {
                    Text(URL(fileURLWithPath: root).lastPathComponent).font(.headline)
                    Text(root).foregroundStyle(.secondary).font(.caption).textSelection(.enabled)
                    Divider()
                    Text("Direction").font(.headline)
                    TextEditor(text: $text).font(.body).padding(7)
                        .background(.background, in: RoundedRectangle(cornerRadius: 8))
                        .accessibilityLabel("Project direction")
                    HStack {
                        Button("Save direction", action: save).keyboardShortcut("s")
                            .disabled(!dirty || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        if dirty { Button("Revert") { text = saved; error = "" } }
                        else if !saved.isEmpty { Text("Saved").foregroundStyle(.secondary) }
                    }
                }
                Spacer(minLength: 0)
                Text("This Mac remembers your last folder and saved directions. Replies last until you switch projects or quit.")
                    .font(.caption).foregroundStyle(.secondary)
            }.padding(22).frame(width: 310).background(.bar)
            Divider()
            VStack(alignment: .leading, spacing: 18) {
                HStack {
                    Text("Activity").font(.title2.bold())
                    Spacer()
                    Group {
                        Button("Maintain") { prepare("Maintain") }
                        Button("Build") { prepare("Build") }.buttonStyle(.borderedProminent)
                    }.disabled(dirty || saved.isEmpty)
                }
                if !error.isEmpty { Text(error).foregroundStyle(.red).textSelection(.enabled) }
                if busy { HStack { ProgressView().controlSize(.small); Text("Waiting for Qwen…") } }
                if replies.isEmpty {
                    Spacer()
                    VStack(alignment: .leading, spacing: 12) {
                        Image(systemName: "folder.badge.gearshape").font(.largeTitle).foregroundStyle(.tint)
                        Text(root.isEmpty ? "Choose a project" : "What do you want to improve?").font(.title2.bold())
                        Text("Open a folder and save a direction. Build suggests a next step. Maintain looks for an obstacle.")
                        Text("Review your direction and top-level names before sending. No file contents, tools or project edits.")
                            .foregroundStyle(.secondary)
                    }.frame(maxWidth: 405).padding(20)
                    Spacer()
                } else {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 18) {
                            ForEach(replies.indices, id: \.self) { i in
                                Text(verbatim: replies[i]).textSelection(.enabled)
                                    .lineSpacing(4).frame(maxWidth: .infinity, alignment: .leading)
                                Divider()
                            }
                        }
                    }
                }
                Text("Read-only proposals  ·  No commands or changes").foregroundStyle(.secondary).font(.caption)
            }.padding(26).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        }
        .disabled(busy)
        .onAppear { if root.isEmpty && !lastProject.isEmpty { load(lastProject) } }
        .sheet(isPresented: Binding(get: { request != nil }, set: { if !$0 && request != nil { cancel() } })) {
            if let request, let prompt = request["prompt"] {
                VStack(alignment: .leading, spacing: 12) {
                    Text("Review \(action) request").font(.title2.bold())
                    Text(verbatim: (request["model"] ?? "") + "\n" + (request["url"] ?? "")).textSelection(.enabled)
                    Text("One request over HTTP with your saved Strata credential. Check the direction and names for sensitive information.")
                    ScrollView {
                        Text(verbatim: prompt).font(.system(.body, design: .monospaced)).textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading).padding()
                    }.background(.background)
                    HStack {
                        Spacer()
                        Button("Cancel", action: cancel).keyboardShortcut(.cancelAction)
                        Button("Send") { send(prompt) }.buttonStyle(.borderedProminent)
                    }
                }.padding(24).frame(width: 710, height: 510)
            }
        }
    }
}

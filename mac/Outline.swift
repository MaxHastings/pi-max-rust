import SwiftUI

struct OutlineEditor: View {
    let root: String
    @Binding var answer: String
    @Environment(\.dismiss) private var dismiss
    @State private var file = ""
    @State private var preview = ""
    @State private var error = ""

    private func read() {
        let result = call(["op": "outline", "root": root, "file": file])
        preview = result["text"] ?? ""
        error = result["error"] ?? ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Preview file outline").font(.title2.bold())
            Text("Read one project file locally, under 1 MiB. See Markdown headings or Rust declaration names and line numbers. Names and titles can contain private information.")
            HStack {
                TextField("Project-relative path, e.g. README.md", text: $file)
                    .accessibilityLabel("File path")
                    .onChange(of: file) { preview = ""; error = "" }
                Button("Read locally", action: read).disabled(file.isEmpty)
            }
            if !error.isEmpty { Text(error).foregroundStyle(.red) }
            ScrollView {
                Text(verbatim: preview).font(.system(.body, design: .monospaced))
                    .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading).padding()
            }.background(.background)
            Text("Add this snapshot to your editable reply. You can remove lines before reviewing the full request. Nothing is sent or saved here.")
                .foregroundStyle(.secondary)
            HStack {
                Spacer()
                Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Add to reply") {
                    answer += (answer.isEmpty ? "" : "\n\n") + preview
                    dismiss()
                }.disabled(preview.isEmpty).buttonStyle(.borderedProminent)
            }
        }.padding(24).frame(width: 635, height: 500)
    }
}

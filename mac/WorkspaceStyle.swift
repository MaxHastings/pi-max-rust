import SwiftUI

// A little separation between the three working surfaces, including
// when another window is active and macOS dims its system controls.
struct WorkspacePalette {
    let dark: Bool

    init(_ scheme: ColorScheme) {
        dark = scheme == .dark
    }

    var canvas: Color { dark ? Color(white: 0.115) : .white }
    var sidebar: Color { dark ? Color(white: 0.089) : Color(white: 0.969) }
    var editor: Color { dark ? Color(white: 0.165) : .white }
    var bubble: Color { dark ? Color(white: 0.19) : Color(white: 0.947) }
    var accent: Color {
        dark ? Color(red: 0.52, green: 0.81, blue: 0.75) : Color(red: 0.06, green: 0.41, blue: 0.36)
    }
}

struct SidebarRow: View {
    let title: String
    let icon: String
    var selected = false
    var draft = false
    var expanded: Bool?
    let action: () -> Void
    @State private var hover = false

    init(_ title: String, _ icon: String, selected: Bool = false, draft: Bool = false,
         expanded: Bool? = nil, action: @escaping () -> Void) {
        self.title = title
        self.icon = icon
        self.selected = selected
        self.draft = draft
        self.expanded = expanded
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: icon).frame(width: 16).foregroundStyle(.secondary)
                Text(verbatim: title).lineLimit(1).truncationMode(.tail)
                Spacer(minLength: 0)
                if draft {
                    Image(systemName: "pencil").font(.caption).accessibilityLabel("Draft")
                }
                if let expanded {
                    Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.caption2.bold()).foregroundStyle(.secondary)
                }
            }
            .font(.system(size: 13, weight: selected ? .medium : .regular))
            .padding(.horizontal, 10).frame(height: 32)
            .contentShape(Rectangle())
            .background(.primary.opacity(selected ? 0.09 : hover ? 0.055 : 0), in: RoundedRectangle(cornerRadius: 8))
        }.buttonStyle(.plain).onHover { hover = $0 }
    }
}

struct ComposerAction: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    @State private var hover = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label.font(.system(size: 12, weight: .medium))
            .padding(.horizontal, 9).frame(height: 29)
            .contentShape(Capsule())
            .background(.primary.opacity(configuration.isPressed ? 0.16 : hover ? 0.10 : 0.055), in: Capsule())
            .opacity(enabled ? 1 : 0.5)
            .onHover { hover = $0 }
    }
}

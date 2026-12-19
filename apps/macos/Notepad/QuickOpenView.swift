import AppKit
import SwiftUI

struct QuickOpenView: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var selectedID: String?

    private var matches: [NoteSummary] {
        QuickOpenRanking.notes(appState.notes, matching: query)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Quick Open")
                .font(.headline)
            QuickOpenSearchField(
                text: $query,
                onUp: { moveSelection(-1) },
                onDown: { moveSelection(1) },
                onReturn: openSelection,
                onEscape: { dismiss() }
            )
            .frame(height: 24)

            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 2) {
                        ForEach(matches, id: \.id) { note in
                            Button {
                                open(note)
                            } label: {
                                HStack {
                                    Text(note.title.isEmpty ? "Untitled Note" : note.title)
                                        .lineLimit(1)
                                    Spacer()
                                    Text(appState.notebookTitle(for: note.notebook) ?? "Unfiled")
                                        .foregroundStyle(.secondary)
                                        .lineLimit(1)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 6)
                                .frame(maxWidth: .infinity)
                                .background(selectedID == note.id ? Color.accentColor.opacity(0.18) : .clear)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("Open \(note.title.isEmpty ? "Untitled Note" : note.title), \(appState.notebookTitle(for: note.notebook) ?? "Unfiled")")
                            .id(note.id)
                        }
                    }
                }
                .onChange(of: selectedID) { _, id in
                    if let id { proxy.scrollTo(id) }
                }
            }
            .frame(height: 320)
            .overlay {
                if matches.isEmpty {
                    ContentUnavailableView(
                        "No Results", systemImage: "magnifyingglass",
                        description: Text(query.isEmpty ? "There are no notes yet." : "No note titles match “\(query)”.")
                    )
                }
            }

            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .padding(18)
        .frame(width: 480)
        .onAppear {
            query = ""
            selectedID = matches.first?.id
        }
        .onChange(of: query) { _, _ in
            selectedID = matches.first?.id
        }
        .onChange(of: matches.map(\.id)) { _, ids in
            if !ids.contains(selectedID ?? "") { selectedID = ids.first }
        }
    }

    private func moveSelection(_ offset: Int) {
        let notes = matches
        guard !notes.isEmpty else { return }
        let current = notes.firstIndex(where: { $0.id == selectedID }) ?? 0
        selectedID = notes[max(0, min(notes.count - 1, current + offset))].id
    }

    private func openSelection() {
        guard let note = matches.first(where: { $0.id == selectedID }) else { return }
        open(note)
    }

    private func open(_ note: NoteSummary) {
        guard appState.core != nil else { return }
        appState.quickOpenShouldRestoreFocus = false
        appState.openNote(note)
        dismiss()
    }
}

private struct QuickOpenSearchField: NSViewRepresentable {
    @Binding var text: String
    let onUp: () -> Void
    let onDown: () -> Void
    let onReturn: () -> Void
    let onEscape: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(text: $text)
    }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.placeholderString = "Search note titles"
        field.setAccessibilityLabel("Search note titles")
        field.delegate = context.coordinator
        context.coordinator.field = field
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {
        let coordinator = context.coordinator
        coordinator.text = $text
        coordinator.onUp = onUp
        coordinator.onDown = onDown
        coordinator.onReturn = onReturn
        coordinator.onEscape = onEscape
        if field.stringValue != text && (field.currentEditor() as? NSTextView)?.hasMarkedText() != true {
            field.stringValue = text
        }
        if !coordinator.didFocus {
            DispatchQueue.main.async { [weak field, weak coordinator] in
                guard let field, let coordinator, let window = field.window else { return }
                window.makeFirstResponder(field)
                coordinator.didFocus = true
            }
        }
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var text: Binding<String>
        weak var field: NSTextField?
        var didFocus = false
        var onUp: (() -> Void)?
        var onDown: (() -> Void)?
        var onReturn: (() -> Void)?
        var onEscape: (() -> Void)?

        init(text: Binding<String>) {
            self.text = text
        }

        func controlTextDidChange(_ notification: Notification) {
            if let field { text.wrappedValue = field.stringValue }
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            if textView.hasMarkedText() { return false }
            switch NSStringFromSelector(selector) {
            case "moveUp:": onUp?()
            case "moveDown:": onDown?()
            case "insertNewline:": onReturn?()
            case "cancelOperation:": onEscape?()
            default: return false
            }
            return true
        }
    }
}

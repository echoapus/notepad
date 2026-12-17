import Foundation
import SwiftUI

enum NoteListData {
    private static let relativeDateFormatter: RelativeDateTimeFormatter = {
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = Locale(identifier: "en_US")
        return formatter
    }()

    /// 釘選的筆記在前，其餘依修改時間新到舊
    static func newestFirst(_ notes: [NoteSummary]) -> [NoteSummary] {
        notes.sorted {
            if $0.isPinned != $1.isPinned { return $0.isPinned }
            if $0.modifiedUnix != $1.modifiedUnix { return $0.modifiedUnix > $1.modifiedUnix }
            if $0.title != $1.title { return $0.title < $1.title }
            return $0.id < $1.id
        }
    }

    static func modifiedDescription(_ modifiedUnix: Int64, relativeTo now: Date = .now) -> String? {
        guard modifiedUnix > 0 else { return nil }
        let modified = Date(timeIntervalSince1970: TimeInterval(modifiedUnix))
        return relativeDateFormatter.localizedString(for: modified, relativeTo: now)
    }
}

enum NoteActionKind: Equatable {
    case rename, delete, move
}

struct NoteActionRequest: Identifiable {
    let kind: NoteActionKind
    let note: NoteSummary

    var id: String { note.id }
}

@MainActor
struct NoteActionPresentation: ViewModifier {
    @EnvironmentObject private var model: AppModel
    @Binding var request: NoteActionRequest?
    @Binding var newTitle: String
    var onMoved: ((String) -> Void)? = nil

    func body(content: Content) -> some View {
        content
            .alert("Rename Note", isPresented: isPresented(.rename), presenting: note(for: .rename)) { note in
                TextField("Name", text: $newTitle)
                Button("Cancel", role: .cancel) {}
                Button("Save") {
                    model.renameNote(note.id, title: newTitle.trimmingCharacters(in: .whitespacesAndNewlines))
                }
                .disabled(newTitle.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .alert("Delete this item?", isPresented: isPresented(.delete), presenting: note(for: .delete)) { note in
                Button("Cancel", role: .cancel) {}
                Button("Delete", role: .destructive) { model.deleteNote(note.id) }
            } message: { note in
                Text("Move “\(note.title.isEmpty ? "Untitled Note" : note.title)” to Trash?")
            }
            .sheet(item: movingRequest) { action in
                MoveNoteSheet(note: action.note, notebooks: model.notebooks) { target in
                    request = nil
                    if target != action.note.notebook {
                        onMoved?(target)
                        model.moveNote(action.note.id, to: target)
                    }
                } onCancel: {
                    request = nil
                }
                .presentationDetents([.medium, .large])
            }
    }

    private func note(for kind: NoteActionKind) -> NoteSummary? {
        request?.kind == kind ? request?.note : nil
    }

    private func isPresented(_ kind: NoteActionKind) -> Binding<Bool> {
        Binding(
            get: { request?.kind == kind },
            set: { if !$0 && request?.kind == kind { request = nil } }
        )
    }

    private var movingRequest: Binding<NoteActionRequest?> {
        Binding(
            get: { request?.kind == .move ? request : nil },
            set: { request = $0 }
        )
    }
}

@MainActor
struct AllNotesScreen: View {
    @EnvironmentObject private var model: AppModel
    @State private var noteAction: NoteActionRequest?
    @State private var newTitle = ""

    var body: some View {
        let notes = NoteListData.newestFirst(model.notes)
        let notebookNames = Dictionary(uniqueKeysWithValues: model.notebooks.map { ($0.id, $0.title) })

        List {
            ForEach(notes, id: \.id) { note in
                NoteActionRow(
                    note: note,
                    notebookName: notebookNames[note.notebook] ?? "Unfiled",
                    showModifiedDate: true,
                    onRename: { requestAction(.rename, for: note) },
                    onMove: { requestAction(.move, for: note) },
                    onDelete: { requestAction(.delete, for: note) },
                    onOpen: { model.pushNote(note.id) }
                )
            }
        }
        .modifier(NoteActionPresentation(request: $noteAction, newTitle: $newTitle))
        .overlay {
            if notes.isEmpty {
                ContentUnavailableView("No notes", systemImage: "doc.on.doc")
            }
        }
        .navigationTitle("All Notes")
        .refreshable { await model.refreshNotes() }
    }

    private func requestAction(_ kind: NoteActionKind, for note: NoteSummary) {
        if kind == .rename { newTitle = note.title }
        noteAction = NoteActionRequest(kind: kind, note: note)
    }
}

@MainActor
struct NoteActionRow: View {
    @EnvironmentObject private var model: AppModel
    let note: NoteSummary
    var notebookName: String? = nil
    var snippet: String? = nil
    var showModifiedDate = false
    let onRename: () -> Void
    let onMove: () -> Void
    let onDelete: () -> Void
    var onOpen: (() -> Void)? = nil

    private var displayTitle: String {
        note.title.isEmpty ? "Untitled Note" : note.title
    }

    private var rowLabel: String {
        note.isPinned ? "Pinned, \(noteLabel)" : noteLabel
    }

    private var noteLabel: String {
        guard let notebookName else { return displayTitle }
        if let snippet { return "\(displayTitle), \(notebookName), \(snippet)" }
        guard showModifiedDate, let modified = NoteListData.modifiedDescription(note.modifiedUnix) else {
            return "\(displayTitle), \(notebookName)"
        }
        return "\(displayTitle), \(notebookName), Modified \(modified)"
    }

    var body: some View {
        Group {
            if let onOpen {
                Button(action: onOpen) {
                    label
                }
                .buttonStyle(.plain)
                .foregroundStyle(.primary)
            } else {
                NavigationLink(value: note.id) {
                    label
                }
            }
        }
        .accessibilityLabel(rowLabel)
        .contextMenu {
            Button {
                model.setNotePinned(note.id, pinned: !note.isPinned)
            } label: {
                Label(note.isPinned ? "Unpin" : "Pin", systemImage: note.isPinned ? "pin.slash" : "pin")
            }
            Button(action: onMove) {
                Label("Move to Notebook…", systemImage: "book.closed")
            }
            Button(action: onRename) {
                Label("Rename", systemImage: "pencil")
            }
            Button(role: .destructive, action: onDelete) {
                Label("Delete", systemImage: "trash")
            }
        }
        .swipeActions(allowsFullSwipe: false) {
            Button(role: .destructive, action: onDelete) {
                Label("Delete", systemImage: "trash")
            }
            Button(action: onRename) {
                Label("Rename", systemImage: "pencil")
            }
            .tint(Color.accentColor)
            Button(action: onMove) {
                Label("Move", systemImage: "book.closed")
            }
            .tint(Color.accentColor)
        }
    }

    private var label: some View {
        HStack(spacing: 10) {
            Image(systemName: note.isKanban ? "rectangle.split.3x1" : "note.text")
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(displayTitle)
                if let notebookName {
                    HStack(spacing: 8) {
                        Text(notebookName)
                        if showModifiedDate, let modified = NoteListData.modifiedDescription(note.modifiedUnix) {
                            Text("·")
                            Text(modified)
                        }
                    }
                    .font(.caption)
                    .foregroundStyle(.secondary)
                }
                if let snippet, !snippet.isEmpty {
                    Text(snippet)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                }
            }
            if note.isPinned {
                Spacer(minLength: 0)
                Image(systemName: "pin.fill")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityHidden(true)
            }
        }
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
    }
}

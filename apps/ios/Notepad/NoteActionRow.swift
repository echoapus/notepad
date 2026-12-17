import Foundation
import SwiftUI

enum NoteListScope: Equatable {
    case all, notebook(String), unfiled, kanban

    var newNoteNotebook: String {
        if case .notebook(let id) = self { return id }
        return ""
    }

    func available(in notebooks: Set<String>) -> Self {
        if case .notebook(let id) = self, !notebooks.contains(id) { return .all }
        return self
    }
}

enum NoteListData {
    struct Row: Identifiable {
        let note: NoteSummary
        let snippet: String?

        var id: String { note.id }
    }

    static func searchRows(_ hits: [SearchHit], in notes: [NoteSummary]) -> [Row] {
        // 用列表裡的最新摘要，改名立即更新，刪除立即消失。
        let notesByID = Dictionary(uniqueKeysWithValues: notes.map { ($0.id, $0) })
        return hits.compactMap { hit in
            notesByID[hit.note.id].map { Row(note: $0, snippet: hit.snippet) }
        }
    }

    static func filteredNotes(
        _ notes: [NoteSummary], scope: NoteListScope, notebookIDs: Set<String>
    ) -> [NoteSummary] {
        let filtered: [NoteSummary]
        switch scope.available(in: notebookIDs) {
        case .all: filtered = notes
        case .notebook(let id): filtered = notes.filter { $0.notebook == id }
        case .unfiled: filtered = notes.filter { $0.notebook.isEmpty || !notebookIDs.contains($0.notebook) }
        case .kanban: filtered = notes.filter(\.isKanban)
        }
        return newestFirst(filtered)
    }

    /// 釘選的筆記在前，其餘依修改時間新到舊
    static func newestFirst(_ notes: [NoteSummary]) -> [NoteSummary] {
        notes.sorted {
            if $0.isPinned != $1.isPinned { return $0.isPinned }
            if $0.modifiedUnix != $1.modifiedUnix { return $0.modifiedUnix > $1.modifiedUnix }
            if $0.title != $1.title { return $0.title < $1.title }
            return $0.id < $1.id
        }
    }

    static func modifiedDescription(
        _ modifiedUnix: Int64,
        relativeTo now: Date = .now,
        calendar: Calendar = .current,
        locale: Locale = .current
    ) -> String? {
        guard modifiedUnix > 0 else { return nil }
        let modified = Date(timeIntervalSince1970: TimeInterval(modifiedUnix))
        if calendar.isDate(modified, inSameDayAs: now) { return "Today" }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: calendar.startOfDay(for: now)),
           calendar.isDate(modified, inSameDayAs: yesterday) {
            return "Yesterday"
        }
        return modified.formatted(Date.FormatStyle(
            date: .numeric, time: .omitted, locale: locale, calendar: calendar, timeZone: calendar.timeZone
        ))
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
struct NoteActionRow: View {
    @EnvironmentObject private var model: AppModel
    let note: NoteSummary
    let notebookName: String
    let snippet: String?
    let onRename: () -> Void
    let onMove: () -> Void
    let onDelete: () -> Void

    private var displayTitle: String {
        note.title.isEmpty ? "Untitled Note" : note.title
    }

    private var excerpt: String? {
        let text = snippet.flatMap { $0.isEmpty ? nil : $0 } ?? note.excerpt
        if !text.isEmpty { return text }
        return note.isKanban ? "Kanban" : nil
    }

    var body: some View {
        let date = NoteListData.modifiedDescription(note.modifiedUnix)
        let excerpt = self.excerpt
        let subtitle = [date, excerpt].compactMap { $0 }.joined(separator: "  ")
        let rowLabel = [
            note.isPinned ? "Pinned" : nil, displayTitle, notebookName,
            date.map { "Modified \($0)" }, excerpt
        ].compactMap { $0 }.joined(separator: ", ")

        NavigationLink(value: note.id) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(displayTitle)
                        .font(.body.weight(.medium))
                        .lineLimit(1)
                    if note.isPinned {
                        Image(systemName: "pin.fill")
                            .font(.caption2)
                            .foregroundStyle(Color.accentColor)
                            .accessibilityHidden(true)
                    }
                }
                .foregroundStyle(Color("SidebarInk"))
                if !subtitle.isEmpty {
                    Text(subtitle)
                        .font(.subheadline)
                        .foregroundStyle(Color("SidebarMuted"))
                        .lineLimit(1)
                }
            }
            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
        }
        .accessibilityLabel(rowLabel)
        .contextMenu {
            pinAction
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
        .swipeActions(edge: .leading) {
            pinAction
                .tint(Color.accentColor)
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

    private var pinAction: some View {
        Button {
            model.setNotePinned(note.id, pinned: !note.isPinned)
        } label: {
            Label(note.isPinned ? "Unpin" : "Pin", systemImage: note.isPinned ? "pin.slash" : "pin")
        }
    }
}

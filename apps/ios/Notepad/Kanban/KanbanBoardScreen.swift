import SwiftUI

@MainActor
struct KanbanBoardScreen: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.openURL) private var openURL
    @ObservedObject var controller: NoteEditorController
    let cardBackground: Color
    @ScaledMetric(relativeTo: .body) private var columnWidth = 280.0
    @State private var form: KanbanForm?
    @State private var formError: String?
    @State private var deletion: ColumnDeletion?
    @State private var confirmedDeletion: ColumnDeletion?
    @State private var isWriting = false
    @State private var isShowingConflict = false

    private var canWrite: Bool {
        !isWriting && !model.isActivating && !NoteEditorController.isSyncLocked
            && !controller.isEditingLocked && !controller.hasSaveConflict
    }

    var body: some View {
        let snapshot = controller.text
        VStack(alignment: .leading, spacing: 0) {
            if let board = kanbanParse(text: snapshot) {
                Button("Add Column", systemImage: "plus") {
                    form = KanbanForm(action: .addColumn, snapshot: snapshot)
                }
                .padding()
                .disabled(!canWrite)

                if board.columns.isEmpty {
                    ContentUnavailableView("No columns", systemImage: "rectangle.split.3x1")
                } else {
                    ScrollView(.horizontal) {
                        LazyHStack(alignment: .top, spacing: 12) {
                            ForEach(board.columns.indices, id: \.self) { index in
                                columnView(board, index: index, snapshot: snapshot)
                            }
                        }
                        .padding([.horizontal, .bottom])
                    }
                }
            } else {
                ContentUnavailableView(
                    "This note isn’t a kanban board",
                    systemImage: "rectangle.split.3x1",
                    description: Text("Use Edit as Text to view the Markdown.")
                )
            }
        }
        .sheet(item: $form, onDismiss: { formError = nil }) { form in
            KanbanTextSheet(form: form, canWrite: canWrite, isWriting: isWriting, error: $formError) { value in
                apply(snapshot: form.snapshot, fromForm: true) { try form.action.apply(text: $0, value: value) }
            }
        }
        .sheet(item: $deletion, onDismiss: deleteConfirmedColumn) { deletion in
            NavigationStack {
                Form {
                    Text("Deleting “\(deletion.title)” removes the entire column and its \(deletion.cardCount) cards.")
                    Button("Delete", role: .destructive) {
                        confirmedDeletion = deletion
                        self.deletion = nil
                    }
                    .disabled(!canWrite)
                }
                .navigationTitle("Delete column?")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel") { self.deletion = nil }
                    }
                }
            }
            .presentationDetents([.medium, .large])
        }
        .alert("The board changed", isPresented: $isShowingConflict) {
            Button("OK", role: .cancel) {}
        } message: {
            Text("The note changed before your board edit could be saved. Review the latest version before trying again.")
        }
    }

    private func columnView(_ board: KanbanBoard, index: Int, snapshot: String) -> some View {
        let column = board.columns[index]
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Text(column.title)
                    .font(.headline)
                    .foregroundStyle(Color("SidebarInk"))
                    .accessibilityAddTraits(.isHeader)
                Spacer()
                Button {
                    form = KanbanForm(action: .addCard(index), snapshot: snapshot)
                } label: {
                    Image(systemName: "plus")
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Add card to \(column.title)")
                .disabled(!canWrite)

                Menu {
                    Button("Rename Column") {
                        form = KanbanForm(action: .renameColumn(index), snapshot: snapshot, initialText: column.title)
                    }
                    Button("Move Left") { moveColumn(index, to: index - 1, snapshot: snapshot) }
                        .disabled(index == 0)
                    Button("Move Right") { moveColumn(index, to: index + 1, snapshot: snapshot) }
                        .disabled(index + 1 == board.columns.count)
                    Button("Delete Column", role: .destructive) {
                        deletion = ColumnDeletion(
                            index: index, title: column.title, cardCount: column.cards.count, snapshot: snapshot
                        )
                    }
                } label: {
                    Image(systemName: "ellipsis.circle")
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .accessibilityLabel("Actions for \(column.title)")
                .disabled(!canWrite)
            }
            .padding(.leading, 12)

            ScrollView {
                LazyVStack(spacing: 8) {
                    ForEach(column.cards.indices, id: \.self) { cardIndex in
                        cardRow(board, columnIndex: index, cardIndex: cardIndex, snapshot: snapshot)
                    }
                }
                .padding(8)
            }
        }
        .frame(width: columnWidth)
        .background(Color("SidebarBackground"), in: RoundedRectangle(cornerRadius: 12))
    }

    private func cardRow(_ board: KanbanBoard, columnIndex: Int, cardIndex: Int, snapshot: String) -> some View {
        let cards = board.columns[columnIndex].cards
        let card = cards[cardIndex]
        var cardText = (try? AttributedString(
            markdown: card.text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        )) ?? AttributedString(card.text)
        let rewrites: [(Range<AttributedString.Index>, URL)] = cardText.runs.compactMap { run in
            guard let url = run.link, url.scheme == nil,
                  let vaultURL = URL(string: "vault://\(url.absoluteString)") else { return nil }
            return (run.range, vaultURL)
        }
        for (range, url) in rewrites {
            cardText[range].link = url
        }
        let edit = KanbanForm(action: .editCard(columnIndex, cardIndex), snapshot: snapshot, initialText: card.text)

        return HStack(alignment: .top, spacing: 0) {
            Button {
                apply(snapshot: snapshot) {
                    try kanbanSetCardDone(
                        text: $0, column: UInt32(clamping: columnIndex), index: UInt32(clamping: cardIndex),
                        done: !card.done
                    )
                }
            } label: {
                Image(systemName: card.done ? "checkmark.circle.fill" : "circle")
                    .foregroundStyle(card.done ? Color.accentColor : Color("SidebarMuted"))
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(card.done ? "Mark incomplete" : "Mark complete")
            .accessibilityHint(Text(card.text))
            .disabled(!canWrite)

            Text(cardText)
                .strikethrough(card.done)
                .foregroundStyle(card.done ? Color("SidebarMuted") : Color("SidebarInk"))
                .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                .contentShape(Rectangle())
                .padding(.trailing, 10)
                .environment(\.openURL, OpenURLAction { url in
                    openCardLink(url.absoluteString)
                    return .handled
                })
        }
        .background(cardBackground, in: RoundedRectangle(cornerRadius: 8))
        .contextMenu {
            Button("Edit Card") { form = edit }
                .disabled(!canWrite)
            if board.columns.count > 1 {
                Menu("Move to") {
                    ForEach(board.columns.indices.filter { $0 != columnIndex }, id: \.self) { target in
                        Button(board.columns[target].title) {
                            moveCard(
                                columnIndex, cardIndex, to: target, at: board.columns[target].cards.count,
                                snapshot: snapshot
                            )
                        }
                    }
                }
                .disabled(!canWrite)
            }
            Button("Move Up") {
                moveCard(columnIndex, cardIndex, to: columnIndex, at: cardIndex - 1, snapshot: snapshot)
            }
            .disabled(!canWrite || cardIndex == 0)
            Button("Move Down") {
                moveCard(columnIndex, cardIndex, to: columnIndex, at: cardIndex + 1, snapshot: snapshot)
            }
            .disabled(!canWrite || cardIndex + 1 == cards.count)
            ForEach(Array(card.links.enumerated()), id: \.offset) { _, href in
                Button("Open Link: \(href)") { openCardLink(href) }
            }
            Button("Delete Card", role: .destructive) {
                apply(snapshot: snapshot) {
                    try kanbanDeleteCard(
                        text: $0, column: UInt32(clamping: columnIndex), index: UInt32(clamping: cardIndex)
                    )
                }
            }
            .disabled(!canWrite)
        }
        .accessibilityAction(named: "Edit Card") {
            if canWrite { form = edit }
        }
    }

    private func openCardLink(_ href: String) {
        if let url = URL(string: href), let scheme = url.scheme?.lowercased(),
           ["http", "https", "mailto"].contains(scheme) {
            openURL(url)
        } else {
            model.openNoteLink(href, from: controller)
        }
    }

    private func moveCard(_ column: Int, _ index: Int, to target: Int, at position: Int, snapshot: String) {
        apply(snapshot: snapshot) {
            try kanbanMoveCard(
                text: $0, fromColumn: UInt32(clamping: column), fromIndex: UInt32(clamping: index),
                toColumn: UInt32(clamping: target), toIndex: UInt32(clamping: position), autoDone: true
            )
        }
    }

    private func moveColumn(_ index: Int, to target: Int, snapshot: String) {
        apply(snapshot: snapshot) {
            try kanbanMoveColumn(text: $0, from: UInt32(clamping: index), to: UInt32(clamping: target))
        }
    }

    private func deleteConfirmedColumn() {
        guard let deletion = confirmedDeletion else { return }
        confirmedDeletion = nil
        apply(snapshot: deletion.snapshot) {
            try kanbanDeleteColumn(text: $0, column: UInt32(clamping: deletion.index))
        }
    }

    private func showConflict(fromForm: Bool) {
        if fromForm {
            formError = "The board changed. Copy your text before closing this sheet to review the latest version."
        } else {
            isShowingConflict = true
        }
    }

    private func apply(
        snapshot: String, fromForm: Bool = false, _ transform: @escaping @Sendable (String) throws -> String
    ) {
        guard canWrite else { return }
        // The indices belong to this exact Markdown snapshot.
        guard snapshot.utf8.elementsEqual(controller.text.utf8) else {
            showConflict(fromForm: fromForm)
            return
        }

        let id = controller.noteID
        if fromForm { formError = nil }
        isWriting = true
        Task {
            defer { isWriting = false }
            do {
                let saved = try await controller.performCoordinatedMutation { core in
                    let updated = try transform(snapshot)
                    if !updated.utf8.elementsEqual(snapshot.utf8) {
                        _ = try core.saveNoteIfUnchanged(id: id, text: updated, expected: snapshot)
                    }
                }
                guard saved else {
                    if fromForm { formError = "The board edit couldn’t be saved." }
                    return
                }
                if let summary = controller.summary { model.noteSaved(summary) }
                if fromForm { form = nil }
            } catch where NoteEditorController.isExternalModificationError(error) {
                await controller.reloadFromDiskIfClean()?.value
                showConflict(fromForm: fromForm)
            } catch {
                if fromForm {
                    formError = AppModel.message(for: error)
                } else {
                    model.report(error)
                }
            }
        }
    }

    private struct ColumnDeletion: Identifiable, Sendable {
        let id = UUID()
        let index: Int
        let title: String
        let cardCount: Int
        let snapshot: String
    }
}

private struct KanbanForm: Identifiable, Sendable {
    enum Action: Sendable {
        case addColumn
        case renameColumn(Int)
        case addCard(Int)
        case editCard(Int, Int)

        var title: String {
            switch self {
            case .addColumn: return "Add Column"
            case .renameColumn: return "Rename Column"
            case .addCard: return "Add Card"
            case .editCard: return "Edit Card"
            }
        }

        var fieldName: String {
            switch self {
            case .addColumn, .renameColumn: return "Column Title"
            case .addCard, .editCard: return "Card Text"
            }
        }

        func apply(text: String, value: String) throws -> String {
            switch self {
            case .addColumn:
                return try kanbanAddColumn(text: text, title: value)
            case .renameColumn(let column):
                return try kanbanRenameColumn(text: text, column: UInt32(clamping: column), title: value)
            case .addCard(let column):
                return try kanbanAddCard(text: text, column: UInt32(clamping: column), cardText: value)
            case .editCard(let column, let index):
                return try kanbanEditCard(
                    text: text, column: UInt32(clamping: column), index: UInt32(clamping: index), cardText: value
                )
            }
        }
    }

    let id = UUID()
    let action: Action
    let snapshot: String
    var initialText = ""
}

private struct KanbanTextSheet: View {
    @Environment(\.dismiss) private var dismiss
    @FocusState private var isFocused: Bool
    @State private var text: String
    let form: KanbanForm
    let canWrite: Bool
    let isWriting: Bool
    @Binding var error: String?
    let onSave: (String) -> Void

    init(
        form: KanbanForm, canWrite: Bool, isWriting: Bool, error: Binding<String?>,
        onSave: @escaping (String) -> Void
    ) {
        self.form = form
        self.canWrite = canWrite
        self.isWriting = isWriting
        _error = error
        self.onSave = onSave
        _text = State(initialValue: form.initialText)
    }

    private var singleLine: String {
        text.components(separatedBy: .newlines).joined(separator: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        NavigationStack {
            Form {
                TextField(form.action.fieldName, text: $text)
                    .focused($isFocused)
                    .submitLabel(.done)
                    .onSubmit(save)
                    .disabled(isWriting)
                if let error {
                    Text(error)
                        .foregroundStyle(.red)
                }
            }
            .navigationTitle(form.action.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .disabled(isWriting)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", action: save)
                        .disabled(!canWrite || singleLine.isEmpty)
                }
            }
            .onAppear { isFocused = true }
        }
        .interactiveDismissDisabled(isWriting)
    }

    private func save() {
        guard canWrite, !singleLine.isEmpty else { return }
        onSave(singleLine)
    }
}

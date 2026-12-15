import SwiftUI

/// 垃圾桶檢視：列出已刪除的筆記，提供救回與永久刪除功能（ARCHITECTURE 5.5）
@MainActor
struct TrashView: View {
    @EnvironmentObject private var appState: AppState
    @Environment(\.dismiss) private var dismiss

    private let coreOverride: NotepadCore?
    private let onChanged: (() -> Void)?

    @State private var entries: [TrashEntry] = []
    @State private var isLoading: Bool = false
    @State private var restoringID: String?
    @State private var isEmptying: Bool = false
    @State private var isDeletingNote = false
    @State private var isConfirmingDeleteNote = false
    @State private var deleteConfirmation: (core: NotepadCore, entry: TrashEntry)?
    @State private var isConfirmingEmptyTrash: Bool = false
    @State private var emptyConfirmationCore: NotepadCore?
    @State private var errorMessage: String?
    @State private var statusMessage: String?

    init(core: NotepadCore? = nil, onChanged: (() -> Void)? = nil) {
        self.coreOverride = core
        self.onChanged = onChanged
    }

    private var activeCore: NotepadCore? {
        coreOverride ?? appState.core
    }

    private var activeCoreID: ObjectIdentifier? {
        activeCore.map(ObjectIdentifier.init)
    }

    private var isWorking: Bool {
        restoringID != nil || isEmptying || isDeletingNote
    }

    var body: some View {
        VStack(spacing: 0) {
            headerBar
            Divider()
            contentArea

            if let errorMessage {
                Divider()
                HStack(spacing: 8) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.orange)
                    Text(errorMessage)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(2)
                    Spacer(minLength: 8)
                    Button("Try Again") {
                        Task { await loadEntries() }
                    }
                    .controlSize(.small)
                    .disabled(isLoading || isWorking)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(Color.orange.opacity(0.08))
            } else if let statusMessage {
                Divider()
                HStack(spacing: 6) {
                    Text(statusMessage)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
            }

            Divider()
            footerBar
        }
        .frame(width: 540, height: 380)
        .environment(\.locale, Locale(identifier: "en_US"))
        .task(id: activeCoreID) {
            await loadEntries()
        }
        .alert(
            "Permanently delete all items in Trash?",
            isPresented: $isConfirmingEmptyTrash,
            presenting: emptyConfirmationCore
        ) { core in
            Button("Cancel", role: .cancel) {}
            Button("Delete All Permanently", role: .destructive) {
                emptyTrash(core: core)
            }
        } message: { _ in
            Text("This can’t be undone. The deletions will sync to your other devices.")
        }
        .alert(
            "Delete this note permanently?",
            isPresented: $isConfirmingDeleteNote,
            presenting: deleteConfirmation
        ) { confirmation in
            Button("Cancel", role: .cancel) {}
            Button("Delete Permanently", role: .destructive) {
                deletePermanently(confirmation.entry, core: confirmation.core)
            }
        } message: { _ in
            Text("This note will be deleted permanently. This can't be undone.")
        }
    }

    // MARK: - Subviews

    private var headerBar: some View {
        HStack(spacing: 8) {
            Label("Trash", systemImage: "trash")
                .font(.headline)

            if !entries.isEmpty {
                Text("\(entries.count) \(entries.count == 1 ? "note" : "notes")")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Spacer()

            Button("Close") {
                dismiss()
            }
            .keyboardShortcut(.cancelAction)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    @ViewBuilder
    private var contentArea: some View {
        if activeCore == nil {
            emptyPlaceholder(
                title: "No notes folder is open",
                subtitle: "Choose a notes folder to view its Trash."
            )
        } else if isLoading && entries.isEmpty {
            VStack(spacing: 10) {
                ProgressView()
                Text("Loading Trash…")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if entries.isEmpty {
            emptyPlaceholder(
                title: "Trash is empty",
                subtitle: "Deleted notes sync to your other devices and are kept in .trash/ for 30 days."
            )
        } else {
            List {
                ForEach(entries, id: \.id) { entry in
                    TrashEntryRow(
                        entry: entry,
                        notebookTitle: appState.notebookTitle(for: entry.originalNotebook) ?? "Unfiled",
                        isRestoring: restoringID == entry.id,
                        isDisabled: isWorking || isLoading,
                        onRestore: { restore(entry) },
                        onDelete: { confirmDelete(entry) }
                    )
                    .contextMenu {
                        Button("Delete Permanently…", role: .destructive) {
                            confirmDelete(entry)
                        }
                        .disabled(isWorking || isLoading)
                    }
                }
            }
            .listStyle(.inset)
        }
    }

    private func emptyPlaceholder(title: String, subtitle: String) -> some View {
        VStack(spacing: 8) {
            Image(systemName: "trash")
                .font(.system(size: 34, weight: .light))
                .foregroundStyle(.secondary)
            Text(title)
                .font(.callout.weight(.medium))
                .foregroundStyle(.secondary)
            Text(subtitle)
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
        }
        .padding(20)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var footerBar: some View {
        HStack(spacing: 10) {
            Text("Items older than 30 days are removed when HamsterNut opens.")
                .font(.caption)
                .foregroundStyle(.secondary)

            Spacer()

            if isEmptying || isDeletingNote {
                ProgressView()
                    .controlSize(.small)
            }

            Button("Delete All Permanently", role: .destructive) {
                emptyConfirmationCore = activeCore
                isConfirmingEmptyTrash = emptyConfirmationCore != nil
            }
            .disabled(activeCore == nil || entries.isEmpty || isWorking || isLoading)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
    }

    // MARK: - Actions

    private func loadEntries() async {
        guard let core = activeCore else {
            entries = []
            errorMessage = nil
            statusMessage = nil
            isLoading = false
            return
        }

        isLoading = true
        errorMessage = nil
        do {
            let loaded = try await Task.detached(priority: .userInitiated) {
                try core.listTrash()
            }.value
            guard !Task.isCancelled, activeCore === core else { return }
            entries = loaded.sorted { lhs, rhs in
                if lhs.deletedUnix != rhs.deletedUnix {
                    return lhs.deletedUnix > rhs.deletedUnix
                }
                if lhs.title != rhs.title {
                    return lhs.title.localizedStandardCompare(rhs.title) == .orderedAscending
                }
                return lhs.id < rhs.id
            }
        } catch {
            guard !Task.isCancelled, activeCore === core else { return }
            errorMessage = formatError(error, fallback: "Couldn’t load Trash.")
        }
        isLoading = false
    }

    private func restore(_ entry: TrashEntry) {
        guard let core = activeCore, !isWorking else { return }
        restoringID = entry.id
        errorMessage = nil
        statusMessage = nil

        let entryID = entry.id
        let title = displayTitle(for: entry)

        Task {
            defer {
                if restoringID == entryID {
                    restoringID = nil
                }
            }
            do {
                _ = try await Task.detached(priority: .userInitiated) {
                    try core.restoreNote(id: entryID)
                }.value
                guard activeCore === core else { return }
                entries.removeAll { $0.id == entryID }
                statusMessage = "Restored “\(title)”."
                notifyChanged()
            } catch {
                guard activeCore === core else { return }
                errorMessage = formatError(error, fallback: "Couldn’t restore “\(title)”.")
            }
        }
    }

    private func emptyTrash(core: NotepadCore) {
        guard activeCore === core, !isWorking else { return }
        isEmptying = true
        errorMessage = nil
        statusMessage = nil

        Task {
            defer { isEmptying = false }
            do {
                let count = try await Task.detached(priority: .userInitiated) {
                    try core.emptyTrash()
                }.value
                guard activeCore === core else { return }
                entries = []
                statusMessage = "Permanently deleted \(count) \(count == 1 ? "item" : "items")."
                notifyChanged()
            } catch {
                guard activeCore === core else { return }
                errorMessage = formatError(error, fallback: "Couldn’t empty Trash. Try again later.")
            }
        }
    }

    private func confirmDelete(_ entry: TrashEntry) {
        guard let core = activeCore, !isWorking, !isLoading else { return }
        deleteConfirmation = (core, entry)
        isConfirmingDeleteNote = true
    }

    private func deletePermanently(_ entry: TrashEntry, core: NotepadCore) {
        guard activeCore === core, !isWorking else { return }
        isDeletingNote = true
        errorMessage = nil
        statusMessage = nil

        let id = entry.id
        let title = displayTitle(for: entry)
        Task {
            defer { isDeletingNote = false }
            do {
                try await Task.detached(priority: .userInitiated) {
                    try core.purgeTrashedNote(id: id)
                }.value
                guard activeCore === core else { return }
                entries.removeAll { $0.id == id }
                statusMessage = "Permanently deleted “\(title)”."
                notifyChanged()
                await loadEntries()
            } catch {
                guard activeCore === core else { return }
                errorMessage = formatError(error, fallback: "Couldn’t delete “\(title)”.")
            }
        }
    }

    private func notifyChanged() {
        if let onChanged {
            onChanged()
        } else if coreOverride == nil {
            appState.reloadTree()
        }
    }

    private func displayTitle(for entry: TrashEntry) -> String {
        entry.title.isEmpty ? "Untitled Note" : entry.title
    }

    private func formatError(_ error: Error, fallback: String) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "Item not found: \(message)"
            case .InvalidInput(let message):
                return "Invalid input: \(message)"
            case .Io(let message):
                return "File error: \(message)"
            case .Sync(let message):
                return "Sync failed: \(message)"
            case .Auth(let message):
                return "Authentication failed: \(message)"
            case .MassDeletion(let message, _, _, _, _, _):
                return "Sync paused: \(message)"
            case .Unsupported(let message):
                return "Unsupported on this platform: \(message)"
            }
        }
        return fallback
    }
}

private struct TrashEntryRow: View {
    let entry: TrashEntry
    let notebookTitle: String
    let isRestoring: Bool
    let isDisabled: Bool
    let onRestore: () -> Void
    let onDelete: () -> Void

    private var titleText: String {
        entry.title.isEmpty ? "Untitled Note" : entry.title
    }

    private var deletedDate: Date? {
        guard entry.deletedUnix > 0 else { return nil }
        return Date(timeIntervalSince1970: TimeInterval(entry.deletedUnix))
    }

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 3) {
                Text(titleText)
                    .font(.body)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(titleText)

                HStack(spacing: 6) {
                    Label(notebookTitle, systemImage: "book.closed")
                        .lineLimit(1)
                        .truncationMode(.middle)

                    Text("·")

                    if let deletedDate {
                        HStack(spacing: 3) {
                            Text("Deleted")
                            let calendar = Calendar(identifier: .gregorian)
                            Text(deletedDate, format: Date.FormatStyle(
                                locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone
                            ).year().month().day().hour().minute())
                        }
                    } else {
                        Text("Deletion date unknown")
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            Spacer(minLength: 8)

            if isRestoring {
                ProgressView()
                    .controlSize(.small)
            }

            Button("Restore", action: onRestore)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(isDisabled)

            Button("Delete Permanently…", role: .destructive, action: onDelete)
                .buttonStyle(.bordered)
                .controlSize(.small)
                .disabled(isDisabled)
        }
        .padding(.vertical, 4)
    }
}

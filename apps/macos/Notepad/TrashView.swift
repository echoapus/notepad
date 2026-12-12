import SwiftUI

/// 垃圾桶檢視：列出已刪除的筆記，提供救回與永久刪除全部功能（ARCHITECTURE 3.4、5.3）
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
        restoringID != nil || isEmptying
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
                    Button("重試") {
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
        .environment(\.locale, Locale(identifier: "zh_Hant_TW"))
        .task(id: activeCoreID) {
            await loadEntries()
        }
        .alert(
            "永久刪除垃圾桶內的所有項目？",
            isPresented: $isConfirmingEmptyTrash,
            presenting: emptyConfirmationCore
        ) { core in
            Button("取消", role: .cancel) {}
            Button("永久刪除全部", role: .destructive) {
                emptyTrash(core: core)
            }
        } message: { _ in
            Text("這項操作無法復原，也會同步到其他裝置。")
        }
    }

    // MARK: - Subviews

    private var headerBar: some View {
        HStack(spacing: 8) {
            Label("垃圾桶", systemImage: "trash")
                .font(.headline)

            if !entries.isEmpty {
                Text("\(entries.count) 則筆記")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Spacer()

            Button("關閉") {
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
                title: "尚未開啟筆記資料夾",
                subtitle: "請先選擇筆記資料夾後再檢視垃圾桶。"
            )
        } else if isLoading && entries.isEmpty {
            VStack(spacing: 10) {
                ProgressView()
                Text("正在載入垃圾桶…")
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else if entries.isEmpty {
            emptyPlaceholder(
                title: "垃圾桶是空的",
                subtitle: "已刪除的筆記會保留於 .trash/ 並同步，超過 30 天將自動清空。"
            )
        } else {
            List {
                ForEach(entries, id: \.id) { entry in
                    TrashEntryRow(
                        entry: entry,
                        notebookTitle: appState.notebookTitle(for: entry.originalNotebook) ?? "未分類",
                        isRestoring: restoringID == entry.id,
                        isDisabled: isWorking || isLoading
                    ) {
                        restore(entry)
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
            Text("超過 30 天的項目會於啟動時自動清空")
                .font(.caption)
                .foregroundStyle(.secondary)

            Spacer()

            if isEmptying {
                ProgressView()
                    .controlSize(.small)
            }

            Button("永久刪除全部", role: .destructive) {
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
            errorMessage = formatError(error, fallback: "無法讀取垃圾桶內容。")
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
                statusMessage = "已救回「\(title)」。"
                notifyChanged()
            } catch {
                guard activeCore === core else { return }
                errorMessage = formatError(error, fallback: "無法救回「\(title)」。")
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
                statusMessage = "已永久刪除 \(count) 個項目。"
                notifyChanged()
            } catch {
                guard activeCore === core else { return }
                errorMessage = formatError(error, fallback: "無法清空垃圾桶，請稍後再試。")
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
        entry.title.isEmpty ? "未命名筆記" : entry.title
    }

    private func formatError(_ error: Error, fallback: String) -> String {
        if let coreError = error as? CoreError {
            switch coreError {
            case .NotFound(let message):
                return "找不到項目：\(message)"
            case .InvalidInput(let message):
                return "輸入無效：\(message)"
            case .Io(let message):
                return "檔案讀寫錯誤：\(message)"
            case .Sync(let message):
                return "同步失敗：\(message)"
            case .Auth(let message):
                return "驗證失敗：\(message)"
            case .MassDeletion(let message, _, _, _, _, _):
                return "同步已暫停：\(message)"
            case .Unsupported(let message):
                return "目前平台不支援：\(message)"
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

    private var titleText: String {
        entry.title.isEmpty ? "未命名筆記" : entry.title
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
                            Text("刪除於")
                            Text(deletedDate, format: .dateTime.year().month().day().hour().minute())
                        }
                    } else {
                        Text("刪除時間未知")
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

            Button("救回", action: onRestore)
                .controlSize(.small)
                .disabled(isDisabled)
        }
        .padding(.vertical, 4)
    }
}

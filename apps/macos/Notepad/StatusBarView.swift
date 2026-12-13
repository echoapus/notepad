import AppKit
import SwiftUI

/// 編輯區底部狀態列：顯示字數（或選取字數）、相對儲存時間與同步／衝突狀態（ARCHITECTURE 3.4、3.7）
@MainActor
struct StatusBarView: View {
    @EnvironmentObject private var syncController: SyncController

    let words: UInt32?
    let selectionWords: UInt32?
    let lastSaved: Date?
    let openNote: (String) -> Void

    @State private var isShowingConflicts: Bool = false

    private static let timelineAnchor = Date()
    private static let englishLocale = Locale(identifier: "en_US")

    private static let numberFormatter: NumberFormatter = {
        let formatter = NumberFormatter()
        formatter.locale = englishLocale
        formatter.numberStyle = .decimal
        return formatter
    }()

    private static let relativeDateFormatter: RelativeDateTimeFormatter = {
        let formatter = RelativeDateTimeFormatter()
        formatter.locale = englishLocale
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.unitsStyle = .full
        formatter.dateTimeStyle = .named
        return formatter
    }()

    private static let exactDateFormatter: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = englishLocale
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.dateStyle = .medium
        formatter.timeStyle = .short
        return formatter
    }()

    init(
        words: UInt32?,
        selectionWords: UInt32?,
        lastSaved: Date?,
        openNote: @escaping (String) -> Void
    ) {
        self.words = words
        self.selectionWords = selectionWords
        self.lastSaved = lastSaved
        self.openNote = openNote
    }

    private var hasWordCount: Bool {
        selectionWords != nil || words != nil
    }

    private var hasSavedTime: Bool {
        lastSaved != nil
    }

    var body: some View {
        HStack(spacing: 6) {
            if let selectionWords {
                Text("\(Self.formatCount(selectionWords)) selected")
                    .monospacedDigit()
                    .help(selectionWordHelpText(selectionWords: selectionWords))
            } else if let words {
                Text("\(Self.formatCount(words)) \(words == 1 ? "word" : "words")")
                    .monospacedDigit()
            }

            if hasWordCount && hasSavedTime {
                separatorDot
            }

            if let lastSaved {
                TimelineView(.periodic(from: Self.timelineAnchor, by: 30)) { context in
                    SavedTimeText(
                        lastSaved: lastSaved,
                        referenceDate: max(context.date, Date())
                    )
                }
            }

            if hasWordCount || hasSavedTime {
                separatorDot
            }

            syncStatusControl

            Spacer(minLength: 0)
        }
        .font(.caption)
        .foregroundStyle(.secondary)
        .lineLimit(1)
        .padding(.horizontal, 12)
        .frame(height: 26)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(nsColor: .windowBackgroundColor))
        .onChange(of: syncController.conflicts.isEmpty) { _, isEmpty in
            if isEmpty {
                isShowingConflicts = false
            }
        }
    }

    // MARK: - Subviews

    private var separatorDot: some View {
        Text("·")
            .foregroundStyle(.tertiary)
    }

    @ViewBuilder
    private var syncStatusControl: some View {
        if syncController.status != .pausedForDeletion && !syncController.conflicts.isEmpty {
            Button {
                isShowingConflicts.toggle()
            } label: {
                Text("⚠ \(syncController.conflicts.count) \(syncController.conflicts.count == 1 ? "conflict" : "conflicts")")
                    .foregroundStyle(.orange)
            }
            .buttonStyle(.plain)
            .help("Review sync conflicts")
            .popover(isPresented: $isShowingConflicts, arrowEdge: .top) {
                ConflictPopover(
                    conflicts: syncController.conflicts,
                    openNote: openNote
                )
            }
        } else {
            Button {
                syncController.syncNow()
            } label: {
                syncStatusLabel
            }
            .buttonStyle(.plain)
            .disabled(!syncController.isEnabled || syncController.status == .syncing)
            .help(syncHelpText)
        }
    }

    @ViewBuilder
    private var syncStatusLabel: some View {
        switch syncController.status {
        case .syncing:
            HStack(spacing: 4) {
                ProgressView()
                    .controlSize(.mini)
                    .scaleEffect(0.75)
                    .frame(width: 12, height: 12)
                Text(syncController.statusText)
            }
            .foregroundStyle(.secondary)
        case .offline:
            HStack(spacing: 4) {
                Image(systemName: "wifi.slash")
                Text(syncController.statusText)
            }
            .foregroundStyle(.secondary)
        case .pausedForDeletion:
            Text(syncController.statusText)
                .foregroundStyle(.orange)
        case .error:
            HStack(spacing: 4) {
                Image(systemName: "exclamationmark.circle.fill")
                Text("Sync failed")
            }
            .foregroundStyle(.red)
        case .idle:
            HStack(spacing: 4) {
                Image(systemName: "arrow.triangle.2.circlepath")
                Text(syncController.statusText)
            }
            .foregroundStyle(syncController.isEnabled ? Color.secondary : Color.secondary.opacity(0.65))
        }
    }

    // MARK: - Helpers

    private var syncHelpText: String {
        switch syncController.status {
        case .syncing:
            return "Syncing…"
        case .offline:
            return "Offline. Click to retry sync."
        case .pausedForDeletion:
            return "Review pending deletions"
        case .error(let message):
            return "\(message) Click to retry."
        case .idle:
            guard syncController.isEnabled else {
                return "Sync is off. Set it up in Settings."
            }
            if let lastSyncDate = syncController.lastSyncDate {
                return "Last sync: \(Self.exactDateString(for: lastSyncDate)). Click to sync now."
            }
            return "Click to sync now"
        }
    }

    private func selectionWordHelpText(selectionWords: UInt32) -> String {
        if let words {
            return "Selected words: \(Self.formatCount(selectionWords)) of \(Self.formatCount(words))"
        }
        return "Selected words: \(Self.formatCount(selectionWords))"
    }

    private static func formatCount(_ count: UInt32) -> String {
        numberFormatter.string(from: NSNumber(value: count)) ?? "\(count)"
    }

    fileprivate static func savedTimeText(for date: Date, relativeTo now: Date) -> String {
        let elapsed = now.timeIntervalSince(date)
        if elapsed < 60 && elapsed > -60 {
            return "Saved · just now"
        }
        let relative = relativeDateFormatter.localizedString(for: date, relativeTo: now)
        return "Saved · \(relative)"
    }

    fileprivate static func exactDateString(for date: Date) -> String {
        exactDateFormatter.string(from: date)
    }
}

private struct SavedTimeText: View {
    let lastSaved: Date
    let referenceDate: Date

    var body: some View {
        Text(StatusBarView.savedTimeText(for: lastSaved, relativeTo: referenceDate))
            .monospacedDigit()
            .help("Last saved: \(StatusBarView.exactDateString(for: lastSaved))")
    }
}

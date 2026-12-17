import SwiftUI

/// 同步衝突清單彈出視窗：列出衝突副本與對應原筆記，供使用者開啟比對與手動合併（ARCHITECTURE 3.7）
@MainActor
struct ConflictPopover: View {
    @EnvironmentObject private var appState: AppState

    let conflicts: [ConflictInfo]
    let openNote: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 6) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(Color.accentColor)
                Text("Sync Conflicts")
                    .font(.headline)
                Spacer()
                if !conflicts.isEmpty {
                    Text("\(conflicts.count) \(conflicts.count == 1 ? "conflict" : "conflicts")")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            Divider()

            if conflicts.isEmpty {
                Text("No sync conflicts.")
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 12)
            } else if conflicts.count > 4 {
                ScrollView {
                    conflictList
                }
                .frame(height: 240)
            } else {
                conflictList
            }

            Divider()

            Text("Copy any changes you want to keep to the original note, then delete the conflict copy to clear the warning.")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(14)
        .frame(width: 360)
    }

    private var conflictList: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(conflicts.enumerated()), id: \.element.copy.id) { index, conflict in
                ConflictRow(
                    conflict: conflict,
                    notebookTitle: appState.notebookTitle(for: conflict.copy.notebook),
                    openNote: openNote
                )
                if index < conflicts.count - 1 {
                    Divider()
                }
            }
        }
    }
}

private struct ConflictRow: View {
    let conflict: ConflictInfo
    let notebookTitle: String?
    let openNote: (String) -> Void

    private var copyTitle: String {
        conflict.copy.title.isEmpty ? "Untitled Note" : conflict.copy.title
    }

    private func displayTitle(for summary: NoteSummary) -> String {
        summary.title.isEmpty ? "Untitled Note" : summary.title
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(copyTitle)
                        .font(.callout.weight(.medium))
                        .lineLimit(2)
                        .truncationMode(.tail)
                        .help(copyTitle)

                    if let notebookTitle {
                        Text(notebookTitle)
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }

                Spacer(minLength: 8)

                Button("Open") {
                    openNote(conflict.copy.id)
                }
                .controlSize(.small)
            }

            HStack(alignment: .center, spacing: 8) {
                if let original = conflict.original {
                    let originalTitle = displayTitle(for: original)
                    Text("Original: \(originalTitle)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .help(originalTitle)

                    Spacer(minLength: 8)

                    Button("Open") {
                        openNote(original.id)
                    }
                    .controlSize(.small)
                } else {
                    Text("Original note not found")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.leading, 12)
        }
    }
}

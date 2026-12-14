import SwiftUI

@MainActor
struct CalendarScreen: View {
    @EnvironmentObject private var model: AppModel
    @State private var selectedDate = Date()
    @State private var activity: [String: [CalendarNoteActivity]] = [:]

    private let calendar = VaultDates.calendar
    private let weekdays = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
    private let columns = Array(repeating: GridItem(.flexible(), spacing: 0), count: 7)
    private let locale = Locale(identifier: "en_US")

    private var dateFormat: Date.FormatStyle {
        Date.FormatStyle(locale: locale, calendar: calendar, timeZone: calendar.timeZone)
    }

    private var dayFormat: Date.FormatStyle {
        dateFormat.weekday(.wide).month(.wide).day().year()
    }

    var body: some View {
        let day = VaultDates.key(for: selectedDate, in: calendar)

        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    monthButton("Previous Month", icon: "chevron.left", offset: -1)
                    Text(selectedDate, format: dateFormat.month(.wide).year())
                        .font(.headline)
                        .accessibilityAddTraits(.isHeader)
                    monthButton("Next Month", icon: "chevron.right", offset: 1)
                    Spacer(minLength: 0)
                    Button("Today") { selectedDate = .now }
                }

                monthGrid(selectedDay: day)
                Divider()
                dayDetails(activity[day] ?? [])
            }
            .frame(maxWidth: 640)
            .padding(.horizontal)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .navigationTitle("Calendar")
        .environment(\.locale, locale)
        .environment(\.calendar, calendar)
        .task(id: model.notes) { [notes = model.notes, calendar] in
            let grouped = await Task.detached(priority: .userInitiated) {
                CalendarNoteActivity.grouped(notes, in: calendar)
            }.value
            if !Task.isCancelled { activity = grouped }
        }
    }

    private func monthButton(_ title: String, icon: String, offset: Int) -> some View {
        Button {
            if let month = calendar.dateInterval(of: .month, for: selectedDate),
               let next = calendar.date(byAdding: .month, value: offset, to: month.start) {
                selectedDate = next
            }
        } label: {
            Image(systemName: icon)
                .frame(minWidth: 44, minHeight: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(Text(title))
    }

    @ViewBuilder
    private func monthGrid(selectedDay: String) -> some View {
        if let month = calendar.dateInterval(of: .month, for: selectedDate),
           let days = calendar.range(of: .day, in: .month, for: month.start) {
            let leading = (calendar.component(.weekday, from: month.start) - calendar.firstWeekday + 7) % 7
            let today = VaultDates.key(for: .now, in: calendar)

            LazyVGrid(columns: columns, spacing: 4) {
                ForEach(weekdays, id: \.self) { weekday in
                    Text(String(weekday.prefix(3)))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .accessibilityLabel(Text(weekday))
                }
                ForEach(0..<leading, id: \.self) { _ in
                    Color.clear.accessibilityHidden(true)
                }
                ForEach(days, id: \.self) { number in
                    if let date = calendar.date(byAdding: .day, value: number - 1, to: month.start) {
                        let key = VaultDates.key(for: date, in: calendar)
                        dayCell(
                            date, number: number, isToday: key == today,
                            isSelected: key == selectedDay, hasNotes: activity[key] != nil
                        )
                    }
                }
            }
        }
    }

    private func dayCell(
        _ date: Date, number: Int, isToday: Bool, isSelected: Bool, hasNotes: Bool
    ) -> some View {
        Button {
            selectedDate = date
        } label: {
            VStack(spacing: 4) {
                Text(number, format: .number)
                Circle()
                    .fill(hasNotes ? Color.accentColor : .clear)
                    .frame(width: 5, height: 5)
            }
            .frame(maxWidth: .infinity, minHeight: 44)
            .background(Color.accentColor.opacity(isSelected ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 6))
            .overlay {
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(isToday ? Color.accentColor : .clear, lineWidth: 1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(date, format: dayFormat))
        .accessibilityValue(Text(isToday ? "Today" : ""))
        .accessibilityHint(hasNotes ? "Has note activity" : "No note activity")
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private func dayDetails(_ entries: [CalendarNoteActivity]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(selectedDate, format: dayFormat)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)

            if entries.isEmpty {
                Text("No notes created or modified on this day.")
                    .foregroundStyle(.secondary)
            }

            ForEach(entries) { entry in
                Button {
                    model.pushNote(entry.note.id)
                } label: {
                    HStack {
                        Text(entry.note.title.isEmpty ? "Untitled Note" : entry.note.title)
                        Spacer()
                        Text(entry.created ? "Created" : "Modified")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Image(systemName: "chevron.right")
                            .font(.caption)
                            .accessibilityHidden(true)
                    }
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
                }
            }
        }
    }
}

struct CalendarNoteActivity: Identifiable, Sendable {
    let note: NoteSummary
    let created: Bool

    var id: String { note.id }

    static func grouped(_ notes: [NoteSummary], in calendar: Calendar) -> [String: [Self]] {
        let creationDates = VaultDates.creationDates(notes)
        var activity: [String: [Self]] = [:]
        for note in notes {
            let createdDay = creationDates[note.id].map { VaultDates.key(for: $0, in: calendar) }
            if let createdDay {
                activity[createdDay, default: []].append(Self(note: note, created: true))
            }
            let modified = Date(timeIntervalSince1970: TimeInterval(note.modifiedUnix))
            let modifiedDay = VaultDates.key(for: modified, in: calendar)
            if modifiedDay != createdDay {
                activity[modifiedDay, default: []].append(Self(note: note, created: false))
            }
        }
        return activity
    }
}

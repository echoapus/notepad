import SwiftUI

@MainActor
struct CalendarScreen: View {
    @EnvironmentObject private var model: AppModel
    @State private var selectedDate = Date()
    @State private var days = CalendarDays()
    @State private var isCreatingDailyNote = false
    @State private var isVisible = false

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
        let inputs = model.notes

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
                dayDetails(day)
            }
            .frame(maxWidth: 640)
            .padding(.horizontal)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity)
        }
        .navigationTitle("Calendar")
        .environment(\.locale, locale)
        .environment(\.calendar, calendar)
        .onAppear { isVisible = true }
        .onDisappear { isVisible = false }
        .task(id: inputs) { [inputs, calendar] in
            let grouped = await Task.detached(priority: .userInitiated) {
                CalendarDays.grouped(notes: inputs, in: calendar)
            }.value
            if !Task.isCancelled { days = grouped }
        }
    }

    private var canWrite: Bool {
        !model.isWritingDailyNote && !model.isActivating && model.sync.status != .syncing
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
           let dayNumbers = calendar.range(of: .day, in: .month, for: month.start) {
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
                ForEach(dayNumbers, id: \.self) { number in
                    if let date = calendar.date(byAdding: .day, value: number - 1, to: month.start) {
                        let key = VaultDates.key(for: date, in: calendar)
                        dayCell(
                            date, number: number, isToday: key == today,
                            isSelected: key == selectedDay, hasActivity: days.activity[key] != nil,
                            hasDailyNote: days.daily[key] != nil
                        )
                    }
                }
            }
        }
    }

    private func dayCell(
        _ date: Date, number: Int, isToday: Bool, isSelected: Bool,
        hasActivity: Bool, hasDailyNote: Bool
    ) -> some View {
        let summary = [
            isToday ? "Today" : nil,
            hasDailyNote ? "Has a daily note" : nil,
            hasActivity ? "Has note activity" : nil,
        ].compactMap { $0 }.joined(separator: ", ")

        return Button {
            selectedDate = date
        } label: {
            VStack(spacing: 3) {
                Text(number, format: .number)
                HStack(spacing: 3) {
                    if hasDailyNote { marker("circle.fill", color: .accentColor) }
                    if hasActivity { marker("square.fill", color: .gray) }
                }
                .frame(height: 7)
                .accessibilityHidden(true)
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
        .accessibilityHint(Text(summary.isEmpty ? "No note activity" : summary))
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private func marker(_ symbol: String, color: Color) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 6))
            .foregroundStyle(color)
    }

    private func dayDetails(_ day: String) -> some View {
        let entries = days.activity[day] ?? []

        return VStack(alignment: .leading, spacing: 8) {
            Text(selectedDate, format: dayFormat)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)

            if let daily = days.daily[day] {
                Button("Open Daily Note") { model.pushNote(daily.id) }
                    .accessibilityLabel("Open Daily Note")
            } else {
                Button("Create Daily Note") {
                    guard !isCreatingDailyNote, canWrite else { return }
                    isCreatingDailyNote = true
                    Task {
                        let id = await model.createDailyNote(on: day)
                        isCreatingDailyNote = false
                        if isVisible, let id { model.pushNote(id) }
                    }
                }
                .accessibilityLabel("Create Daily Note")
                .disabled(isCreatingDailyNote || !canWrite)
            }

            if !entries.isEmpty {
                Text("Notes")
                    .font(.subheadline.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
            } else {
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
                .accessibilityLabel("Open \(entry.note.title.isEmpty ? "Untitled Note" : entry.note.title)")
            }
        }
    }
}

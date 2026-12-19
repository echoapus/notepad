import SwiftUI

@MainActor
struct CalendarView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    @Binding var selectedDate: Date
    @State private var notes = CalendarNotes()
    @State private var todos: [StandaloneTodo] = []
    @State private var isCreatingDailyNote = false

    private let weekdays = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"]
    private let calendar = VaultDates.calendar
    private let columns = Array(repeating: GridItem(.flexible()), count: 7)

    private var dateFormat: Date.FormatStyle {
        Date.FormatStyle(locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone)
    }

    private var dayFormat: Date.FormatStyle {
        dateFormat.weekday(.wide).month(.wide).day().year()
    }

    var body: some View {
        let selectedDay = VaultDates.key(for: selectedDate, in: calendar)
        let today = VaultDates.key(for: Date(), in: calendar)
        let due = Dictionary(grouping: todos.filter { !$0.item.due.isEmpty }, by: \.item.due)

        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                monthHeader(in: calendar)
                monthGrid(in: calendar, today: today, selectedDay: selectedDay, due: due)
                Divider()
                dayDetails(selectedDay, due: due[selectedDay] ?? [])
            }
            .frame(maxWidth: 720)
            .padding(16)
            .frame(maxWidth: .infinity)
        }
        // Text(_:format:) takes the environment locale over the format's own.
        .environment(\.locale, Locale(identifier: "en_US"))
        .environment(\.calendar, calendar)
        .onDisappear { appState.clearTodoUndoActions() }
        .task(id: appState.vaultRevision) {
            let revision = appState.vaultRevision
            let summaries = appState.notes
            async let loadedTodos = appState.loadStandaloneTodos()
            let loadedNotes = await Task.detached(priority: .userInitiated) { [calendar] in
                CalendarNotes(notes: summaries, calendar: calendar)
            }.value
            let items = await loadedTodos
            guard !Task.isCancelled, appState.vaultRevision == revision else { return }
            notes = loadedNotes
            if let items { todos = items }
        }
    }

    private func monthHeader(in calendar: Calendar) -> some View {
        HStack {
            monthButton("Previous Month", icon: "chevron.left", offset: -1, calendar: calendar)
            Text(selectedDate, format: dateFormat.month(.wide).year())
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            monthButton("Next Month", icon: "chevron.right", offset: 1, calendar: calendar)
            Spacer()
            Button("Today") { selectedDate = Date() }
        }
    }

    private func monthButton(_ title: String, icon: String, offset: Int, calendar: Calendar) -> some View {
        Button {
            if let month = calendar.dateInterval(of: .month, for: selectedDate),
               let next = calendar.date(byAdding: .month, value: offset, to: month.start) {
                selectedDate = next
            }
        } label: {
            Image(systemName: icon)
        }
        .accessibilityLabel(Text(title))
        .help(title)
    }

    @ViewBuilder
    private func monthGrid(
        in calendar: Calendar, today: String, selectedDay: String, due: [String: [StandaloneTodo]]
    ) -> some View {
        if let month = calendar.dateInterval(of: .month, for: selectedDate),
           let days = calendar.range(of: .day, in: .month, for: month.start) {
            let leading = (calendar.component(.weekday, from: month.start) - calendar.firstWeekday + 7) % 7
            LazyVGrid(columns: columns, spacing: 6) {
                ForEach(weekdays, id: \.self) { day in
                    Text(String(day.prefix(3)))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .accessibilityLabel(Text(day))
                }
                ForEach(0..<leading, id: \.self) { _ in
                    Color.clear.accessibilityHidden(true)
                }
                ForEach(days, id: \.self) { day in
                    if let date = calendar.date(byAdding: .day, value: day - 1, to: month.start) {
                        let key = VaultDates.key(for: date, in: calendar)
                        dayCell(
                            date, number: day, key: key,
                            isToday: key == today, isSelected: key == selectedDay,
                            hasOpenTodo: due[key]?.contains(where: { !$0.item.done }) == true
                        )
                    }
                }
            }
        }
    }

    private func dayCell(
        _ date: Date, number: Int, key: String, isToday: Bool, isSelected: Bool, hasOpenTodo: Bool
    ) -> some View {
        let hasDailyNote = notes.daily[key] != nil
        let hasActivity = notes.activity[key] != nil
        let summary = [
            isToday ? "Today" : nil,
            hasDailyNote ? "Has a daily note" : nil,
            hasActivity ? "Has note activity" : nil,
            hasOpenTodo ? "Has open todos due" : nil,
        ].compactMap { $0 }.joined(separator: ", ")

        return Button {
            selectedDate = date
        } label: {
            VStack(spacing: 3) {
                Text(number, format: .number)
                HStack(spacing: 3) {
                    if hasDailyNote { dot(.accentColor) }
                    if hasActivity { dot(.gray) }
                    if hasOpenTodo { dot(.orange) }
                }
                .frame(height: 5)
                .accessibilityHidden(true)
            }
            .frame(maxWidth: .infinity, minHeight: 34)
            .background(Color.accentColor.opacity(isSelected ? 0.16 : 0), in: RoundedRectangle(cornerRadius: 6))
            .overlay {
                RoundedRectangle(cornerRadius: 6)
                    .strokeBorder(isToday ? Color.accentColor : .clear, lineWidth: 1)
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(Text(date, format: dayFormat))
        .accessibilityHint(Text(summary))
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private func dot(_ color: Color) -> some View {
        Circle().fill(color).frame(width: 5, height: 5)
    }

    private func dayDetails(_ day: String, due: [StandaloneTodo]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(selectedDate, format: dayFormat)
                .font(.headline)
                .accessibilityAddTraits(.isHeader)

            if let daily = notes.daily[day] {
                noteButton(daily, label: "Daily Note")
            } else {
                Button("Create Daily Note") {
                    isCreatingDailyNote = true
                    Task {
                        await appState.createDailyNote(on: day)
                        isCreatingDailyNote = false
                    }
                }
                .disabled(isCreatingDailyNote || syncController.status == .syncing)
            }

            if !due.isEmpty {
                Text("Todos Due").font(.subheadline.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                ForEach(due) { entry in
                    HStack {
                        TodoCheckbox(entry: entry, registerCompletionUndo: true)
                        Text(entry.item.text)
                            .strikethrough(entry.item.done)
                            .accessibilityHidden(true)
                    }
                }
            }

            if let activity = notes.activity[day] {
                Text("Notes").font(.subheadline.weight(.semibold))
                    .accessibilityAddTraits(.isHeader)
                ForEach(activity) { entry in
                    noteButton(entry.note, label: entry.created ? "Created" : "Modified")
                }
            }
        }
    }

    private func noteButton(_ note: NoteSummary, label: String) -> some View {
        Button {
            appState.openNote(note)
        } label: {
            HStack(spacing: 8) {
                Text(label)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                Text(note.title.isEmpty ? "Untitled Note" : note.title)
            }
        }
        .buttonStyle(.link)
    }
}

private struct CalendarNotes: Sendable {
    struct Activity: Identifiable, Sendable {
        let note: NoteSummary
        let created: Bool

        var id: String { note.id }
    }

    var daily: [String: NoteSummary] = [:]
    var activity: [String: [Activity]] = [:]

    init(notes: [NoteSummary] = [], calendar: Calendar = VaultDates.calendar) {
        let creationDates = VaultDates.creationDates(notes)
        for note in notes {
            if !note.daily.isEmpty {
                if let current = daily[note.daily] {
                    let date = creationDates[note.id] ?? .distantFuture
                    let earliest = creationDates[current.id] ?? .distantFuture
                    if date < earliest || (date == earliest && note.id < current.id) {
                        daily[note.daily] = note
                    }
                } else {
                    daily[note.daily] = note
                }
            }

            var createdDay: String?
            if let date = creationDates[note.id] {
                let key = VaultDates.key(for: date, in: calendar)
                createdDay = key
                activity[key, default: []].append(Activity(note: note, created: true))
            }
            let modified = Date(timeIntervalSince1970: TimeInterval(note.modifiedUnix))
            let key = VaultDates.key(for: modified, in: calendar)
            if key != createdDay {
                activity[key, default: []].append(Activity(note: note, created: false))
            }
        }
    }
}

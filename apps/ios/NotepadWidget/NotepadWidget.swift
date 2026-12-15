import SwiftUI
import WidgetKit

@main
struct NotepadWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: "NotepadTodo", provider: TodoTimelineProvider()) { entry in
            TodoWidgetView(entry: entry)
                .containerBackground(.fill.tertiary, for: .widget)
                .widgetURL(TodoWidgetStore.todoURL)
        }
        .configurationDisplayName("Todo")
        .description("Check off open todos from HamsterNut.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge])
    }
}

private struct TodoTimelineEntry: TimelineEntry {
    let date: Date
    let items: [TodoWidgetItem]
}

private struct TodoTimelineProvider: TimelineProvider {
    func placeholder(in context: Context) -> TodoTimelineEntry {
        TodoTimelineEntry(date: .now, items: [])
    }

    func getSnapshot(in context: Context, completion: @escaping (TodoTimelineEntry) -> Void) {
        completion(entry())
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<TodoTimelineEntry>) -> Void) {
        let entry = entry()
        let calendar = VaultDates.calendar
        let tonight = calendar.nextDate(
            after: entry.date, matching: DateComponents(hour: 0, minute: 0), matchingPolicy: .nextTime
        ) ?? entry.date.addingTimeInterval(86_400)
        completion(Timeline(entries: [entry], policy: .after(tonight)))
    }

    private func entry() -> TodoTimelineEntry {
        let items = (try? TodoWidgetStore.read().items) ?? []
        let sorted = items.sorted {
            if $0.due.isEmpty { return false }
            if $1.due.isEmpty { return true }
            return $0.due < $1.due
        }
        return TodoTimelineEntry(date: .now, items: sorted)
    }
}

private struct TodoWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let entry: TodoTimelineEntry

    var body: some View {
        let calendar = VaultDates.calendar
        let today = VaultDates.key(for: entry.date, in: calendar)
        VStack(alignment: .leading, spacing: 6) {
            Text("Todo")
                .font(.headline)
                .accessibilityAddTraits(.isHeader)
            if entry.items.isEmpty {
                Text("No todos")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(entry.items.prefix(family == .systemLarge ? 7 : 3)) { item in
                    row(item, today: today, calendar: calendar)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }

    private func row(_ item: TodoWidgetItem, today: String, calendar: Calendar) -> some View {
        let due = dueLabel(for: item, today: today, calendar: calendar)
        return HStack(spacing: 5) {
            Button(intent: ToggleTodoIntent(item: item)) {
                Image(systemName: "circle")
                    .frame(width: 26, height: 26)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Complete \(item.text)")

            Text(item.text)
                .font(.subheadline)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let due {
                Text(due)
                    .font(.caption2)
                    .foregroundStyle(item.due < today ? Color.orange : Color.secondary)
                    .fixedSize()
            }
        }
    }

    private func dueLabel(for item: TodoWidgetItem, today: String, calendar: Calendar) -> String? {
        guard !item.due.isEmpty else { return nil }
        if item.due < today { return "Overdue" }
        if item.due == today { return "Today" }
        return VaultDates.date(for: item.due, in: calendar)?.formatted(
            Date.FormatStyle(locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone)
                .month(.abbreviated).day()
        )
    }
}

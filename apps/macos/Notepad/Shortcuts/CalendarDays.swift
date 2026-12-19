import Foundation

struct CalendarNoteActivity: Identifiable, Sendable {
    let note: NoteSummary
    let created: Bool

    var id: String { note.id }
}

/// 行事曆每天的每日筆記、筆記活動與到期待辦
struct CalendarDays: Sendable {
    var daily: [String: NoteSummary] = [:]
    var activity: [String: [CalendarNoteActivity]] = [:]
    var due: [String: [TodoEntry]] = [:]

    static func grouped(notes: [NoteSummary], todos: [TodoEntry] = [], in calendar: Calendar) -> Self {
        let creationDates = VaultDates.creationDates(notes)
        var days = Self()
        for note in notes {
            if !note.daily.isEmpty {
                if let current = days.daily[note.daily] {
                    let date = creationDates[note.id] ?? .distantFuture
                    let earliest = creationDates[current.id] ?? .distantFuture
                    if date < earliest || (date == earliest && note.id < current.id) {
                        days.daily[note.daily] = note
                    }
                } else {
                    days.daily[note.daily] = note
                }
            }
            let createdDay = creationDates[note.id].map { VaultDates.key(for: $0, in: calendar) }
            if let createdDay {
                days.activity[createdDay, default: []].append(CalendarNoteActivity(note: note, created: true))
            }
            let modified = Date(timeIntervalSince1970: TimeInterval(note.modifiedUnix))
            let modifiedDay = VaultDates.key(for: modified, in: calendar)
            if modifiedDay != createdDay {
                days.activity[modifiedDay, default: []].append(CalendarNoteActivity(note: note, created: false))
            }
        }
        for entry in todos where !entry.item.due.isEmpty {
            days.due[entry.item.due, default: []].append(entry)
        }
        return days
    }
}

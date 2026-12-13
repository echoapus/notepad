import AppIntents
import Foundation
import WidgetKit

struct ToggleTodoIntent: AppIntent {
    static let title: LocalizedStringResource = "Complete Todo"
    static let openAppWhenRun = false
    static let isDiscoverable = false

    @Parameter(title: "Note ID") var noteID: String
    @Parameter(title: "Todo Index") var index: Int
    @Parameter(title: "Todo Text") var text: String

    init() {}

    init(item: TodoWidgetItem) {
        noteID = item.noteID
        index = Int(item.index)
        text = item.text
    }

    func perform() async throws -> some IntentResult {
        guard let index = UInt32(exactly: index) else { return .result() }
        let change = PendingTodoChange(noteID: noteID, index: index, text: text, done: true)
        try TodoWidgetStore.update { store in
            if !store.pending.contains(where: {
                $0.noteID == change.noteID && $0.index == change.index &&
                    $0.text.utf8.elementsEqual(change.text.utf8) && $0.done == change.done
            }) {
                store.pending.append(change)
            }
            store.items.removeAll(where: change.matches)
        }
        WidgetCenter.shared.reloadAllTimelines()
        return .result()
    }
}

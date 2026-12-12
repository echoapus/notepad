import XCTest
import UIKit
@testable import Notepad

final class DraftTests: XCTestCase {
    @MainActor
    func testDraftSurvivesOriginalFolderMoving() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let folder = try core.createFolder(parent: "", name: "Original")
        let note = try core.createNote(title: "Test", folder: folder)
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)
        textView.text = editor.text + "unsaved draft"
        editor.handleTextDidChange()
        try core.deleteNote(id: note.id)
        try core.deleteFolder(path: folder)

        XCTAssertFalse(editor.flushSaveSync())
        editor.preserveUnsavedDraft()

        let tree = try core.tree(order: .title)
        let draft = try XCTUnwrap(tree.notes.first { $0.title == "Test（未儲存的編輯）" })
        XCTAssertTrue(try core.readNote(id: draft.id).text.contains("unsaved draft"))
        XCTAssertFalse(editor.isDirty)
    }
}

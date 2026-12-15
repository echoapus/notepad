import XCTest
import UIKit
@testable import Notepad

final class DraftTests: XCTestCase {
    @MainActor
    func testNewNoteFocusPlacesCaretAtUTF16BodyEnd() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Untitled Note", notebook: "")
        let initialText = try core.readNote(id: note.id).text
        _ = try core.saveNote(id: note.id, text: initialText + "🦫")

        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)
        XCTAssertEqual(textView.selectedRange.location, 0)

        editor.focusAtEndOfBodyWhenReady()
        try await Task.sleep(nanoseconds: 20_000_000)
        XCTAssertEqual(textView.selectedRange, NSRange(location: (editor.text as NSString).length, length: 0))

        textView.text = editor.text + "typed"
        textView.selectedRange = NSRange(location: 1, length: 0)
        editor.handleTextDidChange()
        try await Task.sleep(nanoseconds: 80_000_000)
        XCTAssertEqual(textView.selectedRange.location, 1)

        editor.detach(textView: textView)
        let replacement = UITextView()
        editor.attach(textView: replacement)
        XCTAssertEqual(replacement.selectedRange.location, 1)
    }

    @MainActor
    func testDraftSurvivesOriginalNotebookDeletion() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let notebook = try core.createNotebook(title: "Original")
        let note = try core.createNote(title: "Test", notebook: notebook.id)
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
        try core.deleteNotebook(id: notebook.id, notes: [note.id])

        XCTAssertFalse(editor.flushSaveSync())
        editor.preserveUnsavedDraft()

        let notes = try core.listVault(order: .title).notes
        let draft = try XCTUnwrap(notes.first { $0.title == "Test (Unsaved Edits)" })
        XCTAssertEqual(draft.notebook, "")
        XCTAssertTrue(try core.readNote(id: draft.id).text.contains("unsaved draft"))
        XCTAssertFalse(editor.isDirty)
    }

    @MainActor
    func testCoordinatedMovePreservesEditsAndUpdatesBaseline() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let source = try core.createNotebook(title: "Source")
        let target = try core.createNotebook(title: "Target")
        let note = try core.createNote(title: "Moving", notebook: source.id)
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        textView.text = editor.text + "\nbefore move"
        editor.handleTextDidChange()
        XCTAssertTrue(editor.isDirty)

        let noteID = note.id
        let targetID = target.id
        let moved = try await editor.performCoordinatedMutation { core in
            _ = try core.moveNote(id: noteID, notebook: targetID)
        }
        XCTAssertTrue(moved)
        XCTAssertFalse(editor.isDirty)
        XCTAssertEqual(editor.summary?.notebook, targetID)
        XCTAssertTrue(editor.text.contains("before move"))
        XCTAssertTrue(editor.text.contains(targetID))

        textView.text = editor.text + "\nafter move"
        editor.handleTextDidChange()
        let saved = await editor.flushSaveAsync()
        XCTAssertTrue(saved)
        XCTAssertFalse(editor.hasSaveConflict)

        let doc = try core.readNote(id: noteID)
        XCTAssertEqual(doc.summary.notebook, targetID)
        XCTAssertTrue(doc.text.contains("before move"))
        XCTAssertTrue(doc.text.contains("after move"))
    }

    @MainActor
    func testBoardConflictReloadsCanonicallyEquivalentDiskText() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Board", notebook: "")
        let header = "---\nkanban: true\n---\n## To Do\n"
        _ = try core.saveNote(id: note.id, text: header + "- [ ] Caf\u{00E9}\n")
        let editor = NoteEditorController(noteID: note.id)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        let snapshot = editor.text
        _ = try core.saveNote(id: note.id, text: header + "- [ ] Cafe\u{0301}\n")
        let updated = try kanbanAddCard(text: snapshot, column: 0, cardText: "New Card")
        XCTAssertThrowsError(try core.saveNoteIfUnchanged(id: note.id, text: updated, expected: snapshot)) { error in
            XCTAssertTrue(NoteEditorController.isExternalModificationError(error))
        }

        await editor.reloadFromDiskIfClean()?.value
        XCTAssertEqual(Array(editor.text.utf8), Array(try core.readNote(id: note.id).text.utf8))
    }
}

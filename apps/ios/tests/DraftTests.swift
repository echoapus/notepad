import XCTest
import UIKit
@testable import Notepad

final class DraftTests: XCTestCase {
    @MainActor
    func testSyncSavesDirtyDraftWhenDiskIsUnchanged() async throws {
        defer { NoteEditorController.isSyncLocked = false }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Unchanged", notebook: "")
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        NoteEditorController.isSyncLocked = true
        textView.text = editor.text + "typed during sync\n"
        editor.handleTextDidChange()
        XCTAssertTrue(editor.isDirty)
        NoteEditorController.isSyncLocked = false
        await editor.reconcileAfterSync()

        XCTAssertEqual(try core.readNote(id: note.id).text, editor.text)
        XCTAssertFalse(editor.isDirty)
    }

    @MainActor
    func testRecoveryDraftMergesCleanDiskChange() async throws {
        defer { NoteEditorController.isSyncLocked = false }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Recovery", notebook: "")
        let initial = try core.readNote(id: note.id).text + "A\nB\nC\n"
        _ = try core.saveNote(id: note.id, text: initial)
        let base = try core.readNote(id: note.id).text
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }

        NoteEditorController.isSyncLocked = true
        textView.text = base.replacingOccurrences(of: "A\nB", with: "A local\nB")
        editor.handleTextDidChange()
        try editor.writeRecoveryDraft()
        let remote = base.replacingOccurrences(of: "B\nC\n", with: "B\nC remote\n")
        _ = try core.saveNote(id: note.id, text: remote)
        NoteEditorController.isSyncLocked = false
        try NoteEditorController.recoverDrafts(core: core)

        XCTAssertEqual(
            try core.readNote(id: note.id).text,
            base.replacingOccurrences(of: "A\nB\nC\n", with: "A local\nB\nC remote\n")
        )
    }

    @MainActor
    func testRecoveryConflictPreservesDraftCopy() async throws {
        defer { NoteEditorController.isSyncLocked = false }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Recovery Conflict", notebook: "")
        let initial = try core.readNote(id: note.id).text + "A\n"
        _ = try core.saveNote(id: note.id, text: initial)
        let base = try core.readNote(id: note.id).text
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }

        NoteEditorController.isSyncLocked = true
        let local = base.replacingOccurrences(of: "A\n", with: "local\n")
        textView.text = local
        editor.handleTextDidChange()
        try editor.writeRecoveryDraft()
        let remote = base.replacingOccurrences(of: "A\n", with: "remote\n")
        _ = try core.saveNote(id: note.id, text: remote)
        NoteEditorController.isSyncLocked = false
        try NoteEditorController.recoverDrafts(core: core)

        XCTAssertEqual(try core.readNote(id: note.id).text, remote)
        let copy = try XCTUnwrap(core.listVault(order: .title).notes.first {
            $0.title == "Recovery Conflict (Unsaved Edits)"
        })
        XCTAssertTrue(try core.readNote(id: copy.id).text.contains("local\n"))
    }

    @MainActor
    func testSyncReconcilesCleanDraftAgainstChangedDisk() async throws {
        defer { NoteEditorController.isSyncLocked = false }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Merge", notebook: "")
        let initial = try core.readNote(id: note.id).text + "A\nB\nC\n"
        _ = try core.saveNote(id: note.id, text: initial)
        let base = try core.readNote(id: note.id).text
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        NoteEditorController.isSyncLocked = true
        textView.text = base.replacingOccurrences(of: "A\nB", with: "A local\nB")
        editor.handleTextDidChange()
        let remote = base.replacingOccurrences(of: "B\nC\n", with: "B\nC remote\n")
        _ = try core.saveNote(id: note.id, text: remote)
        XCTAssertTrue(editor.isDirty)
        NoteEditorController.isSyncLocked = false
        await editor.reconcileAfterSync()

        let expected = base.replacingOccurrences(of: "A\nB\nC\n", with: "A local\nB\nC remote\n")
        XCTAssertEqual(editor.text, expected)
        XCTAssertEqual(try core.readNote(id: note.id).text, expected)
        XCTAssertFalse(editor.isDirty)
    }

    @MainActor
    func testSyncConflictKeepsLocalTextAndRemoteDisk() async throws {
        defer { NoteEditorController.isSyncLocked = false }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Conflict", notebook: "")
        let initial = try core.readNote(id: note.id).text + "A\n"
        _ = try core.saveNote(id: note.id, text: initial)
        let base = try core.readNote(id: note.id).text
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }

        NoteEditorController.isSyncLocked = true
        let local = base + "local\n"
        textView.text = local
        editor.handleTextDidChange()
        let remote = base + "remote\n"
        _ = try core.saveNote(id: note.id, text: remote)
        NoteEditorController.isSyncLocked = false
        await editor.reconcileAfterSync()

        XCTAssertTrue(editor.hasSaveConflict)
        XCTAssertEqual(editor.text, local)
        XCTAssertEqual(try core.readNote(id: note.id).text, remote)
    }

    @MainActor
    func testTypingAfterAsyncSaveSnapshotIsSavedAgain() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Typing", notebook: "")
        let editor = NoteEditorController(noteID: note.id)
        let textView = UITextView()
        editor.attach(textView: textView)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        textView.text = editor.text + String(repeating: "first\n", count: 10_000)
        editor.handleTextDidChange()
        let saving = Task { await editor.flushSaveAsync() }
        await Task.yield()
        textView.text += "latest\n"
        editor.handleTextDidChange()
        let firstSaved = await saving.value
        let latestSaved = await editor.flushSaveAsync()
        XCTAssertTrue(firstSaved)
        XCTAssertTrue(latestSaved)
        XCTAssertEqual(try core.readNote(id: note.id).text, editor.text)
    }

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

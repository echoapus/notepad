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
        let header = "---\ntitle: \(note.title)\ncreated: \(note.created)\ncustom: 甲😀\n---\n"
        let base = header + "\nA\nB\nC\n"
        let file = directory.appendingPathComponent(note.path)
        try Data(base.utf8).write(to: file, options: .atomic)
        let editor = NoteEditorController(noteID: note.id)
        let textView = ReadingTextView()
        let coordinator = MarkdownTextView.Coordinator()
        textView.delegate = coordinator
        coordinator.attach(textView: textView, to: editor)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }

        NoteEditorController.isSyncLocked = true
        textView.selectedRange = NSRange(location: base.utf16.count, length: 0)
        textView.insertText("Local\n")
        XCTAssertEqual(editor.text, base + "Local\n")
        try editor.writeRecoveryDraft()
        let remoteHeader = header.replacingOccurrences(of: "甲😀", with: "Remote")
        let remote = remoteHeader + "\nA\nB\nC\n"
        try Data(remote.utf8).write(to: file, options: .atomic)
        NoteEditorController.isSyncLocked = false
        try NoteEditorController.recoverDrafts(core: core)

        XCTAssertEqual(
            try core.readNote(id: note.id).text,
            remote + "Local\n"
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
        let header = "---\ntitle: \(note.title)\ncreated: \(note.created)\ncustom: 甲😀\n---\n"
        let base = header + "\nA\nB\nC\n"
        let file = directory.appendingPathComponent(note.path)
        try Data(base.utf8).write(to: file, options: .atomic)
        let editor = NoteEditorController(noteID: note.id)
        let textView = ReadingTextView()
        let coordinator = MarkdownTextView.Coordinator()
        textView.delegate = coordinator
        coordinator.attach(textView: textView, to: editor)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        NoteEditorController.isSyncLocked = true
        textView.selectedRange = NSRange(location: base.utf16.count, length: 0)
        textView.insertText("Local\n")
        XCTAssertEqual(editor.text, base + "Local\n")
        let remoteHeader = header.replacingOccurrences(of: "甲😀", with: "Remote")
        let remote = remoteHeader + "\nA\nB\nC\n"
        try Data(remote.utf8).write(to: file, options: .atomic)
        XCTAssertTrue(editor.isDirty)
        NoteEditorController.isSyncLocked = false
        await editor.reconcileAfterSync()

        let expected = remote + "Local\n"
        XCTAssertEqual(editor.text, expected)
        XCTAssertEqual(textView.text, expected)
        XCTAssertEqual(editor.bodyStart, remoteHeader.utf16.count)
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
    func testPendingTitleCannotReplaceAnExternalRename() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Original", notebook: "")
        let editor = NoteEditorController(noteID: note.id)
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        let draft = NoteEditorController.TitleDraft(title: "Pending", originalTitle: note.title)
        let id = note.id
        editor.pendingTitleDraft = draft
        _ = try core.renameNote(id: id, title: "External")
        let renamed = try await editor.performCoordinatedMutation(
            expectedTitle: draft.originalTitle, clearsTitleDraft: true
        ) { core in
            _ = try core.renameNote(id: id, title: draft.title)
        }

        XCTAssertFalse(renamed)
        XCTAssertNil(editor.pendingTitleDraft)
        XCTAssertEqual(editor.summary?.title, "External")
        XCTAssertEqual(try core.readNote(id: id).summary.title, "External")
    }

    @MainActor
    func testHiddenPropertiesSurviveTypingSelectionPasteAndUndo() async throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Properties", notebook: "")
        let header = "---\ntitle: 'Properties'\ncreated: \(note.created)\ncustom: 甲😀\n..."
        let file = directory.appendingPathComponent(note.path)
        try Data(header.utf8).write(to: file, options: .atomic)

        let editor = NoteEditorController(noteID: note.id)
        let textView = ReadingTextView()
        let coordinator = MarkdownTextView.Coordinator()
        textView.delegate = coordinator
        coordinator.attach(textView: textView, to: editor)
        defer { coordinator.detach() }
        editor.configure(core: core, themeID: "default-light", fontSize: 17, onSaved: { _ in }, onError: { _ in })
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertTrue(editor.isLoaded)

        let scene = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
        let oldWindow = scene?.keyWindow
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 600))
        let host = UIViewController()
        host.view = textView
        window.rootViewController = host
        window.makeKeyAndVisible()
        defer {
            textView.resignFirstResponder()
            window.isHidden = true
            oldWindow?.makeKey()
        }
        XCTAssertTrue(textView.becomeFirstResponder())
        let undo = try XCTUnwrap(textView.undoManager)

        let boundary = header.utf16.count
        XCTAssertEqual(textView.text, header)
        XCTAssertEqual(editor.bodyStart, boundary)
        XCTAssertEqual(textView.selectedRange, NSRange(location: boundary, length: 0))
        XCTAssertEqual(textView.textStorage.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor, .clear)

        textView.selectedTextRange = textView.textRange(
            from: textView.beginningOfDocument, to: textView.endOfDocument
        )
        XCTAssertEqual(textView.selectedRange, NSRange(location: boundary, length: 0))
        XCTAssertFalse(coordinator.textView(
            textView, shouldChangeTextIn: NSRange(location: 1, length: 2), replacementText: "replacement"
        ))
        textView.deleteBackward()
        XCTAssertEqual(textView.text, header)

        undo.beginUndoGrouping()
        textView.insertText("Typed")
        undo.endUndoGrouping()
        XCTAssertEqual(editor.text, header + "\nTyped")
        XCTAssertTrue(undo.canUndo)
        undo.undo()
        XCTAssertEqual(editor.text, header)
        undo.redo()
        XCTAssertEqual(editor.text, header + "\nTyped")

        textView.selectAll(nil)
        XCTAssertEqual(textView.selectedRange, NSRange(location: boundary + 1, length: 5))
        textView.deleteBackward()
        XCTAssertEqual(editor.text, header + "\n")

        let pasteboard = UIPasteboard.general
        let previousItems = pasteboard.items
        defer { pasteboard.items = previousItems }
        pasteboard.string = "Pasted 😀"
        textView.paste(nil)
        XCTAssertEqual(editor.text, header + "\nPasted 😀")
        XCTAssertTrue(editor.flushSaveSync())
        XCTAssertEqual(try Data(contentsOf: file), Data((header + "\nPasted 😀").utf8))

        editor.toggleNoteProperties()
        textView.selectedRange = NSRange(location: 1, length: 1)
        XCTAssertEqual(textView.selectedRange, NSRange(location: 1, length: 1))
        editor.toggleNoteProperties()
        XCTAssertEqual(textView.selectedRange, NSRange(location: boundary + 1, length: 0))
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

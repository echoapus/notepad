import AppKit
import Foundation
@testable import Notepad

@main
struct SaveSmoke {
    @MainActor
    static func main() async throws {
        _ = NSApplication.shared
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }

        let core = try NotepadCore.open(vaultPath: directory.path)
        let note = try core.createNote(title: "Test", notebook: "")
        let app = AppState()
        app.core = core
        guard let editor = app.editorController(for: note.id) else { fatalError("missing editor") }
        let view = MarkdownNSTextView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let scroll = NSScrollView(frame: view.frame)
        scroll.documentView = view
        editor.attach(textView: view, scrollView: scroll, initialScrollPosition: 0)
        editor.loadIfNeeded()
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        precondition(editor.isLoaded, "editor did not load")

        view.string = editor.text + "first\n"
        editor.handleTextDidChange()
        editor.flushSave()
        view.string += "second\n"
        editor.handleTextDidChange()
        precondition(editor.flushSaveSync(), "final save failed")
        try await Task.sleep(nanoseconds: 100_000_000)
        let saved = try core.readNote(id: note.id)
        precondition(saved.text.contains("first\nsecond\n"))

        _ = try core.saveNote(id: note.id, text: "external change\n")
        view.string += "unsaved\n"
        editor.handleTextDidChange()
        let delegate = AppDelegate()
        delegate.appState = app
        precondition(delegate.applicationShouldTerminate(NSApp) == .terminateCancel)
        precondition(editor.isDirty && view.string.contains("unsaved"))
        let external = try core.readNote(id: note.id)
        precondition(external.text.contains("external change"))
        precondition(editor.diskConflict == .modified)
        await app.keepMine(editor)
        let kept = try core.readNote(id: note.id)
        precondition(kept.text.contains("unsaved") && !editor.isDirty && editor.diskConflict == nil)

        _ = try core.saveNote(id: note.id, text: "second external change\n")
        view.string += "discarded\n"
        editor.handleTextDidChange()
        precondition(!editor.flushSaveSync() && editor.diskConflict == .modified)
        await app.discardMine(editor)
        precondition(view.string.contains("second external change") && !view.string.contains("discarded"))
        precondition(!editor.isDirty && editor.diskConflict == nil)

        try core.deleteNote(id: note.id)
        view.string += "kept after delete\n"
        editor.handleTextDidChange()
        precondition(!editor.flushSaveSync() && editor.diskConflict == .deleted)
        await app.keepMine(editor)
        let recovered = try core.listVault(order: .modified).notes.contains {
            try core.readNote(id: $0.id).text.contains("kept after delete")
        }
        precondition(recovered)

        try await checkMissingFolder(core: core)
        try await checkHiddenNoteProperties(core: core, directory: directory)

        let code = "😀\n```\n甲\n```\n" as NSString
        let boxes = highlight(text: code as String, themeId: "default-light").codeBoxes
        precondition(EditorKeyHandler.isSelectionInsideCodeBox(
            NSRange(location: 7, length: 0), in: code, codeBoxes: boxes, isHighlightUpToDate: true
        ))
        precondition(!EditorKeyHandler.isSelectionInsideCodeBox(
            NSRange(location: 9, length: 0), in: code, codeBoxes: boxes, isHighlightUpToDate: true
        ))

        let viewport = NSRect(x: 0, y: 100, width: 400, height: 240)
        let firstLine = NSRect(x: 360, y: 120, width: 2, height: 20)
        let lastLine = NSRect(x: 60, y: 180, width: 2, height: 20)
        let below = FloatingFormatBar.frame(from: firstLine, to: lastLine, in: viewport)
        precondition(below?.minY == 208 && below?.maxX == 392)
        let above = FloatingFormatBar.frame(from: lastLine, to: lastLine, in: viewport)
        precondition(above?.maxY == 172)
        let fullViewport = FloatingFormatBar.frame(from: firstLine, to: viewport, in: viewport)
        precondition(fullViewport?.maxY == 332)
        precondition(FloatingFormatBar.frame(from: .zero, to: .zero, in: viewport) == nil)

        print("SaveSmoke passed")
    }

    /// 整個資料夾不見時要回報錯誤，不能當成筆記被刪除
    @MainActor
    private static func checkMissingFolder(core: NotepadCore) async throws {
        let note = try core.createNote(title: "Missing Folder", notebook: "")
        var reportedError = false
        let editor = EditorController(
            noteID: note.id, core: core, themeID: "default-light",
            isFolderAvailable: { false }, onError: { _ in reportedError = true }
        )
        let view = MarkdownNSTextView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let scroll = NSScrollView(frame: view.frame)
        scroll.documentView = view
        editor.attach(textView: view, scrollView: scroll, initialScrollPosition: 0)
        editor.loadIfNeeded()
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        precondition(editor.isLoaded, "editor did not load")

        try core.deleteNote(id: note.id)
        view.string += "unsaved\n"
        editor.handleTextDidChange()
        precondition(!editor.flushSaveSync() && reportedError && editor.diskConflict == nil && editor.isDirty)
    }

    @MainActor
    private static func checkHiddenNoteProperties(core: NotepadCore, directory: URL) async throws {
        let note = try core.createNote(title: "Properties", notebook: "")
        let file = directory.appendingPathComponent(note.path)
        let header = "---\ntitle:  'Properties' # original spelling\ncreated: \(note.created)\ncustom: 甲😀\n...\t"
        try Data(header.utf8).write(to: file, options: .atomic)

        let editor = EditorController(noteID: note.id, core: core, themeID: "default-light")
        let frame = NSRect(x: 0, y: 0, width: 400, height: 300)
        let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
        let view = MarkdownNSTextView(usingTextLayoutManager: true)
        view.frame = frame
        view.allowsUndo = true
        view.isRichText = false
        let scroll = NSScrollView(frame: frame)
        scroll.documentView = view
        window.contentView = scroll
        let coordinator = MarkdownEditorView.Coordinator()
        view.delegate = coordinator
        coordinator.attach(
            textView: view, scrollView: scroll, to: editor,
            initialScrollPosition: 0, onScrollPositionChange: nil
        )
        defer { coordinator.detach() }
        editor.loadIfNeeded()
        for _ in 0..<100 where !editor.isLoaded {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        precondition(editor.isLoaded)
        window.makeFirstResponder(view)
        guard let undo = view.undoManager else { fatalError("missing undo manager") }
        undo.groupsByEvent = false
        func edit(_ change: () -> Void) {
            undo.beginUndoGrouping()
            change()
            view.breakUndoCoalescing()
            undo.endUndoGrouping()
        }

        let bodyStart = header.utf16.count
        precondition(view.string == header && editor.bodyStart == bodyStart)
        precondition(view.selectedRange() == NSRange(location: bodyStart, length: 0))
        view.setSelectedRange(NSRange(location: 0, length: 1))
        precondition(view.selectedRange() == NSRange(location: bodyStart, length: 0))
        precondition(!view.shouldChangeText(in: NSRange(location: 0, length: 1), replacementString: "x"))
        editor.toggleNoteProperties()
        view.setSelectedRange(NSRange(location: 0, length: 1))
        precondition(view.selectedRange() == NSRange(location: 0, length: 1))
        editor.toggleNoteProperties()
        precondition(view.selectedRange() == NSRange(location: bodyStart, length: 0))
        view.deleteBackward(nil)
        precondition(view.string == header)

        edit { view.insertText("Typed", replacementRange: view.selectedRange()) }
        precondition(view.string == header + "\nTyped")
        undo.undo()
        precondition(view.string == header)
        undo.redo()
        precondition(view.string == header + "\nTyped")

        view.selectAll(nil)
        precondition(view.selectedRange() == NSRange(location: bodyStart + 1, length: 5))
        edit { view.deleteBackward(nil) }
        precondition(view.string == header + "\n")

        let pasteboard = NSPasteboard.withUniqueName()
        pasteboard.setString("Pasted\n", forType: .string)
        edit { precondition(view.readSelection(from: pasteboard, type: .string)) }
        precondition(view.string == header + "\nPasted\n")
        precondition(editor.flushSaveSync())
        let saved = try Data(contentsOf: file)
        precondition(saved == Data((header + "\nPasted\n").utf8))

        EditorController.isSyncLocked = true
        edit {
            view.insertText("Local\n", replacementRange: NSRange(location: view.string.utf16.count, length: 0))
        }
        EditorController.isSyncLocked = false
        let remoteHeader = header.replacingOccurrences(of: "custom: 甲😀", with: "custom: Remote")
        try Data((remoteHeader + "\nPasted\n").utf8).write(to: file, options: .atomic)
        undo.beginUndoGrouping()
        await editor.reconcileAfterSync()
        undo.endUndoGrouping()
        let merged = remoteHeader + "\nPasted\nLocal\n"
        precondition(view.string == merged && editor.bodyStart == (remoteHeader + "\n").utf16.count)
        precondition(editor.flushSaveSync())
        let savedMerge = try Data(contentsOf: file)
        precondition(savedMerge == Data(merged.utf8))
        undo.undo()
        precondition(view.string == header + "\nPasted\nLocal\n")
        undo.redo()
        precondition(view.string == merged)
    }
}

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
}

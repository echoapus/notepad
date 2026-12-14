import SwiftUI
import UIKit
import WebKit

enum NoteExportFormat: String, Sendable {
    case html
    case pdf
}

struct ExportedNote: Identifiable, Sendable {
    let url: URL
    var id: URL { url }
}

actor NoteExportFiles {
    static let shared = NoteExportFiles()

    func write(_ data: Data, title: String, format: NoteExportFormat) throws -> ExportedNote {
        try Task.checkCancellation()
        let manager = FileManager.default
        let directory = URL.temporaryDirectory.appendingPathComponent("NotepadExports", isDirectory: true)
        if manager.fileExists(atPath: directory.path) {
            try manager.removeItem(at: directory)
        }
        try manager.createDirectory(at: directory, withIntermediateDirectories: true)
        let url = directory.appendingPathComponent(Self.filename(title: title, format: format), isDirectory: false)
        try data.write(to: url, options: .atomic)
        return ExportedNote(url: url)
    }

    static func filename(title: String, format: NoteExportFormat) -> String {
        let invalid = CharacterSet.controlCharacters.union(CharacterSet(charactersIn: "/\\:"))
        let clean = title.components(separatedBy: invalid).joined(separator: "_")
            .trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: ".")))

        var base = ""
        var bytes = 0
        for character in clean {
            let size = String(character).utf8.count
            guard bytes + size <= 240 else { break }
            base.append(character)
            bytes += size
        }
        return "\(base.isEmpty ? "Note" : base).\(format.rawValue)"
    }
}

struct NoteShareSheet: UIViewControllerRepresentable {
    let url: URL
    let onDismiss: @MainActor () -> Void

    func makeUIViewController(context: Context) -> UIActivityViewController {
        let controller = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        controller.completionWithItemsHandler = { _, _, _, _ in
            Task { @MainActor in onDismiss() }
        }
        return controller
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

@MainActor
final class NotePDFRenderer: NSObject, WKNavigationDelegate {
    private var load: CheckedContinuation<Void, Error>?

    func render(_ html: String) async throws -> Data {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        let webView = WKWebView(frame: CGRect(x: 0, y: 0, width: 768, height: 1024), configuration: configuration)
        webView.navigationDelegate = self
        defer { webView.navigationDelegate = nil }

        // Match the in-app preview's resource policy while loading the standalone export.
        var page = html
        if let head = page.range(of: "<head>") {
            page.insert(contentsOf: """
                <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src data:;">
                """, at: head.upperBound)
        }

        try await withTaskCancellationHandler {
            try Task.checkCancellation()
            try await withCheckedThrowingContinuation { continuation in
                load = continuation
                if webView.loadHTMLString(page, baseURL: nil) == nil {
                    finishLoading(.failure(URLError(.unknown)))
                }
            }
        } onCancel: {
            Task { @MainActor in
                self.finishLoading(.failure(CancellationError()))
                webView.stopLoading()
            }
        }

        try Task.checkCancellation()
        return try await webView.pdf(configuration: WKPDFConfiguration())
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        finishLoading(.success(()))
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        finishLoading(.failure(error))
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        finishLoading(.failure(error))
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        finishLoading(.failure(URLError(.cannotDecodeContentData)))
    }

    private func finishLoading(_ result: Result<Void, Error>) {
        let continuation = load
        load = nil
        continuation?.resume(with: result)
    }
}

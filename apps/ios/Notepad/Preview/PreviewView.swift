import SwiftUI
import UIKit
import WebKit

/// 從 App bundle 的 `Preview/preview.html` 組合完整預覽頁面，保持內嵌腳本原封不動以維持 CSP SHA-256 雜湊有效
private enum PreviewHTMLBuilder {
    private struct BundleTemplate {
        let html: String
        let baseURL: URL
    }

    private static let cachedTemplate: BundleTemplate? = {
        guard let templateURL = Bundle.main.url(
            forResource: "preview",
            withExtension: "html",
            subdirectory: "Preview"
        ),
        let html = try? String(contentsOf: templateURL, encoding: .utf8)
        else {
            return nil
        }
        let folderURL = templateURL.deletingLastPathComponent().standardizedFileURL
        return BundleTemplate(html: html, baseURL: folderURL)
    }()

    /// 預覽沿用編輯器字級：預設 17 點對應預覽的 17px
    static func fontCSS(size: Double) -> String {
        let pixels = (size * 10).rounded() / 10
        return "\n@media screen { body { font-size: \(pixels)px; } }"
    }

    static func buildPage(
        content: PreviewContent, fontCSS: String, displayTitle: String
    ) -> (html: String, baseURL: URL?) {
        let safeDataTheme = content.dataTheme == "dark" ? "dark" : "light"
        let title = displayTitle
            .replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
        // 保留正文的 HTML 標題索引，供大綱跳轉。
        let titleHTML = title.isEmpty ? "" :
            """
            <div role="heading" aria-level="1" style="font-size:30px;font-weight:700;line-height:1.25;margin-bottom:1em">\(title)</div>
            """
        let bodyHTML = titleHTML + content.bodyHtml
        let margin = NoteReadingLayout.horizontalMargin
        let columnWidth = NoteReadingLayout.maxTextWidth + 2 * margin
        let screenCSS = fontCSS + """

        @media screen {
          main#content {
            box-sizing: border-box;
            max-width: \(columnWidth)px;
            padding-inline: \(margin)px;
            padding-top: \(NoteReadingLayout.topMargin)px;
          }
          main#content > :first-child { margin-top: 0; }
        }
        """

        guard let template = cachedTemplate else {
            return (fallbackHTML(content: content, dataTheme: safeDataTheme, screenCSS: screenCSS, bodyHTML: bodyHTML), nil)
        }

        var page = template.html

        // 1. 僅替換 <html> 開頭標籤中的 data-theme（只取代第一次出現，避免改動正文或內嵌腳本）
        if let range = page.range(of: "data-theme=\"light\"") {
            page.replaceSubrange(range, with: "data-theme=\"\(safeDataTheme)\"")
        } else if let range = page.range(of: "data-theme=\"dark\"") {
            page.replaceSubrange(range, with: "data-theme=\"\(safeDataTheme)\"")
        }

        // 2. 替換主題 CSS 變數佔位符
        if let range = page.range(of: "/*THEME_VARS*/") {
            page.replaceSubrange(range, with: content.themeCss + screenCSS)
        }

        // 3. 最後替換正文 HTML，確保筆記原文含上述佔位字樣時不會干擾前面替換
        if let range = page.range(of: "<!--BODY-->") {
            page.replaceSubrange(range, with: bodyHTML)
        }

        return (page, template.baseURL)
    }

    private static func fallbackHTML(
        content: PreviewContent,
        dataTheme: String,
        screenCSS: String,
        bodyHTML: String
    ) -> String {
        """
        <!DOCTYPE html>
        <html lang="en" data-theme="\(dataTheme)">
        <head>
          <meta charset="utf-8" />
          <meta name="viewport" content="width=device-width, initial-scale=1.0" />
          <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src vault: data:;" />
          <title>Note Preview</title>
          <style>
            \(content.themeCss)
            body {
              margin: 0;
              background: var(--bg, #ffffff);
              color: var(--fg, #2a2320);
              font-family: -apple-system, BlinkMacSystemFont, "PingFang TC", sans-serif;
              line-height: 1.85;
            }
            main#content {
              margin: 0 auto;
              padding-bottom: 24px;
              overflow-wrap: break-word;
            }
            \(screenCSS)
          </style>
        </head>
        <body>
          <main id="content">\(bodyHTML)</main>
        </body>
        </html>
        """
    }
}

/// 將 `WKWebView` 包裝為 iOS SwiftUI 預覽檢視，支援非同步渲染、主題切換、`vault://` 資源與連結攔截
/// 要求預覽捲到第 `index` 個標題；每次點選都是新的 `id`
struct PreviewHeadingJump {
    let id = UUID()
    let index: Int
}

struct PreviewView: UIViewRepresentable {
    /// 所有預覽共用同一個暫存資料區，避免每次切換預覽都新建一個
    @MainActor private static let dataStore = WKWebsiteDataStore.nonPersistent()

    let core: NotepadCore
    let noteID: String
    let displayTitle: String
    let markdown: String
    let themeID: String
    let vaultPath: String
    let vaultRevision: Int
    let editorFontSize: Double
    let headingJump: PreviewHeadingJump?
    var onOpenNoteLink: (@MainActor (String) -> Void)?

    private var fontCSS: String {
        PreviewHTMLBuilder.fontCSS(size: editorFontSize)
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeUIView(context: Context) -> WKWebView {
        let schemeHandler = VaultSchemeHandler(vaultPath: vaultPath)

        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(schemeHandler, forURLScheme: VaultSchemeHandler.scheme)
        configuration.defaultWebpagePreferences.allowsContentJavaScript = true
        configuration.websiteDataStore = Self.dataStore

        let webView = WKWebView(frame: .zero, configuration: configuration)
        webView.navigationDelegate = context.coordinator
        webView.uiDelegate = context.coordinator
        webView.allowsBackForwardNavigationGestures = false
        webView.allowsLinkPreview = false
        webView.isOpaque = false

        let backgroundColor = UIColor(hex: editorColors(themeId: themeID).background) ?? .systemBackground
        webView.backgroundColor = backgroundColor
        webView.scrollView.backgroundColor = backgroundColor
        webView.underPageBackgroundColor = backgroundColor

        context.coordinator.handledJumpID = headingJump?.id
        context.coordinator.attach(
            webView: webView,
            schemeHandler: schemeHandler,
            onOpenNoteLink: onOpenNoteLink
        )
        context.coordinator.renderIfNeeded(
            core: core,
            noteID: noteID,
            markdown: markdown,
            themeID: themeID,
            vaultPath: vaultPath,
            vaultRevision: vaultRevision,
            fontCSS: fontCSS,
            displayTitle: displayTitle
        )

        return webView
    }

    func updateUIView(_ webView: WKWebView, context: Context) {
        let coordinator = context.coordinator
        coordinator.onOpenNoteLink = onOpenNoteLink
        coordinator.renderIfNeeded(
            core: core,
            noteID: noteID,
            markdown: markdown,
            themeID: themeID,
            vaultPath: vaultPath,
            vaultRevision: vaultRevision,
            fontCSS: fontCSS,
            displayTitle: displayTitle
        )
        coordinator.jumpIfNeeded(headingJump)
    }

    static func dismantleUIView(_ webView: WKWebView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        private weak var webView: WKWebView?
        private var schemeHandler: VaultSchemeHandler?

        var onOpenNoteLink: (@MainActor (String) -> Void)?
        var handledJumpID: UUID?

        private var lastRenderedNoteID: String?
        private var lastRenderedMarkdown: String?
        private var lastRenderedThemeID: String?
        private var lastRenderedVaultPath: String?
        private var lastRenderedVaultRevision: Int?
        private var lastRenderedFontCSS: String?
        private var lastRenderedDisplayTitle: String?
        private var previewBaseURL: URL?

        private var renderTask: Task<Void, Never>?
        private var renderGeneration: UInt64 = 0

        func attach(
            webView: WKWebView,
            schemeHandler: VaultSchemeHandler,
            onOpenNoteLink: (@MainActor (String) -> Void)?
        ) {
            self.webView = webView
            self.schemeHandler = schemeHandler
            self.onOpenNoteLink = onOpenNoteLink
        }

        func detach() {
            renderTask?.cancel()
            renderTask = nil
            schemeHandler?.cancelAllTasks()

            webView?.navigationDelegate = nil
            webView?.uiDelegate = nil
            webView = nil
            schemeHandler = nil
            onOpenNoteLink = nil
        }

        func jumpIfNeeded(_ jump: PreviewHeadingJump?) {
            guard let jump, jump.id != handledJumpID else { return }
            handledJumpID = jump.id
            webView?.evaluateJavaScript(
                "document.querySelectorAll('h1,h2,h3,h4,h5,h6')[\(jump.index)]?.scrollIntoView()",
                completionHandler: nil
            )
        }

        func renderIfNeeded(
            core: NotepadCore, noteID: String, markdown: String, themeID: String,
            vaultPath: String, vaultRevision: Int, fontCSS: String, displayTitle: String
        ) {
            if lastRenderedVaultPath != vaultPath {
                schemeHandler?.updateVaultPath(vaultPath)
            }

            guard lastRenderedNoteID != noteID
                || lastRenderedMarkdown?.utf8.elementsEqual(markdown.utf8) != true
                || lastRenderedThemeID != themeID
                || lastRenderedVaultPath != vaultPath
                || lastRenderedVaultRevision != vaultRevision
                || lastRenderedFontCSS != fontCSS
                || lastRenderedDisplayTitle != displayTitle
            else {
                return
            }

            lastRenderedNoteID = noteID
            lastRenderedMarkdown = markdown
            lastRenderedThemeID = themeID
            lastRenderedVaultPath = vaultPath
            lastRenderedVaultRevision = vaultRevision
            lastRenderedFontCSS = fontCSS
            lastRenderedDisplayTitle = displayTitle

            renderTask?.cancel()
            renderGeneration &+= 1
            let generation = renderGeneration

            renderTask = Task { [weak self] in
                guard let self else { return }

                let (content, backgroundHex) = await Task.detached(priority: .userInitiated) {
                    let preview = (try? core.renderNotePreview(id: noteID, markdown: markdown, themeId: themeID))
                        ?? renderPreview(markdown: markdown, themeId: themeID)
                    let palette = editorColors(themeId: themeID)
                    return (preview, palette.background)
                }.value

                guard !Task.isCancelled,
                      generation == self.renderGeneration,
                      let webView = self.webView
                else {
                    return
                }

                let backgroundColor = UIColor(hex: backgroundHex) ?? .systemBackground
                webView.backgroundColor = backgroundColor
                webView.scrollView.backgroundColor = backgroundColor
                webView.underPageBackgroundColor = backgroundColor

                let built = PreviewHTMLBuilder.buildPage(content: content, fontCSS: fontCSS, displayTitle: displayTitle)
                self.previewBaseURL = built.baseURL
                webView.loadHTMLString(built.html, baseURL: built.baseURL)
            }
        }

        // MARK: - WKNavigationDelegate

        // 用 async 版本：iOS 18 SDK 的 decisionHandler 版本簽名不同，舊寫法可能不會被呼叫
        func webView(
            _ webView: WKWebView,
            decidePolicyFor navigationAction: WKNavigationAction
        ) async -> WKNavigationActionPolicy {
            guard let requestURL = navigationAction.request.url else { return .cancel }

            let scheme = requestURL.scheme?.lowercased()

            if scheme == "notepad-note" {
                if navigationAction.navigationType == .linkActivated {
                    onOpenNoteLink?(requestURL.absoluteString)
                }
                return .cancel
            }

            if navigationAction.navigationType == .linkActivated || navigationAction.targetFrame == nil {
                if scheme == "http" || scheme == "https" || scheme == "mailto" {
                    _ = await UIApplication.shared.open(requestURL)
                    return .cancel
                }
                if isVaultMarkdownLink(requestURL) {
                    onOpenNoteLink?(requestURL.absoluteString)
                    return .cancel
                }
                return isSameDocumentAnchor(requestURL, currentURL: webView.url) ? .allow : .cancel
            }

            return isAllowedInitialLoad(requestURL) ? .allow : .cancel
        }

        // MARK: - WKUIDelegate

        func webView(
            _ webView: WKWebView,
            createWebViewWith configuration: WKWebViewConfiguration,
            for navigationAction: WKNavigationAction,
            windowFeatures: WKWindowFeatures
        ) -> WKWebView? {
            if let url = navigationAction.request.url {
                if let scheme = url.scheme?.lowercased(),
                   scheme == "http" || scheme == "https" || scheme == "mailto"
                {
                    UIApplication.shared.open(url)
                } else if url.scheme?.lowercased() == "notepad-note" {
                    if navigationAction.navigationType == .linkActivated {
                        onOpenNoteLink?(url.absoluteString)
                    }
                } else if isVaultMarkdownLink(url) {
                    onOpenNoteLink?(url.absoluteString)
                }
            }
            return nil
        }

        // MARK: - URL Policy Helpers

        private func isVaultMarkdownLink(_ url: URL) -> Bool {
            guard url.scheme?.lowercased() == VaultSchemeHandler.scheme else {
                return false
            }
            let absolute = url.absoluteString
            let schemeColon = "\(VaultSchemeHandler.scheme):"
            guard absolute.count > schemeColon.count,
                  absolute.prefix(schemeColon.count).caseInsensitiveCompare(schemeColon) == .orderedSame
            else {
                return false
            }
            var rawPath = String(absolute.dropFirst(schemeColon.count))
            if rawPath.hasPrefix("//") {
                rawPath = String(rawPath.dropFirst(2))
            }
            if let cutIndex = rawPath.firstIndex(where: { $0 == "#" || $0 == "?" }) {
                rawPath = String(rawPath[..<cutIndex])
            }
            let decoded = rawPath.removingPercentEncoding ?? rawPath
            return decoded.lowercased().hasSuffix(".md")
        }

        private func isAllowedInitialLoad(_ url: URL) -> Bool {
            if url.absoluteString == "about:blank" {
                return true
            }
            guard let previewBaseURL,
                  let stripped = urlWithoutFragment(url),
                  stripped.isFileURL
            else {
                return false
            }
            return stripped.standardizedFileURL.path == previewBaseURL.standardizedFileURL.path
        }

        private func isSameDocumentAnchor(_ url: URL, currentURL: URL?) -> Bool {
            guard url.fragment != nil,
                  let strippedTarget = urlWithoutFragment(url)
            else {
                return false
            }
            if let previewBaseURL, strippedTarget.isFileURL {
                if strippedTarget.standardizedFileURL.path == previewBaseURL.standardizedFileURL.path {
                    return true
                }
            }
            if let currentURL, let strippedCurrent = urlWithoutFragment(currentURL) {
                if strippedTarget.isFileURL && strippedCurrent.isFileURL {
                    return strippedTarget.standardizedFileURL.path == strippedCurrent.standardizedFileURL.path
                }
                return strippedTarget == strippedCurrent
            }
            return false
        }

        private func urlWithoutFragment(_ url: URL) -> URL? {
            guard var components = URLComponents(url: url, resolvingAgainstBaseURL: true) else {
                return nil
            }
            components.fragment = nil
            return components.url
        }
    }
}

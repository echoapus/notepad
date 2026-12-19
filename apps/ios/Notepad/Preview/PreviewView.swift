import SwiftUI
import UIKit
import WebKit

/// 將 `WKWebView` 包裝為 iOS SwiftUI 預覽檢視，支援非同步渲染、主題切換、`vault://` 資源與連結攔截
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
    let previewPreferences: PreviewPreferences
    let headingJump: PreviewHeadingJump?
    var onOpenNoteLink: (@MainActor (String) -> Void)?

    private var fontCSS: String {
        previewStyleCss(style: previewPreferences.style)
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
        private static let screenCSS = """

        @media screen {
          main#content {
            box-sizing: border-box;
            padding-inline: \(NoteReadingLayout.horizontalMargin)px;
            padding-top: \(NoteReadingLayout.topMargin)px;
          }
          main#content > :first-child { margin-top: 0; }
        }
        """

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

                let built = PreviewHTMLBuilder.buildPage(content: content, extraCSS: fontCSS + Self.screenCSS, displayTitle: displayTitle)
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
                if PreviewLinks.isVaultMarkdownLink(requestURL) {
                    onOpenNoteLink?(requestURL.absoluteString)
                    return .cancel
                }
                return PreviewLinks.isSameDocumentAnchor(requestURL, currentURL: webView.url, baseURL: previewBaseURL) ? .allow : .cancel
            }

            return PreviewLinks.isAllowedInitialLoad(requestURL, baseURL: previewBaseURL) ? .allow : .cancel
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
                } else if PreviewLinks.isVaultMarkdownLink(url) {
                    onOpenNoteLink?(url.absoluteString)
                }
            }
            return nil
        }
    }
}

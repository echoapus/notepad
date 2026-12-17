import AppKit
import SwiftUI
import WebKit

/// 自訂 `WKWebView` 子類別：監聽系統外觀變更與使用者捲動互動，以即時同步主題與分頁捲動位置
final class PreviewWKWebView: WKWebView {
    var onEffectiveAppearanceChanged: (@MainActor (Bool) -> Void)?
    var onUserScrollInteraction: (@MainActor () -> Void)?

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        onEffectiveAppearanceChanged?(isDark)
    }

    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        onUserScrollInteraction?()
    }

    override func mouseUp(with event: NSEvent) {
        super.mouseUp(with: event)
        onUserScrollInteraction?()
    }

    override func keyUp(with event: NSEvent) {
        super.keyUp(with: event)
        onUserScrollInteraction?()
    }
}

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

    /// 預覽沿用編輯器字型與字級：預設 16 點對應預覽的 17px
    static func fontCSS(family: String, size: Double) -> String {
        let pixels = (17 * size / AppState.defaultEditorFontSize * 10).rounded() / 10
        let name = family.filter { !"\"\\<>;{}".contains($0) }
        let stack = name.isEmpty ? "" : "font-family: \"\(name)\", var(--font-sans);"
        // 字級只套用在螢幕上，列印沿用 style.css 的列印字級
        return "\nbody { \(stack) }\n@media screen { body { font-size: \(pixels)px; } }"
    }

    static func buildPage(
        content: PreviewContent, fontCSS: String, displayTitle: String
    ) -> (html: String, baseURL: URL?) {
        let safeDataTheme = content.dataTheme == "dark" ? "dark" : "light"
        let title = displayTitle
            .replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
        // 保持 Markdown 大綱與 HTML 標題的索引一致。
        let titleHTML = title.isEmpty ? "" :
            "<div role=\"heading\" aria-level=\"1\" style=\"font-size:30px;font-weight:700;line-height:1.25;margin-bottom:1em\">\(title)</div>"
        let bodyHTML = titleHTML + content.bodyHtml

        guard let template = cachedTemplate else {
            return (fallbackHTML(content: content, dataTheme: safeDataTheme, bodyHTML: bodyHTML), nil)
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
            page.replaceSubrange(range, with: content.themeCss + fontCSS)
        }

        // 3. 最後替換正文 HTML，確保筆記原文含上述佔位字樣時不會干擾前面替換
        if let range = page.range(of: "<!--BODY-->") {
            page.replaceSubrange(range, with: bodyHTML)
        }

        return (page, template.baseURL)
    }

    private static func fallbackHTML(content: PreviewContent, dataTheme: String, bodyHTML: String) -> String {
        """
        <!DOCTYPE html>
        <html lang="en" data-theme="\(dataTheme)">
        <head>
          <meta charset="utf-8" />
          <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src vault: data:;" />
          <title>Note Preview</title>
          <style>
            \(content.themeCss)
            body {
              margin: 0;
              padding: 2rem 1.5rem;
              background: var(--bg, #ffffff);
              color: var(--fg, #2a2320);
              font-family: -apple-system, BlinkMacSystemFont, "PingFang TC", sans-serif;
              font-size: 17px;
              line-height: 1.85;
            }
            main#content {
              max-width: 80ch;
              margin: 0 auto;
            }
          </style>
        </head>
        <body>
          <main id="content">\(bodyHTML)</main>
        </body>
        </html>
        """
    }
}

/// 將 `WKWebView` 包裝為 SwiftUI 預覽檢視，支援非同步渲染、主題切換、捲動位置保留、外部連結攔截與列印
/// 要求預覽捲到第 `index` 個標題；每次點選都是新的 `id`
struct PreviewHeadingJump {
    let id = UUID()
    let index: Int
}

struct PreviewView: NSViewRepresentable {
    /// 所有預覽共用同一個暫存資料區，避免每次切換預覽都新建一個
    @MainActor private static let dataStore = WKWebsiteDataStore.nonPersistent()

    let tabID: String
    let noteID: String?
    let noteTitle: String
    let showsNoteTitle: Bool
    let markdown: String
    let themeID: String
    let vaultPath: String
    let vaultRevision: Int
    let initialScrollPosition: Double
    let headingJump: PreviewHeadingJump?
    let appState: AppState
    var onScrollPositionChange: (@MainActor (Double) -> Void)?
    var onAppearanceChange: (@MainActor (Bool) -> Void)?
    var onOpenNoteLink: (@MainActor (String) -> Void)?

    @MainActor private var fontCSS: String {
        PreviewHTMLBuilder.fontCSS(family: appState.editorFontFamily, size: appState.editorFontSize)
    }

    func makeCoordinator() -> Coordinator {
        Coordinator()
    }

    func makeNSView(context: Context) -> PreviewWKWebView {
        let schemeHandler = VaultSchemeHandler(vaultPath: vaultPath)

        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(schemeHandler, forURLScheme: VaultSchemeHandler.scheme)
        configuration.defaultWebpagePreferences.allowsContentJavaScript = true
        configuration.websiteDataStore = Self.dataStore

        let webView = PreviewWKWebView(frame: .zero, configuration: configuration)
        webView.navigationDelegate = context.coordinator
        webView.uiDelegate = context.coordinator
        webView.allowsBackForwardNavigationGestures = false
        webView.allowsLinkPreview = false
        webView.underPageBackgroundColor = NSColor(hex: editorColors(themeId: themeID).background) ?? .textBackgroundColor
        webView.onEffectiveAppearanceChanged = onAppearanceChange
        webView.onUserScrollInteraction = { [weak coordinator = context.coordinator] in
            coordinator?.scheduleScrollCapture()
        }

        context.coordinator.handledJumpID = headingJump?.id
        context.coordinator.attach(
            webView: webView,
            schemeHandler: schemeHandler,
            tabID: tabID,
            noteTitle: noteTitle,
            initialScrollPosition: initialScrollPosition,
            appState: appState,
            onScrollPositionChange: onScrollPositionChange,
            onOpenNoteLink: onOpenNoteLink
        )
        context.coordinator.renderIfNeeded(
            noteID: noteID,
            markdown: markdown,
            themeID: themeID,
            vaultPath: vaultPath,
            vaultRevision: vaultRevision,
            fontCSS: fontCSS,
            displayTitle: showsNoteTitle ? noteTitle : ""
        )

        return webView
    }

    func updateNSView(_ webView: PreviewWKWebView, context: Context) {
        webView.onEffectiveAppearanceChanged = onAppearanceChange

        let coordinator = context.coordinator
        coordinator.noteTitle = noteTitle
        coordinator.onScrollPositionChange = onScrollPositionChange
        coordinator.onOpenNoteLink = onOpenNoteLink

        if coordinator.tabID != tabID {
            coordinator.switchTab(
                to: tabID,
                noteTitle: noteTitle,
                initialScrollPosition: initialScrollPosition,
                appState: appState
            )
        }

        coordinator.renderIfNeeded(
            noteID: noteID,
            markdown: markdown,
            themeID: themeID,
            vaultPath: vaultPath,
            vaultRevision: vaultRevision,
            fontCSS: fontCSS,
            displayTitle: showsNoteTitle ? noteTitle : ""
        )
        coordinator.jumpIfNeeded(headingJump)
    }

    static func dismantleNSView(_ webView: PreviewWKWebView, coordinator: Coordinator) {
        coordinator.detach()
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        private static let scrollCaptureDebounceNanoseconds: UInt64 = 200_000_000
        private static let printAfterLoadDelayNanoseconds: UInt64 = 150_000_000

        private weak var webView: PreviewWKWebView?
        private var schemeHandler: VaultSchemeHandler?
        private weak var appState: AppState?

        private(set) var tabID: String = ""
        var handledJumpID: UUID?
        var noteTitle: String = ""
        var onScrollPositionChange: (@MainActor (Double) -> Void)?
        var onOpenNoteLink: (@MainActor (String) -> Void)?

        private var lastRenderedMarkdown: String?
        private var lastRenderedThemeID: String?
        private var lastRenderedVaultPath: String?
        private var lastRenderedVaultRevision: Int?
        private var lastRenderedFontCSS: String?
        private var lastRenderedDisplayTitle: String?
        private var lastLoadedHTML: String?
        private var lastLoadedBackgroundHex: String?
        private var previewBaseURL: URL?
        private var pageNavigation: WKNavigation?

        private var renderTask: Task<Void, Never>?
        private var renderGeneration: UInt64 = 0
        private var scrollCaptureTask: Task<Void, Never>?
        private var delayedPrintTask: Task<Void, Never>?

        private var isPageReady: Bool = false
        private var hasRestoredInitialScroll: Bool = false
        private var pendingScrollToRestore: Double = 0
        private var latestScrollY: Double = 0
        private var lastReportedScrollY: Double = 0

        func attach(
            webView: PreviewWKWebView,
            schemeHandler: VaultSchemeHandler,
            tabID: String,
            noteTitle: String,
            initialScrollPosition: Double,
            appState: AppState,
            onScrollPositionChange: (@MainActor (Double) -> Void)?,
            onOpenNoteLink: (@MainActor (String) -> Void)?
        ) {
            self.webView = webView
            self.schemeHandler = schemeHandler
            self.tabID = tabID
            self.noteTitle = noteTitle
            self.appState = appState
            self.onScrollPositionChange = onScrollPositionChange
            self.onOpenNoteLink = onOpenNoteLink

            let initialY = initialScrollPosition.isFinite ? max(0, initialScrollPosition) : 0
            self.pendingScrollToRestore = initialY
            self.latestScrollY = initialY
            self.lastReportedScrollY = initialY
            self.hasRestoredInitialScroll = false
            self.isPageReady = false

            registerPrintHandler(with: appState, for: tabID)
        }

        func switchTab(
            to newTabID: String,
            noteTitle: String,
            initialScrollPosition: Double,
            appState: AppState
        ) {
            flushKnownScrollPosition()
            self.appState?.unregisterPreviewPrintHandler(for: tabID)

            renderTask?.cancel()
            renderTask = nil
            scrollCaptureTask?.cancel()
            scrollCaptureTask = nil
            delayedPrintTask?.cancel()
            delayedPrintTask = nil

            self.tabID = newTabID
            self.noteTitle = noteTitle
            self.appState = appState
            self.lastRenderedMarkdown = nil
            self.lastRenderedThemeID = nil
            self.lastRenderedVaultPath = nil
            self.lastLoadedHTML = nil
            self.pageNavigation = nil
            self.isPageReady = false
            self.hasRestoredInitialScroll = false

            let initialY = initialScrollPosition.isFinite ? max(0, initialScrollPosition) : 0
            self.pendingScrollToRestore = initialY
            self.latestScrollY = initialY
            self.lastReportedScrollY = initialY

            registerPrintHandler(with: appState, for: newTabID)
        }

        func detach() {
            renderTask?.cancel()
            renderTask = nil
            scrollCaptureTask?.cancel()
            scrollCaptureTask = nil
            delayedPrintTask?.cancel()
            delayedPrintTask = nil

            appState?.unregisterPreviewPrintHandler(for: tabID)
            schemeHandler?.cancelAllTasks()

            if hasRestoredInitialScroll {
                flushKnownScrollPosition()
                if let webView, let callback = onScrollPositionChange {
                    webView.evaluateJavaScript("window.scrollY") { result, _ in
                        guard let y = Self.extractScrollY(from: result) else { return }
                        Task { @MainActor in
                            callback(y)
                        }
                    }
                }
            }

            webView?.navigationDelegate = nil
            webView?.uiDelegate = nil
            webView?.onEffectiveAppearanceChanged = nil
            webView?.onUserScrollInteraction = nil
            webView = nil
            schemeHandler = nil
            appState = nil
            onScrollPositionChange = nil
            onOpenNoteLink = nil
        }

        func renderIfNeeded(
            noteID: String?, markdown: String, themeID: String, vaultPath: String,
            vaultRevision: Int, fontCSS: String, displayTitle: String
        ) {
            if lastRenderedVaultPath != vaultPath {
                schemeHandler?.updateVaultPath(vaultPath)
                lastLoadedHTML = nil
            }

            guard lastRenderedMarkdown != markdown
                || lastRenderedThemeID != themeID
                || lastRenderedVaultPath != vaultPath
                || (noteID != nil && lastRenderedVaultRevision != vaultRevision)
                || lastRenderedFontCSS != fontCSS
                || lastRenderedDisplayTitle != displayTitle
            else {
                return
            }

            let isRerender = lastRenderedMarkdown != nil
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

                if isRerender && self.hasRestoredInitialScroll {
                    if let currentY = await self.readCurrentScrollY() {
                        self.latestScrollY = currentY
                        self.reportScrollPosition(currentY)
                    }
                }

                guard !Task.isCancelled, generation == self.renderGeneration else { return }

                let core = self.appState?.core
                let (content, backgroundHex) = await Task.detached(priority: .userInitiated) {
                    let preview = noteID.flatMap { id in
                        try? core?.renderNotePreview(id: id, markdown: markdown, themeId: themeID)
                    } ?? renderPreview(markdown: markdown, themeId: themeID)
                    let palette = editorColors(themeId: themeID)
                    return (preview, palette.background)
                }.value

                guard !Task.isCancelled,
                      generation == self.renderGeneration,
                      let webView = self.webView
                else {
                    return
                }

                self.renderTask = nil
                let built = PreviewHTMLBuilder.buildPage(content: content, fontCSS: fontCSS, displayTitle: displayTitle)
                guard self.lastLoadedHTML != built.html || self.lastLoadedBackgroundHex != backgroundHex
                else {
                    self.schedulePrintAfterLoad()
                    return
                }

                if self.hasRestoredInitialScroll {
                    self.pendingScrollToRestore = self.latestScrollY
                }
                self.isPageReady = false
                self.delayedPrintTask?.cancel()
                self.delayedPrintTask = nil
                webView.underPageBackgroundColor = NSColor(hex: backgroundHex) ?? .textBackgroundColor
                self.previewBaseURL = built.baseURL
                self.pageNavigation = webView.loadHTMLString(built.html, baseURL: built.baseURL)
                self.lastLoadedHTML = self.pageNavigation == nil ? nil : built.html
                self.lastLoadedBackgroundHex = backgroundHex
            }
        }

        // MARK: - Scroll Tracking & Restoration

        func jumpIfNeeded(_ jump: PreviewHeadingJump?) {
            guard let jump, jump.id != handledJumpID else { return }
            handledJumpID = jump.id
            webView?.evaluateJavaScript(
                "document.querySelectorAll('h1,h2,h3,h4,h5,h6')[\(jump.index)]?.scrollIntoView()",
                completionHandler: nil
            )
            scheduleScrollCapture()
        }

        func scheduleScrollCapture() {
            guard hasRestoredInitialScroll else { return }
            scrollCaptureTask?.cancel()
            scrollCaptureTask = Task { [weak self] in
                do {
                    try await Task.sleep(nanoseconds: Self.scrollCaptureDebounceNanoseconds)
                } catch {
                    return
                }
                guard let self, !Task.isCancelled, self.hasRestoredInitialScroll else { return }
                if let y = await self.readCurrentScrollY() {
                    self.latestScrollY = y
                    self.reportScrollPosition(y)
                }
            }
        }

        private func readCurrentScrollY() async -> Double? {
            guard let webView else { return nil }
            return await withCheckedContinuation { continuation in
                webView.evaluateJavaScript("window.scrollY") { result, _ in
                    continuation.resume(returning: Self.extractScrollY(from: result))
                }
            }
        }

        private func flushKnownScrollPosition() {
            guard hasRestoredInitialScroll else { return }
            reportScrollPosition(latestScrollY, force: true)
        }

        private func reportScrollPosition(_ scrollY: Double, force: Bool = false) {
            let clamped = scrollY.isFinite ? max(0, scrollY) : 0
            guard force || abs(lastReportedScrollY - clamped) >= 1.0 else { return }
            lastReportedScrollY = clamped
            onScrollPositionChange?(clamped)
        }

        nonisolated private static func extractScrollY(from result: Any?) -> Double? {
            if let number = result as? NSNumber {
                let value = number.doubleValue
                return value.isFinite ? max(0, value) : nil
            }
            if let value = result as? Double {
                return value.isFinite ? max(0, value) : nil
            }
            return nil
        }

        // MARK: - Printing

        private func registerPrintHandler(with appState: AppState, for tabID: String) {
            appState.registerPreviewPrintHandler(for: tabID) { [weak self] in
                self?.triggerPrintIfReady() ?? false
            }
        }

        private func triggerPrintIfReady() -> Bool {
            guard isPageReady, renderTask == nil, webView != nil else { return false }
            delayedPrintTask?.cancel()
            delayedPrintTask = nil
            performPrint()
            return true
        }

        private func schedulePrintAfterLoad() {
            guard isPageReady, delayedPrintTask == nil,
                  appState?.hasPendingPrint(for: tabID) == true
            else { return }
            delayedPrintTask = Task { [weak self] in
                do {
                    try await Task.sleep(nanoseconds: Self.printAfterLoadDelayNanoseconds)
                } catch {
                    return
                }
                guard let self, !Task.isCancelled else { return }
                self.delayedPrintTask = nil
                guard self.isPageReady, self.renderTask == nil, self.webView != nil,
                      self.appState?.consumePendingPrint(for: self.tabID) == true
                else { return }
                self.performPrint()
            }
        }

        private func performPrint() {
            guard let webView else { return }
            let printOperation = webView.printOperation(with: NSPrintInfo.shared)
            printOperation.showsPrintPanel = true
            printOperation.showsProgressPanel = true
            if !noteTitle.isEmpty {
                printOperation.jobTitle = noteTitle
            }
            if let window = webView.window ?? NSApp.keyWindow ?? NSApp.mainWindow {
                printOperation.runModal(for: window, delegate: nil, didRun: nil, contextInfo: nil)
            } else {
                _ = printOperation.run()
            }
        }

        // MARK: - WKNavigationDelegate

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            guard let navigation, navigation === pageNavigation else { return }
            isPageReady = true
            let restoreY = pendingScrollToRestore
            hasRestoredInitialScroll = true
            latestScrollY = restoreY

            if restoreY > 0 {
                let script = "window.scrollTo(0, \(restoreY)); requestAnimationFrame(function () { window.scrollTo(0, \(restoreY)); });"
                webView.evaluateJavaScript(script, completionHandler: nil)
            }

            schedulePrintAfterLoad()
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            guard let navigation, navigation === pageNavigation else { return }
            isPageReady = false
            lastLoadedHTML = nil
        }

        func webView(
            _ webView: WKWebView,
            didFailProvisionalNavigation navigation: WKNavigation!,
            withError error: Error
        ) {
            self.webView(webView, didFail: navigation, withError: error)
        }

        func webView(
            _ webView: WKWebView,
            decidePolicyFor navigationAction: WKNavigationAction,
            decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
        ) {
            guard let requestURL = navigationAction.request.url else {
                decisionHandler(.cancel)
                return
            }

            let scheme = requestURL.scheme?.lowercased()

            if scheme == "notepad-note" {
                decisionHandler(.cancel)
                if navigationAction.navigationType == .linkActivated {
                    openWikiLink(requestURL)
                }
                return
            }

            if navigationAction.navigationType == .linkActivated || navigationAction.targetFrame == nil {
                if scheme == "http" || scheme == "https" || scheme == "mailto" {
                    NSWorkspace.shared.open(requestURL)
                    decisionHandler(.cancel)
                    return
                }
                if isVaultMarkdownLink(requestURL) {
                    handleVaultMarkdownLink(requestURL)
                    decisionHandler(.cancel)
                    return
                }
                if isSameDocumentAnchor(requestURL, currentURL: webView.url) {
                    decisionHandler(.allow)
                    scheduleScrollCapture()
                    return
                }
                decisionHandler(.cancel)
                return
            }

            if isAllowedInitialLoad(requestURL) {
                decisionHandler(.allow)
                return
            }

            decisionHandler(.cancel)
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
                    NSWorkspace.shared.open(url)
                } else if url.scheme?.lowercased() == "notepad-note",
                          navigationAction.navigationType == .linkActivated {
                    openWikiLink(url)
                } else if isVaultMarkdownLink(url) {
                    handleVaultMarkdownLink(url)
                }
            }
            return nil
        }

        // MARK: - URL Policy Helpers

        private func openWikiLink(_ url: URL) {
            let id = String(url.absoluteString.dropFirst("notepad-note:".count))
            if let appState, let note = appState.findNote(id: id) {
                appState.openNote(note)
            }
        }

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

        private func handleVaultMarkdownLink(_ url: URL) {
            if let onOpenNoteLink {
                onOpenNoteLink(url.absoluteString)
            } else {
                appState?.openNoteLink(href: url.absoluteString, allowExternalHTTP: false)
            }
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

import Foundation

/// 從 App bundle 的 `Preview/preview.html` 組合完整預覽頁面，保持內嵌腳本原封不動以維持 CSP SHA-256 雜湊有效
enum PreviewHTMLBuilder {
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

    /// `extraCSS` 接在主題變數之後：預覽字型設定，以及各平台自己的版面規則
    static func buildPage(
        content: PreviewContent, extraCSS: String, displayTitle: String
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
            return (fallbackHTML(content: content, dataTheme: safeDataTheme, extraCSS: extraCSS, bodyHTML: bodyHTML), nil)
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
            page.replaceSubrange(range, with: content.themeCss + extraCSS)
        }

        // 3. 最後替換正文 HTML，確保筆記原文含上述佔位字樣時不會干擾前面替換
        if let range = page.range(of: "<!--BODY-->") {
            page.replaceSubrange(range, with: bodyHTML)
        }

        return (page, template.baseURL)
    }

    private static func fallbackHTML(
        content: PreviewContent, dataTheme: String, extraCSS: String, bodyHTML: String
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
              font-size: 17px;
              line-height: 1.85;
            }
            main#content {
              max-width: 80ch;
              margin: 0 auto;
              padding: 2rem 1.5rem;
              overflow-wrap: break-word;
            }
            \(extraCSS)
          </style>
        </head>
        <body>
          <main id="content">\(bodyHTML)</main>
        </body>
        </html>
        """
    }
}

/// 要求預覽捲到第 `index` 個標題；每次點選都是新的 `id`
struct PreviewHeadingJump {
    let id = UUID()
    let index: Int
}

/// 預覽頁的連結判斷，兩個平台共用
@MainActor
enum PreviewLinks {
    static func isVaultMarkdownLink(_ url: URL) -> Bool {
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

    static func isAllowedInitialLoad(_ url: URL, baseURL: URL?) -> Bool {
        if url.absoluteString == "about:blank" {
            return true
        }
        guard let baseURL,
              let stripped = urlWithoutFragment(url),
              stripped.isFileURL
        else {
            return false
        }
        return stripped.standardizedFileURL.path == baseURL.standardizedFileURL.path
    }

    static func isSameDocumentAnchor(_ url: URL, currentURL: URL?, baseURL: URL?) -> Bool {
        guard url.fragment != nil,
              let strippedTarget = urlWithoutFragment(url)
        else {
            return false
        }
        if let baseURL, strippedTarget.isFileURL {
            if strippedTarget.standardizedFileURL.path == baseURL.standardizedFileURL.path {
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

    private static func urlWithoutFragment(_ url: URL) -> URL? {
        guard var components = URLComponents(url: url, resolvingAgainstBaseURL: true) else {
            return nil
        }
        components.fragment = nil
        return components.url
    }
}

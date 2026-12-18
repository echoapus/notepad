import Foundation
import WebKit

/// 處理預覽頁 `vault://<相對路徑>` 資源請求，限制讀取範圍在 Vault 根目錄內
@MainActor
final class VaultSchemeHandler: NSObject, WKURLSchemeHandler {
    static let scheme = "vault"

    private static let schemePrefix = "vault://"

    private static let mimeTypesByExtension: [String: String] = [
        "png": "image/png",
        "jpg": "image/jpeg",
        "jpeg": "image/jpeg",
        "gif": "image/gif",
        "webp": "image/webp",
        "heic": "image/heic",
        "heif": "image/heif",
        "tif": "image/tiff",
        "tiff": "image/tiff",
        "bmp": "image/bmp",
        "avif": "image/avif",
        "ico": "image/x-icon",
        "svg": "image/svg+xml",
        "pdf": "application/pdf",
    ]

    private var canonicalVaultRootURL: URL
    private var activeTasks: [ObjectIdentifier: ActiveTask] = [:]

    private struct ActiveTask {
        let schemeTask: WKURLSchemeTask
        let loadTask: Task<Void, Never>
    }

    init(vaultPath: String) {
        self.canonicalVaultRootURL = Self.canonicalRootURL(for: vaultPath)
        super.init()
    }

    func updateVaultPath(_ vaultPath: String) {
        canonicalVaultRootURL = Self.canonicalRootURL(for: vaultPath)
    }

    func cancelAllTasks() {
        for entry in activeTasks.values {
            entry.loadTask.cancel()
        }
        activeTasks.removeAll()
    }

    // MARK: - WKURLSchemeHandler

    func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let requestURL = urlSchemeTask.request.url else {
            urlSchemeTask.didFailWithError(URLError(.badURL))
            return
        }

        let resolution = Self.resolveResource(
            for: requestURL,
            canonicalVaultRoot: canonicalVaultRootURL
        )

        switch resolution {
        case .failure(let error):
            urlSchemeTask.didFailWithError(error)
            return

        case .success(let resolved):
            let taskID = ObjectIdentifier(urlSchemeTask as AnyObject)
            let fileURL = resolved.fileURL
            let mimeType = resolved.mimeType

            let loadTask = Task { [weak self] in
                let readResult: Result<Data, Error> = await Task.detached(priority: .userInitiated) {
                    do {
                        let data = try Data(contentsOf: fileURL, options: [.mappedIfSafe])
                        return .success(data)
                    } catch {
                        return .failure(error)
                    }
                }.value

                guard let self,
                      !Task.isCancelled,
                      let active = self.activeTasks.removeValue(forKey: taskID)
                else {
                    return
                }

                switch readResult {
                case .success(let data):
                    let response = Self.makeResponse(
                        for: requestURL,
                        mimeType: mimeType,
                        contentLength: data.count
                    )
                    active.schemeTask.didReceive(response)
                    active.schemeTask.didReceive(data)
                    active.schemeTask.didFinish()

                case .failure:
                    active.schemeTask.didFailWithError(URLError(.fileDoesNotExist))
                }
            }

            activeTasks[taskID] = ActiveTask(schemeTask: urlSchemeTask, loadTask: loadTask)
        }
    }

    func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {
        let taskID = ObjectIdentifier(urlSchemeTask as AnyObject)
        if let active = activeTasks.removeValue(forKey: taskID) {
            active.loadTask.cancel()
        }
    }

    // MARK: - Path Resolution & Validation

    private struct ResolvedResource {
        let fileURL: URL
        let mimeType: String
    }

    private static func canonicalRootURL(for vaultPath: String) -> URL {
        URL(fileURLWithPath: vaultPath, isDirectory: true)
            .standardizedFileURL
            .resolvingSymlinksInPath()
    }

    private static func resolveResource(
        for requestURL: URL,
        canonicalVaultRoot: URL
    ) -> Result<ResolvedResource, URLError> {
        guard requestURL.scheme?.lowercased() == scheme else {
            return .failure(URLError(.unsupportedURL))
        }

        let absolute = requestURL.absoluteString
        guard absolute.count > schemePrefix.count,
              absolute.prefix(schemePrefix.count).caseInsensitiveCompare(schemePrefix) == .orderedSame
        else {
            return .failure(URLError(.badURL))
        }

        var rawRelative = String(absolute.dropFirst(schemePrefix.count))
        if let queryOrFragmentIndex = rawRelative.firstIndex(where: { $0 == "?" || $0 == "#" }) {
            rawRelative = String(rawRelative[..<queryOrFragmentIndex])
        }

        guard !rawRelative.isEmpty,
              let decodedRelative = rawRelative.removingPercentEncoding,
              !decodedRelative.isEmpty
        else {
            return .failure(URLError(.badURL))
        }

        // 拒絕絕對路徑、空字元與反斜線，避免跨路徑逃逸
        if decodedRelative.hasPrefix("/")
            || decodedRelative.contains("\0")
            || decodedRelative.contains("\\")
        {
            return .failure(URLError(.noPermissionsToReadFile))
        }

        let rawSegments = decodedRelative.split(separator: "/", omittingEmptySubsequences: false)
        var cleanSegments: [String] = []
        cleanSegments.reserveCapacity(rawSegments.count)

        for segment in rawSegments {
            let part = String(segment)
            if part == ".." {
                return .failure(URLError(.noPermissionsToReadFile))
            }
            if part.isEmpty {
                return .failure(URLError(.badURL))
            }
            if part == "." {
                continue
            }
            cleanSegments.append(part)
        }

        guard !cleanSegments.isEmpty else {
            return .failure(URLError(.badURL))
        }

        var candidateURL = canonicalVaultRoot
        for (index, segment) in cleanSegments.enumerated() {
            let isDirectory = index < cleanSegments.count - 1
            candidateURL.appendPathComponent(segment, isDirectory: isDirectory)
        }

        let resolvedURL = candidateURL.standardizedFileURL.resolvingSymlinksInPath()
        let rootPath = canonicalVaultRoot.path
        let rootPrefix = rootPath.hasSuffix("/") ? rootPath : rootPath + "/"
        let resolvedPath = resolvedURL.path

        // 確認解析符號連結後仍嚴格位於 Vault 根目錄內
        guard resolvedPath.hasPrefix(rootPrefix) else {
            return .failure(URLError(.noPermissionsToReadFile))
        }

        let ext = resolvedURL.pathExtension.lowercased()
        guard let mimeType = mimeTypesByExtension[ext] else {
            return .failure(URLError(.noPermissionsToReadFile))
        }

        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: resolvedPath, isDirectory: &isDirectory),
              !isDirectory.boolValue
        else {
            return .failure(URLError(.fileDoesNotExist))
        }

        return .success(ResolvedResource(fileURL: resolvedURL, mimeType: mimeType))
    }

    private static func makeResponse(
        for requestURL: URL,
        mimeType: String,
        contentLength: Int
    ) -> URLResponse {
        let contentType = mimeType == "image/svg+xml" ? "image/svg+xml; charset=utf-8" : mimeType
        let headers: [String: String] = [
            "Content-Type": contentType,
            "Content-Length": "\(contentLength)",
            "Cache-Control": "no-store",
        ]
        if let httpResponse = HTTPURLResponse(
            url: requestURL,
            statusCode: 200,
            httpVersion: "HTTP/1.1",
            headerFields: headers
        ) {
            return httpResponse
        }
        return URLResponse(
            url: requestURL,
            mimeType: mimeType,
            expectedContentLength: contentLength,
            textEncodingName: mimeType == "image/svg+xml" ? "utf-8" : nil
        )
    }
}

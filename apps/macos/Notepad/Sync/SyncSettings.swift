import Foundation

struct SyncSettings: Codable, Equatable, Sendable {
    enum Kind: String, Codable, Sendable {
        case none, webdav, localDir
    }

    var kind: Kind = .none
    var webdavURL = ""
    var webdavUsername = ""
    var localDirPath = ""
    var requiresEncryption = false

    var target: SyncTarget {
        switch kind {
        case .none:
            return .none
        case .webdav:
            return .webDav(url: webdavURL, username: webdavUsername, requiresEncryption: requiresEncryption)
        case .localDir:
            return .localDir(path: localDirPath, requiresEncryption: requiresEncryption)
        }
    }

    /// 去掉前後空白並展開 `~`
    var normalized: Self {
        var settings = self
        settings.webdavURL = webdavURL.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.webdavUsername = webdavUsername.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.localDirPath = (localDirPath.trimmingCharacters(in: .whitespacesAndNewlines) as NSString)
            .expandingTildeInPath
        return settings
    }

    /// WebDAV 網址或帳號有問題時的說明；可用時回 nil
    var webdavProblem: String? {
        guard let url = URLComponents(string: webdavURL),
              let scheme = url.scheme?.lowercased(),
              let host = url.host?.lowercased(), !host.isEmpty,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
              scheme == "https" || (scheme == "http" && ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host))
        else {
            return "Enter a valid HTTPS server URL without a username or password. HTTP is allowed for localhost."
        }
        return webdavUsername.isEmpty ? "Enter your WebDAV username." : nil
    }

    private static let defaultsKey = "syncSettings"

    static func load(from defaults: UserDefaults = .standard) -> Self {
        guard let data = defaults.data(forKey: defaultsKey),
              let settings = try? JSONDecoder().decode(Self.self, from: data) else {
            return Self()
        }
        return settings
    }

    func save(to defaults: UserDefaults = .standard) throws {
        defaults.set(try JSONEncoder().encode(self), forKey: Self.defaultsKey)
    }
}

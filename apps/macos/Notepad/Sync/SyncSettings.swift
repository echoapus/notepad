import Foundation

struct SyncSettings: Codable, Equatable, Sendable {
    enum Kind: String, Codable, Sendable {
        case none, webdav, localDir
    }

    var kind: Kind = .none
    var webdavURL = ""
    var webdavUsername = ""
    var localDirPath = ""

    var target: SyncTarget {
        switch kind {
        case .none:
            return .none
        case .webdav:
            return .webDav(url: webdavURL, username: webdavUsername)
        case .localDir:
            return .localDir(path: localDirPath)
        }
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

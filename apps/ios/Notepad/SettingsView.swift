import Foundation
import SwiftUI

@MainActor
struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var sync: SyncController
    @State private var draft = SyncSettings.load()
    @State private var password = ""
    @State private var hasStoredPassword = false
    @State private var isWorking = false
    @State private var message: String?

    private static let themes = Dictionary(grouping: listThemes(), by: \.family)

    var body: some View {
        NavigationStack {
            Form {
                Section("外觀") {
                    Picker("配色主題", selection: $model.themeFamily) {
                        ForEach(Self.themes.keys.sorted(), id: \.self) { family in
                            Text(Self.themeName(family)).tag(family)
                        }
                    }
                    Stepper(value: $model.editorFontSize, in: 12...32, step: 1) {
                        Text("編輯器字級：\(Int(model.editorFontSize))")
                    }
                }
                Section("同步") {
                    Toggle("啟用 WebDAV 同步", isOn: Binding(
                        get: { draft.kind == .webdav },
                        set: { draft.kind = $0 ? .webdav : .none }
                    ))
                    if draft.kind == .webdav {
                        TextField("伺服器網址", text: $draft.webdavURL)
                            .keyboardType(.URL)
                            .textContentType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        TextField("帳號", text: $draft.webdavUsername)
                            .textContentType(.username)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        SecureField(hasStoredPassword ? "密碼已儲存" : "密碼", text: $password)
                            .textContentType(.password)
                        Button("測試連線", action: testConnection)
                        Picker("同步間隔", selection: $sync.intervalMinutes) {
                            ForEach(SyncController.intervalChoices, id: \.self) { minutes in
                                Text("\(minutes) 分鐘").tag(minutes)
                            }
                        }
                    }
                    Button("儲存同步設定", action: saveSettings)
                    if isWorking {
                        ProgressView()
                    }
                    if let message {
                        Text(message)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .disabled(isWorking)
            .navigationTitle("設定")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                        .disabled(isWorking)
                }
            }
        }
        .interactiveDismissDisabled(isWorking)
        .task(id: normalizedDraft) {
            await refreshPasswordStatus(for: normalizedDraft)
        }
    }

    private var normalizedDraft: SyncSettings {
        var settings = draft
        settings.webdavURL = settings.webdavURL.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.webdavUsername = settings.webdavUsername.trimmingCharacters(in: .whitespacesAndNewlines)
        return settings
    }

    private static func themeName(_ family: String) -> String {
        if family == "default" { return "預設" }
        guard let theme = themes[family]?.first(where: { !$0.dark }) ?? themes[family]?.first else {
            return family
        }
        let suffix = theme.dark ? " Dark" : " Light"
        return theme.displayName.hasSuffix(suffix)
            ? String(theme.displayName.dropLast(suffix.count))
            : theme.displayName
    }

    private func refreshPasswordStatus(for settings: SyncSettings) async {
        hasStoredPassword = false
        guard settings.kind == .webdav,
              !settings.webdavURL.isEmpty,
              !settings.webdavUsername.isEmpty else { return }

        let exists = await Task.detached(priority: .utility) {
            hasWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername)
        }.value
        if !Task.isCancelled {
            hasStoredPassword = exists
        }
    }

    private func validateWebDAV(_ settings: SyncSettings) -> Bool {
        guard let url = URLComponents(string: settings.webdavURL),
              let scheme = url.scheme?.lowercased(),
              let host = url.host?.lowercased(), !host.isEmpty,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
              scheme == "https" || (scheme == "http" && ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host))
        else {
            message = "請輸入有效的 HTTPS 伺服器網址。本機 localhost 可使用 HTTP。"
            return false
        }
        guard !settings.webdavUsername.isEmpty else {
            message = "請輸入 WebDAV 帳號。"
            return false
        }
        return true
    }

    private func testConnection() {
        let settings = normalizedDraft
        let password = self.password
        guard validateWebDAV(settings) else { return }
        guard !password.isEmpty else {
            message = "請輸入 WebDAV 密碼以測試連線。"
            return
        }
        perform {
            try await Task.detached(priority: .userInitiated) {
                try testWebdav(url: settings.webdavURL, username: settings.webdavUsername, password: password)
            }.value
            return "連線成功。"
        }
    }

    private func saveSettings() {
        let settings = normalizedDraft
        let password = self.password
        guard settings.kind != .webdav || validateWebDAV(settings) else { return }
        perform {
            if settings.kind == .webdav {
                let available = try await Task.detached(priority: .userInitiated) {
                    if password.isEmpty {
                        return hasWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername)
                    }
                    try storeWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername, password: password)
                    return true
                }.value
                guard available else { return "請輸入 WebDAV 密碼。" }
                hasStoredPassword = true
            }
            try settings.save()
            draft = settings
            self.password = ""
            model.restartSync()
            return "已儲存同步設定。"
        }
    }

    private func perform(_ action: @escaping @MainActor () async throws -> String) {
        guard !isWorking else { return }
        isWorking = true
        message = nil
        Task {
            defer { isWorking = false }
            do {
                message = try await action()
            } catch {
                switch SyncController.failureStatus(error) {
                case .offline: message = "無法連線，請確認網路連線。"
                case .error(let detail): message = detail
                default: message = "操作失敗，請稍後再試。"
                }
            }
        }
    }
}

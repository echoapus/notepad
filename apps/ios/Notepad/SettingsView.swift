import Foundation
import SwiftUI

@MainActor
struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var sync: SyncController
    @AppStorage("autoPair") private var autoPair = true
    @AppStorage("continueLists") private var continueLists = true
    @AppStorage("pasteURLsAsLinks") private var pasteURLsAsLinks = true
    @AppStorage("pasteWebContentAsMarkdown") private var pasteWebContentAsMarkdown = true
    @AppStorage("typewriterMode") private var typewriterMode = false

    @State private var draft = SyncSettings.load()
    @State private var password = ""
    @State private var hasStoredPassword = false
    @State private var isWorking = false
    @State private var message: String?

    private static let themes = Dictionary(grouping: listThemes(), by: \.family)

    var body: some View {
        NavigationStack {
            Form {
                Section("Appearance") {
                    Picker("Theme", selection: $model.themeFamily) {
                        ForEach(Self.themes.keys.sorted(), id: \.self) { family in
                            Text(Self.themeName(family)).tag(family)
                        }
                    }
                    Stepper(value: $model.editorFontSize, in: 12...32, step: 1) {
                        Text("Editor font size: \(Int(model.editorFontSize)) pt")
                    }
                    PreviewAppearanceSettings(preferences: $model.previewPreferences)
                }
                Section("Editor") {
                    Toggle("Auto-Pair Brackets and Quotes", isOn: $autoPair)
                    Toggle("Continue Lists on Return", isOn: $continueLists)
                    Toggle("Paste URLs as Links", isOn: $pasteURLsAsLinks)
                    Picker("Paste Web Content as", selection: $pasteWebContentAsMarkdown) {
                        Text("Markdown").tag(true)
                        Text("Plain Text").tag(false)
                    }
                    Toggle("Typewriter Mode", isOn: $typewriterMode)
                }
                ImageImportSettings()
                Section("Sync") {
                    LabeledContent("Status", value: sync.statusText)
                    if !sync.conflicts.isEmpty {
                        LabeledContent("Sync Conflicts", value: sync.conflicts.count.formatted())
                    }
                    Toggle("Enable WebDAV Sync", isOn: Binding(
                        get: { draft.kind == .webdav },
                        set: { draft.kind = $0 ? .webdav : .none }
                    ))
                    if draft.kind == .webdav {
                        TextField("Server URL", text: $draft.webdavURL)
                            .keyboardType(.URL)
                            .textContentType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        TextField("Username", text: $draft.webdavUsername)
                            .textContentType(.username)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                        SecureField(hasStoredPassword ? "Password saved" : "Password", text: $password)
                            .textContentType(.password)
                        Button("Test Connection", action: testConnection)
                        Picker("Sync Interval", selection: $sync.intervalMinutes) {
                            ForEach(SyncController.intervalChoices, id: \.self) { minutes in
                                Text("\(minutes) min").tag(minutes)
                            }
                        }
                    }
                    Button("Save Sync Settings", action: saveSettings)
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
            .navigationTitle("Settings")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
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
        if family == "default" { return "Default" }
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
            message = "Enter a valid HTTPS server URL. HTTP is allowed for localhost."
            return false
        }
        guard !settings.webdavUsername.isEmpty else {
            message = "Enter your WebDAV username."
            return false
        }
        return true
    }

    private func testConnection() {
        let settings = normalizedDraft
        let password = self.password
        guard validateWebDAV(settings) else { return }
        guard !password.isEmpty else {
            message = "Enter your WebDAV password to test the connection."
            return
        }
        perform {
            try await Task.detached(priority: .userInitiated) {
                try testWebdav(url: settings.webdavURL, username: settings.webdavUsername, password: password)
            }.value
            return "Connection successful."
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
                guard available else { return "Enter your WebDAV password." }
                hasStoredPassword = true
            }
            try settings.save()
            draft = settings
            self.password = ""
            model.restartSync()
            return "Sync settings saved."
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
                case .offline: message = "Couldn’t connect. Check your network connection."
                case .error(let detail): message = detail
                default: message = "The operation failed. Try again later."
                }
            }
        }
    }
}

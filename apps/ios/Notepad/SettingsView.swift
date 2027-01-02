import Foundation
import SwiftUI

@MainActor
struct SettingsView: View {
    @EnvironmentObject private var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @ObservedObject var sync: SyncController
    let reviewPendingDeletions: () -> Void
    @AppStorage("autoPair") private var autoPair = true
    @AppStorage("continueLists") private var continueLists = true
    @AppStorage("pasteURLsAsLinks") private var pasteURLsAsLinks = true
    @AppStorage("pasteWebContentAsMarkdown") private var pasteWebContentAsMarkdown = true
    @AppStorage("typewriterMode") private var typewriterMode = false

    @State private var draft = SyncSettings.load()
    @State private var savedSettings = SyncSettings.load()
    @State private var password = ""
    @State private var encryptionPassword = ""
    @State private var hasStoredPassword = false
    @State private var passwordGeneration: UInt64 = 0
    @State private var isConfirmingSignOut = false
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
                    LabeledContent("Status") { SyncStatusText(sync: sync) }
                    if sync.isEnabled, sync.pendingDeletion != nil, sync.status != .syncing {
                        Button("Review Pending Deletions", action: reviewPendingDeletions)
                    }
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
                        Toggle("Encrypted Sync Data", isOn: $draft.requiresEncryption)
                        if draft.requiresEncryption {
                            Text("Use a sync folder encrypted from the Mac or Windows app.")
                                .foregroundStyle(.secondary)
                        }
                        Button("Test Connection", action: testConnection)
                        Picker("Sync Interval", selection: $sync.intervalMinutes) {
                            ForEach(SyncController.intervalChoices, id: \.self) { minutes in
                                Text("\(minutes) min").tag(minutes)
                            }
                        }
                    }
                    Button("Save Sync Settings", action: saveSettings)
                    if savedSettings.kind == .webdav {
                        Button("Sign Out", role: .destructive) { isConfirmingSignOut = true }
                    }
                    if isWorking {
                        ProgressView()
                    }
                    if let message {
                        Text(message)
                            .foregroundStyle(.secondary)
                    }
                }
                if savedSettings.kind != .none {
                    encryptionSection
                }
            }
            .disabled(isWorking || sync.isWorkingOnEncryption)
            .navigationTitle("Settings")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .disabled(isWorking || sync.isWorkingOnEncryption)
                }
            }
        }
        .interactiveDismissDisabled(isWorking || sync.isWorkingOnEncryption)
        .alert("Sign out of WebDAV?", isPresented: $isConfirmingSignOut) {
            Button("Cancel", role: .cancel) {}
            Button("Sign Out", role: .destructive, action: signOut)
        } message: {
            Text("Signing out stops automatic sync and removes the saved password from Keychain. Your local notes stay on this device.")
        }
        .task(id: draft.normalized) {
            await refreshPasswordStatus(for: draft.normalized)
        }
        .onAppear { sync.refreshEncryptionStatus() }
        .onChange(of: savedSettings) { _, _ in encryptionPassword = "" }
        .onChange(of: sync.encryptionStatus) { _, _ in encryptionPassword = "" }
    }

    private var encryptionSection: some View {
        Section("Encryption") {
            if sync.isWorkingOnEncryption { ProgressView() }
            Group {
                switch sync.encryptionStatus {
                case .off:
                    Text("Turn on encryption from the Mac or Windows app.")
                case .missingKey:
                    Text("The encryption key file is missing. Sync is stopped. Check this folder on your Mac or Windows PC.")
                case .locked:
                    Text("This sync folder is encrypted. Enter its password to continue syncing.")
                    SecureField("Encryption Password", text: $encryptionPassword)
                        .textContentType(.password)
                    Button("Unlock") {
                        let password = encryptionPassword
                        encryptionPassword = ""
                        sync.performEncryptionAction(for: savedSettings) { core, target in
                            try core.unlockSyncEncryption(target: target, password: password)
                        }
                    }
                    .disabled(encryptionPassword.isEmpty)
                case .unlocked:
                    Text("Synced data is encrypted.")
                    Button("Forget Password on This iPhone") {
                        sync.performEncryptionAction(for: savedSettings) { core, target in
                            try core.forgetSyncEncryptionKey(target: target)
                        }
                    }
                case .encrypting, .decrypting:
                    Text("Finish this change on your Mac or Windows PC.")
                case nil:
                    if !sync.isWorkingOnEncryption {
                        Button("Refresh Status") { sync.refreshEncryptionStatus() }
                    }
                }
            }
            .disabled(!sync.isEnabled)
            if let error = sync.encryptionError {
                Text(error).foregroundStyle(.secondary)
            }
        }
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
        guard !Task.isCancelled, settings == draft.normalized else { return }
        let generation = passwordGeneration
        hasStoredPassword = false
        guard settings.kind == .webdav,
              !settings.webdavURL.isEmpty,
              !settings.webdavUsername.isEmpty else { return }

        let exists = await Task.detached(priority: .utility) {
            hasWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername)
        }.value
        if !Task.isCancelled, generation == passwordGeneration, settings == draft.normalized {
            hasStoredPassword = exists
        }
    }

    private func validateWebDAV(_ settings: SyncSettings) -> Bool {
        guard let problem = settings.webdavProblem else { return true }
        message = problem
        return false
    }

    private func testConnection() {
        let settings = draft.normalized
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
        let settings = draft.normalized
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
                passwordGeneration &+= 1
                hasStoredPassword = true
            }
            try settings.save()
            savedSettings = settings
            draft = settings
            self.password = ""
            model.restartSync()
            return "Sync settings saved."
        }
    }

    private func signOut() {
        let account = savedSettings
        perform {
            try await Task.detached(priority: .userInitiated) {
                do {
                    try removeWebdavPassword(url: account.webdavURL, username: account.webdavUsername)
                } catch CoreError.Auth(_) {
                    // 鑰匙圈項目已不存在，仍可完成登出。
                }
            }.value
            passwordGeneration &+= 1
            hasStoredPassword = false
            var settings = account
            settings.kind = .none
            try settings.save()
            savedSettings = settings
            draft = settings
            password = ""
            model.restartSync()
            return "Signed out of WebDAV."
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

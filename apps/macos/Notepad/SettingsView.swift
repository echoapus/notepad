import AppKit
import SwiftUI

enum SettingsTab {
    case sync, appearance, editor, notesFolder
}

@MainActor
struct SettingsView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    @AppStorage("tabWidth") private var tabWidth = 4
    @AppStorage("autosaveDelay") private var autosaveDelay = 1.0
    @AppStorage("lastCodeLanguage") private var lastCodeLanguage = ""

    @AppStorage("autoPair") private var autoPair = true
    @AppStorage("continueLists") private var continueLists = true
    @AppStorage("pasteURLsAsLinks") private var pasteURLsAsLinks = true
    @AppStorage("pasteWebContentAsMarkdown") private var pasteWebContentAsMarkdown = true
    @AppStorage("typewriterMode") private var typewriterMode = false

    @State private var draft = SyncSettings.load()
    @State private var savedSettings = SyncSettings.load()
    @State private var password = ""
    @State private var hasStoredPassword = false
    @State private var passwordCheckTask: Task<Void, Never>?
    @State private var accountMessage: StatusMessage?
    @State private var isWorkingOnAccount = false
    @State private var isConfirmingSignOut = false
    @State private var vaultMessage: StatusMessage?
    @State private var isWorkingOnVault = false
    @State private var imageCleanup: ImageCleanup?
    @State private var isConfirmingEmptyTrash = false
    @State private var isConfirmingReset = false
    @State private var trashConfirmationCore: NotepadCore?

    private let changeVault: (() -> Void)?

    private static let themesByFamily = Dictionary(grouping: listThemes(), by: \.family)
    private static let fontFamilies = NSFontManager.shared.availableFontFamilies
        .sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    private static let languages = listLanguages()

    init(changeVault: (() -> Void)? = nil) {
        self.changeVault = changeVault
    }

    var body: some View {
        TabView(selection: $appState.settingsTab) {
            syncTab
                .tabItem { Label("Sync", systemImage: "arrow.triangle.2.circlepath") }
                .tag(SettingsTab.sync)
            appearanceTab
                .tabItem { Label("Appearance", systemImage: "paintbrush") }
                .tag(SettingsTab.appearance)
            editorTab
                .tabItem { Label("Editor", systemImage: "text.alignleft") }
                .tag(SettingsTab.editor)
            vaultTab
                .tabItem { Label("Notes Folder", systemImage: "folder") }
                .tag(SettingsTab.notesFolder)
        }
        .frame(minWidth: 520, minHeight: 430)
        .environment(\.locale, Locale(identifier: "en_US"))
        .onAppear {
            appState.bindSyncController(syncController)
            refreshStoredPasswordStatus(debounce: false)
        }
        .onDisappear {
            passwordCheckTask?.cancel()
            passwordCheckTask = nil
        }
    }

    private var syncTab: some View {
        Form {
            Section {
                Picker("Sync Method", selection: $draft.kind) {
                    Text("Off").tag(SyncSettings.Kind.none)
                    Text("WebDAV").tag(SyncSettings.Kind.webdav)
                    Text("Local Folder").tag(SyncSettings.Kind.localDir)
                }
                if draft.kind == .webdav {
                    TextField("Server URL", text: $draft.webdavURL)
                    TextField("Username", text: $draft.webdavUsername)
                    SecureField(
                        "Password",
                        text: $password,
                        prompt: hasStoredPassword ? Text("Leave blank to use the password in Keychain") : nil
                    )
                } else if draft.kind == .localDir {
                    HStack {
                        TextField("Sync Folder Path", text: $draft.localDirPath)
                        Button("Choose…", action: chooseLocalSyncFolder)
                    }
                }
                HStack {
                    if draft.kind == .webdav {
                        Button("Test Connection", action: testConnection)
                    }
                    Button("Save", action: saveAccount)
                    if savedSettings.kind == .webdav {
                        Button("Sign Out", role: .destructive) {
                            isConfirmingSignOut = true
                        }
                    }
                    if isWorkingOnAccount {
                        ProgressView().controlSize(.small)
                    }
                }
            }
            .disabled(isWorkingOnAccount)

            if let accountMessage {
                SettingsStatusBanner(message: accountMessage)
            }

            Section {
                LabeledContent("Sync Status", value: syncController.statusText)
                // 同步關閉時，以下設定都不會生效。
                if savedSettings.kind != .none {
                    LabeledContent("Last Sync") {
                        if let date = syncController.lastSyncDate {
                            let calendar = Calendar(identifier: .gregorian)
                            Text(date, format: Date.FormatStyle(
                                locale: Locale(identifier: "en_US"), calendar: calendar, timeZone: calendar.timeZone
                            ).year().month().day().hour().minute())
                        } else {
                            Text("Never synced").foregroundStyle(.secondary)
                        }
                    }
                    Picker("Sync Interval", selection: $syncController.intervalMinutes) {
                        ForEach(SyncController.intervalChoices, id: \.self) { minutes in
                            Text(minutes == 60 ? "Hourly" : "Every \(minutes) min").tag(minutes)
                        }
                    }
                    Picker("Deletion Warning Threshold", selection: $syncController.deletionPercent) {
                        ForEach(SyncController.deletionPercentChoices, id: \.self) { percent in
                            Text("\(percent)%").tag(percent)
                        }
                    }
                    Stepper(
                        "Warn When Deleting at Least \(syncController.deletionMinFiles) \(syncController.deletionMinFiles == 1 ? "File" : "Files")",
                        value: $syncController.deletionMinFiles,
                        in: SyncController.minDeletionFiles...SyncController.maxDeletionFiles
                    )
                    Button("Sync Now") { syncController.syncNow() }
                        .disabled(!syncController.isEnabled || isWorkingOnAccount)
                }
            }
        }
        .formStyle(.grouped)
        .onChange(of: draft) { _, _ in
            if !isWorkingOnAccount && draft != savedSettings { accountMessage = nil }
            refreshStoredPasswordStatus(debounce: true)
        }
        .alert("Sign out of WebDAV?", isPresented: $isConfirmingSignOut) {
            Button("Cancel", role: .cancel) {}
            Button("Sign Out", role: .destructive, action: signOut)
        } message: {
            Text("Signing out stops automatic sync and removes the saved password from Keychain. Your local notes stay on this device.")
        }
    }

    private var appearanceTab: some View {
        Form {
            Picker("Theme", selection: $appState.themeFamily) {
                ForEach(Self.themesByFamily.keys.sorted(), id: \.self) { family in
                    Text(family == "default" ? "Default" : family.capitalized).tag(family)
                }
                if Self.themesByFamily[appState.themeFamily] == nil {
                    Text(appState.themeFamily).tag(appState.themeFamily)
                }
            }
            Picker("Appearance", selection: $appState.appearance) {
                Text("System").tag("system")
                Text("Light").tag("light")
                Text("Dark").tag("dark")
            }
            Picker("Editor Font", selection: $appState.editorFontFamily) {
                Text("System Font").tag("")
                ForEach(Self.fontFamilies, id: \.self) { family in
                    Text(family).tag(family)
                }
                if !appState.editorFontFamily.isEmpty && !Self.fontFamilies.contains(appState.editorFontFamily) {
                    Text(appState.editorFontFamily).tag(appState.editorFontFamily)
                }
            }
            Stepper(
                value: $appState.editorFontSize,
                in: AppState.minEditorFontSize...AppState.maxEditorFontSize,
                step: 1
            ) {
                Text("Editor Font Size: \(appState.editorFontSize, format: .number) pt")
            }
            Picker("Line Spacing", selection: $appState.editorLineSpacing) {
                Text("Standard").tag(1.0)
                Text("Comfortable").tag(1.3)
                Text("Loose").tag(1.6)
            }
            Toggle(isOn: $appState.limitLineWidth) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Limit Line Width")
                    Text("Center editor text at a comfortable reading width.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Stepper(
                "Maximum Line Width: \(appState.editorMaxLineWidth) characters",
                value: $appState.editorMaxLineWidth,
                in: AppState.minEditorMaxLineWidth...AppState.maxEditorMaxLineWidth,
                step: AppState.editorMaxLineWidthStep
            )
            .disabled(!appState.limitLineWidth)
            PreviewAppearanceSettings(preferences: $appState.previewPreferences)
        }
        .formStyle(.grouped)
    }

    private var editorTab: some View {
        Form {
            Section {
                Picker("Open Notes in", selection: $appState.defaultOpenMode) {
                    Text("Edit").tag("edit")
                    Text("Preview").tag("preview")
                }
                Stepper("Tab Width: \(tabWidth) \(tabWidth == 1 ? "space" : "spaces")", value: $tabWidth, in: 1...8)
                Stepper(value: $autosaveDelay, in: 0.5...10, step: 0.5) {
                    Text("Autosave Delay: \(autosaveDelay, format: .number) s")
                }
                Picker("Default Code Block Language", selection: $lastCodeLanguage) {
                    Text("None").tag("")
                    ForEach(Self.languages, id: \.token) { language in
                        Text(language.name).tag(language.token)
                    }
                    if !lastCodeLanguage.isEmpty && !Self.languages.contains(where: { $0.token == lastCodeLanguage }) {
                        Text(lastCodeLanguage).tag(lastCodeLanguage)
                    }
                }
            }
            Section {
                Toggle("Auto-Pair Brackets and Quotes", isOn: $autoPair)
                Toggle("Continue Lists on Return", isOn: $continueLists)
                Toggle("Paste URLs as Links", isOn: $pasteURLsAsLinks)
                Picker("Paste Web Content as", selection: $pasteWebContentAsMarkdown) {
                    Text("Markdown").tag(true)
                    Text("Plain Text").tag(false)
                }
                Toggle("Typewriter Mode", isOn: $typewriterMode)
                Toggle("Smart Quotes", isOn: $appState.editorSmartQuotes)
                Toggle("Smart Dashes", isOn: $appState.editorSmartDashes)
                Toggle("Check Spelling", isOn: $appState.editorSpellCheck)
            }
            ImageImportSettings()
            Section("Kanban") {
                Toggle("Mark Cards Complete in the Last Column", isOn: $appState.kanbanAutoDone)
                TextField(
                    "Default Columns for New Boards",
                    text: $appState.kanbanDefaultColumns,
                    prompt: Text("To Do, In Progress, Done")
                )
            }
        }
        .formStyle(.grouped)
    }

    private var vaultTab: some View {
        Form {
            LabeledContent("Current Location") {
                Text(appState.vaultPath ?? "No folder selected")
                    .font(.callout.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            if appState.isVaultMissing {
                SettingsStatusBanner(message: StatusMessage(
                    kind: .error,
                    text: "This folder can’t be found. Put it back, or choose its new location."
                ))
            } else if syncController.isVaultInTrash {
                SettingsStatusBanner(message: StatusMessage(
                    kind: .error,
                    text: "This folder is in the Trash. Emptying the Trash will delete your notes. Sync is paused until you move the folder and choose it again."
                ))
            }
            Button("Change Location…") {
                if let changeVault {
                    changeVault()
                } else {
                    appState.chooseVault()
                }
            }
            .disabled(isWorkingOnVault)

            Section {
                Button("Clean Up Unused Images…", action: scanUnusedImages)
                Button("Empty Trash…", role: .destructive) {
                    trashConfirmationCore = appState.core
                    isConfirmingEmptyTrash = trashConfirmationCore != nil
                }
            }
            .disabled(appState.core == nil || appState.isVaultMissing || isWorkingOnVault)

            Section {
                Button("Reset HamsterNut…", role: .destructive) { isConfirmingReset = true }
                    .disabled(isWorkingOnVault || isWorkingOnAccount)
                    .alert("Reset HamsterNut?", isPresented: $isConfirmingReset) {
                        Button("Cancel", role: .cancel) {}
                        Button("Reset and Quit", role: .destructive, action: reset)
                    } message: {
                        Text("This clears all settings, signs out of sync, and forgets your notes folder. Your notes stay in their folder and on the sync server. HamsterNut will quit; open it again to start over.")
                    }
            }

            if isWorkingOnVault {
                ProgressView().controlSize(.small)
            }
            if let vaultMessage {
                SettingsStatusBanner(message: vaultMessage)
            }
        }
        .formStyle(.grouped)
        .onChange(of: appState.vaultPath) { _, _ in vaultMessage = nil }
        .sheet(item: $imageCleanup) { cleanup in
            UnusedImagesSheet(paths: cleanup.paths) { selected in
                guard appState.core === cleanup.core else {
                    vaultMessage = StatusMessage(kind: .error, text: "The notes folder changed. Scan again.")
                    return
                }
                runVaultAction(core: cleanup.core, failure: "Couldn’t move the images. Scan again and retry.") {
                    try cleanup.core.trashUnusedImages(paths: selected)
                    let count = selected.count
                    return "Moved \(count) \(count == 1 ? "image" : "images") to Trash."
                }
            }
        }
        .alert("Permanently delete all items in Trash?", isPresented: $isConfirmingEmptyTrash, presenting: trashConfirmationCore) { core in
            Button("Cancel", role: .cancel) {}
            Button("Delete All Permanently", role: .destructive) {
                guard appState.core === core else { return }
                runVaultAction(core: core, failure: "Couldn’t empty Trash. Try again later.") {
                    let count = try core.emptyTrash()
                    return "Permanently deleted \(count) \(count == 1 ? "item" : "items")."
                }
            }
        } message: { _ in
            Text("This can’t be undone. The deletions will sync to your other devices.")
        }
    }

    private func reset() {
        isWorkingOnVault = true
        // 重設期間也不能改同步帳號
        isWorkingOnAccount = true
        vaultMessage = nil
        Task {
            defer {
                isWorkingOnVault = false
                isWorkingOnAccount = false
            }
            if let failure = await appState.resetAndQuit() {
                vaultMessage = StatusMessage(kind: .error, text: failure)
            }
        }
    }

    private func chooseLocalSyncFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.title = "Choose Sync Folder"
        panel.prompt = "Choose"

        let currentPath = normalizedDraft().localDirPath
        if !currentPath.isEmpty {
            panel.directoryURL = URL(fileURLWithPath: currentPath, isDirectory: true)
        }

        guard panel.runModal() == .OK, let url = panel.url else { return }
        draft.localDirPath = url.path
    }

    private func refreshStoredPasswordStatus(debounce: Bool) {
        passwordCheckTask?.cancel()
        let settings = normalizedDraft()
        guard settings.kind == .webdav,
              !settings.webdavURL.isEmpty,
              !settings.webdavUsername.isEmpty
        else {
            hasStoredPassword = false
            return
        }
        passwordCheckTask = Task {
            if debounce {
                do {
                    try await Task.sleep(nanoseconds: 250_000_000)
                } catch {
                    return
                }
            }
            guard !Task.isCancelled else { return }
            let exists = await Task.detached(priority: .utility) {
                hasWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername)
            }.value
            guard !Task.isCancelled else { return }
            hasStoredPassword = exists
        }
    }

    private func normalizedDraft() -> SyncSettings {
        var settings = draft
        settings.webdavURL = settings.webdavURL.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.webdavUsername = settings.webdavUsername.trimmingCharacters(in: .whitespacesAndNewlines)
        settings.localDirPath = (settings.localDirPath.trimmingCharacters(in: .whitespacesAndNewlines) as NSString)
            .expandingTildeInPath
        return settings
    }

    private func validateWebdav(_ settings: SyncSettings) -> Bool {
        guard let url = URLComponents(string: settings.webdavURL),
              let scheme = url.scheme?.lowercased(), ["http", "https"].contains(scheme),
              let host = url.host, !host.isEmpty,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else {
            accountMessage = StatusMessage(
                kind: .error,
                text: "Enter a valid HTTPS server URL and fill in the username and password separately. HTTP is allowed for localhost."
            )
            return false
        }
        guard scheme == "https" || Self.isLoopbackHost(host) else {
            accountMessage = StatusMessage(
                kind: .error,
                text: "Use HTTPS for the server URL. HTTP is allowed for localhost."
            )
            return false
        }
        guard !settings.webdavUsername.isEmpty else {
            accountMessage = StatusMessage(kind: .error, text: "Enter your WebDAV username.")
            return false
        }
        return true
    }

    private static func isLoopbackHost(_ host: String) -> Bool {
        ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host.lowercased())
    }

    private func testConnection() {
        let settings = normalizedDraft()
        guard validateWebdav(settings) else { return }
        let password = self.password
        guard !password.isEmpty else {
            accountMessage = StatusMessage(kind: .error, text: "Enter your WebDAV password to test the connection.")
            return
        }
        runAccountAction {
            try await Task.detached(priority: .userInitiated) {
                try testWebdav(url: settings.webdavURL, username: settings.webdavUsername, password: password)
            }.value
            return StatusMessage(kind: .success, text: "Connection successful.")
        }
    }

    private func saveAccount() {
        let settings = normalizedDraft()
        if settings.kind == .webdav && !validateWebdav(settings) { return }
        if settings.kind == .localDir && !settings.localDirPath.hasPrefix("/") {
            accountMessage = StatusMessage(kind: .error, text: "Enter the full path to the sync folder.")
            return
        }
        let password = self.password
        runAccountAction {
            if settings.kind == .webdav {
                let hasPassword = try await Task.detached(priority: .userInitiated) {
                    if password.isEmpty {
                        return hasWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername)
                    }
                    try storeWebdavPassword(url: settings.webdavURL, username: settings.webdavUsername, password: password)
                    return true
                }.value
                guard hasPassword else {
                    return StatusMessage(kind: .error, text: "Enter your WebDAV password.")
                }
            }
            try applySettings(settings)
            return StatusMessage(kind: .success, text: "Sync settings saved.")
        }
    }

    private func signOut() {
        let account = savedSettings
        runAccountAction {
            try await Task.detached(priority: .userInitiated) {
                do {
                    try removeWebdavPassword(url: account.webdavURL, username: account.webdavUsername)
                } catch CoreError.Auth(_) {
                    // 鑰匙圈項目已不存在，仍可完成登出。
                }
            }.value
            var settings = account
            settings.kind = .none
            try applySettings(settings)
            return StatusMessage(kind: .success, text: "Signed out of WebDAV.")
        }
    }

    private func applySettings(_ settings: SyncSettings) throws {
        try settings.save()
        savedSettings = settings
        draft = settings
        password = ""
        refreshStoredPasswordStatus(debounce: false)
        if let core = appState.core, !appState.isVaultMissing {
            syncController.start(core: core, settings: settings)
        } else {
            syncController.stop()
        }
    }

    private func runAccountAction(_ action: @escaping @MainActor () async throws -> StatusMessage) {
        guard !isWorkingOnAccount else { return }
        isWorkingOnAccount = true
        accountMessage = nil
        Task {
            defer { isWorkingOnAccount = false }
            do {
                accountMessage = try await action()
            } catch {
                switch SyncController.failureStatus(error) {
                case .offline:
                    accountMessage = StatusMessage(kind: .error, text: "Couldn’t connect. Check your network and server.")
                case .error(let message):
                    accountMessage = StatusMessage(kind: .error, text: message)
                default:
                    accountMessage = StatusMessage(kind: .error, text: "The operation failed. Try again later.")
                }
            }
        }
    }

    private func scanUnusedImages() {
        guard let core = appState.core, !isWorkingOnVault else { return }
        isWorkingOnVault = true
        vaultMessage = nil
        Task {
            defer { isWorkingOnVault = false }
            do {
                let paths = try await Task.detached(priority: .userInitiated) { try core.unusedImages() }.value
                guard appState.core === core else { return }
                if paths.isEmpty {
                    vaultMessage = StatusMessage(kind: .success, text: "No unused images found.")
                } else {
                    imageCleanup = ImageCleanup(core: core, paths: paths.sorted())
                }
            } catch {
                guard appState.core === core else { return }
                vaultMessage = StatusMessage(kind: .error, text: "Couldn’t scan for unused images. Try again later.")
            }
        }
    }

    private func runVaultAction(
        core: NotepadCore,
        failure: String,
        _ action: @escaping @Sendable () throws -> String
    ) {
        guard !isWorkingOnVault else { return }
        isWorkingOnVault = true
        vaultMessage = nil
        Task {
            defer { isWorkingOnVault = false }
            let result = try? await Task.detached(priority: .userInitiated, operation: action).value
            guard appState.core === core else { return }
            if let result {
                syncController.noteEdited()
                vaultMessage = StatusMessage(kind: .success, text: result)
            } else {
                vaultMessage = StatusMessage(kind: .error, text: failure)
            }
        }
    }
}

private struct StatusMessage {
    enum Kind {
        case success
        case error
    }

    let kind: Kind
    let text: String
}

private struct SettingsStatusBanner: View {
    let message: StatusMessage

    var body: some View {
        Label {
            Text(message.text)
        } icon: {
            Image(systemName: message.kind == .success ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
        }
        .foregroundStyle(message.kind == .success ? Color.green : Color.red)
    }
}

private struct ImageCleanup: Identifiable, Sendable {
    let id = UUID()
    let core: NotepadCore
    let paths: [String]
}

private struct UnusedImagesSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var selected: Set<String> = []

    let paths: [String]
    let onConfirm: ([String]) -> Void

    private var allSelected: Bool {
        !paths.isEmpty && selected.count == Set(paths).count
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Select images to move to Trash")
                    .font(.headline)
                Spacer()
                Button(allSelected ? "Deselect All" : "Select All") {
                    if allSelected {
                        selected.removeAll()
                    } else {
                        selected = Set(paths)
                    }
                }
                .disabled(paths.isEmpty)
            }
            List(paths, id: \.self) { path in
                Toggle(isOn: Binding(
                    get: { selected.contains(path) },
                    set: { checked in
                        if checked {
                            selected.insert(path)
                        } else {
                            selected.remove(path)
                        }
                    }
                )) {
                    Text(path)
                }
                .toggleStyle(.checkbox)
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Move to Trash (\(selected.count))", role: .destructive) {
                    onConfirm(paths.filter { selected.contains($0) })
                    dismiss()
                }
                .disabled(selected.isEmpty)
            }
        }
        .padding(16)
        .frame(minWidth: 520, minHeight: 340)
    }
}

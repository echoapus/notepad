import AppKit
import SwiftUI

@MainActor
struct SettingsView: View {
    @EnvironmentObject private var appState: AppState
    @EnvironmentObject private var syncController: SyncController

    @AppStorage("tabWidth") private var tabWidth = 4
    @AppStorage("autosaveDelay") private var autosaveDelay = 1.0
    @AppStorage("lastCodeLanguage") private var lastCodeLanguage = ""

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
        TabView {
            syncTab
                .tabItem { Label("同步帳號", systemImage: "arrow.triangle.2.circlepath") }
            appearanceTab
                .tabItem { Label("外觀", systemImage: "paintbrush") }
            editorTab
                .tabItem { Label("編輯器", systemImage: "text.alignleft") }
            vaultTab
                .tabItem { Label("筆記資料夾", systemImage: "folder") }
        }
        .frame(minWidth: 520, minHeight: 430)
        .environment(\.locale, Locale(identifier: "zh_Hant_TW"))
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
                Picker("同步方式", selection: $draft.kind) {
                    Text("不使用同步").tag(SyncSettings.Kind.none)
                    Text("WebDAV").tag(SyncSettings.Kind.webdav)
                    Text("本機資料夾").tag(SyncSettings.Kind.localDir)
                }
                if draft.kind == .webdav {
                    TextField("伺服器網址", text: $draft.webdavURL)
                    TextField("帳號", text: $draft.webdavUsername)
                    SecureField(
                        "密碼",
                        text: $password,
                        prompt: hasStoredPassword ? Text("已儲存在鑰匙圈（留空沿用）") : nil
                    )
                } else if draft.kind == .localDir {
                    HStack {
                        TextField("同步資料夾路徑", text: $draft.localDirPath)
                        Button("選擇…", action: chooseLocalSyncFolder)
                    }
                }
                HStack {
                    if draft.kind == .webdav {
                        Button("測試連線", action: testConnection)
                    }
                    Button("儲存", action: saveAccount)
                    if savedSettings.kind == .webdav {
                        Button("登出", role: .destructive) {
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
                LabeledContent("同步狀態", value: syncController.statusText)
                LabeledContent("上次同步") {
                    if let date = syncController.lastSyncDate {
                        Text(date, format: .dateTime.year().month().day().hour().minute())
                    } else {
                        Text("尚未同步").foregroundStyle(.secondary)
                    }
                }
                Picker("定期同步間隔", selection: $syncController.intervalMinutes) {
                    ForEach(SyncController.intervalChoices, id: \.self) { minutes in
                        Text(minutes == 60 ? "每小時" : "每 \(minutes) 分鐘").tag(minutes)
                    }
                }
                Picker("大量刪除警告門檻", selection: $syncController.deletionPercent) {
                    ForEach(SyncController.deletionPercentChoices, id: \.self) { percent in
                        Text("\(percent)%").tag(percent)
                    }
                }
                Stepper(
                    "至少刪除 \(syncController.deletionMinFiles) 個檔案才警告",
                    value: $syncController.deletionMinFiles,
                    in: SyncController.minDeletionFiles...SyncController.maxDeletionFiles
                )
                Button("立即同步") { syncController.syncNow() }
                    .disabled(!syncController.isEnabled || isWorkingOnAccount)
            }
        }
        .formStyle(.grouped)
        .onChange(of: draft) { _, _ in
            if !isWorkingOnAccount && draft != savedSettings { accountMessage = nil }
            refreshStoredPasswordStatus(debounce: true)
        }
        .alert("確定要登出 WebDAV 同步帳號？", isPresented: $isConfirmingSignOut) {
            Button("取消", role: .cancel) {}
            Button("登出", role: .destructive, action: signOut)
        } message: {
            Text("這會停止自動同步並從鑰匙圈移除已儲存的密碼，本機筆記不會受到影響。")
        }
    }

    private var appearanceTab: some View {
        Form {
            Picker("配色主題", selection: $appState.themeFamily) {
                ForEach(Self.themesByFamily.keys.sorted(), id: \.self) { family in
                    Text(family == "default" ? "預設" : family.capitalized).tag(family)
                }
                if Self.themesByFamily[appState.themeFamily] == nil {
                    Text(appState.themeFamily).tag(appState.themeFamily)
                }
            }
            Picker("外觀", selection: $appState.appearance) {
                Text("跟隨系統").tag("system")
                Text("淺色").tag("light")
                Text("深色").tag("dark")
            }
            Picker("編輯器字型", selection: $appState.editorFontFamily) {
                Text("系統字型").tag("")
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
                Text("編輯器字級：\(appState.editorFontSize, format: .number) 點")
            }
            Picker("行距", selection: $appState.editorLineSpacing) {
                Text("標準").tag(1.0)
                Text("舒適").tag(1.3)
                Text("寬鬆").tag(1.6)
            }
            Toggle(isOn: $appState.limitLineWidth) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("限制行寬")
                    Text("將編輯區文字維持在舒適的閱讀寬度並置中顯示")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Stepper(
                "最大行寬：\(appState.editorMaxLineWidth) 字元",
                value: $appState.editorMaxLineWidth,
                in: AppState.minEditorMaxLineWidth...AppState.maxEditorMaxLineWidth,
                step: AppState.editorMaxLineWidthStep
            )
            .disabled(!appState.limitLineWidth)
        }
        .formStyle(.grouped)
    }

    private var editorTab: some View {
        Form {
            Section {
                Picker("開啟筆記時", selection: $appState.defaultOpenMode) {
                    Text("編輯").tag("edit")
                    Text("預覽").tag("preview")
                }
                Stepper("Tab 寬度：\(tabWidth) 個空格", value: $tabWidth, in: 1...8)
                Stepper(value: $autosaveDelay, in: 0.5...10, step: 0.5) {
                    Text("自動儲存延遲：\(autosaveDelay, format: .number) 秒")
                }
                Picker("程式碼區塊預設語言", selection: $lastCodeLanguage) {
                    Text("未指定").tag("")
                    ForEach(Self.languages, id: \.token) { language in
                        Text(language.name).tag(language.token)
                    }
                    if !lastCodeLanguage.isEmpty && !Self.languages.contains(where: { $0.token == lastCodeLanguage }) {
                        Text(lastCodeLanguage).tag(lastCodeLanguage)
                    }
                }
            }
            Section {
                Toggle("智慧引號", isOn: $appState.editorSmartQuotes)
                Toggle("智慧破折號", isOn: $appState.editorSmartDashes)
                Toggle("拼字檢查", isOn: $appState.editorSpellCheck)
            }
            Section("看板") {
                Toggle("卡片移入最後一欄時標記完成，移出時取消完成", isOn: $appState.kanbanAutoDone)
                TextField(
                    "新看板的預設欄位",
                    text: $appState.kanbanDefaultColumns,
                    prompt: Text("待辦, 進行中, 完成")
                )
            }
        }
        .formStyle(.grouped)
    }

    private var availableFolderPaths: [String] {
        appState.availableFolderPaths
    }

    private var vaultTab: some View {
        Form {
            LabeledContent("目前位置") {
                Text(appState.vaultPath ?? "尚未選擇")
                    .font(.callout.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
            }
            Button("更換位置…") {
                if let changeVault {
                    changeVault()
                } else {
                    appState.chooseVault()
                }
            }
            .disabled(isWorkingOnVault)

            Section {
                Picker("新筆記預設資料夾", selection: $appState.defaultNoteFolder) {
                    Text("根目錄").tag("")
                    ForEach(availableFolderPaths, id: \.self) { path in
                        Text(path).tag(path)
                    }
                    if !appState.defaultNoteFolder.isEmpty && !availableFolderPaths.contains(appState.defaultNoteFolder) {
                        Text("\(appState.defaultNoteFolder)（不存在，將改存於根目錄）").tag(appState.defaultNoteFolder)
                    }
                }
                .disabled(appState.core == nil)
            }

            Section {
                Button("清理未使用的圖片…", action: scanUnusedImages)
                Button("清空垃圾桶…", role: .destructive) {
                    trashConfirmationCore = appState.core
                    isConfirmingEmptyTrash = trashConfirmationCore != nil
                }
            }
            .disabled(appState.core == nil || isWorkingOnVault)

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
                    vaultMessage = StatusMessage(kind: .error, text: "筆記資料夾位置已變更，請重新掃描。")
                    return
                }
                runVaultAction(core: cleanup.core, failure: "無法移動圖片，請重新掃描後再試。") {
                    try cleanup.core.trashUnusedImages(paths: selected)
                    return "已將 \(selected.count) 張圖片移到垃圾桶。"
                }
            }
        }
        .alert("永久刪除垃圾桶內的所有項目？", isPresented: $isConfirmingEmptyTrash, presenting: trashConfirmationCore) { core in
            Button("取消", role: .cancel) {}
            Button("永久刪除全部", role: .destructive) {
                guard appState.core === core else { return }
                runVaultAction(core: core, failure: "無法清空垃圾桶，請稍後再試。") {
                    let count = try core.emptyTrash()
                    return "已永久刪除 \(count) 個項目。"
                }
            }
        } message: { _ in
            Text("這項操作無法復原，也會同步到其他裝置。")
        }
    }

    private func chooseLocalSyncFolder() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.allowsMultipleSelection = false
        panel.title = "選擇同步資料夾"
        panel.prompt = "選擇"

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
                text: "請輸入有效的 HTTPS 伺服器網址（僅本機 localhost 允許使用 HTTP），並將帳號密碼填在各自的欄位。"
            )
            return false
        }
        guard scheme == "https" || Self.isLoopbackHost(host) else {
            accountMessage = StatusMessage(
                kind: .error,
                text: "除了本機（localhost）外，伺服器網址必須使用 HTTPS。"
            )
            return false
        }
        guard !settings.webdavUsername.isEmpty else {
            accountMessage = StatusMessage(kind: .error, text: "請輸入 WebDAV 帳號。")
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
            accountMessage = StatusMessage(kind: .error, text: "請輸入 WebDAV 密碼以測試連線。")
            return
        }
        runAccountAction {
            try await Task.detached(priority: .userInitiated) {
                try testWebdav(url: settings.webdavURL, username: settings.webdavUsername, password: password)
            }.value
            return StatusMessage(kind: .success, text: "連線成功。")
        }
    }

    private func saveAccount() {
        let settings = normalizedDraft()
        if settings.kind == .webdav && !validateWebdav(settings) { return }
        if settings.kind == .localDir && !settings.localDirPath.hasPrefix("/") {
            accountMessage = StatusMessage(kind: .error, text: "請輸入同步資料夾的完整路徑。")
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
                    return StatusMessage(kind: .error, text: "請輸入 WebDAV 密碼。")
                }
            }
            try applySettings(settings)
            return StatusMessage(kind: .success, text: "已儲存同步設定。")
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
            return StatusMessage(kind: .success, text: "已登出 WebDAV。")
        }
    }

    private func applySettings(_ settings: SyncSettings) throws {
        try settings.save()
        savedSettings = settings
        draft = settings
        password = ""
        refreshStoredPasswordStatus(debounce: false)
        if let core = appState.core {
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
                    accountMessage = StatusMessage(kind: .error, text: "目前無法連線，請確認網路與伺服器狀態。")
                case .error(let message):
                    accountMessage = StatusMessage(kind: .error, text: message)
                default:
                    accountMessage = StatusMessage(kind: .error, text: "操作失敗，請稍後再試。")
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
                    vaultMessage = StatusMessage(kind: .success, text: "沒有未使用的圖片。")
                } else {
                    imageCleanup = ImageCleanup(core: core, paths: paths.sorted())
                }
            } catch {
                guard appState.core === core else { return }
                vaultMessage = StatusMessage(kind: .error, text: "無法掃描未使用的圖片，請稍後再試。")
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
                Text("選擇要移到垃圾桶的圖片")
                    .font(.headline)
                Spacer()
                Button(allSelected ? "取消全選" : "全選") {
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
                Button("取消", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("移到垃圾桶（\(selected.count)）", role: .destructive) {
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

# Notepad

Notepad 是一款跨 macOS、iOS／iPadOS 與 Windows 的 Markdown 筆記 App，共用 Rust 核心，Apple 平台使用 SwiftUI，Windows 使用 Tauri 2 與 Leptos。筆記以純 `.md` 檔案儲存，macOS 使用自選的 Vault 資料夾，iOS 使用 App 的 `Documents/Notes`。macOS 與 iOS／iPadOS 支援 WebDAV 三方自動合併同步。Windows 第一階段使用 `%USERPROFILE%\Documents\Notepad`，同步留待第二階段。

> [!WARNING]
> **早期版本／Early version（0.1.0）**
> 先前版本已通過 CI 編譯與 Rust 核心測試，實機介面仍待完整驗收。M8 macOS 左欄捷徑、全英文介面與 M9 iOS Todo 畫面及互動 Widget 均已實作並交叉審查，尚未建置或測試。試用前請先備份資料，並使用 Vault 副本。

## 功能特色

- **編輯體驗**：原始 Markdown 語法上色、類似 Word 的格式工具列與快捷鍵、Code box（依程式語言上色、可點選切換語言、自動補齊圍欄與縮排）、自動儲存、狀態列字數統計；macOS 另提供多筆記分頁與行寬置中限制。
- **預覽與列印**：按按鈕即時切換 `WKWebView` 預覽（關閉即釋放資源），內建 Mermaid 11.17.2 流程圖渲染與 Code box 一鍵複製；macOS 支援系統列印與存成 PDF。
- **純文字 Vault 與索引**：筆記以 ULID 命名並以 front matter 儲存標題與建立時間，統一採用 UTF-8＋LF；本機 SQLite 索引（schema v4）可刪除重建。
- **筆記本分類**：App 內單層筆記本分類（存於 `.notebooks/`，不對應實體資料夾），支援拖曳搬移與合併；首次開啟舊版資料夾結構的 Vault 時，每台裝置會自動執行一次資料夾移轉。
- **可同步的垃圾桶**：刪除的筆記與附帶圖片移至 Vault 內的 `.trash/` 並參與同步，可從任一裝置救回或永久刪除；啟動時自動清除超過 30 天的項目。
- **看板筆記**：以 front matter 的 `kanban: true` 標記一般 Markdown 筆記，`##` 標題為欄位、待辦項目為卡片，預設欄名為 `To Do`、`In Progress`、`Done`。
- **macOS 左欄捷徑**：`All Notes`、`Kanban` 提供平面列表，`Todo` 彙整 `todo: true` 的待辦清單（如 `- [ ] text 📅 YYYY-MM-DD`），`Calendar` 顯示筆記活動、到期待辦與每日筆記（`daily: YYYY-MM-DD`）。
- **iOS Todo 與互動 Widget**：App 內可新增、編輯或完成待辦。主畫面 Widget 讀取 App Group 快照並將勾選加入佇列，App 開啟或回到前景時先套用再開始同步。
- **英文介面**：macOS、iOS、Rust 錯誤訊息與 CLI 輸出均使用英文。預設待辦清單為 `Todo`、未分類為 `Unfiled`。新衝突副本為 `<title> (conflict YYYY-MM-DD)`，舊版 `(衝突 YYYY-MM-DD)` 仍可辨識。舊版空白資料夾移轉保留「未命名」以維持筆記本 ID。
- **WebDAV 與 macOS 本機資料夾同步**：支援自動三方合併、衝突時另存副本並於狀態列提示手動合併，以及大量刪除保護告警；同步帳密儲存在系統鑰匙圈。
- **圖片與附件**：圖片依筆記歸檔於 `assets/<筆記ULID>/`；macOS 支援選檔、貼上與拖放匯入，設定頁提供手動清理未使用的圖片。
- **外觀主題**：支援跟隨系統、淺色與深色模式，內建 Default、Solarized、Nord 配色主題，編輯器、Code box 與預覽配色一致。

> [!NOTE]
> iOS／iPadOS 首版採單篇筆記介面，支援編輯、預覽（含本機圖片顯示）、筆記本管理、前景同步、Todo 畫面及主畫面互動 Widget。垃圾桶管理、插入圖片、列印與看板操作介面留待後續版本。

## 支援平台與需求

### 執行需求

- **macOS**：macOS 14.0 以上，僅支援 Apple Silicon（`arm64`）
- **iOS／iPadOS**：iOS／iPadOS 17.0 以上（iPhone 與 iPad 共用同一個 App）

- **Windows**：Windows 10／11，使用 WebView2。第一階段已實作，尚未建置。

### 建置需求（Apple 平台）

- Apple Silicon Mac
- Xcode 15.3 以上（Swift 5 語言模式，需含對應的 iOS SDK／模擬器）
- Rust（透過 `rustup` 安裝）
- XcodeGen（`brew install xcodegen`）

## 安裝方式

### macOS（下載 CI 建置版本）

macOS 產物由 GitHub Actions 建置（Release、`arm64`、ad-hoc 簽章、未經 Apple 公證），僅適用於 Apple Silicon Mac：

1. 前往 GitHub Actions 的 **Build** 執行頁面，在 **Artifacts** 下載 `Notepad-macOS.zip`（保留 14 天，為單層壓縮檔，解壓一次即可）。也可試用 `gh run download <run-id>`；若 CLI 無法下載直接上傳的產物，請改從網頁下載（見 [ARCHITECTURE 11.4](docs/ARCHITECTURE.md#114-安裝方式)）。
2. 解壓後將 `Notepad.app` 移至 `/Applications`。
3. 移除系統隔離屬性後即可開啟：
   ```bash
   xattr -dr com.apple.quarantine /Applications/Notepad.app
   ```

### iOS／iPadOS

CI 僅編譯 iOS 模擬器目標，無法直接下載安裝至真機：

1. 在 Mac 上依下方步驟產生專案並以 Xcode 開啟。
2. 於 `Notepad` 和 `NotepadWidget` 的 **Signing & Capabilities** 選擇同一個 **Personal Team**，並確認兩個 target 使用同一個 App Group。Widget 真機驗收需要可配置該 App Group 的團隊。詳見 [iOS 簽署步驟](apps/ios/README.md#install-on-an-iphone-or-ipad)。
3. 免費 Personal Team 簽章的 App 有效期限為 **7 天**，到期後需透過 Xcode 重新安裝。若需 TestFlight、App Store 發佈或 macOS 公證，須另行加入 Apple Developer Program（US$99／年）。

### Windows

Windows 安裝程式下載與原始碼建置步驟見 [apps/windows/README.md](apps/windows/README.md)。

## 從原始碼建置（Apple 平台）

先在儲存庫根目錄編譯 Rust 核心、產生 UniFFI 0.33 Swift 綁定與共用 `NotepadFFI.xcframework`（含 macOS、iOS 真機與 iOS 模擬器三個 `arm64` slices）：

```bash
./apps/macos/scripts/build-core.sh
```

再依目標平台產生 Xcode 專案並開啟：

- **macOS**（完整步驟與驗收清單見 [apps/macos/README.md](apps/macos/README.md)）：
  ```bash
  cd apps/macos && xcodegen generate && open Notepad.xcodeproj
  ```
- **iOS／iPadOS**（完整步驟與簽章說明見 [apps/ios/README.md](apps/ios/README.md)）：
  ```bash
  cd apps/ios && xcodegen generate && open Notepad.xcodeproj
  ```

## 專案結構

```text
notepad/
├── core/            # Rust workspace（核心邏輯，單一實作供各平台共用）
│   ├── crates/      # vault、index、kanban、todo、merge、sync、markdown、highlight、codehl、format、theme、stats
│   ├── ffi/         # 對外 API 契約（UniFFI 0.33）與 uniffi-bindgen
│   └── cli/         # 開發與測試用命令列工具（notepad）
├── apps/
│   ├── macos/       # macOS App（含 Notepad/Shortcuts/）、XcodeGen 設定與共用建置腳本
│   ├── ios/         # iOS／iPadOS App、NotepadWidget/、Shared/（快照與佇列）
│   └── windows/     # 獨立 Cargo workspace，Tauri App 與 Leptos WASM 介面
├── resources/       # preview.html、style.css、mermaid.min.js、配色主題 themes/*.toml、App 圖示
└── docs/            # 設計與規格文件
```

## 開發與 CI

### Rust 核心檢查

在 `core/` 目錄下執行格式、靜態分析與測試：

```bash
cd core
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

### 手動觸發 CI

CI 定義於 [.github/workflows/build.yml](.github/workflows/build.yml)，為避免私有儲存庫過度消耗 macOS runner 配額（macOS runner 分鐘數以 10 倍計費，免費額度每月 2,000 分鐘，單次執行約 4–8 分鐘），採**純手動觸發（`workflow_dispatch`）**：

- 網頁操作：GitHub **Actions → Build → Run workflow**
- 命令列觸發：`gh workflow run build.yml`

工作流程包含三個 job：

- **Rust core (`ubuntu-latest`)**：執行 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings` 與 `cargo test --workspace`。
- **macOS and iOS apps (`macos-15`)**：執行 `./apps/macos/scripts/build-core.sh`、編譯 macOS Release（`arm64`）並上傳 `Notepad-macOS.zip`（保留 14 天），同時建置 iOS App（內嵌 `NotepadWidget`）與 `NotepadTests` 模擬器目標（僅編譯檢查，不執行模擬器測試）。

- **Windows app and installer (`windows-latest`)**：檢查 Windows workspace，建置 Tauri App 並上傳 NSIS 安裝程式（保留 14 天）。

## 文件索引

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — 系統架構、資料格式與設計決定（唯一真相來源）
- [docs/FFI.md](docs/FFI.md) — Rust ↔ Swift 介面契約
- [docs/RFP.md](docs/RFP.md) — 原始需求、範圍調整與目前進度
- [docs/WORKPLAN.md](docs/WORKPLAN.md) — 歷史分工與開發紀錄

## 授權

本專案採用 **GNU GPL 第 3 版或更新版本**（`GPL-3.0-or-later`），全文見 [LICENSE](LICENSE)。

內附的第三方元件保留各自授權：`resources/mermaid.min.js` 為 [Mermaid](https://github.com/mermaid-js/mermaid)（MIT 授權，Copyright (c) 2014 - 2022 Knut Sveidqvist）；Rust 依賴的授權見各套件（皆與 GPL-3.0 相容）。

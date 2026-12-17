# HamsterNut

HamsterNut 是一款跨 macOS、iOS／iPadOS 與 Windows 的 Markdown 筆記 App，共用 Rust 核心，Apple 平台使用 SwiftUI，Windows 使用 Tauri 2 與 Leptos。筆記以純 `.md` 檔案儲存，macOS 使用自選的 Vault 資料夾，iOS 使用 App 的 `Documents/Notes`，Windows 使用 `%USERPROFILE%\Documents\Notepad`。三個平台均支援 WebDAV 三方自動合併同步。

> [!WARNING]
> **早期版本／Early version（0.1.0）**
> 2026-12-14 的 CI `49248074666` 三個 job 全數通過，共 229 個測試。iOS App、Widget 與模擬器測試目標已編譯，iOS 測試尚未執行。新功能待實機驗收，Windows App 尚未在實機執行。2026-12-15 的更名、圖示、iOS 即時新增筆記、標題搜尋與 `All Notes`、macOS／Windows 快速切換筆記更新尚未建置或執行測試。試用前請先備份資料，並使用 Vault 副本。

## 功能特色

- **編輯體驗**：原始 Markdown 語法上色、格式指令與快捷鍵、Code box（依程式語言上色、可點選切換語言、自動補齊圍欄與縮排）、自動儲存與字數統計。
- **macOS 編輯區**：置中的文字欄上方留白，開啟至少兩個分頁時顯示分頁列。編輯與預覽右上角提供大綱、模式切換及 `More Actions`，收納筆記操作、字數及最後儲存時間。完成文字選取後，浮動格式列提供常用格式，鍵盤也可透過 `Format` 選單操作。狀態列只在同步需要注意時顯示。此變更尚未建置或執行測試。
- **全文搜尋**：三平台可搜尋標題與正文，結果顯示摘要。macOS 與 iOS／iPadOS 在新搜尋完成前保留上一批結果。macOS／Windows 按 ⌘⇧F／Ctrl+Shift+F 聚焦搜尋。此變更尚未建置或執行測試。
- **快速切換筆記**：macOS 按 ⌘O、Windows 按 Ctrl+O，依標題搜尋並開啟筆記分頁；無查詢時先顯示最近修改的筆記。
- **釘選筆記**：三平台的筆記選單可用 `Pin`／`Unpin` 釘選，釘選的筆記在筆記本與 `All Notes` 中排在最前（front matter `pinned: true`）。此變更尚未建置或執行測試。
- **筆記大綱**：`Outline` 列出筆記的標題，點選後跳到該處，編輯與預覽皆可用（iOS 在 **More Actions** 選單）。此變更尚未建置或執行測試。
- **預覽與筆記互連**：切換到預覽即可渲染 Mermaid 11.17.2 流程圖、複製 Code box，並開啟 `[[標題]]` 或 `Linked from` 反向連結指向的筆記。
- **筆記連結補全**：編輯時輸入 `[[` 會列出筆記標題，選取後補成完整連結；`Linked from` 在編輯模式也能查看。此變更尚未建置或執行測試。
- **HTML 與 PDF 匯出**：macOS 以 ⇧⌘E 匯出 HTML，Windows 將 HTML 存到下載資料夾。兩個桌面平台可用列印對話框存成 PDF，iOS／iPadOS 可從分享面板匯出 HTML 或 PDF。
- **純文字 Vault 與索引**：筆記以 ULID 命名並以 front matter 儲存標題與建立時間，統一採用 UTF-8＋LF；本機 SQLite 索引（schema v6）可刪除重建，並為筆記列表提供單行正文摘要。摘要功能尚未建置或執行測試。
- **筆記標題與屬性**：三平台皆可在正文上方改名。正文已有相同的第一個標題時，編輯與預覽都省略額外標題。iOS／iPadOS 按 Return 會等改名流程結束再聚焦正文，重載筆記時會清除暫留的標題。Windows 切換至預覽或看板會提交標題，空白草稿會還原為目前標題。編輯器預設隱藏並保護已閉合的 front matter，可從 `More Actions → Show Note Properties` 顯示原文。此變更尚未建置或執行測試。
- **筆記本分類**：App 內單層筆記本分類（存於 `.notebooks/`，不對應實體資料夾），支援搬移筆記與合併筆記本；首次開啟舊版資料夾結構的 Vault 時，每台裝置會自動執行一次資料夾移轉。
- **可同步的垃圾桶**：刪除的筆記與附帶圖片移至 Vault 內的 `.trash/` 並參與同步。macOS 與 Windows 可還原、逐筆永久刪除或清空垃圾桶。啟動時自動清除超過 30 天的項目。
- **看板筆記**：以 front matter 的 `kanban: true` 標記一般 Markdown 筆記，`##` 標題為欄位、待辦項目為卡片，預設欄名為 `To Do`、`In Progress`、`Done`。
- **macOS 左欄**：頂端選單切換 `All Notes`、各筆記本及 `Unfiled`，平面清單顯示標題、日期與摘要。`More` 收納 `Kanban`、`Todo`、`Calendar` 及 `Trash`。此變更尚未建置或執行測試。
- **Windows 左欄**：頂端選單切換清單、管理筆記本及排序。平面清單釘選優先，顯示修改日期與摘要。新增筆記及看板會歸入所選筆記本，未選筆記本時歸入 `Unfiled`。`More` 收納捷徑、設定及同步操作，並記住展開狀態。此變更尚未建置或執行測試。
- **Windows 編輯區**：至少兩頁才顯示分頁列，文字欄置中，選取文字後顯示浮動格式列。右上角 `More actions` 收納插入、匯出、列印、釘選與儲存資訊。底部只在有待處理事項時顯示，空畫面可直接新增筆記。此變更尚未建置或執行測試。
- **iOS Todo 與互動 Widget**：App 內可新增、編輯或完成待辦。主畫面 Widget 讀取 App Group 快照並將勾選加入佇列，App 開啟或回到前景時先套用再開始同步。
- **iOS 行事曆**：月曆區分每日筆記、筆記活動及未完成到期待辦；選定日期可開啟或建立每日筆記，查看、勾選與復原到期待辦。此更新尚未建置或執行測試。
- **英文介面**：macOS、iOS、Windows、Rust 錯誤訊息與 CLI 輸出均使用英文。預設待辦清單為 `Todo`、未分類為 `Unfiled`。新衝突副本為 `<title> (conflict YYYY-MM-DD)`，舊版 `(衝突 YYYY-MM-DD)` 仍可辨識。舊版空白資料夾移轉保留「未命名」以維持筆記本 ID。
- **WebDAV 與桌面本機資料夾同步**：支援自動三方合併、衝突副本與大量刪除保護。同步帳密儲存在系統帳密儲存區。不區分大小寫的檔案系統支援單檔純大小寫更名同步，資料夾純大小寫更名仍會報錯。
- **同步期間持續編輯**：三平台文字編輯器可繼續輸入，延後儲存並於同步結束後合併草稿與磁碟內容；此變更尚未建置或測試。
- **圖片與附件**：圖片依筆記歸檔於 `assets/<筆記ULID>/`；macOS 支援選檔、貼上與拖放匯入，設定頁提供手動清理未使用的圖片。
- **外觀主題**：支援跟隨系統、淺色與深色模式，內建 Default、Solarized、Nord 配色主題，編輯器、Code box 與預覽配色一致。
  Default 採用榛棕色與倉鼠橘作為淺色與深色的強調色，並放寬編輯器和預覽的預設行距。此變更尚未建置或執行測試。

> [!NOTE]
> iOS／iPadOS 採單篇筆記介面，支援編輯、預覽（含本機圖片顯示）、筆記本管理、前景同步、看板操作、行事曆、Todo 畫面及互動 Widget。垃圾桶管理、插入圖片與直接列印留待後續版本。

iOS／iPadOS 的 **New Note** 會在所選筆記本立即建立 `Untitled Note` 並開啟鍵盤，游標位於內文末端；筆記畫面的 **More Actions → Rename…** 可直接改名。

iOS／iPadOS 的暖色平面列表可從標題選單切換 **All Notes**、各筆記本及 **Unfiled**。筆記列依釘選與修改時間排序，顯示日期與摘要。標題下方的 **Search** 涵蓋所有筆記本，依相關性顯示結果，清除後回到所選列表。右下角的方框鉛筆按鈕可新增筆記，右上角 **More** 提供 **Todo**、**Calendar**、**Kanban** 篩選與 **Settings**。列表底部只顯示同步警示。此更新尚未建置或執行測試。

iOS／iPadOS 筆記畫面可用眼睛或鉛筆切換預覽和編輯，按省略號開啟 **More Actions** 釘選筆記或匯出 HTML／PDF。編輯與預覽共用留白，在寬版 iPad 上將內文置中。鍵盤格式列把常用格式放在前面，看板沿用暖色配色。此更新尚未建置或執行測試。

## 支援平台與需求

### 執行需求

- **macOS**：macOS 14.0 以上，僅支援 Apple Silicon（`arm64`）
- **iOS／iPadOS**：iOS／iPadOS 17.0 以上（iPhone 與 iPad 共用同一個 App）
- **Windows**：Windows 10／11，使用 WebView2。第一至三階段已實作並通過 CI 建置，尚未在 Windows 實機執行。

### 建置需求（Apple 平台）

- Apple Silicon Mac
- Xcode 15.3 以上（Swift 5 語言模式，需含對應的 iOS SDK／模擬器）
- Rust（透過 `rustup` 安裝）
- XcodeGen（`brew install xcodegen`）

## 安裝方式

### macOS（下載 CI 建置版本）

macOS 產物由 GitHub Actions 建置（Release、`arm64`、ad-hoc 簽章、未經 Apple 公證），僅適用於 Apple Silicon Mac。以下檔名適用於更名後的建置：

1. 前往 GitHub Actions 的 **Build** 執行頁面，在 **Artifacts** 下載 `HamsterNut-macOS.zip`（保留 14 天，為單層壓縮檔，解壓一次即可）。也可試用 `gh run download <run-id>`；若 CLI 無法下載直接上傳的產物，請改從網頁下載（見 [ARCHITECTURE 11.4](docs/ARCHITECTURE.md#114-安裝方式)）。
2. 解壓後將 `HamsterNut.app` 移至 `/Applications`。
3. 移除系統隔離屬性後即可開啟：
   ```bash
   xattr -dr com.apple.quarantine /Applications/HamsterNut.app
   ```

### iOS／iPadOS

CI 僅編譯 iOS 模擬器目標，無法直接下載安裝至真機：

1. 在 Mac 上依下方步驟產生專案並以 Xcode 開啟。
2. 於 `Notepad` 和 `NotepadWidget` 的 **Signing & Capabilities** 選擇同一個 **Personal Team**，並確認兩個 target 使用同一個 App Group。Widget 真機驗收需要可配置該 App Group 的團隊。詳見 [iOS 簽署步驟](apps/ios/README.md#install-on-an-iphone-or-ipad)。
3. 免費 Personal Team 簽章的 App 有效期限為 **7 天**，到期後需透過 Xcode 重新安裝。若需 TestFlight、App Store 發佈或 macOS 公證，須另行加入 Apple Developer Program（US$99／年）。

### Windows

更名後的 Windows 安裝程式為 `HamsterNut_0.1.0_x64-setup.exe`。下載與原始碼建置步驟見 [apps/windows/README.md](apps/windows/README.md)。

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
├── resources/       # preview.html、style.css、mermaid.min.js、主題、App 圖示（icon/make_icon.py）
└── docs/            # 設計與規格文件
```

圖示以暖杏色為底，倉鼠抱著印有白色 Markdown `#` 的橡實。產生器僅依賴 Pillow，輸出 Apple 平台圖示及 `apps/windows/src-tauri/icons/icon.ico`（16–256 px）。[圖示產生器](resources/icon/make_icon.py)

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

CI 採**純手動觸發（`workflow_dispatch`）**。 [.github/workflows/build.yml](.github/workflows/build.yml)

- 網頁操作：GitHub **Actions → Build → Run workflow**
- 命令列觸發：`gh workflow run build.yml`

工作流程包含三個 job：

- **Rust core (`ubuntu-latest`)**：執行 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings` 與 `cargo test --workspace`。
- **macOS and iOS apps (`macos-15`)**：執行 `./apps/macos/scripts/build-core.sh`、編譯 macOS Release（`arm64`）並上傳 `HamsterNut-macOS.zip`（保留 14 天），同時建置 iOS App（內嵌 `NotepadWidget`）與 `NotepadTests` 模擬器目標（僅編譯檢查，不執行模擬器測試）。
- **Windows app and installer (`windows-latest`)**：執行格式檢查、原生與 wasm32 Clippy、工作區測試及 `cargo tauri build`，並上傳 NSIS 安裝程式（保留 14 天）。

## 文件索引

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — 系統架構、資料格式與設計決定（唯一真相來源）
- [docs/FFI.md](docs/FFI.md) — Rust ↔ Swift 介面契約
- [docs/RFP.md](docs/RFP.md) — 原始需求、範圍調整與目前進度
- [docs/WORKPLAN.md](docs/WORKPLAN.md) — 歷史分工與開發紀錄

## 授權

本專案採用 **GNU GPL 第 3 版或更新版本**（`GPL-3.0-or-later`），全文見 [LICENSE](LICENSE)。

內附的第三方元件保留各自授權：`resources/mermaid.min.js` 為 [Mermaid](https://github.com/mermaid-js/mermaid)（MIT 授權，Copyright (c) 2014 - 2022 Knut Sveidqvist）；Rust 依賴的授權見各套件（皆與 GPL-3.0 相容）。

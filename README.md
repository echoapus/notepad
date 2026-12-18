# HamsterNut

HamsterNut 是跨 macOS、iOS／iPadOS、Windows 與 Linux 的 Markdown 筆記 App。筆記以 UTF-8 Markdown 檔案儲存，共用 Rust 核心；Apple 平台使用 SwiftUI，Windows 與 Linux 使用 Tauri 2 與 Leptos。macOS 使用自選 Vault，iOS 使用 App 的 `Documents/Notes`，Windows 預設使用 `%USERPROFILE%\Documents\Notepad`，Linux 使用 `$HOME/Documents/Notepad`。支援 WebDAV 同步及自動三方合併；macOS、Windows 與 Linux 另支援本機資料夾同步。

> [!WARNING]
> **早期版本／Early version（0.1.0）**
> GitHub Actions run `50042857521`（commit `611c66c`）：三個 job 全數通過，255 個測試通過。iOS 測試已編譯但未執行；macOS smoke test 未在 CI 執行；尚未完成實機驗收。試用前請先備份資料，並使用 Vault 副本。

## 功能

- Markdown 編輯、語法上色、格式快捷鍵、預覽、Mermaid、程式碼區塊及圖片。
- 插入圖片時可設定最長邊縮小上限及隨機、日期時間、筆記標題檔名。
- 可設定括號與引號自動配對、Return 延續清單及打字機模式。
- 貼上網址可將選取文字轉為 Markdown 連結，網頁內容可貼為 Markdown 或純文字。
- macOS／Windows／Linux 筆記本樹狀列表、iOS 平面筆記列表、全文搜尋、釘選、快速切換、大綱、`[[wiki links]]` 與反向連結。
- 看板、Todo、每日筆記與行事曆；macOS、Windows 與 Linux 在左欄搜尋框下方提供 Todo、Calendar、Kanban 捷徑，iOS 提供互動 Todo Widget。
- 自動儲存、同步期間持續編輯、衝突保護與可同步垃圾桶。
- HTML／PDF 匯出；多主題與淺色、深色及系統外觀，獨立設定預覽字型、字級及行寬，匯出沿用預覽設定。

## 平台與安裝

- **macOS 14+（Apple Silicon）**：從 GitHub Actions 的 Build 工作流程下載 `HamsterNut-macOS.zip`。ad-hoc 簽章尚未公證；下載安裝步驟見 [macOS README](apps/macos/README.md)。
- **iOS／iPadOS 17+**：需在 Mac 上以 Xcode 簽署並安裝，步驟見 [iOS README](apps/ios/README.md)。
- **Windows 10／11**：使用 WebView2。從 Build 工作流程下載 `HamsterNut_0.1.0_x64-setup.exe`；建置步驟見 [Windows README](apps/windows/README.md)。
- **Linux（Debian／Ubuntu 系列）**：使用 WebKitGTK 4.1，提供尚未驗收的 `.deb` 版本；安裝步驟見 [Windows／Linux README](apps/windows/README.md)。

## 從原始碼建置 Apple App

需要 Apple Silicon Mac、Xcode 15.3+、Rust（rustup）及 XcodeGen。由儲存庫根目錄執行：

```sh
./apps/macos/scripts/build-core.sh
cd apps/macos && xcodegen generate && open Notepad.xcodeproj
```

iOS 專案可改在 `apps/ios` 執行 `xcodegen generate`。Windows 與 Linux 建置需求見平台 README。

## 文件

- [架構與設計](docs/ARCHITECTURE.md)（唯一設計依據）
- [Rust ↔ Swift FFI 契約](docs/FFI.md)
- [需求與狀態](docs/RFP.md)
- [開發與驗證規則](docs/WORKPLAN.md)

## 授權

本專案採用 **GNU GPL 第 3 版或更新版本**（`GPL-3.0-or-later`），全文見 [LICENSE](LICENSE)。第三方元件保留各自授權。

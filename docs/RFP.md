# 需求規格

## 產品範圍

HamsterNut 是支援 macOS、iOS／iPadOS、Windows 與 Linux 的 Markdown 筆記 App。共用 Rust 核心；Apple 平台使用 SwiftUI，Windows 與 Linux 使用 Tauri 2 與 Leptos。筆記以使用者可存取的純 Markdown 檔案保存。

## 需求與目前狀態

| 需求 | 狀態 |
|---|---|
| macOS、iOS／iPadOS、Windows | 支援；最低版本與建置方式見各平台 README |
| Linux | 共用 Windows 的 Tauri App，以 `.deb` 交付，尚未驗收 |
| Markdown 編輯與預覽 | 支援語法上色、格式指令、快捷鍵、可設定的括號與引號配對、清單延續及打字機模式、網址貼上為連結及網頁內容貼上為 Markdown／純文字、Mermaid、程式碼區塊、圖片（插入時可縮小並選擇檔名規則）及 HTML／PDF 匯出 |
| Vault 與筆記整理 | ULID 筆記檔、front matter、筆記本樹狀列表（macOS／Windows／Linux）、平面列表（iOS）、搜尋、釘選、大綱、wiki 連結、反向連結與垃圾桶 |
| 同步 | WebDAV 自動三方合併；macOS、Windows 與 Linux 另支援本機資料夾。同步中保留編輯草稿、採條件儲存並保護衝突；大量刪除會先要求確認 |
| 筆記工具 | 看板、待辦清單、每日筆記與行事曆；iOS／iPadOS 提供互動待辦 Widget |
| 外觀與介面 | 英文介面；支援系統、淺色及深色外觀與多種主題；獨立設定預覽字型、字級及行寬，並套用至 HTML／PDF 匯出 |
| 不在範圍 | OneDrive、Dropbox、Google Drive 整合；端對端加密；Android App |

## 交付

- macOS：GitHub Actions 提供 Apple Silicon ad-hoc 簽章產物，未經 Apple 公證。
- iOS／iPadOS：在 Mac 上以 Xcode 簽署及安裝；App 與 Widget 須使用相同 App Group。
- Windows：GitHub Actions 提供 NSIS 安裝程式。
- Linux：GitHub Actions 提供 `.deb` 套件，使用 WebKitGTK 4.1；WebDAV 需 Secret Service 鑰匙圈。

平台安裝與建置說明見各平台 README；系統設計以 [架構文件](ARCHITECTURE.md) 為準。

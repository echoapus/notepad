A note-taking app

0. Support MacOS/iOS
1. Base on Rust
2. Support markdown format
3. Sync via WebDav/Onedrive/Googledrive/Dropbox
4. Support flow chart
5. Support Mermaid 

---

## 需求釐清與範圍調整（2026-12-01）

原始需求保留在上方，以下是討論後的解讀與調整。詳細設計見 `ARCHITECTURE.md`。

| # | 原始需求 | 解讀／調整 |
|---|---|---|
| 0 | 支援 macOS／iOS | 先做 macOS；iOS／iPadOS 已於 2026-12-10 加入 |
| 1 | 以 Rust 開發 | Rust 核心負責所有邏輯，介面使用 SwiftUI |
| 2 | 支援 Markdown | 筆記存成純 `.md` 檔；編輯模式有語法上色和格式工具列，按按鈕切換到預覽 |
| 3 | 同步 WebDAV | 支援自動三方合併；OneDrive、Dropbox、Google Drive 的 M5 已取消 |
| 4 | 支援流程圖 | 用 Mermaid 流程圖實作，與第 5 點合併 |
| 5 | 支援 Mermaid | 在預覽模式中渲染 |

### 討論中新增的需求

- 類似 Word 的格式工具列與快捷鍵
- Code box：依程式語言上色、語言標籤、複製按鈕
- 圖片／附件（依筆記分資料夾存放，手動清理未使用的圖片）
- 會同步的垃圾桶，任何裝置都能救回已刪除的筆記
- 筆記檔名使用 ULID，標題存在檔案開頭的 front matter
- 筆記本：類似 Evernote 的 App 內分類，不對應實體資料夾；舊資料夾自動移轉（2026-12-12）
- 桌面版兩欄版面＋分頁、狀態列（字數、最後修改時間、同步狀態）
- 淺色／深色＋可選配色主題
- 設定頁：同步帳號、外觀、編輯器、Vault
- 同步衝突時在狀態列提示，手動合併
- 從預覽模式列印，可存成 PDF

### 第一版暫不做

- 全文搜尋、筆記互連、快速切換筆記
- 端對端加密
- 匯出 HTML
- Android／Linux

### 專案性質與交付

- 個人自用
- 在 Mac 上開發、編譯
- 單一 git repo
- 不簽章，直接執行

### 進度（2026-12-12）

- ✅ M1、M2：Rust 核心（儲存、Markdown 轉換、語法上色、格式工具列、主題、字數、索引、三方合併、同步引擎、WebDAV）與測試用 CLI；目前全工作區測試、Clippy 與格式檢查已通過。
- ✅ Mermaid 11.17.2 已加入預覽資源
- 🟡 M3 macOS App：Apple Silicon Release 已編譯並啟動，儲存保護已通過隔離測試，其餘介面待實機驗收。
- ✅ WebDAV 本機實測通過（中文路徑、圖片、合併、衝突、垃圾桶、錯誤處理）
- 🟡 C3：核心、FFI 與 macOS App 已接上 `CodeBoxRange` 新欄位；highlight 和 FFI 測試及 Mac ARM64 App 編譯已通過。
- 🟡 儲存缺陷修復：macOS 背景儲存、條件儲存及結束前保護已通過隔離測試。
- ⛔ M5（OneDrive、Dropbox、Google Drive）已取消。
- ✅ iOS／iPadOS App 已加入（2026-12-10，見 `ARCHITECTURE.md` 第 10 章）
- 🟡 M7 筆記本（2026-12-12）：Rust 核心完成並通過測試；macOS／iOS 待 Mac 編譯與驗收
- 詳見 `ARCHITECTURE.md` 第 9 章與 `WORKPLAN.md`

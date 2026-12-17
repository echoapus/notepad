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
| 0 | 支援 macOS／iOS | 先做 macOS；iOS／iPadOS 於 2026-12-10 加入，Windows 第一至三階段於 2026-12-14 通過 CI |
| 1 | 以 Rust 開發 | 共用 Rust 核心，Apple 平台使用 SwiftUI，Windows 使用 Tauri 2 與 Leptos |
| 2 | 支援 Markdown | 筆記存成純 `.md` 檔，編輯模式有語法上色和格式指令，可切換到預覽 |
| 3 | 同步 WebDAV | 支援自動三方合併；同步時文字編輯繼續、儲存延後，結束後合併草稿與磁碟內容，iOS 背景草稿保留至復原成功；OneDrive、Dropbox、Google Drive 的 M5 已取消。此編輯變更尚未建置或測試 |
| 4 | 支援流程圖 | 用 Mermaid 流程圖實作，與第 5 點合併 |
| 5 | 支援 Mermaid | 在預覽模式中渲染 |

### 討論中新增的需求

- 格式指令與快捷鍵，macOS 由 `Format` 選單與 `More Actions → Insert` 提供。完成文字選取後，常用格式會出現在選取範圍旁的浮動格式列。此變更尚未建置或執行測試。
- Code box：依程式語言上色、語言標籤、複製按鈕
- 圖片／附件（依筆記分資料夾存放，手動清理未使用的圖片）
- 會同步的垃圾桶，macOS／Windows 可還原或逐筆永久刪除筆記
- 筆記檔名使用 ULID，標題存在檔案開頭的 front matter
- 三平台編輯器預設隱藏並保護已閉合的 front matter，可從 `More Actions` 顯示原文。正文上方的標題欄可直接改名，正文已顯示相同開頭標題時省略，預覽亦同。此變更尚未建置或執行測試。
- Windows 切換至預覽或看板會提交標題；空白標題還原為目前標題，選擇 `Use disk version` 則採用磁碟上的標題。此變更尚未建置或執行測試。
- iOS／iPadOS 在標題欄按 Return 時，改名流程完成後才聚焦正文。重新載入、解決衝突或改名成功會清除暫留的標題。此修正尚未建置或執行測試。
- 筆記本：類似 Evernote 的 App 內分類；舊資料夾在每台裝置各自移轉一次（2026-12-12，見 `ARCHITECTURE.md` 5.3、5.4）
- 桌面版兩欄版面與分頁。macOS 在開啟至少兩個分頁時顯示分頁列，字數及最後儲存時間放在 `More Actions`。狀態列只顯示同步失敗、離線、衝突或因大量刪除而暫停。此變更尚未建置或執行測試。
- 淺色／深色＋可選配色主題
- Default 淺色採榛棕色、深色採倉鼠橘，主題文字與背景的對比至少 4.5:1。預覽內文預設 17 px、行高 1.85，編輯器採較寬鬆的預設行距。此變更尚未建置或執行測試。
- 設定頁：同步帳號、外觀、編輯器、Vault
- 同步衝突時在狀態列提示，手動合併
- ✅ 筆記互連：三個平台均支援 `[[標題]]` 與 `Linked from` 反向連結
- 三個平台輸入 `[[` 時提供筆記標題補全，編輯模式也可查看 `Linked from`；此變更尚未建置或執行測試
- ✅ 匯出 HTML：macOS 用 ⇧⌘E，Windows 存至下載資料夾，iOS／iPadOS 用分享面板
- macOS／Windows 可從預覽列印並存成 PDF，iOS／iPadOS 可從分享面板匯出 PDF
- iOS／iPadOS 新筆記立即以 `Untitled Note` 建立並選取標題，按 Return 提交並移至正文開頭
- macOS／iOS／Windows 既有搜尋欄支援跨筆記本的標題與正文全文搜尋，顯示摘要，支援中文短詞與多詞 AND。此變更尚未建置或執行測試。
- iOS／iPadOS 使用單一暖色筆記列表，以標題選單切換筆記本，依釘選與修改時間排序並顯示日期與摘要。標題下方的 `Search` 依相關性顯示結果，與 macOS 一樣在新搜尋完成前保留上一批結果。右下角的方框鉛筆按鈕可新增筆記，`More` 收納捷徑，列表底部只顯示同步警示。此變更尚未建置或執行測試。
- iOS／iPadOS 筆記導覽列省略可見標題，`More Actions` 提供釘選與 HTML／PDF 匯出。編輯與預覽使用相同留白及置中行寬，鍵盤格式列優先顯示常用格式並使用至少 44 × 44 pt 的按鈕，看板沿用暖色配色。此變更尚未建置或執行測試。
- 共用核心為筆記列表提供最多 80 字元的單行正文摘要，空白筆記與看板的摘要為空。此變更尚未建置或執行測試。
- macOS 左欄採暖色平面清單，以頂端選單切換及管理筆記本，依選用的排序顯示標題、日期與摘要。全文搜尋涵蓋整個 Vault，底部 `More` 收納看板、待辦、行事曆及垃圾桶。此變更尚未建置或執行測試。

### 第一版暫不做

- iOS 快速切換筆記
- 端對端加密
- Android／Linux

### 專案性質與交付

- 個人自用
- 在 Mac 上開發，使用手動觸發的 GitHub Actions 驗證建置
- 單一 GitHub 儲存庫 `echoapus/notepad`
- macOS 以 ad-hoc 簽章的 Apple Silicon CI 建置提供安裝。iOS／iPadOS 真機透過 Xcode 安裝，App 與 Widget 選擇同一個 Personal Team，Widget 需要團隊能配置共用 App Group（見 `ARCHITECTURE.md` 11.4）。
- Windows 由 CI 提供 NSIS 安裝程式（更名後為 `HamsterNut_0.1.0_x64-setup.exe`）。

### 進度（2026-12-15）

2026-12-14 的 CI `49248074666` 三個 job 全數通過，共 229 個測試。2026-12-15 的 HamsterNut 更名與圖示更新尚未經 CI 建置。

2026-12-15 的 iOS 即時新增筆記與筆記畫面重新命名也尚未建置或執行測試。

2026-12-17 的 iOS／iPadOS 筆記列表更新與全文搜尋尚未建置或執行測試。

2026-12-15 的 macOS／Windows `Quick Open…` 已加入，⌘O／Ctrl+O 可依標題快速找筆記並開在分頁；此變更尚未建置或執行測試。

2026-12-15 的 Windows 快捷鍵、App 內對話框、可收合側邊欄與 `Settings` 已加入；此變更尚未建置或執行測試。

2026-12-17 的 Windows 左欄改為釘選優先的平面清單，頂端選單切換及管理筆記本並調整排序，底部 `More` 收納捷徑、設定與同步操作。此變更尚未建置或執行測試。

2026-12-17 的 Windows 編輯區採置中欄寬，至少開啟兩個分頁才顯示分頁列。右上角選單收納筆記操作，選取文字時顯示浮動格式列，底部平時隱藏狀態提示。未開啟筆記時提供倉鼠插圖及新增筆記按鈕。此變更尚未建置或執行測試。

2026-12-15 的三平台筆記釘選已加入；此變更尚未建置或執行測試。

2026-12-15 的三平台筆記大綱 `Outline` 已加入；此變更尚未建置或執行測試。

- ✅ M1、M2：Rust 核心（儲存、Markdown 轉換、語法上色、格式工具列、主題、字數、索引、三方合併、同步引擎、WebDAV）與測試用 CLI；全工作區測試、Clippy 與格式檢查已通過。
- ✅ Mermaid 11.17.2 已加入預覽資源
- 🟡 M3 macOS App：Apple Silicon Release 已通過 CI 建置並提供下載。編輯器換行、捲動位置與拖曳修正待實機驗收。
- ✅ WebDAV 本機實測通過（中文路徑、圖片、合併、衝突、垃圾桶、錯誤處理）
- 🟡 C3：核心、FFI 與 macOS App 已接上 `CodeBoxRange` 新欄位；highlight 和 FFI 測試及 Mac ARM64 App 編譯已通過。
- 🟡 儲存缺陷修復：macOS 背景儲存、條件儲存及結束前保護已通過隔離測試。
- ⛔ M5（OneDrive、Dropbox、Google Drive）已取消。
- 🟡 M6 iOS／iPadOS App：CI 已編譯模擬器版 App 與 `NotepadTests`，測試尚未執行，待實機驗收。
- 🟡 M7 筆記本：Rust 核心完成並通過測試，macOS 與 iOS 已通過 CI 編譯，待實機驗收移轉、筆記本操作與跨裝置同步。
- 🟡 M8 macOS 左欄捷徑、待辦清單與每日筆記已通過 CI，待 Mac 實機驗收。
- 🟡 macOS、iOS、核心錯誤訊息與 CLI 的英文介面已通過 CI，待實機驗收。
- 🟡 M9 iOS／iPadOS Todo 畫面與互動 Widget 已通過 CI 編譯。模擬器測試目標已編譯，測試尚未執行，待實機驗收。
- 🟡 Windows 第一至三階段已實作，CI `49216599730` 與 `49248074666` 已建置 NSIS 安裝程式，尚未在 Windows 實機執行。
- 🟡 逐筆永久刪除、筆記互連、HTML／PDF 匯出、iOS 看板與行事曆，以及單檔純大小寫更名同步已通過 CI，待實機驗收。
- 🟡 iOS 行事曆新增每日筆記、到期待辦勾選與復原，以及三種可辨識的月曆標記；此變更尚未建置或執行測試。
- 詳見 `ARCHITECTURE.md` 第 9 章與 `WORKPLAN.md`

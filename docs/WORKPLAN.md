# 工作計畫

設計依據：`docs/ARCHITECTURE.md`；需求：`docs/RFP.md`。使用者已將後續開發、整合與文件更新交由 Codex 處理。

## 目前狀態（2026-12-13）

- 專案支援 Apple Silicon macOS 與 iOS／iPadOS；雲端服務整合 M5 已取消。
- 既有 CI、核心測試與 WebDAV 實測結果均為本批變更前的紀錄。
- M1、M2 的 Rust 核心與 WebDAV 已完成；WebDAV 已使用本機 WsgiDAV 驗證。
- 首批 GitHub Actions 執行（2026-12-12 至 2026-12-13）全數通過，首次在 CI 編譯兩個 App 的 Swift 程式碼。手動觸發與產物安裝見 `docs/ARCHITECTURE.md` 第 11 章。
- M3 macOS App 已有 Apple Silicon Release 產物。2026-12-13 修正編輯器換行、短筆記高度與捲動位置恢復，以及左欄與分頁的拖曳操作（`2f2389d`），待 Mac 實機驗收。
- M6 iOS／iPadOS App 與 `NotepadTests` 已為模擬器編譯。CI 不執行 iOS 測試，真機安裝與介面操作待驗收。
- M7 筆記本改為 App 內分類，舊資料夾在每台裝置各自移轉一次（ARCHITECTURE 5.3、5.4）。
  - Rust 核心（vault、index、sync、ffi、CLI）完成；全工作區 169 個測試、Clippy 與格式檢查通過。
  - macOS 與 iOS 已依 `docs/FFI.md` 新契約修改並通過 CI 編譯。
  - 已由 Codex 與 Gemini 交叉審查，找出的問題均已修正。
  - 待辦：安裝 CI 建置的 macOS App，透過 Xcode 安裝 iOS App 到真機，依兩份 README 實測。先用舊 Vault 的副本驗證移轉，再驗證跨裝置同步。
- M8 macOS 左欄捷徑（All Notes、Kanban、Todo、Calendar）、待辦清單與每日筆記已實作並交叉審查，尚未建置或測試。包含 `todo` crate、索引 schema v4 與 FFI 第 9 節。待驗證核心及索引移轉、CI 編譯與 Mac 操作。
- 英文介面改版已實作並交叉審查，尚未建置或測試。範圍包括 macOS、iOS、Rust 錯誤訊息、CLI 輸出與共用預覽資源。
- M9 iOS／iPadOS Todo 畫面及互動 Widget 已實作並交叉審查，尚未建置或測試。待驗證 App 與 Widget 的 App Group 簽署，以及 App 回到前景後在同步前套用待處理佇列。

## 歷史分工（M7）

- 設計與文件、Rust 核心、編譯與測試：Claude。
- macOS App：Codex（`/cc-suite:implement`）；iOS App：agy（`/cc-suite:agy`）。兩者在 Linux 開發機上不編譯，只依 `docs/FFI.md` 撰寫。
- 程式審查交給不同的模型：作者不審自己的程式碼（Codex 審核心與 iOS，Gemini 審 macOS）。

## 開發與驗證

- Rust 工作區：`cd core && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`。
- macOS：`apps/macos/scripts/build-core.sh` 產生 Apple Silicon 核心與 Swift 綁定，再用 XcodeGen 建置 App。
- macOS 編輯、同步與左欄捷徑的手動驗收見 `apps/macos/README.md`。iOS 筆記本、Todo 畫面與 Widget 驗收見 `apps/ios/README.md`。
- 使用者筆記和既有未提交變更必須保留；程式碼與文件以 UTF-8＋LF 儲存。

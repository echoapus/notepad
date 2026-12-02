# 工作計畫

設計依據：`docs/ARCHITECTURE.md`；需求：`docs/RFP.md`。使用者已將後續開發、整合與文件更新交由 Codex 處理。

## 目前狀態（2026-12-02）

- 專案目前專注於 Apple Silicon macOS；雲端服務整合 M5 已取消。
- M1、M2 的 Rust 核心與 WebDAV 已完成；全工作區測試、Clippy 與格式檢查已通過。WebDAV 已使用本機 WsgiDAV 驗證。
- M3 的 Apple Silicon Release 已編譯並啟動；可直接開啟 `apps/macos/Notepad.app`。完整介面操作仍待實機驗收。
- C3 的核心、FFI 與 macOS App 已接上 code box 內文及閉合圍欄位置。highlight 13 項、FFI 16 項測試和編輯器邊界隔離測試已通過。
- 背景儲存、外部變更保護及儲存失敗時取消結束已用隔離資料夾驗證；其他介面流程仍待驗收。
- 初始提交為 `b65f0b5`；目前修復、測試與文件更新尚未提交。建置產物不納入 Git。

## 開發與驗證

- Rust 工作區：`cd core && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`。
- macOS：`apps/macos/scripts/build-core.sh` 產生 Apple Silicon 核心與 Swift 綁定，再用 XcodeGen 建置 App。
- 保存衝突、編輯器按鍵、預覽、圖片、同步與垃圾桶的手動驗收項目見 `apps/macos/README.md`。
- 使用者筆記和既有未提交變更必須保留；程式碼與文件以 UTF-8＋LF 儲存。

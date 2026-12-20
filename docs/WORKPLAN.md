# 工作計畫

設計依據：`docs/ARCHITECTURE.md`；需求：`docs/RFP.md`。

## 開發與驗證

- 程式與文件由 Codex 和 agy 撰寫並互相審查，Claude 只負責指揮，不寫程式；分工細節見 `AGENTS.md`。依工作範圍選模型：一般功能、同步與存檔使用 `gpt-6.2-sol`；文件、文字與小修正使用 `gpt-6-luna`；思考強度為 medium。agy 對應使用 Gemini Neon（一般功能、同步與存檔）或 Gemini Hydrogen（文件、文字與小修正），思考強度為 Medium。
- 大功能先拆成小工作。程式變更由另一方交叉 code review；作者不審自己的程式碼，審查意見由原作者修正後再複查。
- 交給 agy 審查時，把 diff 與相關程式碼直接放進提示，並註明不要使用任何工具：唯讀模式下 agy 只要嘗試執行指令就會中止，沒有輸出。不要為此放寬 agy 的權限。
- Rust workspace 位於 `core/`。由 Claude 統一執行編譯與測試；AI 代理不執行 `cargo`、`rustc`、`clippy`、`rustfmt` 或其他建置／測試指令。除非使用者明確要求，不觸發 CI，也不在本機建置或測試。
- Claude 在低資源 Linux 開發機編譯時使用 `CARGO_BUILD_JOBS=1 nice cargo ... --offline`。該環境沒有網路；新依賴由 Claude 先加入並下載。API 以讀取程式碼及 `~/.cargo/registry/src/` 原始碼核對。Swift 需在 Mac 建置；此 Linux 環境不編譯 Swift，也不編譯 `uniffi_bindgen` 的 `bindgen` 功能。
- 記憶體不足時 Claude Code 可能停止背景程序；不要自行重啟，先回報使用者。
- Rust 檢查命令及手動觸發 CI 步驟見 `AGENTS.md`。各平台建置與手動驗收步驟見 [macOS](../apps/macos/README.md)、[iOS](../apps/ios/README.md)、[Windows](../apps/windows/README.md)。
- 保留使用者筆記與既有未提交變更。文件及程式碼使用 UTF-8＋LF；介面文字位置使用 UTF-16 code unit。

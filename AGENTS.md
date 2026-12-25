# Project Instructions

> HamsterNut

## Guidelines

macOS／iOS／Windows Markdown 筆記 App，Rust 核心＋SwiftUI（Apple）／Tauri 2 與 Leptos（Windows）。

- 設計依據：`docs/ARCHITECTURE.md`（唯一真相來源）；需求：`docs/RFP.md`
- 分工（2026-12-20 起）：程式與文件由 Codex 和 agy 撰寫，並互相審查：Codex 寫的由 agy 審，agy 寫的由 Codex 審。審查者只有唯讀權限；發現的問題由原作者修正，再由同一位審查者複查
- 有兩項以上可獨立的工作時，Codex 和 agy 同時進行，各自負責不重疊的檔案；兩邊都寫完後再同時互審
- Claude 只負責指揮：釐清需求、拆分與派工、判斷審查意見、維護本檔規則、新增依賴，以及在使用者要求時編譯、commit 與 push。Claude 不寫也不修改程式，小修正也派工
- 開發與驗證規則見 `docs/WORKPLAN.md`
- Rust workspace 在 `core/`：`cd core && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
- 目前仍在早期階段，不需要考慮版本間的相容性：不為舊版的資料格式、設定或 API 加相容或移轉程式碼
- Windows 版已恢復開發（2026-12-20 起）：共用核心或 `docs/FFI.md` 有變動時，一併更新 `apps/windows/`，並由 CI 的 Windows 工作編譯驗證
- 功能對齊（2026-12-21 起）：macOS 是功能基準，Windows 補齊到與 macOS 相同；iOS 以讀取和簡單閱讀、編輯為主，不加入複雜功能
- 文字一律 UTF-8＋LF；給介面的文字位置一律用 UTF-16 code unit
- 不使用需要 C 函式庫的依賴（例如 syntect 用 `default-fancy`；rusqlite 用 `bundled` 可接受）
- 介面（含錯誤訊息、預設名稱）一律英文；程式註解可用繁體中文；識別字用英文
- HTTP／TLS 用 `reqwest`＋`rustls`＋`ring`，不要引入 `aws-lc-rs`；macOS 與 Windows 使用 `keyring`（iOS 用 `keyring-core`＋`apple-native-keyring-store`）
- `resources/preview.html` 的內嵌腳本受 CSP 的 SHA-256 雜湊保護：修改腳本必須同步更新雜湊
- Rust ↔ 介面的 API 契約是 `docs/FFI.md`：Swift（`apps/macos/`、`apps/ios/`）只使用其中列出的名稱
- `core/ffi` 使用 UniFFI **0.33**；`uniffi-bindgen` 只在 `bindgen` 功能下編譯
- macOS：SwiftUI、macOS 14+、Swift 5.10；XcodeGen（`apps/macos/project.yml`）
- CI（`.github/workflows/build.yml`）只手動觸發：GitHub Actions → Build → Run workflow，或執行 `gh workflow run build.yml`；只建置未簽署 iOS IPA 時執行 `gh workflow run build.yml -f target=ios-ipa`
- 不要主動編譯或測試：不觸發 CI，本機也不執行 `cargo`／`xcodebuild`。程式改完只做交叉 code review（不同模型互審）；使用者明確要求時才編譯
- 所有編譯與測試都交給 GitHub Actions（2026-12-21 起）：本機不跑測試、clippy 或編譯，只在 commit 前執行 `cargo fmt`

### 低資源 Linux 開發機（1 CPU／1.6 GB）

目前開發機是這台低資源 Linux。App 在 GitHub Actions 手動建置，亦可在對應的平台本機建置。以下限制適用於這台。

- AI 代理（Codex、agy）**不執行** `cargo`、`rustc`、`clippy`、`rustfmt` 或任何編譯、測試指令；直接讀 `~/.cargo/registry/src/` 的原始碼確認 API。編譯與測試由 GitHub Actions 執行
- Claude 在本機只執行 `cargo fmt`（必要時下載依賴），使用 `CARGO_BUILD_JOBS=1 nice cargo ... --offline`
- 新依賴由 Claude 先加入並下載；沙盒內沒有網路
- 這台無法編譯 Swift：App 程式碼在 Mac 編譯
- 這台不要編譯 `uniffi_bindgen`（`--features bindgen`）：記憶體不足；Swift 綁定在 Mac 用建置腳本產生
- 記憶體不足時 Claude Code 會停掉背景程序（伺服器、編譯）；被停掉的程序不要自行重啟，先回報使用者
- 代理寫程式時：**每寫好一個檔案就先存檔**，不要等到最後才一次寫出（時限到時已寫好的檔案才會保留）
- 派工規則與經驗見 `docs/WORKPLAN.md`「開發與驗證」
- 派給 Codex 的模型：一般功能、同步和存檔用 `gpt-6.2-sol`；文件、文字、小修正用 `gpt-6-luna`；思考強度都用 `medium`
- 派給 agy 的模型：一般功能、同步和存檔（含審查）用 `Gemini Neon (Medium)`；文件、文字、小修正用 `Gemini Hydrogen (Medium)`。不要用 agy 內的 Claude 模型，維持不同模型互審
- 大功能先拆成較小的工作再派，避免一次用掉大半額度
- Codex 或 agy 其中一方額度用完或無法使用時，先回報使用者，由使用者決定等待或改派；Claude 不接手寫程式，也不略過互審

## Shared Memory

**Always write new instructions, rules, and memory to `AGENTS.md` only.**

Never modify `CLAUDE.md` directly — it only imports `AGENTS.md`.
This keeps Claude Code, Codex CLI, and Antigravity CLI (`agy`) on the same
context; Codex and `agy` both read `AGENTS.md` natively.

## Project Structure

- `apps/macos/Notepad/Shortcuts/` — macOS 左欄捷徑的 Calendar，以及與 iOS 共用的行事曆與日期邏輯
- `apps/ios/` — iOS 17+ App（XcodeGen），與 macOS 共用的檔案列在 `apps/ios/project.yml`（路徑為 `../macos/Notepad/…`）
- `apps/windows/` — 獨立 Cargo workspace，Tauri 2 後端、Leptos WASM 介面與共用 serde API
- `.claude/` — Claude Code skills
- `.agents/skills/` — symlink to `.claude/skills/` (Codex skill scan path)
- `.codex/prompts/` — Codex slash-command prompts
- `.codex/config.toml` — Codex config

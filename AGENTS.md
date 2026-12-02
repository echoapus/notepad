# Project Instructions

> notepad

## Guidelines

跨平台 Markdown 筆記 App（macOS／Windows），Rust 核心＋原生介面。

- 設計依據：`docs/ARCHITECTURE.md`（唯一真相來源）；需求：`docs/RFP.md`
- 分工與檔案所有權：`docs/WORKPLAN.md`。只修改分配給你的路徑；不要修改 `docs/`
- Rust workspace 在 `core/`：`cd core && cargo test && cargo clippy --all-targets -- -D warnings && cargo fmt --check`
- 文字一律 UTF-8＋LF；給介面的文字位置一律用 UTF-16 code unit
- 不使用需要 C 函式庫的依賴（例如 syntect 用 `default-fancy`；rusqlite 用 `bundled` 可接受）
- 使用者面向的訊息、註解可用繁體中文；識別字用英文
- HTTP／TLS 用 `reqwest`＋`rustls`＋`ring`，不要引入 `aws-lc-rs`；`keyring` 只在 macOS／Windows 引入
- `resources/preview.html` 的內嵌腳本受 CSP 的 SHA-256 雜湊保護：修改腳本必須同步更新雜湊
- Rust ↔ 介面的 API 契約是 `docs/FFI.md`：Swift（`apps/macos/`）與 C#（`apps/windows/`）只使用其中列出的名稱
- `core/ffi` 固定 UniFFI **0.32**（C# 綁定工具 `uniffi-bindgen-cs` v0.12.0+v0.32.0 最高支援 0.32）；`uniffi-bindgen` 只在 `bindgen` 功能下編譯
- macOS：SwiftUI、macOS 14+、Swift 5.10；XcodeGen（`apps/macos/project.yml`）
- Windows：WinUI 3、.NET 8、免安裝（unpackaged）、x64／arm64；`RichEditBox` 換行是 `\r`，與核心的 `\n` 一對一，UTF-16 位置不變

### 在目前的 Linux 開發機上（1 CPU／1.6 GB）

- AI 代理（Codex、agy）**不執行** `cargo`、`rustc`、`clippy`、`rustfmt` 或任何編譯、測試指令；直接讀 `~/.cargo/registry/src/` 的原始碼確認 API。編譯與測試由 Claude 統一執行
- Claude 編譯時使用 `CARGO_BUILD_JOBS=1 nice cargo ... --offline`
- 新依賴由 Claude 先加入並下載；沙盒內沒有網路
- 這台無法編譯 Swift／C#：App 程式碼由使用者在 Mac／Windows 編譯，錯誤回報後再修
- 這台不要編譯 `uniffi_bindgen`（`--features bindgen`）：記憶體不足；Swift／C# 綁定在 Mac／Windows 用建置腳本產生
- 記憶體不足時 Claude Code 會停掉背景程序（伺服器、編譯）；被停掉的程序不要自行重啟，先回報使用者
- 代理寫程式時：**每寫好一個檔案就先存檔**，不要等到最後才一次寫出（時限到時已寫好的檔案才會保留）
- 派工規則與經驗見 `docs/WORKPLAN.md` 第 3 節

## Shared Memory

**Always write new instructions, rules, and memory to `AGENTS.md` only.**

Never modify `CLAUDE.md` directly — it only imports `AGENTS.md`.
This keeps Claude Code, Codex CLI, and Antigravity CLI (`agy`) on the same
context; Codex and `agy` both read `AGENTS.md` natively.

## Project Structure

- `.claude/` — Claude Code skills, agents, rules, hooks, commands
- `.agents/skills/` — symlink to `.claude/skills/` (Codex skill scan path)
- `.codex/prompts/` — Codex slash-command prompts
- `.codex/hooks.json` / `.codex/config.toml` — Codex hooks/config (optional)
- `.mcp.json` — MCP server registrations (Claude Code + Codex)

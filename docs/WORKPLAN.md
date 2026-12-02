# 分工計畫（M1＋M2：Rust 核心）

設計依據：`docs/ARCHITECTURE.md`。整合與審查：Claude。

> **狀態：M1、M2 已完成（2026-12-02）。** 全 workspace 112 個測試、`clippy -D warnings`、`fmt --check` 通過。

## 1. 分工與檔案所有權

| 方向 | 負責 | 擁有的路徑 |
|---|---|---|
| A. 資料與同步 | Codex | `core/crates/{vault,index,merge,sync}/`、`core/cli/src/data.rs`、`core/cli/tests/data_*.rs` |
| B. 編輯與渲染 | agy | `core/crates/{markdown,highlight,codehl,format,theme,stats}/`、`core/cli/src/render.rs`、`core/cli/tests/render_*.rs`、`resources/` |
| 整合 | Claude | `core/Cargo.toml`、`core/cli/Cargo.toml`、`core/cli/src/main.rs`、依賴選擇、編譯與驗收、小修正 |

## 2. 任務與結果

### A. 資料與同步（Codex）

| 任務 | 內容 | 結果 |
|---|---|---|
| A1 | `vault`：ULID、front matter、UTF-8＋LF、資料夾名稱、圖片、垃圾桶、未使用圖片 | ✅ 8 個測試 |
| A2 | `index`（SQLite）、`merge`（三方合併、衝突標題） | ✅ 4＋6 個測試 |
| A3 | `sync`：`RemoteStorage`、`LocalDirRemote`、同步引擎、journal、排程 | ✅ 18 個測試 |
| A4 | `sync`：`WebDavRemote`（PROPFIND／GET／PUT／DELETE／MKCOL／MOVE） | ✅ 累計 23 個測試；第 1 次因 Codex 後端斷線失敗，重派成功 |
| A5 | CLI 資料指令＋6 種同步情境整合測試 | ✅ 6 個整合測試 |

### B. 編輯與渲染（agy）

| 任務 | 內容 | 結果 |
|---|---|---|
| B0 | `codehl`、`theme`（6 個主題）、`stats`（第一輪大任務的產出） | ✅ 6＋5＋5 個測試 |
| B1 | `highlight`：上色區段、code box 範圍、UTF-16 | ✅ 12 個測試 |
| B2 | `format`：工具列指令、格式狀態 | ✅ 13 個測試 |
| B3 | `markdown`：轉 HTML、Mermaid、code box、XSS 防護 | ✅ 10 個測試 |
| B4 | `resources/`：`preview.html`、`style.css`、Mermaid 佔位檔、README | ✅ 人工驗收（CSP 雜湊、class 與 CSS 變數對應）；第 1 次因模型名稱錯誤失敗，改用代號重派成功 |
| B5 | CLI 渲染指令＋整合測試 | ✅ 7 個整合測試 |

### 整合時 Claude 做的修改

- `keyring` 改為只在 macOS／Windows 引入（Linux 上不編譯 `zbus`），`Credentials` 在其他平台回傳 `CredentialError::Unsupported`
- WebDAV 的 TLS 改用 `rustls`＋`ring`（不用 `aws-lc-rs`），並預先加入依賴
- 預先加入 CLI 對所有 crate 的依賴，避免兩邊同時修改 `core/cli/Cargo.toml`
- 小修：移除 2 個未使用的 import、1 個未使用的依賴、修正 2 處 clippy 警告；修正 1 個假設錯誤的測試（行首 `~~~~` 是程式碼區塊開頭）

## 3. 經驗與規則（之後派工沿用）

1. **代理不編譯。** 開發機只有 1 CPU／1.6 GB：兩個代理加上 `cargo` 同時跑會互搶資源，大任務全部超時。改成「代理只寫程式碼（讀 `~/.cargo/registry` 原始碼確認 API），Claude 統一編譯」後，每個任務 5～13 分鐘完成
2. **任務要小。** 一個任務一個 crate（或一個功能），時限 25 分鐘
3. **依賴由 Claude 先加並下載。** Codex 沙盒沒有網路；依賴要先 `cargo add`／`cargo fetch`，並檢查依賴樹沒有重量級套件
4. **共用檔案由 Claude 負責。** 兩邊會同時用到的檔案（`Cargo.toml`、`main.rs`）先準備好，代理只改自己的檔案
5. **驗收順序。** 兩邊都結束後才編譯：`CARGO_BUILD_JOBS=1 nice cargo test --offline -p <crate>` → `clippy -D warnings` → `fmt --check`
6. **失敗只重派一次。** Codex 後端斷線、agy 模型名稱錯誤這類暫時性問題重派一次；再失敗就改由 Claude 做
7. **agy 用模型代號**（例如 `gemini-4-neon-high`），不要用顯示名稱
8. **要求代理「寫好一個檔就先存」**：agy 習慣最後才寫檔，時限一到就全部遺失；大任務（例如編輯器）要拆到 3～4 個小任務
9. **共用檔案衝突時改用「元件＋整合」兩段式**：先讓代理只寫新檔案（不動共用檔），再派一個整合任務接線（S3b→S3a-2、W4a→W4b）
10. **Codex 有用量額度**：用完時訊息會寫恢復時間，等它恢復再派，或改派 agy

## 4. 尚待處理

- [x] 下載 Mermaid 函式庫替換 `resources/mermaid.min.js`（11.17.2，2026-12-02）
- [x] WebDAV 實機測試（本機 WsgiDAV，2026-12-02）；之後再對 Nextcloud／NAS 測一次
- [ ] 提交 git commit
- [x] M3：建立 `core/ffi/`（UniFFI）與 macOS App（程式碼已寫完，待 Mac 編譯）

---

# M3 分工（macOS App）

API 規格：`docs/FFI.md`（Rust 與 Swift 兩邊都依此實作）。

| 方向 | 負責 | 擁有的路徑 |
|---|---|---|
| C. FFI | Codex | `core/ffi/`；必要時在 `core/crates/vault`、`core/crates/sync` **只新增**公開函式（例如 `move_note`、`rename_folder`） |
| S. SwiftUI | agy | `apps/macos/` |
| 整合 | Claude | 依賴、`core/Cargo.toml`、編譯 Rust、產生 Swift 綁定、驗收 |

Swift 程式碼在這台 Linux 上無法編譯：由使用者在 Mac 上執行 `apps/macos/scripts/build-core.sh` 與 XcodeGen／Xcode 編譯，錯誤回報給 Claude 修正。

| 任務 | 內容 | 狀態 |
|---|---|---|
| C1 | 錯誤型別、`NotepadCore` 的 Vault／垃圾桶／圖片／衝突 API、編輯器／預覽／主題函式（FFI.md 1、2、4、5 節） | ✅ 15 個測試（含 C2）、clippy、fmt |
| C2 | 同步 API、callback、WebDAV 密碼、檔案監看（FFI.md 3 節與 `start_watching`） | ✅ |
| S1 | XcodeGen `project.yml`、`build-core.sh`、App 進入點、`AppState`、首次選擇 Vault、樹狀列表、分頁 | ✅ 已寫（待 Mac 編譯） |
| S2 | 編輯器（`NSTextView` 包裝、上色、格式工具列與快捷鍵、code box 方框、貼上／拖入圖片） | ✅ 已寫，拆成 S2a／S2b／S2c-1／S2c-2（待 Mac 編譯） |
| S3 | 預覽（`WKWebView`＋`vault://`）、列印、狀態列、設定頁、垃圾桶、衝突提示、自動同步 | ✅ 已寫，拆成 S3a-1／S3a-2／S3b（待 Mac 編譯） |

---

# M4 分工（Windows App）

API 規格：`docs/FFI.md`（第 8 節為 C# 對應）。綁定工具 `uniffi-bindgen-cs` v0.12.0+v0.32.0，因此 `core/ffi` 改用 UniFFI 0.32。

| 方向 | 負責 | 擁有的路徑 |
|---|---|---|
| W. WinUI 3 | Codex（M3 的 Swift 由 agy 收尾） | `apps/windows/` |
| 整合 | Claude | `core/`、`docs/`、驗收 |

C# 程式碼在這台 Linux 上無法編譯：由使用者在 Windows 上執行 `apps/windows/scripts/build-core.ps1` 與 Visual Studio 編譯，錯誤回報給 Claude 修正。

| 任務 | 內容 | 狀態 |
|---|---|---|
| W1 | 方案與專案（WinUI 3、.NET 8、免安裝）、`build-core.ps1`、App 進入點、`AppState`、選擇 Vault、`TreeView` 樹狀列表、`TabView` 分頁、設定存檔 | ✅ 已寫（待 Windows 編譯） |
| W2 | 編輯器原型：`RichEditBox` 純文字、上色、格式工具列與快捷鍵、復原群組；量測大筆記效能 | ✅ 已寫（待 Windows 編譯；需實測上色耗時與復原行為） |
| W3 | code box 方框（疊加畫布）、code box 按鍵行為、清單延續、圖片貼上／拖入、行寬 | ✅ 已寫（code box 用疊加畫布；待 Windows 編譯） |
| W4 | 預覽（WebView2＋虛擬主機對應）、列印、狀態列、設定頁、垃圾桶、衝突提示、自動同步 | ✅ 已寫，拆成 W4a（agy）／W4b（Codex）（待 Windows 編譯） |

## M3／M4 狀態（2026-12-02）

- Rust：`core/ffi` 改用 UniFFI 0.32（C# 綁定需要）；全 workspace **137 個測試**、clippy、fmt 通過
- macOS：20 個 Swift 檔、約 8,700 行；靜態檢查（重複型別、FFI 名稱）通過；**待使用者在 Mac 編譯**
- Windows：26 個 C#／XAML 檔、約 7,640 行；靜態檢查（重複型別、FFI 名稱、XAML 格式）通過；**待使用者在 Windows 編譯**
- 經驗：agy 習慣最後才寫檔，任務要更小並要求「寫好一個檔就先存」；Codex 有一次用量額度用完（約 6 分鐘後恢復）
- FFI 待補：`CodeBoxRange` 增加本文起訖與閉合圍欄位置（W3 回饋）→ C3 部分完成，見下節

## 2026-12-02 晚：WebDAV 實測、C3、暫停

### WebDAV 本機實測（WsgiDAV 4.4.1，Basic auth，CLI `sync-webdav`）

| 情境 | 結果 |
|---|---|
| 中文＋空格資料夾、emoji 標題、圖片上傳／下載 | ✅ |
| 兩邊改不同段落（一邊 CRLF） | ✅ 自動合併，統一成 LF |
| 兩邊改同一段 | ✅ 產生「(衝突 2026-12-02)」副本 |
| 刪除 → 同步 → 救回 → 同步 | ✅ |
| 改標題（ULID 檔名不變） | ✅ |
| 無變更再同步 | ✅ 上傳 0／下載 0 |
| 密碼錯誤／未設密碼／伺服器連不上 | ✅ 明確錯誤、結束碼 1，不會卡住 |
| 同一個 Vault 換到另一個遠端 | ✅ 擋下（同步狀態屬於另一個遠端） |

觀察（非 bug）：CLI `new` 需要資料夾已存在，CLI 沒有建立資料夾指令（App 有）；連不上伺服器時的錯誤訊息是英文技術訊息（App 的同步控制器會轉為「離線」）。

### C3：`CodeBoxRange` 新增欄位（Codex）— ⏸ 部分完成，未編譯

- 已改：`core/crates/highlight/src/lib.rs`、`core/ffi/src/tests.rs`
- 未完成：`core/ffi` 的 `CodeBoxRange` record 尚未加入 `content_start`、`content_end`、`closing_fence_start`；兩個 App 尚未改用新欄位
- 中斷原因：Codex 後端逾時、服務暫時無法使用
- 繼續方式：接續 C3 → Claude 編譯驗證；或 `git diff` 檢視後還原這兩個檔案

### 綁定產生（在這台）— ✗ 放棄

- `cargo build -p notepad-ffi --features bindgen` 編譯 `uniffi_bindgen` 時記憶體不足（rustc 被 OOM killer 終止，之後 Claude Code 也因記憶體不足停掉背景編譯）
- 決定：Swift／C# 綁定改在 Mac／Windows 由 `build-core.sh`／`build-core.ps1` 產生

### 目前狀態

- 所有 Codex／agy 工作、編譯、本機 WebDAV 伺服器都已停止（使用者要求）
- 所有變更尚未 commit

### 恢復前建議

1. 加 swap（2～4 GB）或關閉不需要的 `codex`／`agy` 程序
2. 接續 C3，或還原 C3 的部分修改
3. 交叉審查：Codex 審 Swift、agy 審 C#（只讀不編譯）
4. 在 Mac／Windows 編譯 App，錯誤回報後修正

# 筆記 App 架構文件

> 來源：`RFP.md` 與設計討論｜更新日期：2026-12-01｜用途：個人自用
>
> 目錄：1 概述｜2 設計決定｜3 介面與編輯體驗｜4 分層架構｜5 資料結構｜6 關鍵流程｜7 平台差異｜8 風險與對策｜9 里程碑｜10 未來階段：iOS／iPadOS｜11 開發與發佈｜12 變更紀錄

---

## 1. 概述

一款跨平台 Markdown 筆記 App：

- **平台**：macOS、Windows（iOS／iPadOS 列入未來階段，見第 10 節）
- **核心**：Rust，所有邏輯只寫一次
- **介面**：各平台原生介面
  - 編輯模式：原始 Markdown 加語法上色，搭配類似 Word 的格式工具列
  - 預覽模式：按按鈕切換，顯示渲染後的結果
- **資料**：純 `.md` 檔，使用者擁有自己的檔案
- **同步**：WebDAV、OneDrive、Dropbox、Google Drive，支援自動三方合併
- **圖表**：Mermaid 流程圖

### 設計原則

1. **邏輯放核心，介面只負責顯示。** 語法上色的計算和格式工具的文字處理都在 Rust 裡做，介面只負責套用結果。
2. **檔案就是唯一的資料來源。** 索引可以刪掉重建。
3. **不浪費資源。** 只在預覽時才開 webview，切回編輯就關掉。
4. **可替換。** 同步的雲端服務透過介面（trait）抽換。

---

## 2. 設計決定

### 2.1 平台與技術

| 項目 | 決定 | 理由 |
|---|---|---|
| 平台範圍 | 第一階段只做 macOS 和 Windows；iOS／iPadOS 放到未來階段 | 先把桌面版做穩 |
| 技術架構 | Rust 核心＋原生介面（SwiftUI／WinUI 3） | 體驗好；邏輯共用 |
| Markdown 解析器 | `pulldown-cmark` | 可以取得每個語法元素在原文中的位置，上色要用到 |
| 程式語言上色 | `syntect`（使用純 Rust 的 regex 引擎），編輯和預覽共用 | 只寫一次；預覽不需要另外的 JS 上色函式庫 |
| Rust ↔ 介面綁定 | UniFFI **0.32**（proc-macro）；Swift 用 `uniffi-bindgen`，C# 用 `uniffi-bindgen-cs` v0.12.0+v0.32.0 | 兩個平台共用同一份 `core/ffi`；C# 工具最高支援 UniFFI 0.32 |
| HTTP／TLS | `reqwest`（blocking）＋`rustls`，加密實作用 `ring`（不用 `aws-lc-rs`） | `aws-lc-rs` 需編譯大量 C 程式碼，小機器編不動 |
| 鑰匙圈套件範圍 | `keyring` 只在 macOS／Windows 引入；其他平台回傳「不支援」 | 避免在 Linux 拉進 `zbus`（D-Bus）；Linux 不在支援範圍 |

### 2.2 編輯與介面

| 項目 | 決定 | 理由 |
|---|---|---|
| 編輯模式 | 原始 Markdown＋語法上色＋類似 Word 的格式工具列 | 好讀、好操作，不用記 Markdown 語法 |
| 預覽模式 | 按按鈕切換；Rust 把 Markdown 轉成 HTML，放進 webview 顯示 | 各平台共用同一份 HTML／CSS |
| 流程圖／Mermaid | 用 Mermaid（RFP 第 4、5 點合併），在預覽用的 webview 裡直接渲染 | 一個功能滿足兩點；不需要額外的渲染流程 |
| Code box | 程式碼區塊以方框顯示、依程式語言上色、語言標籤、複製按鈕 | 寫技術筆記時容易閱讀 |
| 主視窗 | 兩欄（樹狀列表＋編輯區）＋分頁；限制行寬置中；底部狀態列 | 見 3.4 |
| 外觀 | 淺色／深色／跟隨系統＋可選配色主題 | 見 3.5 |
| 設定頁 | 同步帳號、外觀、編輯器、Vault 四個分頁 | 見 3.6 |
| 列印／PDF | 從預覽模式列印（⌘/Ctrl＋P），用系統列印對話框存成 PDF | 幾乎不用額外工作 |
| 快速切換筆記 | 不做（用樹狀列表） | 不需要 |

### 2.3 資料與儲存

| 項目 | 決定 | 理由 |
|---|---|---|
| 儲存格式 | 純 `.md`＋本機 SQLite 索引 | 檔案可攜；索引可重建 |
| Vault | 一個筆記資料夾，第一次開啟時由使用者選擇位置，之後可在設定中更換 | 簡單；對應一組同步設定 |
| 筆記檔名 | ULID，例如 `01JE8Z3KXQ7M2T5V9B4N6R8WCD.md`；建立後永不改變 | Mac／Windows 都合法、不重複、含建立時間可排序；改標題不影響同步 |
| 標題與建立時間 | 存在檔案開頭的 front matter（`title`、`created`） | 檔案系統的建立時間在同步後不可靠 |
| 資料夾名稱 | 使用者自訂、可讀；自動替換 Windows 不允許的字元，並避免只差大小寫的重名 | 方便整理 |
| 換行與編碼 | 一律 UTF-8（不加 BOM）＋LF；讀到 CRLF 或 BOM 時自動轉換 | 避免三方合併把每一行都當成有修改 |
| 圖片存放 | `assets/<筆記ULID>/<圖片ULID>.<副檔名>` | 圖片歸屬清楚；刪除筆記時可一起處理 |
| 未使用的圖片 | 手動清理：設定中的「清理未使用的圖片」列出清單，確認後移到垃圾桶 | 不會在編輯途中誤刪 |
| 刪除與救回 | Vault 內建 `.trash/`，會同步；任何裝置都能救回；超過 30 天自動清空 | 防止誤刪經同步擴散 |

### 2.4 同步

| 項目 | 決定 | 理由 |
|---|---|---|
| 同步順序 | WebDAV → OneDrive → Dropbox → Google Drive | 從最容易做的開始 |
| 衝突處理 | 自動三方合併；同一段衝突時另存衝突副本 | 不遺失資料，也少手動處理 |
| 衝突提示 | 狀態列提示＋手動合併，不做左右比對畫面 | 最簡單；個人使用很少衝突 |
| 同步頻率 | 停止輸入 5 秒後；每 5 分鐘檢查遠端；另可手動 | 及時又不浪費流量 |
| 帳密存放 | 系統鑰匙圈（macOS 鑰匙圈／Windows 認證管理員），用 `keyring` 套件（僅 macOS／Windows 引入） | 安全；兩平台一套程式 |

### 2.5 開發與範圍

| 項目 | 決定 | 理由 |
|---|---|---|
| 程式碼結構 | 單一 git repo（見第 11 章） | 核心修改時兩個平台同步更新 |
| 安裝方式 | 不簽章，直接執行 | 個人自用，免費 |
| 第一版額外功能 | 圖片／附件、垃圾桶 | — |
| 暫不做 | 全文搜尋、端對端加密、筆記互連、快速切換筆記、匯出 HTML、Android／Linux | 第一版不需要 |

---

## 3. 介面與編輯體驗

### 3.1 語法上色

Markdown 符號保留在畫面上，只用顏色和字型樣式凸顯結構：

| 元素 | 樣式 |
|---|---|
| `# 標題` | 粗體、依層級放大字級；`#` 符號用淡色 |
| `**粗體**`、`*斜體*`、`~~刪除線~~` | 套用對應樣式；符號用淡色 |
| `` `行內程式碼` `` | 等寬字型、淡底色 |
| 程式碼區塊 | 以 code box 顯示，詳見 3.3 |
| ` ```mermaid ` 區塊 | 等寬字型、專屬底色 |
| `[連結](url)`、`![圖片](path)` | 文字用連結色；網址用淡色 |
| `- 清單`、`1. 編號`、`- [ ] 待辦` | 項目符號用強調色 |
| `> 引用` | 斜體、灰色 |
| front matter（檔案開頭的 `---` 區塊） | 整塊淡色、較小字級 |
| 表格 | 等寬字型；`\|` 用淡色 |

### 3.2 格式工具列

| 群組 | 按鈕 | 對選取文字做的事 | 快捷鍵 |
|---|---|---|---|
| 文字 | 粗體／斜體／刪除線／行內程式碼 | 加上或移除 `**`／`*`／`~~`／`` ` `` | ⌘/Ctrl＋B／I／⇧X／E |
| 段落 | 標題（H1–H3 下拉選單） | 在行首設定或切換 `#` | ⌘/Ctrl＋1／2／3 |
| 段落 | 項目清單／編號清單／待辦清單 | 在每行行首加上或移除 `- `／`1. `／`- [ ] ` | — |
| 段落 | 引用 | 在每行行首加上或移除 `> ` | — |
| 插入 | 連結 | 插入 `[選取文字](網址)`，游標停在網址 | ⌘/Ctrl＋K |
| 插入 | 圖片 | 選檔、貼上或拖入 → 複製到 `assets/<筆記ULID>/<圖片ULID>.png` → 插入 `![](assets/…)` | — |
| 插入 | 表格 | 插入 N×M 表格範本 | — |
| 插入 | Code box | 跳出程式語言選單（可搜尋，記住上次的選擇）→ 用 ` ```語言 ` 包住選取範圍 | ⌘/Ctrl＋⇧C |
| 插入 | Mermaid 流程圖 | 插入 ` ```mermaid ` 流程圖範本 | — |
| 檢視 | 編輯／預覽切換 | 切換模式 | ⌘/Ctrl＋⇧P |
| 檢視 | 列印／存成 PDF | 在預覽模式開啟系統列印對話框 | ⌘/Ctrl＋P |

- **切換式按鈕。** 已經是粗體的文字再按一次「粗體」就取消。工具列按鈕會依游標位置顯示目前狀態（例如游標在粗體裡，粗體按鈕就呈按下狀態）。

### 3.3 Code box

````
```rust
fn main() {
    println!("hello");
}
```
````

**編輯模式**

| 項目 | 行為 |
|---|---|
| 外觀 | 整個區塊（含上下兩行 ` ``` `）畫成一個圓角方框，有底色，寬度撐滿編輯器 |
| 上色 | 依 ` ``` ` 後面標示的語言上色（例如關鍵字、字串、註解）；沒標示語言就只用等寬字型 |
| 語言標籤 | 方框右上角顯示語言名稱；點一下可以換語言（只改開頭那行的 ` ```語言 `） |
| Tab 鍵 | 在 code box 裡按 Tab 插入縮排，不會跳出編輯器；⇧Tab 減少縮排 |
| Enter 鍵 | 換行時保留上一行的縮排 |
| 自動補齊 | 輸入 ` ``` ` 後按 Enter，自動補上結尾的 ` ``` `，並把游標放在中間 |

**預覽模式**

| 項目 | 行為 |
|---|---|
| 外觀 | 和編輯模式相同的圓角方框與上色主題 |
| 語言標籤 | 方框左上角 |
| 複製按鈕 | 方框右上角，一鍵複製整段程式碼 |
| 長行 | 水平捲動，不自動換行 |

- 編輯和預覽用同一個 `syntect` 上色結果，兩邊的顏色一致
- 支援 `syntect` 內建的常用語言（Rust、Python、JavaScript、Swift、C#、Shell、JSON、YAML、SQL……）
- ` ```mermaid ` 不是一般的 code box：編輯時用專屬底色，預覽時畫成流程圖

### 3.4 主視窗（macOS／Windows）

兩欄版面：左側是樹狀檔案列表，右側是編輯區，編輯區上方有分頁標籤。

```
┌──────────────┬──────────────────────────────────────────────┐
│ 筆記    🔍 ✎ │ [會議記錄 ×] [專案規劃 ×] [+]                 │
│              ├──────────────────────────────────────────────┤
│ ▾ 工作       │ [B][I][S][</>] [H▾] [•][1.][☑][❝] [🔗][🖼][▦][{ }][◇]  [預覽] │
│   ▐會議記錄  ├──────────────────────────────────────────────┤
│    專案規劃  │                                              │
│ ▸ 個人       │        # 會議記錄                             │
│   讀書筆記   │        今天討論了專案的時程，決定先做         │
│              │        Rust 核心……                            │
│              │                                              │
│              │        ┌────────────────────────── rust ┐    │
│              │        │ fn main() {}                   │    │
│              │        └────────────────────────────────┘    │
│              ├──────────────────────────────────────────────┤
│              │ 1,234 字 · 已儲存 2 分鐘前 · ⟳ 已同步          │
└──────────────┴──────────────────────────────────────────────┘
```

**左欄：樹狀檔案列表**
- 資料夾和筆記放在同一棵樹裡，資料夾可以展開／收合
- 筆記顯示 front matter 裡的**標題**，不顯示 ULID 檔名；同一資料夾內依標題或建立時間排序（可切換）
- 只顯示筆記和資料夾；`assets/`、`.trash/`、`.notepad/` 隱藏
- 左欄底部有「🗑 垃圾桶」：列出已刪除的筆記，可以救回或永久刪除
- 上方有過濾框（依標題篩選樹狀列表）和新增筆記按鈕
- 右鍵選單：新增筆記、新增資料夾、重新命名（筆記改的是 front matter 的標題，檔名不變）、刪除（移到垃圾桶）、在 Finder／檔案總管中顯示
- 可以拖拉來移動筆記或資料夾
- 可以收合整個左欄（⌘/Ctrl＋\），讓編輯區變寬

**分頁標籤**
- 從樹狀列表點筆記：如果已經開著就切過去，沒開就開新分頁
- ⌘/Ctrl＋W 關閉分頁，⌘/Ctrl＋⇧T 重開剛關掉的分頁
- 可以拖拉調整分頁順序；關閉 App 再開啟時，恢復上次開著的分頁
- 每個分頁記住自己的捲動位置，以及目前是編輯或預覽模式

**編輯區**
- 限制行寬，置中顯示（約 40 個中文字／80 個英文字寬），設定裡可以關閉
- Code box、表格、圖片可以比文字寬

**狀態列（編輯區底部）**
- 字數：中文以字計、英文以詞計；有選取文字時顯示選取範圍的字數
- 最後修改時間：例如「已儲存 · 2 分鐘前」
- 同步狀態：已同步／同步中／離線／⚠ N 個衝突；點一下立即同步，有衝突時點一下列出衝突副本（見 3.7）

### 3.5 外觀主題

- 淺色／深色預設跟隨系統，設定裡可以固定成其中一種
- 另外提供幾組可選的配色主題（例如 Solarized、Nord），每組都包含淺色和深色版本
- 一個主題同時決定三件事的配色，保持一致：
  1. 編輯模式的 Markdown 語法上色
  2. Code box 的程式語言上色（`syntect` 主題）
  3. 預覽模式的 CSS
- 主題定義放在 Rust 核心（`theme` 模組），各平台讀同一份設定

### 3.6 設定頁

| 分頁 | 項目 |
|---|---|
| 同步帳號 | 選擇雲端（WebDAV／OneDrive／Dropbox／Google Drive）、登入／登出、立即同步、上次同步時間 |
| 外觀 | 配色主題、淺色／深色／跟隨系統、編輯器字型、字級、行寬限制開關 |
| 編輯器 | Tab 寬度、自動儲存間隔、code box 預設程式語言 |
| Vault | 目前位置、更換位置、清理未使用的圖片、清空垃圾桶 |

- WebDAV：輸入伺服器網址、帳號、密碼；按「測試連線」確認
- OneDrive／Dropbox／Google Drive：按「登入」開啟瀏覽器授權，完成後自動回到 App
- 登出時一併刪除鑰匙圈裡的密碼或授權憑證

### 3.7 衝突提示

```
狀態列：  1,234 字 · 已儲存 2 分鐘前 · ⚠ 1 個衝突   ← 點一下
                                         ▼
                        ┌────────────────────────────────┐
                        │ 同步衝突                        │
                        │ 會議記錄 (衝突 2026-12-01)  [開啟] │
                        │   原筆記：會議記錄          [開啟] │
                        └────────────────────────────────┘
```

- 列出所有衝突副本與它對應的原筆記，可以各自開在分頁裡
- 自己把需要的內容複製到原筆記，再刪除衝突副本
- 刪除衝突副本後提示自動消失；衝突副本在樹狀列表中以 ⚠ 標示

---

## 4. 分層架構

```
┌─────────────────────────────────────────────────────────────────┐
│ ① 介面層                                                        │
│   macOS：SwiftUI                     Windows：WinUI 3             │
│   ・筆記列表、設定                    ・同左                       │
│   ・格式工具列                        ・同左                       │
│   ・編輯模式：可上色的文字編輯器      ・同左                       │
│   ・預覽模式：WKWebView               ・預覽模式：WebView2         │
├─────────────────────────────────────────────────────────────────┤
│ ② 綁定層                                                        │
│   core/ffi（UniFFI 0.32）→ Swift 綁定 ／ C# 綁定（uniffi-bindgen-cs）│
├─────────────────────────────────────────────────────────────────┤
│ ③ Rust 核心                                                      │
│   vault ─ markdown ─ highlight ─ codehl ─ format ─ theme ─ stats │
│   index ─ merge ─ sync                                          │
│   ＋ 預覽資源：preview.html / style.css / mermaid.min.js          │
├─────────────────────────────────────────────────────────────────┤
│ ④ 外部服務                                                       │
│   WebDAV │ OneDrive (Graph API) │ Dropbox API │ Google Drive API │
└─────────────────────────────────────────────────────────────────┘
```

### 4.1 Rust 核心模組

| 模組 | 負責 | 主要套件 | 測試 |
|---|---|---|---|
| `vault` | 讀寫筆記與 `assets/`；ULID 檔名；front matter（手寫解析 `title`、`created`）；UTF-8＋LF 正規化與原子寫入；資料夾名稱合法化；垃圾桶（移入、救回、30 天清空）；找出未使用的圖片；監看檔案變更 | `ulid`（`std`）、`time`、`notify`、`percent-encoding`、`pulldown-cmark` | 8 |
| `index` | SQLite：筆記清單、標題、建立時間、修改時間、雜湊值、同步狀態；可刪除重建 | `rusqlite`（`bundled`）、`time` | 4 |
| `merge` | 三方合併文字；衝突副本標題 `原標題 (衝突 YYYY-MM-DD)` | `diffy` | 6 |
| `sync` | `RemoteStorage` trait；`LocalDirRemote`、`WebDavRemote`；同步引擎（`.notepad/base/`、journal 讓中斷後可接續）；排程（5 秒延遲、5 分鐘週期）；`Credentials` 帳密存取 | `reqwest`、`rustls`（`ring`）、`quick-xml`、`httpdate`、`serde_json`、`keyring`（僅 macOS／Windows） | 23 |
| `markdown` | Markdown 轉 HTML（略過 front matter）；` ```mermaid ` → `<pre class="mermaid">`；code box（語言標籤＋複製按鈕，交給 `codehl` 上色）；相對路徑改成 `vault://`；原始 HTML 一律跳脫、`javascript:` 連結失效 | `pulldown-cmark` | 10 |
| `highlight` | 編輯模式上色區段與 code box 範圍，位置用 **UTF-16**；code box 內容交給 `codehl` | `pulldown-cmark`（`into_offset_iter`） | 12 |
| `codehl` | 依程式語言上色：上色區段（編輯）或 HTML（預覽）；語言清單 | `syntect`（`default-fancy`，純 Rust） | 6 |
| `format` | 格式工具列指令（切換式、最小替換範圍）；游標所在位置的格式狀態 | —（使用 `highlight` 的位置換算） | 13 |
| `theme` | 6 個 TOML 主題（default／solarized／nord × 淺／深）：Markdown 上色顏色、`syntect` 主題、預覽 CSS 變數 | `serde`、`toml` | 5 |
| `stats` | 字數統計（中文以字計、英文以詞計） | `unicode-segmentation` | 5 |
| `ffi` | 對外 API（`NotepadCore` 物件與獨立函式），規格見 `docs/FFI.md`；`bindgen` 功能才編譯 `uniffi-bindgen`（只在 Mac 產生 Swift 綁定時用） | `uniffi` 0.32 | 15 |

預覽資源（`resources/`）：`preview.html`（`/*THEME_VARS*/`、`<!--BODY-->` 兩個替換點；CSP 以 SHA-256 允許內嵌腳本，改腳本必須更新雜湊）、`style.css`（含 `@media print`）、`mermaid.min.js`（Mermaid 11.17.2，版本與雜湊見 `resources/README.md`）、`themes/*.toml`。由各平台共用，打包在 App 裡。

### 4.1.1 測試用 CLI（`core/cli`，執行檔 `notepad`）

| 類別 | 指令 |
|---|---|
| 資料 | `new <vault> <title> [folder]`、`list <vault>`、`rename <vault> <id> <title>`、`rm <vault> <id>`、`trash <vault> [list\|restore <id>\|empty\|purge]`、`unused-images <vault> [--trash]` |
| 同步 | `sync <vault> <remote-dir>`（本機資料夾當遠端）、`sync-webdav <vault> <url> <user>`（密碼從環境變數 `NOTEPAD_WEBDAV_PASSWORD` 讀取） |
| 渲染 | `render <file.md> [-o out.html] [--theme <name>] [--dark] [--resources <dir>]`（輸出可直接用瀏覽器開啟的單一 HTML）、`highlight <file.md>`、`stats <file.md> [start end]`、`format <file.md> <start> <end> <command> [arg]`、`themes` |

整合測試：`cli/tests/data_sync.rs`（6 種同步情境）、`cli/tests/render_cli.rs`（7 項）。CLI 單元測試 7 項。

### 4.2 模組相依關係

```
sync ──► merge ──► vault
  │                  ▲
  └────► index ──────┘
markdown ──► codehl、theme
highlight ──► codehl、theme
format ──► highlight（UTF-16 位置換算）
theme ··► codehl（僅測試）
stats：純文字處理，不相依其他模組
cli ──► 以上全部
```

介面層只透過綁定層呼叫核心公開的 API，不直接使用個別模組。

---

## 5. 資料結構

### 5.1 Vault 資料夾

```
MyNotes/                                   ← Vault（使用者自選位置；同步範圍）
├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD.md          ← 筆記（ULID 檔名）
├── 專案/                                  ← 使用者自訂的資料夾（可讀名稱）
│   └── 01JE9A0B1C2D3E4F5G6H7J8K9M.md
├── assets/                                ← 圖片／附件
│   ├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD/         ← 依筆記 ULID 分資料夾
│   │   └── 01JE8Z5P…….png                  ← 圖片也用 ULID 命名
│   └── 01JE9A0B1C2D3E4F5G6H7J8K9M/
├── .trash/                                ← 垃圾桶（會同步；30 天自動清空）
│   ├── 01JE7Y…….md                         ← 被刪除的筆記
│   └── assets/01JE7Y……/                     ← 連同它的圖片
└── .notepad/                              ← App 內部資料（不同步，可刪除重建）
    ├── index.sqlite                       ← 索引與同步狀態
    └── base/                              ← 上次同步的版本（三方合併用）
```

### 5.2 筆記檔案格式

```markdown
---
title: 會議記錄
created: 2026-12-01T21:30:00+08:00
---

# 會議記錄

今天討論了……
```

- 編碼：UTF-8（不加 BOM）；換行：LF
- `title`：樹狀列表、分頁顯示的名稱；改標題只改這裡，檔名不變
- `created`：建立時間，含時區
- front matter 在編輯模式中以淡色顯示；預覽模式不顯示
- 用其他 App 建立、沒有 front matter 的 `.md` 檔：標題用第一個 `#` 標題或檔名，建立時間用檔案時間；第一次在本 App 編輯時補上 front matter

### 5.3 刪除與垃圾桶

- 刪除筆記：把 `.md` 和 `assets/<筆記ULID>/` 一起移到 `.trash/`，並記錄原本所在的資料夾和刪除時間
- 救回：移回原本的位置；原資料夾已不存在時放回 Vault 根目錄
- 30 天自動清空：App 啟動時檢查
- 因為 `.trash/` 會同步，刪除在其他裝置上也只是「移到垃圾桶」，任何一台都能救回

### 5.4 清理未使用的圖片

- 設定中的「清理未使用的圖片」：掃描每則筆記的 `assets/<筆記ULID>/`，列出沒有被引用的圖片
- 使用者確認後移到 `.trash/`（仍可救回）

---

## 6. 關鍵流程

### 6.1 輸入與語法上色

```
使用者輸入
     ▼
（短暫延遲，例如 50ms，連續輸入時合併成一次）
     ▼
highlight 模組：全文 ──► 上色區段（UTF-16 位置）
     ▼
介面套用文字樣式（不改變文字內容）
     ▼
自動儲存 ──► vault 寫檔 ──► index 更新雜湊值，標記「待同步」
```

筆記很大時可以優化：只重新解析被修改的段落。先量測，需要再做。

### 6.2 格式工具列

```
按下 [粗體]（或 ⌘B）
     ▼
介面把「全文＋選取範圍＋指令 Bold」交給 format 模組
     ▼
format 回傳：替換範圍 (10, 15)、新文字 "**hello**"、新選取範圍 (12, 17)
     ▼
介面套用替換（透過編輯器的修改 API，才能「復原」）、設定選取範圍
     ▼
觸發 6.1 重新上色
```

- 套用替換時要走編輯器的正式修改 API，不能直接覆寫整份文字，否則 ⌘Z 復原會失效
- 游標移動時呼叫 format 取得目前的格式狀態，更新按鈕是否呈按下狀態

### 6.3 切換到預覽

```
按下 [預覽]
     ▼
markdown 模組：.md ──► HTML（Mermaid 區塊轉成 <pre class="mermaid">）
     ▼
介面建立 webview，載入 preview.html＋HTML 內容
     ▼
mermaid.min.js 在 webview 裡把流程圖畫出來
     ▼
按下 [編輯] ──► 關閉 webview，回到文字編輯器
```

- 只在預覽時才有 webview，切回編輯就關掉並釋放記憶體
- 列印：預覽模式按 ⌘/Ctrl＋P，呼叫 webview 的列印功能；`style.css` 有 `@media print` 樣式（隱藏複製按鈕、code box 長行自動換行）
- 圖片：webview 透過自訂協定（例如 `vault://assets/...`）讀取 `assets/` 裡的圖片
- 額外佔用的硬碟空間：只有 `mermaid.min.js`，約幾 MB；webview 是系統元件

### 6.4 同步

```
1. 取得遠端變更清單（ETag／cursor／delta API）
2. 比對本機 index，把每個檔案分類：
   ├─ 只有本機改了 ─► 上傳
   ├─ 只有遠端改了 ─► 下載
   ├─ 兩邊都改了
   │    ├─ 文字檔 ─► 用 base/ 做三方合併
   │    │             ├─ 成功 ─► 寫回並上傳
   │    │             └─ 同一段衝突 ─► 另存成新的 ULID 檔，標題為「原標題 (衝突 YYYY-MM-DD)」
   │    └─ 二進位檔 ─► 另存副本（新的 ULID 檔名）
   ├─ 移到垃圾桶 ─► 視為搬移到 .trash/，兩邊都可救回
   └─ 永久刪除（垃圾桶清空）─► 同步刪除
3. 更新 base/ 與 index
```

- 時機：App 開啟、切回前景、停止輸入 5 秒後、每 5 分鐘、手動點狀態列
- 同一時間只跑一個同步；同步中又有新修改時，結束後再跑一次
- 比對與合併前一律先轉成 UTF-8＋LF，避免換行差異造成假衝突
- 因為檔名永不改變，改標題在同步上只是一般的內容修改；刪除則是「移到 `.trash/`」，同步上就是檔案搬移

---

## 7. 平台差異

| 項目 | macOS | Windows |
|---|---|---|
| 介面 | SwiftUI | WinUI 3 |
| 編輯器 | `NSTextView`（包進 SwiftUI） | `RichEditBox`（純文字模式） |
| 套用上色 | `NSTextStorage` 屬性 | `ITextRange.CharacterFormat` |
| Code box 方框 | 自訂 TextKit 2 版面片段（`NSTextLayoutFragment`）繪製 | 在 `RichEditBox` 後方疊一層畫布，依區塊位置繪製方框 |
| 主版面 | 兩欄（`NavigationSplitView`）＋分頁 | 兩欄（`NavigationView`）＋分頁（`TabView`） |
| 工具列位置 | 編輯區上方 | 編輯區上方 |
| 狀態列 | 有 | 有 |
| 深色模式 | 跟隨系統外觀 | 跟隨 Windows 主題 |
| 預覽 webview | WKWebView | WebView2 |
| 讀取本機圖片 | `WKURLSchemeHandler` | `SetVirtualHostNameToFolderMapping` |
| 綁定 | UniFFI 0.32 → Swift（`build-core.sh`） | `uniffi-bindgen-cs` v0.12.0+v0.32.0 → C#（`build-core.ps1`） |
| 同步時機 | 隨時 | 隨時 |

> SwiftUI 內建的 `TextEditor` 不能做語法上色，所以 macOS 要把 `NSTextView` 包進 SwiftUI 使用。macOS 選 SwiftUI 而不是 AppKit，是為了未來做 iOS 時能共用大部分介面程式碼。Windows 的 `TextBox` 也不支援上色，所以改用 `RichEditBox`，只用來上色，不存 RTF 格式。

---

## 8. 風險與對策

| 風險 | 影響 | 對策 |
|---|---|---|
| 上色效能 | 大筆記每次輸入都重新解析，可能會卡 | 延遲合併輸入；必要時只重新解析修改的段落 |
| Windows `RichEditBox` | 大量套用樣式時可能較慢；復原（undo）的行為要確認 | 已實作：上色時暫停復原記錄、格式修改為單一復原步驟、記錄上色耗時（`Debug.WriteLine`）；**待 Windows 實測** |
| Windows code box 方框 | `RichEditBox` 只能設定文字底色，畫不出整塊圓角方框；疊加畫布時要跟著捲動和換行對齊 | 已實作疊加畫布；**待 Windows 實測**，不行就退而只用整行底色 |
| `syntect` 體積 | 內建語法和主題會讓 App 多幾 MB | 只打包常用語言 |
| UTF-8／UTF-16 位置換算 | 中文或 emoji 的上色位置可能錯位 | 核心統一輸出 UTF-16 位置，並用中文和 emoji 寫測試 |
| C# 綁定 | `uniffi-bindgen-cs` 是第三方專案，版本落後 UniFFI | 已決定：`core/ffi` 固定 UniFFI 0.32；升級 UniFFI 前先確認 C# 工具支援 |
| Google Drive 測試模式 | 授權約 7 天過期 | 排在最後；只申請 `drive.file` 權限 |
| 三方合併誤判 | 可能合併出錯誤的內容 | 合併前保留原始檔；以測試涵蓋各種情境 |
| WebDAV 實機測試 | 已用本機 WsgiDAV 4.4.1（Basic auth）實測；尚未對 Nextcloud／NAS 測試 | 2026-12-02 本機實測全數通過（見 9 章 M2）；之後對實際 NAS 再測一次 |
| Swift／C# 未編譯 | M3、M4 程式碼在 Linux 上寫成，未經編譯器檢查 | 使用者在 Mac／Windows 編譯，錯誤回報後分派修正；已做靜態檢查（重複型別、FFI 名稱、XAML 格式） |
| code box 邊界 | `CodeBoxRange` 沒有本文起訖與閉合圍欄位置，編輯器自行推算 | C3 進行中（部分完成、未編譯，見 `docs/WORKPLAN.md`） |
| 開發機資源不足 | 1 CPU／1.6 GB、無 swap：AI 代理加上編譯會互搶資源而超時；記憶體不足時 rustc 會被 OOM killer 終止，Claude Code 也會停掉背景程序（本機 WebDAV 伺服器、`uniffi_bindgen` 編譯） | 代理只寫程式碼不編譯；整合時 `CARGO_BUILD_JOBS=1`；避免重量級依賴（`aws-lc-rs`、`zbus`）；Swift／C# 綁定改在 Mac／Windows 用建置腳本產生；**建議加 2～4 GB swap** |

---

## 9. 里程碑

| 里程碑 | 內容 | 驗收方式 |
|---|---|---|
| **M1** ✅ | 建立 git repo；Rust 核心：vault（ULID、front matter、UTF-8＋LF、垃圾桶）、markdown（轉 HTML）、highlight、codehl、format、theme、stats、index，加上預覽資源與測試用 CLI | 單元測試（含中文和 emoji 位置）；命令列工具輸出 HTML，用瀏覽器確認 Mermaid 和 code box 上色都正常 — **2026-12-02 完成** |
| **M2** ✅ | WebDAV 同步＋三方合併＋鑰匙圈帳密＋同步排程 | 用命令列在兩個資料夾之間同步，涵蓋衝突情境 — **2026-12-02 完成**（全 workspace 112 個測試、clippy、fmt 通過）；WebDAV 已用本機 WsgiDAV 實測（中文路徑、圖片、合併、衝突、垃圾桶、改名、錯誤處理）|
| **M3** 🟡 | `core/ffi`＋macOS 介面（語法上色、code box、格式工具列、編輯／預覽切換、分頁、圖片、垃圾桶、設定頁、衝突提示、列印） | 在 Mac 上實際使用 — **程式碼已寫完（2026-12-02）**；`ffi` 15 個測試通過（全 workspace 137 個）；Swift 待 Mac 編譯 |
| **M4** 🟡 | Windows 介面（功能同 M3） | 在 Windows 上實際使用 — **程式碼已寫完（2026-12-02）**；C# 待 Windows 編譯 |
| **M5** | OneDrive → Dropbox → Google Drive | Mac 和 Windows 透過各雲端互相同步 |

---

## 10. 未來階段：iOS／iPadOS

第一階段（M1～M5）只做 macOS 和 Windows。iOS／iPadOS 放到之後，以下是已經討論過的設計，留待屆時使用。

### 10.1 第一階段要先預留的事

| 項目 | 做法 |
|---|---|
| Rust 核心 | 不使用 iOS 不支援的功能（例如背景執行緒常駐、任意存取檔案系統）；CI 加上 iOS 目標（`aarch64-apple-ios`）的編譯檢查 |
| macOS 介面 | 用 SwiftUI，讓 iOS 能共用大部分程式碼；編輯器包裝層把 `NSTextView` 的部分隔離開，之後換成 `UITextView` |
| 同步引擎 | 設計成可以中斷、下次繼續，因為 iOS 會限制背景執行 |

### 10.2 iPhone 介面（已討論的設計）

以編輯為主：打開 App 就回到上次的筆記，從左邊緣滑出樹狀列表來切換。

```
  編輯畫面                      從左邊緣滑出的列表
┌───────────────────┐        ┌─────────────┬─────┐
│ ☰  會議記錄    👁 ⋯│        │ 筆記   🔍 ✎ │     │
├───────────────────┤        ├─────────────┤     │
│ # 會議記錄         │        │ ▾ 工作      │ 編  │
│ 今天討論了專案的   │        │   會議記錄  │ 輯  │
│ 時程……             │        │   專案規劃  │ 畫  │
│                    │        │ ▸ 個人      │ 面  │
│                    │        │             │ (暗)│
├───────────────────┤        │             │     │
│[B][I][H][•][☑][</>]→│        │ ⟳ 已同步    │     │
│ ⌨ 鍵盤             │        └─────────────┴─────┘
└───────────────────┘
```

- 上方列：☰ 開啟列表、筆記標題、👁 切換預覽、⋯ 更多（字數、同步狀態、分享）
- 沒有分頁；在列表點選筆記就換掉目前的筆記
- 不顯示狀態列；字數和同步狀態放在「⋯」選單裡
- iPad 使用 3.4 的桌面版兩欄版面＋分頁
- 格式工具列放在鍵盤上方（`inputAccessoryView`），可以左右滑動；較少用的按鈕收進「更多」選單

### 10.3 iOS 平台差異

| 項目 | iOS／iPadOS |
|---|---|
| 編輯器 | `UITextView`（包進 SwiftUI） |
| 套用上色 | `NSTextStorage` 屬性 |
| Code box 方框 | 與 macOS 相同（TextKit 2） |
| 預覽 webview | WKWebView＋`WKURLSchemeHandler` |
| 綁定 | UniFFI（與 macOS 共用） |
| 同步時機 | 只在前景時；不依賴背景同步 |

### 10.4 里程碑

| 里程碑 | 內容 | 驗收方式 |
|---|---|---|
| **M6** | iOS／iPadOS 介面 | 在 iPhone 和 iPad 上實際使用，並與 Mac、Windows 互相同步 |

---

## 11. 開發與發佈

### 11.1 開發環境

| 電腦 | 用途 | 工具 |
|---|---|---|
| Mac | Rust 核心、macOS App | rustup、Xcode、XcodeGen（`brew install xcodegen`）；`apps/macos/scripts/build-core.sh` |
| Windows | Rust 核心、Windows App | rustup（MSVC）、Visual Studio 2022（WinUI／Windows App SDK）、.NET 8 SDK、`uniffi-bindgen-cs`；`apps/windows/scripts/build-core.ps1` |
| Linux 伺服器（目前） | Rust 核心與 `ffi`、Swift／C# 原始碼撰寫、AI 代理分工（無法編譯 Swift／C#） | Rust 1.100、gcc、cc-suite（Codex、agy）；1 CPU／1.6 GB |

Rust 核心三台都能開發和測試；各平台的 App 在各自的電腦上編譯。

常用指令（在 `core/`）：

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo run -p notepad-cli -- render note.md --dark
```

小機器上加 `CARGO_BUILD_JOBS=1`，離線環境加 `--offline`。

### 11.2 程式碼結構（單一 git repo）

```
notepad/
├── core/                    ← Rust workspace
│   ├── crates/
│   │   ├── vault/
│   │   ├── markdown/
│   │   ├── highlight/
│   │   ├── codehl/
│   │   ├── format/
│   │   ├── theme/
│   │   ├── stats/
│   │   ├── index/
│   │   ├── merge/
│   │   └── sync/
│   ├── ffi/                 ← 對外 API（UniFFI 0.32）；uniffi.toml（C# 設定）；bin uniffi-bindgen（需 bindgen 功能）
│   └── cli/                 ← 測試用命令列工具（M1、M2）
│       ├── src/main.rs      ← 分派：先 data，再 render
│       ├── src/data.rs      ← 資料與同步指令
│       ├── src/render.rs    ← 渲染指令
│       └── tests/           ← data_sync.rs、render_cli.rs
├── apps/
│   ├── macos/               ← SwiftUI App
│   │   ├── project.yml      ← XcodeGen 專案設定
│   │   ├── scripts/build-core.sh  ← 編 Rust、產生 Swift 綁定、打包 XCFramework
│   │   └── Notepad/         ← AppState、Sidebar、Tabs、Editor/、Preview/、Sync/、設定、垃圾桶、狀態列、衝突
│   └── windows/             ← WinUI 3 App
│       ├── Notepad.sln
│       ├── scripts/build-core.ps1 ← 編 Rust（x64／arm64）、產生 C# 綁定
│       └── Notepad/         ← MainWindow、Controls/、Views/、ViewModels/、Services/
├── resources/               ← preview.html、style.css、mermaid.min.js（Mermaid 11.17.2）、README.md、themes/*.toml
├── docs/                    ← RFP.md、ARCHITECTURE.md、FFI.md、WORKPLAN.md
├── AGENTS.md                ← 給 Claude／Codex／agy 的共用規則（CLAUDE.md 引用它）
└── .cc-suite.md             ← cc-suite 設定
```

### 11.3 安裝方式（不簽章）

| 平台 | 產出 | 安裝 |
|---|---|---|
| macOS | `.app` | 拖到「應用程式」；第一次開啟時右鍵 →「打開」，或在「系統設定 → 隱私權與安全性」允許 |
| Windows | 免安裝資料夾（`.exe`＋相依檔） | 解壓縮後執行；SmartScreen 警告時按「其他資訊 → 仍要執行」 |

- 之後若要正式發佈，再申請 Apple 開發者帳號與 Windows 程式碼簽章憑證

---

## 12. 變更紀錄

| 日期 | 變更 |
|---|---|
| 2026-12-01 | 初版：Rust 核心＋原生介面、純 `.md`＋SQLite 索引、三方合併、WebDAV 優先 |
| 2026-12-01 | Mermaid 改為隱藏 webview 渲染＋快取（後由下一項取代） |
| 2026-12-01 | 取消左右分割與邊打邊渲染，改為「編輯 ↔ 預覽」按鈕切換；預覽用 webview，Mermaid 直接在預覽中渲染 |
| 2026-12-01 | 編輯模式加入語法上色與類似 Word 的格式工具列（新增 `highlight`、`format` 模組） |
| 2026-12-01 | 加入 code box：依程式語言上色、語言標籤、複製按鈕（新增 `codehl` 模組） |
| 2026-12-01 | 確定 UI：兩欄＋分頁、限制行寬、狀態列、淺深色＋配色主題（新增 `theme`、`stats` 模組） |
| 2026-12-01 | iOS／iPadOS 移到未來階段（第 10 章），第一階段只做 macOS 和 Windows |
| 2026-12-01 | 定案 Vault（單一、自選位置）、ULID 檔名＋front matter、UTF-8＋LF、圖片依筆記分資料夾、手動清理未用圖片、會同步的垃圾桶 |
| 2026-12-01 | 定案帳密存放（系統鑰匙圈）、同步頻率（5 秒＋5 分鐘）、設定頁四個分頁、衝突提示＋手動合併；不做快速切換筆記 |
| 2026-12-01 | 定案開發環境（Mac＋Windows）、單一 git repo 結構、不簽章安裝、從預覽列印／存 PDF；第 11 章改為「開發與發佈」 |
| 2026-12-01 | 全文一致性整理：設計決定分成五類、補齊分層圖的模組、同步流程改為垃圾桶搬移、里程碑內容補齊 |
| 2026-12-02 | M1、M2 完成：10 個 crate＋CLI＋預覽資源，112 個測試通過；新增決定：TLS 用 `ring`、`keyring` 僅 macOS／Windows；4.1 改為實際套件與測試數，新增 CLI 指令表；風險新增 WebDAV 未實測、Mermaid 未打包、開發機資源不足 |
| 2026-12-02 | 加入 Mermaid 11.17.2（已核對 jsDelivr 雜湊），取代佔位檔 |
| 2026-12-02 | M3、M4 程式碼完成（待各平台編譯）；`core/ffi` 改用 UniFFI 0.32 並支援 C#；4.1 新增 `ffi`；風險、里程碑、開發環境、程式碼結構同步更新 |
| 2026-12-02 | WebDAV 本機實測通過；C3（`CodeBoxRange` 欄位）部分完成；記錄開發機記憶體限制，綁定改在 Mac／Windows 產生；所有工作暫停 |

# 筆記 App 架構文件

> 來源：`RFP.md` 與設計討論｜更新日期：2026-12-15｜用途：個人自用
>
> 目錄：1 概述｜2 設計決定｜3 介面與編輯體驗｜4 分層架構｜5 資料結構｜6 關鍵流程｜7 macOS 介面｜8 風險與對策｜9 里程碑｜10 iOS／iPadOS｜11 開發與發佈｜12 變更紀錄｜13 Windows

---

## 1. 概述

HamsterNut 是一款跨 macOS、iOS／iPadOS 與 Windows 的 Markdown 筆記 App。

- **平台**：macOS、iOS／iPadOS（見第 10 節）、Windows（見第 13 節）
- **核心**：Rust，所有邏輯只寫一次
- **介面**：Apple 平台使用 SwiftUI，Windows 使用 Tauri 2 與 Leptos
  - 編輯模式：原始 Markdown 加語法上色，搭配格式指令與快捷鍵
  - 預覽模式：按按鈕切換，顯示渲染後的結果
- **資料**：純 `.md` 檔，使用者擁有自己的檔案
- **同步**：WebDAV，支援自動三方合併；OneDrive、Dropbox、Google Drive 的 M5 已取消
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
| 平台範圍 | macOS 14+、iOS／iPadOS 17+、Windows 10／11 | 以各平台介面提供共用核心功能 |
| 技術架構 | Rust 核心＋SwiftUI（Apple）／Tauri 2 與 Leptos（Windows） | 體驗好；邏輯與介面分離 |
| Markdown 解析器 | `pulldown-cmark` | 可以取得每個語法元素在原文中的位置，上色要用到 |
| 程式語言上色 | `syntect`（使用純 Rust 的 regex 引擎），編輯和預覽共用 | 只寫一次；預覽不需要另外的 JS 上色函式庫 |
| Rust ↔ 介面綁定 | UniFFI **0.33**（proc-macro），Swift 使用 `uniffi-bindgen`，Windows 後端直接連結 `notepad-ffi` | 使用 `core/ffi` 提供介面契約 |
| HTTP／TLS | `reqwest`（blocking）＋`rustls`，加密實作用 `ring`（不用 `aws-lc-rs`） | `aws-lc-rs` 需編譯大量 C 程式碼，小機器編不動 |
| 鑰匙圈套件範圍 | macOS 與 Windows 使用 `keyring`（Windows 預設啟用 `windows-native-keyring-store`）；iOS 使用 `keyring-core` 與 `apple-native-keyring-store` 的受保護儲存區；Linux 等其他平台回傳「不支援」 | 各支援平台使用系統帳密儲存區 |

### 2.2 編輯與介面

| 項目 | 決定 | 理由 |
|---|---|---|
| 編輯模式 | 原始 Markdown＋語法上色＋格式指令與快捷鍵 | 好讀、好操作，不用記 Markdown 語法 |
| 介面語言 | macOS、iOS、Windows、共用預覽、Rust 錯誤訊息與 CLI 輸出使用英文。App 顯示名稱為 `HamsterNut`；舊版空白資料夾移轉沿用「未命名」（5.4） | 各平台的 App 標籤、選單、預設名稱與日期顯示一致 |
| 看板 | 一般 Markdown 筆記以 front matter 的 `kanban: true` 標記。欄是 `##` 標題，卡片是欄內的頂層待辦項目。新看板的初始欄名可自訂，預設為 `To Do`、`In Progress`、`Done` | 沿用筆記的編輯、儲存與同步流程 |
| 待辦與行事曆 | 待辦筆記以 front matter 的 `todo: true` 標記，每日筆記以 `daily: YYYY-MM-DD` 標記。三平台行事曆顯示筆記活動、到期待辦及每日筆記 | 沿用筆記的編輯、儲存、同步與三方合併。各平台介面見 3.8、10.2、10.4 與第 13 章 |
| 預覽模式 | 按按鈕切換；Rust 把 Markdown 轉成 HTML，放進 webview 顯示 | App 與 CLI 共用 HTML／CSS |
| 流程圖／Mermaid | 用 Mermaid（RFP 第 4、5 點合併），在預覽用的 webview 裡直接渲染 | 一個功能滿足兩點；不需要額外的渲染流程 |
| Code box | 程式碼區塊以方框顯示、依程式語言上色、語言標籤、複製按鈕 | 寫技術筆記時容易閱讀 |
| 主視窗 | 兩欄（筆記本列表＋編輯區）＋分頁；限制行寬置中；macOS 底部僅顯示同步警示 | 見 3.4 |
| 外觀 | 淺色／深色／跟隨系統＋可選配色主題 | 見 3.5 |
| 設定頁 | `Sync`、`Appearance`、`Editor`、`Notes Folder` 四個分頁 | 見 3.6 |
| HTML／PDF 匯出 | 三個平台均可匯出 HTML。macOS 與 Windows 使用列印對話框存成 PDF，iOS 使用分享面板 | 見 6.3、6.3.2 |
| 快速切換筆記 | macOS／Windows 提供 `Quick Open…`（⌘O／Ctrl+O）；依標題比對排序並開在分頁 | 鍵盤可快速找到筆記 |

### 2.3 資料與儲存

| 項目 | 決定 | 理由 |
|---|---|---|
| 儲存格式 | 純 `.md`＋本機 SQLite 索引 | 檔案可攜；索引可重建 |
| Vault | 一個筆記資料夾，第一次開啟時由使用者選擇位置，之後可在設定中更換 | 簡單；對應一組同步設定 |
| 筆記檔名 | ULID，例如 `01JE8Z3KXQ7M2T5V9B4N6R8WCD.md`；建立後永不改變 | 不重複、含建立時間可排序；改標題不影響同步 |
| 標題與建立時間 | 存在檔案開頭的 front matter（`title`、`created`） | 檔案系統的建立時間在同步後不可靠 |
| 筆記本 | App 內的分類，不對應實體資料夾：新筆記建在 Vault 根目錄，舊筆記可留在原資料夾，位置不影響分組；front matter 的 `notebook` 記筆記本 ULID；每個筆記本是 `.notebooks/<ULID>.md` 一個小檔（見 5.3） | 改名只改一個檔案；搬移只改一篇筆記的一行；同步衝突最少（參考 Joplin） |
| 標籤 | 暫不做；之後在 front matter 加 `tags`，不需移轉 | 先解決筆記本 |
| 換行與編碼 | 一律 UTF-8（不加 BOM）＋LF；讀到 CRLF 或 BOM 時自動轉換 | 避免三方合併把每一行都當成有修改 |
| 圖片存放 | `assets/<筆記ULID>/<圖片ULID>.<副檔名>` | 圖片歸屬清楚；刪除筆記時可一起處理 |
| 未使用的圖片 | 設定中的 `Clean Up Unused Images…` 列出清單，確認後移到垃圾桶 | 不會在編輯途中誤刪 |
| 刪除與救回 | Vault 內建 `.trash/` 並參與同步。macOS 與 Windows 可救回或逐筆永久刪除，超過 30 天的項目啟動時自動清理 | 防止誤刪經同步擴散 |

### 2.4 同步

| 項目 | 決定 | 理由 |
|---|---|---|
| 同步方式 | WebDAV；macOS 與 Windows 另支援 `Local Folder` | M5 雲端服務整合已取消 |
| 衝突處理 | 自動三方合併，同一段衝突時另存衝突副本。缺少共同基準時，內容相同則記為已同步，內容不同則另存衝突副本 | 保留兩端的不同內容，避免切換遠端後為相同檔案建立副本 |
| 衝突提示 | 狀態列提示＋手動合併，不做左右比對畫面 | 最簡單；個人使用很少衝突 |
| 同步頻率 | 停止輸入 5 秒後；定期檢查遠端（預設 5 分鐘，可在設定改為 1–60 分鐘）；另可手動 | 及時又不浪費流量 |
| 同步中的文字編輯 | 三平台文字編輯器可繼續輸入、格式化與復原；同步期間延後自動儲存，結束後以編輯器已儲存版本、草稿、磁碟版本三方合併，乾淨合併再條件式寫入，衝突保留草稿。輸入法組字結束後才套用磁碟內容；iOS 背景或離開畫面時在 Application Support 暫存延後儲存的草稿，啟動時復原。看板、待辦等 Vault 修改仍受同步鎖保護 | 避免輸入中斷與覆蓋已同步內容 |
| 大量刪除告警 | 刪除的檔案數與其占已同步檔案的比例都達到門檻時先暫停，分別顯示本機與遠端缺少的檔案數，讓使用者選擇還原、繼續刪除或暫停本次同步。兩項門檻皆可設定，預設為 1 個檔案與 30%。已同步檔案數排除 `.trash/`，移動不計入刪除。確認綁定缺少檔案的路徑與所在端，範圍變動且仍達兩項門檻時重新詢問；選擇還原時只要範圍變動就重新詢問 | 防止遠端或本機被清空時把刪除擴散到另一端，也避免舊確認套用到新的刪除範圍 |
| 帳密存放 | macOS 與 iOS 使用系統鑰匙圈（`service = "notepad"`、`account = "webdav:<username>@<url>"`）；Windows 使用 Windows Credential Manager（同一邏輯 account 經小寫 `%xx` 編碼以保留大小寫區別，編碼後超過 513 位元組上限時回傳明確錯誤）；Linux 維持不支援（`has_webdav_password` 回傳 `false`，其餘回傳 `Unsupported`） | 安全儲存帳密 |

### 2.5 開發與範圍

| 項目 | 決定 | 理由 |
|---|---|---|
| 程式碼結構 | 單一 git repo（見第 11 章） | 核心與介面維持一致 |
| 安裝方式 | macOS 下載 ad-hoc 簽章的 CI 建置，iOS／iPadOS 由 Xcode 簽署 App 與 Widget 並共用 App Group，Windows 下載 CI 的 NSIS 安裝程式（見 11.4） | 個人自用 |
| 第一版額外功能 | 圖片／附件、垃圾桶、筆記互連、HTML 匯出 | — |
| 暫不做 | 端對端加密、iOS 快速切換筆記、Android／Linux | 第一版不需要 |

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
| front matter（檔案開頭的 `---` 區塊） | 三平台預設隱藏已閉合的區塊，顯示時採語法上色 |
| 表格 | 等寬字型；`\|` 用淡色 |

### 3.2 格式指令

| 群組 | 指令 | 對選取文字做的事 | 快捷鍵 |
|---|---|---|---|
| 文字 | 粗體／斜體／刪除線／行內程式碼 | 加上或移除 `**`／`*`／`~~`／`` ` `` | ⌘B／⌘I／⌘⇧X／⇧⌘I |
| 段落 | 標題（H1–H3） | 在行首設定或切換 `#` | ⌘＋1／2／3 |
| 段落 | 項目清單／編號清單／待辦清單 | 在每行行首加上或移除 `- `／`1. `／`- [ ] ` | — |
| 段落 | 引用 | 在每行行首加上或移除 `> ` | — |
| 插入 | 連結 | 插入 `[選取文字](網址)`，游標停在網址 | ⌘＋K |
| 插入 | 圖片 | 選檔、貼上或拖入 → 複製到 `assets/<筆記ULID>/<圖片ULID>.png` → 插入 `![](assets/…)` | — |
| 插入 | 表格 | 插入 N×M 表格範本 | — |
| 插入 | Code box | 選擇程式語言（可搜尋，記住上次的選擇）→ 用 ` ```語言 ` 包住選取範圍 | ⌘＋⇧C |
| 插入 | Mermaid 流程圖 | 插入 ` ```mermaid ` 流程圖範本 | — |
| 檢視 | 編輯／預覽切換 | 切換模式 | ⌘＋⇧P |
| 匯出 | 匯出為 HTML | 開啟儲存對話框並匯出 HTML 檔案 | ⇧⌘E |
| 檢視 | 列印／存成 PDF | 在預覽模式開啟系統列印對話框 | ⌘＋P |

- 支援切換的格式可用同一指令取消，例如對粗體文字再執行一次 `Bold`。macOS 用選單列的 `Format` 或快捷鍵執行格式指令，`More Actions → Insert` 提供選檔、表格尺寸、程式語言與 Mermaid 範本。⌘⇧C 沿用上次的程式語言。
- macOS 編輯器在滑鼠完成選取或鍵盤選取停頓約 150 ms 後，於選取範圍上方顯示浮動格式列，空間不足時移到下方。格式列提供粗體、斜體、刪除線、標題、行內程式碼、項目清單、待辦清單與連結。鍵盤與 VoiceOver 可從 `Format` 選單操作。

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
| `Copy` 按鈕 | 方框右上角，一鍵複製整段程式碼 |
| 長行 | 水平捲動，不自動換行 |

- 編輯和預覽用同一個 `syntect` 上色結果，兩邊的顏色一致
- 支援 `syntect` 內建的常用語言（Rust、Python、JavaScript、Swift、C#、Shell、JSON、YAML、SQL……）
- ` ```mermaid ` 不是一般的 code box：編輯時用專屬底色，預覽時畫成流程圖

### 3.4 主視窗（macOS）

兩欄版面由左側筆記列表與右側編輯區組成。開啟兩個以上的分頁時，標籤顯示在編輯區上方。

```
┌────────────────────────┬───────────────────────────────────────────────┐
│ All Notes ⌄         ✎  │ [Meeting Notes ×] [Project Plan ×]            │
│ Search                 │                      [Outline] [👁] […]      │
│                        │                                               │
│ Meeting Notes          │        # Meeting Notes                        │
│ Today  Start with Rust │                                               │
│                        │        Start with the Rust core.              │
│ Project Plan           │                                               │
│ Yesterday  Milestones  │                                               │
│                        │                                               │
│ › More                 │                                               │
└────────────────────────┴───────────────────────────────────────────────┘
```

**左欄**
- 左欄採暖色背景與無分隔線版面。頂端選單切換 `All Notes`、筆記本及 `Unfiled`，並提供筆記本管理、`Sort By`、新增看板及在 Finder 顯示 Vault。啟動與切換 Vault 時預設選取 `All Notes`。所選筆記本被移除時回到 `All Notes`。
- 各處的 `New Note` 與 `New Kanban Board` 都在左欄所選筆記本建立。選取 `All Notes`、`Unfiled` 或 `Kanban` 時建立於 `Unfiled`。
- 平面清單先列釘選筆記，再依 `Sort By` 選取的標題、建立時間或修改時間排序。每列顯示標題、修改日期及單行正文摘要。日期在本機時區以 `Today`、`Yesterday` 或當地短日期呈現，跨年時加上年份。空摘要的看板顯示 `Kanban`。
- `Search` 以約 200 毫秒防抖搜尋所有筆記的標題與正文，新結果完成前保留上一批命中與摘要，僅在目前查詢完成且無命中時顯示 `No notes match`。⌘⇧F 聚焦搜尋。清除搜尋會回到所選清單，選擇清單會結束目前搜尋。
- 筆記右鍵選單提供新增筆記或看板、改名、釘選、`Move to Notebook…`、在 Finder 顯示及移到垃圾桶。從頂端選單管理所選筆記本，合併和刪除均須確認。刪除筆記本會將其筆記移到垃圾桶。
- 筆記列可拖到支援筆記拖放的看板與可見的分頁標籤。列表支援方向鍵，筆記列可用 Tab／空白鍵與 VoiceOver 操作。`All Notes` 的筆記列會朗讀來源筆記本。
- 底部 `More` 預設收合，展開狀態會保留（見 3.8）。可用 ⌘＋\ 收合整個左欄。

**分頁標籤**
- 從筆記列表點筆記：如果已經開著就切過去，沒開就開新分頁
- ⌘＋W 關閉分頁，⌘＋⇧T 重開剛關掉的分頁
- 可以拖拉調整分頁順序；關閉 App 再開啟時，恢復上次開著的分頁
- 每個分頁記住自己的捲動位置，以及目前是編輯或預覽模式

**編輯區**
- 限制行寬，置中顯示（約 40 個中文字／80 個英文字寬），設定裡可以關閉
- 文字依視窗內的編輯區寬度換行，短筆記也填滿可視區；切換筆記後等版面配置完成，再恢復捲動位置
- Code box、表格、圖片可以比文字寬。編輯器首行上方留約 34 pt。
- 編輯與預覽右上角共用無分隔線的一列控制項，包括 `Outline`、編輯／預覽切換與 `More Actions`。看板筆記保留 `Kanban`／`Edit`／`Preview` 切換。
- `More Actions` 收納插入（僅編輯模式）、改名、釘選、HTML／PDF 匯出、列印及已啟用同步時的 `Sync Now`，並顯示全文與選取字數及最後儲存時間。左右兩處改名前都先存檔，若有衝突則保留草稿。
- 標題欄置於正文上方，與正文共用置中欄寬。新建的 `Untitled Note` 選取標題；Return 提交並將游標移到正文開頭，失去焦點也會提交，Esc 取消。改名沿用先存草稿的流程，同步及筆記鎖定時停用。正文第一個標題與筆記標題相同時省略額外標題，預覽亦同。
- `More Actions → Show Note Properties`／`Hide Note Properties` 切換目前開啟的筆記屬性。預設以文字屬性折疊已閉合的 front matter，游標、選取及一般編輯限於正文。編輯器、UTF-16 位置、條件儲存與同步合併都使用完整原文。
- 未開啟筆記時顯示倉鼠插圖及 `New Note`。Vault 無筆記時顯示 `Nothing stashed yet`，其餘顯示 `No note open`。

**狀態列（編輯區底部）**
- 只在同步失敗、離線、發現衝突或因大量刪除暫停同步時顯示。點選提示可重試、查看衝突清單或處理待確認的刪除（見 3.7）。

### 3.5 外觀主題

- 淺色／深色預設跟隨系統，設定裡可以固定成其中一種
- 另外提供幾組可選的配色主題（例如 Solarized、Nord），每組都包含淺色和深色版本
- 一個主題同時決定三件事的配色，保持一致：
  1. 編輯模式的 Markdown 語法上色
  2. Code box 的程式語言上色（`syntect` 主題）
  3. 預覽模式的 CSS
- 主題定義放在 Rust 核心（`theme` 模組），App 讀取同一份設定
- Default 淺色使用榛棕色，深色使用倉鼠橘。Apple App 透過共用資產目錄設定強調色，Windows 配合使用同一組暖色介面配色。核心主題測試涵蓋 Default 主題定義的文字與背景，對比至少為 4.5:1。
- 共用 Markdown 預覽內文預設 17 px、行高 1.85，行寬上限為 80ch，iOS／iPadOS 預覽採第 10.2 節的行寬。macOS 編輯器預設 16 pt，行距選項為 1.6。iOS 預設 17 pt，內文行高約為字級的 1.8 倍。Windows 編輯器與上色覆層共用 16 px 字級、1.8 行高及約 80ch 的置中欄寬。已儲存的字級與行距設定優先。

### 3.6 設定頁

| 分頁 | 項目 |
|---|---|
| `Sync` | 選擇 Off／WebDAV／Local Folder、登入／登出、立即同步、上次同步時間 |
| `Appearance` | 配色主題、淺色／深色／跟隨系統、編輯器字型、字級、行寬限制開關 |
| `Editor` | Tab 寬度、自動儲存間隔、code box 預設程式語言 |
| `Notes Folder` | 目前位置、更換位置、清理未使用的圖片、清空垃圾桶 |

- WebDAV：輸入伺服器網址、帳號、密碼；按 `Test Connection` 確認
- OneDrive／Dropbox／Google Drive 整合已取消。
- 登出時一併刪除鑰匙圈裡的密碼或授權憑證

### 3.7 衝突提示

```
狀態列：                                      ⚠ 1 conflict   ← 點一下
                                                  ▼
                        ┌──────────────────────────────────────────────┐
                        │ Sync Conflicts                               │
                        │ Meeting Notes (conflict 2026-12-01)   [Open] │
                        │   Original: Meeting Notes             [Open] │
                        └──────────────────────────────────────────────┘
```

- 列出所有衝突副本與它對應的原筆記，可以各自開在分頁裡
- 自己把需要的內容複製到原筆記，再刪除衝突副本
- 刪除衝突副本後提示自動消失；衝突副本在筆記列表中以 ⚠ 標示
- 編輯器有未儲存的修改、而磁碟上的筆記已被改過且無法自動合併，或已被刪除時，由使用者選擇保留哪一份：macOS 與 Windows 在編輯區上方顯示提示列，iOS 跳出提示視窗。筆記已被刪除時，macOS 與 Windows 可把草稿存成新筆記。macOS 因此無法關閉分頁或結束 App 時，會切到該分頁

### 3.8 左欄 More（macOS）

底部的 `More` 顯示以下捷徑。iOS 的 Todo 入口見 10.4。

| 捷徑 | 行為 |
|---|---|
| `Kanban` | 左欄只列出看板筆記（`kanban: true`），沿用 `Sort By` |
| `Todo` | 右側開啟「Todo」分頁（同一時間只有一個），以清單介面顯示所有待辦清單筆記的項目 |
| `Calendar` | 右側開啟「Calendar」分頁（同一時間只有一個），顯示月曆 |
| `Trash` | 列出已刪除的筆記，可還原或永久刪除 |

**Todo**
- 待辦清單是一篇一般筆記，front matter 有 `todo: true`（格式見 5.7）。打開 `Todo` 且 Vault 裡沒有清單時，App 等同步閒置，並等已啟用的同步目標完成首次同步，再在 `Unfiled` 建立 `Todo`
- 有多篇待辦清單筆記（例如兩台裝置各自第一次建立）時，待辦分頁合併顯示所有筆記的項目；新增的項目寫入建立時間最早的那一篇
- 每列：勾選框、文字、到期日（沒有就不顯示）、來源筆記標題（只有多篇時才顯示）。順序：未完成在上、已完成在下；未完成依到期日（沒到期日的排最後），同日依原本順序；已完成依原本順序。已過期的到期日用警示色
- 操作：上方輸入框新增（可選到期日）；勾選／取消；點文字就地編輯；設定或清除到期日；刪除（不另外確認，可用 ⌘＋Z 復原）；可隱藏已完成項目
- 待辦清單筆記也能在一般分頁以 Markdown 編輯。待辦分頁與該筆記的編輯分頁同時開著時，以筆記檔案為準：任一邊儲存後另一邊重新載入
- 每次修改都用 Rust 純函式產生新的全文，再走一般的條件儲存。遇到條件儲存衝突時最多重讀重試兩次。如果全文已有變更，編輯既有項目須能在原文與新全文唯一比對文字、完成狀態與到期日

**Calendar**
- 月曆：上方英文月份切換（如「‹ December 2026 ›」）與「Today」按鈕；週一開始；今天加框
- 每一天最多三個小點：每日筆記（強調色）、當天建立或修改的筆記（灰色）、當天到期且未完成的待辦（橘色）
- 日期以本機時區計算：建立日期取 front matter `created` 換算成本機日期；修改日期取檔案修改時間
- 點某一天，月曆下方列出：
  1. 每日筆記：有就顯示並可開啟；沒有就顯示建立每日筆記按鈕
  2. 當天到期的待辦：可直接勾選完成
  3. 當天建立的筆記、當天修改的筆記（同一篇只列一次，標示建立或修改）
- 每日筆記是一般筆記：標題為日期（`2026-12-13`）、front matter `daily: 2026-12-13`、放在「Unfiled」。同一天有多篇時開啟建立時間最早的那篇

---

## 4. 分層架構

```
┌─────────────────────────────────────────────────────────────────┐
│ ① 介面層                                                        │
│   macOS：SwiftUI、NSTextView、WKWebView                           │
│   iOS：SwiftUI、UITextView、WKWebView，另有 WidgetKit extension    │
├─────────────────────────────────────────────────────────────────┤
│ ② 綁定層                                                        │
│   core/ffi（UniFFI 0.33）→ Swift 綁定                           │
├─────────────────────────────────────────────────────────────────┤
│ ③ Rust 核心                                                      │
│   vault ─ markdown ─ highlight ─ codehl ─ format ─ theme ─ stats │
│   index ─ merge ─ sync ─ kanban ─ todo                          │
│   ＋ 預覽資源：preview.html / style.css / mermaid.min.js          │
├─────────────────────────────────────────────────────────────────┤
│ ④ 外部服務                                                       │
│                      WebDAV │ 本機資料夾                        │
└─────────────────────────────────────────────────────────────────┘
```

### 4.1 Rust 核心模組

測試欄為原始碼中的單元測試數量。

| 模組 | 負責 | 主要套件 | 測試 |
|---|---|---|---|
| `vault` | 讀寫筆記與 `assets/`；ULID 檔名；front matter（手寫解析 `title`、`created`、`notebook`）；UTF-8＋LF 正規化與原子寫入；筆記本（`.notebooks/`）與資料夾移轉；垃圾桶（移入、救回、逐筆永久刪除、30 天清理）；找出未使用的圖片；監看檔案變更 | `ulid`（`std`）、`time`、`notify`、`percent-encoding`、`pulldown-cmark` | 14 |
| `index` | SQLite：筆記清單、標題、單行正文摘要、建立時間、修改時間、雜湊值、同步狀態、看板／待辦／每日筆記標記、所屬筆記本；可刪除重建 | `rusqlite` 0.44（`bundled`）、`time` | 8 |
| `todo` | 辨識待辦清單筆記（`todo: true`）與每日筆記（`daily: YYYY-MM-DD`）；解析與編輯待辦項目、到期日；保留原始 Markdown | `pulldown-cmark` | 14 |
| `kanban` | 辨識看板筆記、解析與編輯欄及卡片、擷取卡片連結；保留原始 Markdown | `pulldown-cmark` | 11 |
| `merge` | 三方合併文字；產生衝突副本標題 `<title> (conflict YYYY-MM-DD)`，由 FFI 辨識新舊命名 | `diffy` | 6 |
| `sync` | `RemoteStorage` trait；`LocalDirRemote`、`WebDavRemote`；同步引擎（`.notepad/base/`、journal 讓中斷後可接續）；單檔純大小寫更名；排程（5 秒延遲、可設定的週期）；`Credentials` 帳密存取 | `reqwest`、`rustls` 0.23.49（`ring`）、`quick-xml`、`httpdate`、`serde_json`、`keyring`（macOS、Windows）、`keyring-core` ＋ `apple-native-keyring-store`（iOS） | 58 |
| `markdown` | Markdown 轉 HTML（略過 front matter，支援 wiki 連結）；` ```mermaid ` → `<pre class="mermaid">`；code box（語言標籤＋複製按鈕，交給 `codehl` 上色）；相對路徑改成 `vault://`；原始 HTML 一律跳脫、`javascript:` 連結失效 | `pulldown-cmark` | 15 |
| `highlight` | 編輯模式上色區段與 code box 範圍，位置用 **UTF-16**；code box 內容交給 `codehl` | `pulldown-cmark`（`into_offset_iter`） | 13 |
| `codehl` | 依程式語言上色：上色區段（編輯）或 HTML（預覽）；語言清單 | `syntect`（`default-fancy`，純 Rust） | 6 |
| `format` | 格式工具列指令（切換式、最小替換範圍）；游標所在位置的格式狀態 | —（使用 `highlight` 的位置換算） | 14 |
| `theme` | 6 個 TOML 主題（default／solarized／nord × 淺／深）：Markdown 上色顏色、`syntect` 主題、預覽 CSS 變數 | `serde`、`toml` | 5 |
| `stats` | 字數統計（中文以字計、英文以詞計） | `unicode-segmentation` | 5 |
| `ffi` | 對外 API（`NotepadCore` 物件與獨立函式），規格見 `docs/FFI.md`；`bindgen` 功能才編譯 `uniffi-bindgen`（只在 Mac 產生 Swift 綁定時用） | `uniffi` 0.33 | 26 |

預覽資源（`resources/`）：`preview.html`（`data-theme="light"`、`/*THEME_VARS*/`、`<!--BODY-->` 三個替換點；CSP 以 SHA-256 允許內嵌腳本，改腳本必須更新雜湊）、`style.css`（含 `@media print`）、`mermaid.min.js`（Mermaid 11.17.2，版本與雜湊見 `resources/README.md`）、`themes/*.toml`。由 App 與 CLI 共用，打包在 App 裡。

### 4.1.1 測試用 CLI（`core/cli`，執行檔 `notepad`）

| 類別 | 指令 |
|---|---|
| 資料 | `new <vault> <title> [notebook-id]`、`list <vault>`、`notebook <vault> [list\|new <title>\|rename <id> <title>\|rm <id>]`、`rename <vault> <id> <title>`、`rm <vault> <id>`、`trash <vault> [list\|restore <id>\|empty\|purge]`、`unused-images <vault> [--trash]` |
| 同步 | `sync <vault> <remote-dir>`（本機資料夾當遠端）、`sync-webdav <vault> <url> <user>`（密碼從環境變數 `NOTEPAD_WEBDAV_PASSWORD` 讀取） |
| 渲染 | `render <file.md> [-o out.html] [--theme <name>] [--dark] [--resources <dir>]`（輸出可直接用瀏覽器開啟的單一 HTML）、`highlight <file.md> [--theme <name>] [--dark]`、`stats <file.md> [start end]`、`format <file.md> <start> <end> <command> [arg]`、`themes [--resources <dir>]` |

CLI 的說明、輸出標籤及錯誤訊息使用英文。原始碼包含 `cli/tests/data_sync.rs` 6 項、`cli/tests/render_cli.rs` 9 項整合測試，以及 7 項 CLI 單元測試。

### 4.2 模組相依關係

```
sync ──► merge ──► vault
  │                  ▲
  └────► index ──────┘
index ──► kanban、todo
markdown ──► codehl、theme
highlight ──► codehl、theme
format ──► highlight（UTF-16 位置換算）
theme ··► codehl（僅測試）
stats：純文字處理，不相依其他模組
ffi ──► 核心模組（公開 API 由 FFI 統一提供）
```

介面層只透過綁定層呼叫核心公開的 API，不直接使用個別模組。

---

## 5. 資料結構

### 5.1 Vault 資料夾

```
MyNotes/                                   ← Vault（使用者自選位置；同步範圍）
├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD.md          ← 筆記（ULID 檔名；新筆記建在根目錄）
├── 01JE9A0B1C2D3E4F5G6H7J8K9M.md          ← front matter 有 notebook: 01JF3K…
├── .notebooks/                            ← 筆記本（會同步）
│   └── 01JF3K2M4N6P8Q0R2S4T6V8W0X.md       ← 一個筆記本一個檔案
├── 工作/                                  ← 舊版的資料夾（移轉後保留，不影響分組）
│   └── 01JE7X…….md
├── assets/                                ← 圖片／附件
│   ├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD/         ← 依筆記 ULID 分資料夾
│   │   └── 01JE8Z5P…….png                  ← 圖片也用 ULID 命名
│   └── 01JE9A0B1C2D3E4F5G6H7J8K9M/
├── .trash/                                ← 垃圾桶（會同步；30 天自動清空）
│   ├── 01JE7Y…….md                         ← 被刪除的筆記
│   └── assets/01JE7Y……/                     ← 連同它的圖片
└── .notepad/                              ← App 內部資料（不同步，可刪除重建）
    ├── index.sqlite                       ← schema v6，索引與同步狀態
    ├── notebooks-migrated                 ← 這台裝置已完成資料夾移轉（5.4）
    └── base/                              ← 上次同步的版本（三方合併用）
```

SQLite 索引的 schema v4 增加 `is_todo` 與 `daily`，v5 增加 `is_pinned`，v6 增加 `excerpt`。v3 至 v5 索引在交易中原地移轉，從現有筆記補值、移除已失效的筆記索引，保留有效項目的 `sync_state`。更早版本的索引從 Vault 重建。

`excerpt` 取自 front matter 後的第一行非空白正文，略過與筆記標題相同的開頭標題及程式碼圍欄，圍欄內的文字可納入摘要。摘要移除簡單 Markdown 格式、合併空白，最多保留 80 個 Unicode 字元。看板及空白正文的摘要為空字串。儲存、匯入及同步更新索引時一併重算，列表可直接從同一筆 SQLite 查詢取得摘要。

### 5.2 筆記檔案格式

```markdown
---
title: 會議記錄
created: 2026-12-01T21:30:00+08:00
notebook: 01JF3K2M4N6P8Q0R2S4T6V8W0X
---

# 會議記錄

今天討論了……
```

- 編碼：UTF-8（不加 BOM）；換行：LF
- `title`：筆記列表、分頁顯示的名稱；改標題只改這裡，檔名不變
- `created`：建立時間，含時區
- `notebook`：所屬筆記本的 ULID；沒有這欄＝`Unfiled`
- `kanban: true`：看板筆記（見 `docs/FFI.md` 第 8 節）
- `todo: true`：待辦清單筆記（頂層 front matter 鍵，值可加引號與行尾 `#` 註解，見 5.7）
- `daily: YYYY-MM-DD`：該日的每日筆記（頂層 front matter 鍵，值可加引號與行尾 `#` 註解，見 3.8）
- `pinned: true`：釘選的筆記，列表中排在最前（頂層 front matter 鍵）
- 不認得的欄位原樣保留（之後的 `tags` 等欄位不會被舊版 App 洗掉）
- 三平台預設折疊已閉合的 front matter。預覽省略 front matter。條件儲存正文時，具有效標題及建立時間的未修改 front matter 會依既有 UTF-8＋LF 正規化規則保留原有位元組。
- 用其他 App 建立、沒有 front matter 的 `.md` 檔：標題用第一個 `#` 標題或檔名，建立時間用檔案時間；第一次在本 App 編輯時補上 front matter

### 5.3 筆記本

```markdown
---
title: 專案
created: 2026-12-12T10:00:00+08:00
---
```

- 檔案：`.notebooks/<筆記本ULID>.md`（副檔名小寫），只有 front matter（`title`、`created`），內文必須空白。之後的排序、堆疊、圖示等屬性也加在這裡
- 筆記本 ULID 建立後不變；改名只改 `title`，不碰任何筆記
- 名稱：去掉前後空白、不可空白、不可含換行；本機建立或改名時拒絕與現有筆記本只差大小寫的名稱（同步仍可能產生同名筆記本，由使用者合併）
- 搬移筆記：只改那篇筆記 front matter 的 `notebook` 那一行，其他行原樣保留；檔案不動
- 刪除筆記本：在同一個 vault 鎖內，把裡面的筆記移到垃圾桶，再刪除 `.notebooks/<ULID>.md`。介面傳入使用者確認過的筆記清單；確認期間同步帶進了清單外的筆記時整個操作取消，什麼都不改
- 合併筆記本：把 A 的筆記全部改成 B，再刪除 A
- 筆記指向不存在的筆記本（例如另一台裝置刪了筆記本、救回的筆記原筆記本已刪除）：顯示在「Unfiled」，不修改檔案；同一個筆記本檔案之後同步回來時自動歸位

### 5.4 從資料夾移轉（一次性）

舊版用實體資料夾當筆記本。每台裝置第一次用新版開啟 Vault 時（`.notepad/notebooks-migrated` 不存在），核心檢查根目錄以外（不含 `assets/`、`.trash/`、`.notebooks/`、`.notepad/`）的資料夾：

1. 每個直接含筆記、或是空的資料夾，對應一個筆記本，名稱為相對路徑（巢狀以 `/` 連接，例如 `工作/會議`；去掉前後空白，空白名稱改為「未命名」）。已有同名筆記本（不分大小寫）就沿用；否則建立新的，**ID 由資料夾路徑算出固定值**，所以兩台裝置各自移轉會得到同一個筆記本
2. 資料夾裡還沒有 `notebook` 的筆記補上 `notebook`。**檔案留在原位不搬動**：筆記本與位置無關，不搬檔案就不會在同步上產生搬移、誤判大量刪除，舊連結與外部檔名的 ID 也維持不變；新筆記一律建在根目錄
3. 刪除空的資料夾
4. 寫入 `.notepad/notebooks-migrated`，之後不再執行（不會把使用者改成「Unfiled」的筆記歸回去）。中斷時標記還沒寫入，下次開啟重跑；每一步都可重跑

- 空白資料夾名稱沿用舊版的「未命名」，以維持既有的筆記本 ID。兩台裝置寫入相同的 `notebook` 值，避免移轉本身造成合併衝突
- 救回垃圾桶中、新版之前從資料夾刪除的筆記時，以同樣規則補上 `notebook`
- 舊版若剛好有名為 `.notebooks` 的資料夾：裡面有內文的 `.md` 視為筆記，移到根目錄並歸入「.notebooks」筆記本；`.notebooks/` 裡只有 front matter、內文空白的 `<ULID>.md` 才是筆記本

### 5.5 刪除與垃圾桶

- 刪除筆記：把 `.md` 和 `assets/<筆記ULID>/` 一起移到 `.trash/`，並記錄原本的路徑和刪除時間；所屬筆記本記在筆記的 front matter，跟著筆記一起進垃圾桶
- 救回：移回原本的位置；原位置的資料夾已不存在時放回 Vault 根目錄；原筆記本已刪除時顯示在「Unfiled」
- 逐筆永久刪除（macOS／Windows）：在 Vault 鎖內移除指定的垃圾桶筆記與隨附圖片，與清空垃圾桶共用操作日誌及永久刪除紀錄。獨立移入垃圾桶的未使用圖片由清空垃圾桶或到期清理處理
- 30 天自動清空：App 啟動時檢查
- `.trash/` 會同步，其他裝置也會收到移到垃圾桶的項目，可在 macOS 或 Windows 救回

### 5.6 清理未使用的圖片

- 設定中的 `Clean Up Unused Images…` 會掃描每則筆記的 `assets/<筆記ULID>/`，列出沒有被引用的圖片
- 使用者確認後移到 `.trash/`（仍可救回）

### 5.7 待辦清單筆記

```markdown
---
title: Todo
created: 2026-12-13T09:00:00+08:00
todo: true
---
- [ ] 買牛奶 📅 2026-12-20
- [x] 繳電話費
- [ ] 整理照片
  子項目或說明（縮排的行屬於上一個項目）
```

- 項目：以 `pulldown-cmark` 依 CommonMark 解析的頂層待辦清單項目（行首沒有縮排的 `- [ ] `、`- [x] `、`- [X] `，不含程式碼區塊、引用或巢狀清單內項目）。屬於該清單項目的後續行刪除時一併刪除，不會吞掉項目外的獨立程式碼區塊
- 到期日：只認項目第一行結尾最後一個合法的 ` 📅 YYYY-MM-DD`（`📅` 前須為 ASCII 空白）；其餘前面的文字都是項目文字（手動編輯的檔案可能原本就帶有先前的標記）。新增或編輯項目時，若項目文字結尾本身帶有 ` 📅 YYYY-MM-DD` 標記會回傳錯誤（請改用到期日欄位設定）；設定新到期日只替換最後一個標記（原本沒有則加在行尾）；清除到期日只移除最後一個標記，若剩餘的第一行因此以 ` 📅 YYYY-MM-DD` 結尾，會把該 `📅` 前的 ASCII 空白換成不換行空白（U+00A0），保留原文字外觀並避免被再次解析成到期日
- 新增的項目加在最後一個項目之後；還沒有項目時加在本文最後。若本文結尾的 HTML 區塊可用空行分隔（如 `<div>…</div>`），必要時會補空行。若插入的位置仍在未關閉的程式碼或 HTML 區塊內，回傳錯誤
- 其他內容（標題、段落）原樣保留；沒有修改時，解析再輸出逐位元組相同
- 項目索引依出現順序從 0 起算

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

### 6.2 格式指令

```
選擇 Format → Bold（或 ⌘B）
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
- macOS 浮動格式列沿用 wiki-link 補全的編輯器內嵌檢視，以 `EditorController.formatState` 顯示作用中格式，並呼叫 `applyFormatCommand` 套用指令。格式列保留編輯器焦點，組字時隱藏。輸入、捲動、Esc、切換分頁或模式、視窗失去焦點都會關閉格式列。執行格式指令後若仍選有文字，格式列會移到新位置。

### 6.3 切換到預覽

```
按下 [Preview]
     ▼
markdown 模組：.md ──► HTML（Mermaid 區塊轉成 <pre class="mermaid">）
     ▼
介面建立 webview，載入 preview.html＋HTML 內容
     ▼
mermaid.min.js 在 webview 裡把流程圖畫出來
     ▼
按下 [Edit] ──► 關閉 webview，回到文字編輯器
```

- 只在預覽時才有 webview，切回編輯就關掉並釋放記憶體
- macOS 從預覽按 ⌘P，Windows 選 `Print / Save as PDF`，即可開啟列印對話框。`style.css` 的 `@media print` 會隱藏複製按鈕並讓 code box 長行換行。iOS 可透過分享面板匯出 PDF
- 圖片：webview 透過自訂協定（例如 `vault://assets/...`）讀取 `assets/` 裡的圖片
- 額外佔用的硬碟空間：只有 `mermaid.min.js`，約幾 MB；webview 是系統元件

#### 6.3.1 Wiki 連結與反向連結

- 一般 Markdown 文字可用 `[[標題]]` 或 `[[標題|顯示文字]]`。標題前後空白會移除，空標題保留原文。程式碼、Markdown 連結文字、圖片替代文字、原始 HTML 及 front matter 皆略過
- 只比對現存筆記的標題，先移除前後空白，再轉成 Unicode 小寫。有多則符合時，依序優先選來源筆記所在的筆記本、建立時間最早的筆記、ULID 最小的筆記。未分類視為同組，無效的建立時間排在有效時間之後，筆記可連結自身
- 筆記預覽以 `notepad-note:<ULID>` 作為已解析連結的 `href`，未解析的連結以較淡的文字和虛線底線顯示。反向連結使用相同的解析規則，列出指向該筆記的其他現存筆記，依標題和 ULID 排序
- 三個平台皆可從預覽開啟已解析的 wiki 連結，以及 `Linked from` 列出的來源筆記；編輯模式也有 `Linked from`（macOS／Windows 預設收合，停止存檔約 1 秒後更新）
- 輸入 `[[` 時依 Quick Open 的排序列出最多 8 個標題：macOS 在游標旁、Windows 在編輯區底部、iOS 暫時取代鍵盤上方的格式列。macOS／Windows 以上下鍵選取、Return 或 Tab 插入、Esc 關閉。code box、行內程式碼、`|` 之後、有選取範圍與組字中不提供；含 `|`、`[[`、`]]`、換行，或以 `[` 開頭、`]` 結尾的標題不列出

#### 6.3.2 HTML 匯出

- 將已儲存的筆記輸出成 UTF-8 HTML5 文件，內含筆記標題、共用 `style.css` 與指定主題的 CSS 變數。Wiki 連結以文字標籤顯示，Mermaid 區塊保留為程式碼，文件無內嵌或外部腳本
- Vault 相對路徑的 PNG、JPEG、GIF、WebP 和 SVG 圖片，每張最多 20 MiB，通過 Vault 路徑檢查後以 Base64 資料 URL 內嵌。其他圖片保留原有 URL
- macOS 用 ⇧⌘E 選擇儲存位置，Windows 存到 `%USERPROFILE%\Downloads` 並在檔案總管顯示，iOS 從分享面板匯出

### 6.4 同步

```
1. 取得遠端變更清單（ETag／cursor／delta API）
2. 比對本機 index，把每個檔案分類：
   ├─ 只有本機改了 ─► 上傳
   ├─ 只有遠端改了 ─► 下載
   ├─ 兩邊都改了
   │    ├─ 文字檔 ─► 用 base/ 做三方合併
   │    │             ├─ 成功 ─► 寫回並上傳
   │    │             └─ 同一段衝突 ─► 另存成新的 ULID 檔，標題為「<title> (conflict YYYY-MM-DD)」
   │    └─ 二進位檔 ─► 另存副本（新的 ULID 檔名）
   ├─ 移到垃圾桶 ─► 視為搬移到 .trash/，兩邊都可救回
   └─ 永久刪除（垃圾桶清空）─► 同步刪除
3. 更新 base/ 與 index
```

- 時機：App 開啟、切回前景、停止輸入 5 秒後、定期（預設每 5 分鐘，可設定）、手動選 `Sync Now`（macOS 位於 `More Actions`）
- 同一時間只跑一個同步；同步中又有新修改時，結束後再跑一次
- 比對與合併前一律先轉成 UTF-8＋LF，避免換行差異造成假衝突
- 因為檔名永不改變，改標題在同步上只是一般的內容修改；刪除則是「移到 `.trash/`」，同步上就是檔案搬移
- 筆記本檔案（`.notebooks/*.md`）兩邊都改且三方合併衝突時**不另存衝突副本**（副本會變成多一個空的筆記本），改成保留本機版本並上傳，以最後同步的裝置為準
- 改筆記本名稱和搬移筆記改的是不同檔案，兩台裝置同時做也不會衝突
- 在 macOS、iOS 與 Windows 上，同步會對路徑逐字元套用單字元大寫對映（展開為多字元者如 `ß`、`ᾀ` 保留原字元）後再轉小寫，藉此檢查本機、遠端與 `.notepad/base/` 的所有路徑與上層資料夾（保留 `K`／`K`、`σ`／`ς`、`ᾀ`／`ᾈ` 等大小寫別名碰撞，同時維持 `straße` 與 `strasse` 區別）。單一檔案的上層路徑拼法完全相同，且基準只有一個舊檔名時，僅本機更名會請遠端搬移檔案，再更新基準（需遠端接受純大小寫搬移）；僅遠端更名會更新本機及基準；兩端都已使用同一個新檔名時只更新基準。更名依當前清單判定，本機與基準的中斷更名可從含目標檔名的暫存檔復原；若目的地已被佔用，保留暫存檔並中止。重新列出路徑後再合併內容，更名不計為刪除。資料夾更名、同端有多種拼法、一端已刪除、無法辨認唯一舊名或新名，以及新檔名的十六進位編碼超過 200 位元組時，仍以 `paths differ only by case` 錯誤中止同步

---

## 7. macOS 介面

使用 SwiftUI 和 NSTextView 編輯筆記；TextKit 2 繪製 code box，WKWebView 顯示預覽，透過 UniFFI 呼叫 Rust 核心。

---

## 8. 風險與對策

| 風險 | 影響 | 對策 |
|---|---|---|
| 上色效能 | 大筆記每次輸入都重新解析，可能會卡 | 延遲合併輸入；必要時只重新解析修改的段落 |
| `syntect` 體積 | 內建語法和主題會讓 App 多幾 MB | 只打包常用語言 |
| UTF-8／UTF-16 位置換算 | 中文或 emoji 的上色位置可能錯位 | 核心統一輸出 UTF-16 位置，並用中文和 emoji 寫測試 |
| 三方合併誤判 | 可能合併出錯誤的內容 | 合併前保留原始檔；以測試涵蓋各種情境 |
| WebDAV 實機測試 | 已用本機 WsgiDAV 4.4.1（Basic auth）實測；尚未對 Nextcloud／NAS 測試 | 2026-12-02 本機實測全數通過（見 9 章 M2）；之後對實際 NAS 再測一次 |
| 各平台介面驗收 | CI 已建置 macOS ARM64、iOS ARM64 模擬器版與 Windows 安裝程式。新功能尚未實機驗收，Windows App 尚未在實機執行 | 依各平台 App README 驗收 |
| code box 邊界 | 核心、FFI 與 macOS App 已接上本文及閉合圍欄位置 | 先前版本已通過 highlight 與 FFI 測試及 Mac ARM64 編譯 |
| 儲存與同步 | macOS 已接上條件儲存 | 先前版本的 macOS 背景儲存與結束保護已通過隔離測試 |

---

## 9. 里程碑

2026-12-14 的 CI `49248074666` 三個 job 全數通過，共 229 個測試。2026-12-15 的更名與圖示更新尚未經 CI 建置。

| 里程碑 | 內容 | 驗收方式 |
|---|---|---|
| **M1** ✅ | 建立 git repo；Rust 核心：vault（ULID、front matter、UTF-8＋LF、垃圾桶）、markdown（轉 HTML）、highlight、codehl、format、theme、stats、index，加上預覽資源與測試用 CLI | 單元測試（含中文和 emoji 位置）；命令列工具輸出 HTML，用瀏覽器確認 Mermaid 和 code box 上色都正常 — **2026-12-02 完成** |
| **M2** ✅ | WebDAV 同步＋三方合併＋鑰匙圈帳密＋同步排程 | 用命令列在兩個資料夾之間同步，涵蓋衝突情境 — **2026-12-02 完成**（全 workspace 112 個測試、clippy、fmt 通過）；WebDAV 已用本機 WsgiDAV 實測（中文路徑、圖片、合併、衝突、垃圾桶、改名、錯誤處理）|
| **M3** 🟡 | `core/ffi`＋macOS 介面（語法上色、code box、格式工具列、編輯／預覽切換、分頁、圖片、垃圾桶、設定頁、衝突提示、列印） | CI 已建置 Apple Silicon Release。2026-12-13 修正編輯器換行、版面配置後恢復捲動，以及左欄筆記列與分頁拖曳（`2f2389d`）；待 Mac 實機驗收 |
| **M5** ⛔ | OneDrive → Dropbox → Google Drive | 已取消 |
| **M7** 🟡 | 筆記本改為 App 內分類（5.3、5.4）：核心、同步規則、FFI、CLI、macOS 與 iOS 左欄 | **2026-12-12 核心完成**（全 workspace 169 個測試、clippy、fmt 通過）。核心測試涵蓋改名、搬移、刪除、合併、移轉（含重跑與兩台裝置各自移轉結果一致）及筆記本檔案衝突。兩個 App 已通過 CI 編譯，待實機驗收每台裝置的一次性移轉，並在兩台裝置同步時驗證一台改筆記本名稱、另一台同時搬筆記的結果 |
| **M8** 🟡 | macOS 左欄捷徑（3.8）：`All Notes`、`Kanban`、`Todo`（5.7）、`Calendar` 與每日筆記。含 `todo` crate、索引 schema v4、FFI 第 9 節 | 已交叉審查並通過 CI，待 Mac 實機驗收 |
| **英文介面** 🟡 | macOS、iOS、共用預覽、Rust 錯誤訊息與 CLI 輸出（2.2） | 已交叉審查並通過 CI，待驗收英文標籤、日期、預設名稱及新舊衝突副本辨識 |
| Windows 1 🟡 | 筆記本、分頁、編輯、預覽、主題與垃圾桶 | CI 已建置 NSIS 安裝程式，待 Windows 實機驗收 |
| Windows 2 🟡 | WebDAV 與本機資料夾同步、刪除保護與衝突提示 | 已通過 CI，待 Windows 實機驗收 |
| Windows 3 🟡 | Kanban、Todo、Calendar | 已通過 CI，待 Windows 實機驗收 |
| 2026-12-14 功能更新 🟡 | 逐筆永久刪除、筆記互連、HTML／PDF 匯出、iOS 看板與行事曆、單檔純大小寫更名同步 | 已通過 CI，待實機驗收 |

---

## 10. iOS／iPadOS

### 10.1 App 與資料

`apps/ios/` 使用 SwiftUI、UIKit 及 XcodeGen，以 Swift 5 語言模式編譯（見 11.1）。iPhone 和 iPad 使用同一個 App，最低支援 iOS／iPadOS 17。Vault 位於 App 的 `Documents/Notes`，可從「檔案」App 存取。啟動時清理超過 30 天的垃圾桶項目。

### 10.2 介面

- iPhone 和 iPad 共用兩欄 `NavigationSplitView`，iPhone 窄版面在列表與筆記間切換。App 記住上次開啟的筆記。
- 左欄使用共用暖色配色與單一平面列表。標題選單切換 `All Notes`、各筆記本與 `Unfiled`，並提供筆記本新增、改名及刪除。所選筆記本消失時回到 `All Notes`。右上角 `More` 收納 `Todo`、`Calendar`、`Kanban` 篩選及 `Settings`。右下角 `New Note` 在所選筆記本或 `Unfiled` 建立 `Untitled Note`，開啟後聚焦並選取標題。可下拉同步，列表底部只在同步離線、失敗、暫停或有衝突時顯示通往設定的提示。一般同步狀態在設定中顯示。
- 筆記釘選優先，其餘依修改時間新到舊。筆記列顯示標題、修改日期（`Today`、`Yesterday` 或當地短日期）與單行摘要，VoiceOver 亦讀出筆記本。標題列下方的 `Search` 欄跨筆記本搜尋標題與排除 front matter 的正文，空白分詞採 AND、不區分大小寫，支援單字中文。搜尋依核心相關性排序，並在新結果完成前保留上一批命中與摘要。送出查詢會收起鍵盤，清除後回到原篩選。窄版列表隱藏導覽列，寬版保留系統側欄切換按鈕。筆記列可向右滑釘選或取消釘選，向左滑刪除、改名或搬移。操作提示與搬移面板由列表持有。
- 筆記導覽列沿用筆記底色，省略可見標題及分隔線，保留輔助使用與返回記錄的標題。眼睛與鉛筆按鈕切換預覽和編輯，`More Actions` 以省略號收納釘選、改名、HTML／PDF 匯出及其他筆記操作，匯出時原位顯示進度。看板筆記保留看板與文字切換，欄與卡片採暖色配色。
- 編輯器在正文上方固定顯示 27 pt 粗體標題欄，支援動態字級。Return 提交，等改名流程結束後再聚焦正文開頭；離開標題欄也會提交。改名先協調既有存檔流程，同步或編輯鎖定時停用。標題草稿由編輯器控制器持有，改名成功、重新載入或解決衝突時清除，延後提交時會核對磁碟上的原標題。正文第一個標題相同時，編輯與預覽省略額外標題。
- `More Actions → Show Note Properties`／`Hide Note Properties` 切換原文屬性。UITextView 保留含前置資料的完整文字，依 UTF-16 正文起點限制選取與編輯。載入、存檔、合併與復原草稿皆使用完整原文。
- 編輯和預覽的內文左右各留 24 pt，上方留 16 pt。寬版 iPad 將內文置中，寬度上限為 680 pt。鍵盤格式列採無分隔線的主題配色，所有按鈕至少 44 × 44 pt，依序顯示粗體、斜體、H1 至 H3、待辦、項目符號、編號、連結及其餘指令，並保留 wiki 連結建議和收起鍵盤按鈕。
- 筆記列表的 `More → Calendar` 以週一為首日，按本機日期顯示建立或修改的筆記、未完成到期待辦及每日筆記標記，三種標記有不同形狀及輔助使用說明。選定日期可開啟既有每日筆記，或在 `Unfiled` 建立；同日多篇時選建立時間最早的一篇。`Todos Due` 同時列出未完成與已完成項目，可勾選、復原變更或開啟來源筆記。建立與勾選遵守同步及 Vault 操作鎖定，待辦沿用條件儲存與衝突處理。
- 採單篇筆記畫面。圖片可在預覽中顯示，垃圾桶管理、插入圖片與直接列印留待後續。

### 10.3 iOS 平台差異

| 項目 | iOS／iPadOS |
|---|---|
| 編輯器 | SwiftUI 包裝 `UITextView`，用文字屬性套用上色與程式碼區塊背景，鍵盤上方的 `inputAccessoryView` 提供可橫向捲動的格式工具列 |
| 預覽 | WKWebView，與 macOS 共用預覽資源及 `VaultSchemeHandler` |
| 綁定 | 與 macOS 共用 UniFFI 產生的 Swift 綁定，Rust 函式庫使用對應的 iOS XCFramework slice |
| 同步 | 共用 `SyncController` 與 `SyncSettings`；回到前景時啟動，進入背景時停止排程 |
| 鑰匙圈 | `apple-native-keyring-store` 的受保護儲存區，由 `keyring-core` 存取 WebDAV 密碼 |

### 10.4 Todo 畫面與 Widget

- 筆記列表的 `More → Todo` 與 `notepad://todo` 都開啟同一畫面。它彙整 Vault 中所有 `todo: true` 筆記，支援新增、勾選／取消、編輯文字、設定或清除到期日、隱藏已完成，以及滑動刪除後用 `Undo` 復原。日期使用本機時區、Gregorian 日曆及 `en_US`。
- 新增項目寫入建立時間最早的待辦清單。Vault 沒有清單時才在 `Unfiled` 建立 `Todo`。自動建立須等同步閒置，已啟用同步時須先完成該同步目標的第一次同步。變更沿用編輯器的條件儲存，刪除復原也會比對刪除後的全文。
- `NotepadWidget` 是 iOS 17+ WidgetKit extension，提供小、中、大尺寸，透過 `group.com.local.notepad.ios` App Group 讀取未完成項目的 JSON 快照。每項包含來源筆記 ID、索引、文字、到期日及來源標題。Widget 先列過期、再列有到期日的項目，最後列無到期日的項目；到期日顯示如 `Dec 15`、`Today` 或 `Overdue`。點勾選按鈕以 `ToggleTodoIntent` 更新 App Group；點其他位置進入 Todo 畫面。
- Widget 將勾選操作加入待處理佇列，並在同一筆原子寫入中從快照移除對應項目。App 與 Widget 以 `todo.lock` 保護跨程序的讀取、修改與寫回，讀取端取得原子替換前或後的完整 `todo.json`。Widget 存取限於 App Group，Rust 及 Vault 存取由 App 負責。
- App 開啟 Vault 及每次 scene 進入 active 時，先等先前同步停止，再處理當時已排入的 Widget 操作，接著刷新快照並開始同步。每筆操作先核對索引和文字；索引對不上時只接受唯一文字匹配。若重排後另一個同名項目位於原索引，現有格式會把它視為匹配。筆記不存在、已非待辦清單或無法匹配時丟棄。條件儲存失敗的項目留到下一次啟用，成功及丟棄的項目則依佇列 ID 原子移除，保留期間新加入的操作。App 內變更、同步完成及轉入背景時也會刷新快照，並在共享資料變更時要求 WidgetKit 重載時間軸。

### 10.5 里程碑

| 里程碑 | 內容 | 驗收方式 |
|---|---|---|
| **M6** 🟡 | iOS／iPadOS 介面 | CI 已編譯模擬器版 App 與 `NotepadTests`，測試尚未執行。待 iPhone／iPad 實機操作與 Mac 雙向同步驗收 |
| **M9** 🟡 | iOS／iPadOS Todo 畫面及互動 Widget（10.4） | CI 已編譯 App、Widget 與模擬器測試目標，測試尚未執行。待驗收兩個 target 的 App Group 簽署、Widget 三種尺寸、前景套用佇列及條件儲存衝突 |

---

## 11. 開發與發佈

### 11.1 開發環境

| 電腦 | 用途 | 工具 |
|---|---|---|
| Apple Silicon Mac | Rust 核心、macOS 與 iOS App | rustup、Xcode 15.3 以上、XcodeGen（`brew install xcodegen`）、`apps/macos/scripts/build-core.sh` |

Rust 核心、macOS 與 iOS App 在 Mac 上開發和測試。兩個 App 的 `project.yml` 都設定 `SWIFT_VERSION: "5.0"`，由 Xcode 15.3（Swift 5.10 編譯器）以上以 Swift 5 語言模式編譯。建置腳本產生共用 UniFFI 綁定，並封裝 macOS、iOS 真機及 iOS 模擬器三個 ARM64 slices。

常用指令（在 `core/`）：

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo run -p notepad-cli -- render note.md --dark
```

小機器上加 `CARGO_BUILD_JOBS=1`，離線環境加 `--offline`。

### 11.2 程式碼結構（單一 git repo）

GitHub 儲存庫 `echoapus/notepad` 為公開儲存庫。Rust workspace 版本為 `0.1.0`，`license` 欄位為 `GPL-3.0-or-later`，全文見根目錄 `LICENSE`。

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
│   │   ├── kanban/
│   │   ├── todo/
│   │   ├── merge/
│   │   └── sync/
│   ├── ffi/                 ← 對外 API（UniFFI 0.33）；bin uniffi-bindgen（需 bindgen 功能）
│   └── cli/                 ← 測試用命令列工具（M1、M2）
│       ├── src/main.rs      ← 分派：先 data，再 render
│       ├── src/data.rs      ← 資料與同步指令
│       ├── src/render.rs    ← 渲染指令
│       └── tests/           ← data_sync.rs、render_cli.rs
├── apps/
│   ├── macos/               ← SwiftUI App
│   │   ├── project.yml      ← XcodeGen 專案設定
│   │   ├── scripts/build-core.sh  ← 編 Rust、產生 Swift 綁定、打包 XCFramework
│   │   └── Notepad/         ← AppState、Sidebar、Tabs、Editor/、Preview/、Sync/
│   │       ├── Kanban/      ← 看板介面
│   │       └── Shortcuts/   ← Todo、Calendar
│   │           ├── TodoEntry.swift   ← 待辦項目，與 iOS 共用
│   │           └── VaultDates.swift  ← 日期邏輯，與 iOS 共用
│   ├── ios/                 ← iPhone／iPad App，共用 macOS 的綁定、同步、預覽資源處理及上述兩個 Shortcuts 檔案
│   │   ├── project.yml      ← XcodeGen 專案設定
│   │   ├── Notepad/         ← AppModel、筆記樹、Todo 畫面、Editor/、Preview/、設定
│   │   ├── NotepadWidget/   ← 待辦事項 Widget 與 App Intent
│   │   └── Shared/          ← App 與 Widget 共用的待辦快照與操作佇列
│   └── windows/             ← Tauri 後端、Leptos WASM 介面與 serde API
├── resources/               ← preview.html、style.css、mermaid.min.js（Mermaid 11.17.2）、README.md、themes/*.toml
├── docs/                    ← RFP.md、ARCHITECTURE.md、FFI.md、WORKPLAN.md
├── AGENTS.md                ← 給 Claude／Codex／agy 的共用規則（CLAUDE.md 引用它）
└── .cc-suite.md             ← cc-suite 設定
```

App 圖示是暖杏色底板上抱著橡實的倉鼠，橡實上有白色 Markdown `#`。產生器僅依賴 Pillow，輸出 macOS／iOS 圖示、設計預覽圖與 `apps/windows/src-tauri/icons/icon.ico`（16–256 px）。[圖示產生器](../resources/icon/make_icon.py)

### 11.3 GitHub Actions CI

`.github/workflows/build.yml` 只接受手動觸發（`workflow_dispatch`）。在儲存庫選 **Actions → Build → Run workflow**，或在儲存庫目錄執行 `gh workflow run build.yml`。

| 工作 | 執行環境 | 檢查與產出 |
|---|---|---|
| Rust core (test, clippy, fmt) | `ubuntu-latest` | 在 `core/` 執行 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` |
| macOS and iOS apps | `macos-15` | 以 `apps/macos/scripts/build-core.sh` 建置 Rust 核心、UniFFI Swift 綁定及 XCFramework，再用 XcodeGen 產生兩個 App 的 Xcode 專案。建置 macOS Release（`arm64`、ad-hoc 簽章），直接上傳 `HamsterNut-macOS.zip`，保留 14 天。iOS App（內嵌 `NotepadWidget`）與 `NotepadTests` 只為模擬器編譯，CI 不會執行 iOS 測試 |
| Windows app and installer | `windows-latest` | 執行 Windows workspace 格式檢查、原生與 wasm32 Clippy、工作區測試及 `cargo tauri build`，再上傳 NSIS 安裝程式，保留 14 天。 |

- 2026-12-12 至 2026-12-13 的首批 CI 全數通過，完成兩個 Apple App 首次編譯。
- 2026-12-14 的 `49216599730` 與 `49248074666` 均完成 Windows 建置及 NSIS 打包。`49248074666` 三個 job 全數通過，共 229 個測試（核心 217 個、Windows 12 個），並編譯 macOS App、iOS App、Widget 與 iOS 模擬器測試目標。iOS 測試尚未執行。
- 每次 CI 約 4–8 分鐘。公開儲存庫使用標準 GitHub 託管 runner（含 macOS）不計分鐘數。[GitHub Actions 計費](https://docs.github.com/en/billing/concepts/product-billing/github-actions)

### 11.4 安裝方式

**macOS（僅限 Apple Silicon）**

以下檔名適用於更名後的建置。

1. 登入 GitHub 帳號，在 **Actions → Build** 開啟成功的執行紀錄，從 **Artifacts** 下載 `HamsterNut-macOS.zip`。也可試用 `gh run download <run-id>`，此指令通常會自動解壓縮 ZIP。如果 CLI 無法下載直接上傳的產物，請從 GitHub 執行頁下載。[GitHub CLI 手冊](https://cli.github.com/manual/gh_run_download)、[CLI 相容性追蹤](https://github.com/cli/cli/issues/13012)
2. 若下載的是 ZIP，解壓縮一次。把 `HamsterNut.app` 移到「應用程式」（`/Applications`）。
3. CI 產物採 ad-hoc 簽章，尚未經 Apple 公證。在終端機清除該 App 的隔離屬性，再從 Finder 開啟。

   ```sh
   xattr -dr com.apple.quarantine /Applications/HamsterNut.app
   ```

**iOS／iPadOS**

CI 只編譯模擬器版本，真機安裝須在 Mac 上用 Xcode 建置。在 `Notepad` 與 `NotepadWidget` 的 **Signing & Capabilities** 為兩個 target 選擇同一個 **Personal Team** 和同一個 App Group（預設為 `group.com.local.notepad.ios`）。若 Personal Team 無法配置 App Group，Widget 真機驗收需使用可配置該群組的團隊。Personal Team 簽署描述檔 7 天後到期，屆時從 Xcode 重新建置並安裝。操作步驟見 [iOS 建置說明](../apps/ios/README.md)。[Apple 帳號與 Personal Team 說明](https://developer.apple.com/help/account/basics/about-your-developer-account)

App Store、TestFlight 與 macOS 公證需加入 Apple Developer Program（US$99／年）。[Apple Developer Program](https://developer.apple.com/programs/)

**Windows**

更名後的 NSIS 安裝程式為 `HamsterNut_0.1.0_x64-setup.exe`。建置與下載方式見 [Windows README](../apps/windows/README.md)。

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
| 2026-12-01 | 定案 Vault（單一、自選位置）、ULID 檔名＋front matter、UTF-8＋LF、圖片依筆記分資料夾、手動清理未用圖片、會同步的垃圾桶 |
| 2026-12-01 | 定案帳密存放（系統鑰匙圈）、同步頻率（5 秒＋5 分鐘）、設定頁四個分頁、衝突提示＋手動合併；不做快速切換筆記 |
| 2026-12-01 | 全文一致性整理：設計決定分成五類、補齊分層圖的模組、同步流程改為垃圾桶搬移、里程碑內容補齊 |
| 2026-12-02 | 加入 Mermaid 11.17.2（已核對 jsDelivr 雜湊），取代佔位檔 |
| 2026-12-02 | 取消 M5；Codex 接手缺陷修復。條件儲存及 macOS 分頁保護待編譯驗證，結束時儲存失敗保護仍待完成。 |
| 2026-12-02 | macOS Apple Silicon Release 已編譯並啟動；背景儲存、結束保護及 code box 邊界通過隔離測試。 |
| 2026-12-10 | 加入 iPhone／iPad App 設計、iOS 鑰匙圈及共用 XCFramework 的三個 Apple 平台 slices。 |
| 2026-12-12 | 筆記本改為 App 內分類：筆記平放在根目錄、front matter `notebook` 記筆記本 ULID、筆記本存在 `.notebooks/`；舊資料夾一次性移轉；筆記本檔案衝突以最後同步者為準；標籤延後（M7） |
| 2026-12-12 | M7 交叉審查修正：移轉不搬檔案、筆記本 ID 由資料夾路徑決定（多裝置結果一致）、每台裝置只移轉一次；刪除筆記本在核心一次完成；搬移只改 `notebook` 那一行；FFI 合併為 `list_vault` |
| 2026-12-13 | 依賴升級至最新版：UniFFI 0.33、rusqlite 0.44；GitHub Actions 改用 checkout／upload-artifact v7。 |
| 2026-12-13 | 補上手動 CI、macOS 產物下載安裝、iOS 真機部署與 Swift 語言模式說明；更新 M3、M6、M7 編譯進度及 macOS 編輯器、拖曳與鍵盤操作的實機驗收項目。 |
| 2026-12-13 | M8 新增 macOS 左欄捷徑（3.8）、`todo` crate、待辦清單筆記 `todo: true`（5.7）、每日筆記 `daily:` 與索引 schema v4。 |
| 2026-12-13 | 新增 iOS Todo 畫面與互動 Widget、App Group 快照和待處理佇列（10.4）；M9 |
| 2026-12-13 | App 介面（含錯誤訊息、預設名稱與日期格式）改為全英文：App 顯示名稱 `Notepad`、左欄捷徑 `All Notes`／`Kanban`／`Todo`／`Calendar`、看板預設欄 `To Do`／`In Progress`／`Done`、預設待辦標題 `Todo`、未分類 `Unfiled`、衝突副本 `<title> (conflict YYYY-MM-DD)`（衝突辨識亦相容舊版 `(衝突 YYYY-MM-DD)`）。 |
| 2026-12-13 | 記錄 M8、英文介面及 M9 已完成交叉審查，尚未建置或測試。補充 iOS App 與 Widget 的共同簽署及 App Group 設定。 |
| 2026-12-14 | 實作 Windows 第一階段與手動 CI 打包流程。 |
| 2026-12-14 | 完成 Windows 第二階段（WebDAV／本機資料夾同步）與第三階段（Kanban、Todo、Calendar）。CI `49216599730` 與 `49248074666` 均完成 Windows 檢查、測試與 NSIS 打包，待實機驗收。 |
| 2026-12-14 | 新增 macOS／Windows 垃圾桶逐筆永久刪除、三平台 wiki 連結與 `Linked from`、HTML／PDF 匯出、iOS 看板與行事曆，以及不區分大小寫檔案系統的單檔純大小寫更名同步。macOS 的 Inline Code 改用 ⇧⌘I，HTML 匯出用 ⇧⌘E。`66cf5d4` 及後續三筆修正通過 CI `49248074666`（三個 job、229 個測試），待實機驗收。 |
| 2026-12-15 | App 顯示名稱改為 `HamsterNut`（macOS／iOS 的 `PRODUCT_NAME` 與顯示名稱、Widget、Windows `productName` 與視窗標題）。更名後的產物為 `HamsterNut-macOS.zip`、`HamsterNut.app` 與 `HamsterNut_0.1.0_x64-setup.exe`。沿用 Swift 模組 `Notepad`、Xcode target／scheme `Notepad`／`NotepadWidget`／`NotepadTests`、Bundle ID `com.local.notepad*`、App Group、鑰匙圈 service `notepad`、URL scheme `notepad`、Windows Vault `%USERPROFILE%\Documents\Notepad`、`notepad-*` crates 與 `echoapus/notepad`。新圖示是暖杏色底板上的倉鼠，抱著印有白色 Markdown `#` 的橡實，由 `resources/icon/make_icon.py` 產生（見 11.2）。 |
| 2026-12-15 | iOS 新增筆記改為立即建立 `Untitled Note`、開啟並聚焦內文末端；筆記畫面更多選單可重新命名。此變更尚未建置或執行測試。 |
| 2026-12-15 | iOS 筆記列表新增標題搜尋與 `All Notes` 平面列表；共用筆記列操作，清除搜尋後保留筆記本展開狀態。筆記操作改由列表呈現，無有效修改時間時省略日期。此變更尚未建置或執行測試。 |
| 2026-12-15 | iOS Calendar 新增每日筆記開啟／建立、當日已完成與未完成待辦及勾選復原，月曆以不同形狀與輔助使用文字標出每日筆記、筆記活動及未完成到期待辦。此變更尚未建置或執行測試。 |
| 2026-12-15 | macOS／Windows 新增 `Quick Open…`（⌘O／Ctrl+O）：最多列出 50 筆，標題依完全、開頭、詞首、包含、依序子序列比對，無查詢時依修改時間排序；顯示筆記本並沿用分頁開啟流程。此變更尚未建置或執行測試。 |
| 2026-12-15 | 三平台文字編輯器同步期間持續接受輸入與格式操作，延後寫檔並在同步結束後對磁碟變更進行三方合併；組字時延後重載，iOS 背景草稿另存於 Vault 外並於啟動時復原；核心新增 `merge_note_text`。此變更尚未建置或執行測試。 |
| 2026-12-15 | 核心新增掃描式全文搜尋；macOS、iOS、Windows 的既有搜尋欄顯示標題、筆記本與摘要，約 200 毫秒防抖並捨棄過期結果；macOS／Windows 可用 ⌘⇧F／Ctrl+Shift+F 聚焦。此變更尚未建置或執行測試。 |
| 2026-12-15 | 三平台編輯器輸入 `[[` 時提供筆記標題補全，編輯模式也顯示 `Linked from`；`backlinks` 掃描期間不再占用核心鎖，讀不到的筆記略過。此變更尚未建置或執行測試。 |
| 2026-12-15 | Windows 新增鍵盤快捷鍵（新增筆記／看板、關閉／重開／切換分頁、側邊欄、編輯器字級）、可收合側邊欄與 `Settings` 對話框，並以 App 內對話框取代瀏覽器的輸入與確認視窗；看板在對話框開啟期間改變時拒絕套用。此變更尚未建置或執行測試。 |
| 2026-12-15 | 三平台筆記選單新增 `Pin`／`Unpin`（front matter `pinned: true`），釘選的筆記在筆記本、`All Notes` 與空白查詢的 `Quick Open…` 中排在最前；索引 schema v5 原地移轉。此變更尚未建置或執行測試。 |
| 2026-12-15 | 三平台新增 `Outline`：核心 `note_outline` 列出標題，編輯模式將游標移到標題，預覽模式捲到對應標題。此變更尚未建置或執行測試。 |
| 2026-12-17 | 三平台調整 Default 暖色配色、強調色、編輯器預設字級與行距，以及共用預覽的字級和行高，並加入預設主題的文字對比測試。此變更尚未建置或執行測試。 |
| 2026-12-17 | 核心新增 `NoteSummary.excerpt`，索引 schema v6 原地移轉 v3 至 v5 並保留同步狀態。此變更尚未建置或執行測試。 |
| 2026-12-17 | macOS 左欄改採暖色平面清單，頂端選單切換清單及管理筆記本，筆記列顯示修改日期與摘要，底部 `More` 收納捷徑。此變更尚未建置或執行測試。 |
| 2026-12-17 | macOS 編輯區改用右上角 `More Actions` 與 `Format` 選單，分頁列於至少兩頁時顯示，狀態列只顯示同步警示，空畫面加入倉鼠插圖。此變更尚未建置或執行測試。 |
| 2026-12-17 | macOS 編輯器完成文字選取後顯示浮動格式列，沿用現有格式指令、復原與儲存流程。此變更尚未建置或執行測試。 |
| 2026-12-17 | iOS／iPadOS 筆記列表改為暖色平面列表，頂端選單切換筆記本，`More` 收納捷徑，右下角可新增筆記。筆記列顯示日期與摘要，底部只顯示同步警示。此變更尚未建置或執行測試。 |
| 2026-12-17 | iOS／iPadOS 將搜尋欄移到列表標題下方，依核心相關性顯示結果，新增筆記按鈕改用方框鉛筆圖示。iOS 與 macOS 在新搜尋完成前保留上一批命中與摘要。此變更尚未建置或執行測試。 |
| 2026-12-17 | iOS／iPadOS 筆記畫面簡化導覽列，將釘選與匯出收入 `More Actions`，統一編輯與預覽留白，調整鍵盤格式列順序、按鈕尺寸及看板配色。此變更尚未建置或執行測試。 |
| 2026-12-17 | Windows 左欄改採暖色平面清單，頂端選單切換清單、管理筆記本及排序，筆記列顯示當地修改日期與摘要，底部 `More` 收納捷徑、設定及同步操作。此變更尚未建置或執行測試。 |
| 2026-12-17 | Windows 編輯區改用右上角操作列與選取格式列，至少開啟兩個分頁才顯示分頁列。編輯欄置中，平時隱藏狀態列，空畫面加入倉鼠插圖。此變更尚未建置或執行測試。 |
| 2026-12-17 | macOS 預設隱藏並保護已閉合的筆記屬性，於正文上方提供標題欄，預覽省略重複標題。核心提供正文的 UTF-16 起點，條件儲存保留未改動的 front matter。此變更尚未建置或執行測試。 |
| 2026-12-17 | macOS 標題提交失敗後可直接按 Return 重試，改名成功或重載筆記時會清除暫留的標題。將純文字拖入結束分隔線後沒有換行的空筆記時，編輯器會補上換行再插入正文。此變更尚未建置或執行測試。 |
| 2026-12-17 | iOS／iPadOS 編輯器預設隱藏並保護已閉合的筆記屬性，提供可編輯的標題欄，新筆記選取標題，預覽省略重複標題。此變更尚未建置或執行測試。 |
| 2026-12-17 | iOS／iPadOS 在改名流程完成後才將焦點移到正文，短暫重試標題聚焦，並在筆記重載、解決衝突或改名後清除暫留的標題。此變更尚未建置或執行測試。 |
| 2026-12-17 | Windows 編輯器預設隱藏已閉合的筆記屬性，將正文的 UTF-16 位置對應至完整原文，並提供可編輯的標題欄。新筆記選取標題，預覽省略重複標題。此變更尚未建置或執行測試。 |
| 2026-12-17 | Windows 切換至預覽或看板時提交標題，捨棄空白標題及採用磁碟版本時的標題草稿。看板的 `More actions` 顯示整份筆記的字數。此變更尚未建置或執行測試。 |

---

## 13. Windows

Windows App 第一至三階段已實作並通過 CI 建置與 NSIS 打包，尚未在 Windows 實機執行。程式碼位於 `apps/windows/`，採獨立 Cargo workspace，Rust 核心的 Linux CI 不需要 Tauri 系統函式庫。

- `src-tauri/` 以 Rust library 方式直接呼叫 `notepad-ffi`，沿用 [FFI 契約](FFI.md)。Vault 固定開在 `%USERPROFILE%\Documents\Notepad`，檔案作業透過 Tauri 背景執行緒執行。
- `ui/` 以 Trunk 建置 Leptos CSR（`wasm32-unknown-unknown`）。介面透過 Tauri invoke 與後端交換 `api/` 的 serde 資料，編輯範圍以 UTF-16 表示。分頁順序及模式儲存在 WebView2 的 localStorage。後端條件儲存比較最近讀取的磁碟內容，Vault 監看事件會重新整理清單並提示處理仍有本機編輯的衝突。
- 編輯器的輸入區與上色圖層預設只顯示正文。`More Actions → Show Note Properties`／`Hide Note Properties` 切換完整原文，分頁、條件儲存及合併一律使用完整 Markdown。正文上方的標題欄沿用改名流程，Enter 提交並聚焦正文，失去焦點（包括切換至預覽或看板）也會提交，Esc 還原。空白標題草稿會還原為目前標題，關閉分頁或 App 繼續依原有流程儲存。選擇 `Use disk version` 會一併捨棄標題草稿。新筆記選取標題，正文的第一個標題相同時，編輯與預覽均省略額外標題。此變更尚未建置或執行測試。
- 預覽在 iframe 載入 Tauri 的 `notepad` 自訂 scheme（Windows 上為 `http://notepad.localhost`）。共用 HTML、CSS 與 Mermaid，保留內嵌腳本的 CSP 雜湊。本機圖片經過相對路徑檢查及解析符號連結後的 Vault 範圍檢查。
- 第一階段支援筆記本、分頁、Markdown 編輯與預覽、主題、垃圾桶還原與清空。後續已加入逐筆永久刪除、wiki 連結與反向連結、HTML 匯出及預覽列印。
- 第二階段提供 WebDAV 與本機資料夾同步。設定儲存在與主題、分頁相同的 WebView2 localStorage，WebDAV 密碼由核心存入 Windows Credential Manager。設定可調整自動同步、週期與大量刪除門檻。
- 啟動時先載入本機筆記，再嘗試同步。左欄 `More → Sync Now` 或 Ctrl+Shift+S 可立即同步，自動同步由核心排程。手動同步和關閉前先存檔。關閉視窗時，分頁存檔成功後最多等待 10 秒讓同步完成，再次要求關閉可略過剩餘等待。自動同步期間暫停 autosave，完成後以 Vault 監看和條件式存檔流程重新比對開啟的分頁。
- 同步狀態列只在失敗、離線、發現衝突或有待確認的刪除時顯示。上次同步時間可在 `Sync Settings` 查看。大量刪除時暫停排程，顯示兩端缺少的檔案數，並將確認指紋原值傳回核心。衝突副本與原始筆記可由清單開啟。
- 左欄預設為 `All Notes`，頂端選單可切換筆記本或 `Unfiled`、管理筆記本及依標題、建立日期或修改日期排序。平面清單釘選優先，第二行顯示本機日期（`Today`、`Yesterday` 或短日期）與摘要。全文搜尋跨筆記本，沿用相關性排序及命中摘要。新增筆記與看板使用所選筆記本，未選筆記本時歸入 `Unfiled`；所選筆記本消失後回到 `All Notes`。底部 `More` 收納 `Kanban`、`Todo`、`Calendar`、`Trash`、`Settings`、`Sync Settings` 與 `Sync Now`，展開狀態儲存於 localStorage。
- 開啟至少兩個分頁才顯示分頁列，Todo 與 Calendar 也計入。側邊欄開關隨時可用。編輯區右上角提供 `Outline`、模式切換與 `More actions`，選單收納插入、格式、HTML 匯出、列印、釘選、字數與儲存狀態。仍有未存草稿時可用 `Save Now`，磁碟變更提示保留草稿處理選項。
- 滑鼠或鍵盤選取文字約 150 毫秒後，在編輯區上方中央顯示格式列。可按 Tab 移入格式列。輸入、捲動、按 Esc、焦點離開編輯區、切換模式或分頁以及開始組字時會關閉格式列。文字欄置中，上色覆層與輸入區共用排版。未開啟筆記時顯示倉鼠插圖及 `New Note`。
- Todo 與 Calendar 捷徑開啟可隨工作階段還原的分頁。Kanban 筆記預設以看板開啟，可切換到 Markdown 編輯。欄與卡片的變更由 FFI 純函式產生，再依畫面使用的筆記版本做條件儲存。
- Todo 彙總 Vault 內所有待辦清單筆記，可設定到期日、編輯、勾選與復原刪除。新增項目寫入建立時間最早的待辦清單筆記，Vault 內沒有清單時才在 Unfiled 建立 Todo 筆記。自動建立須等同步閒置且已設定的同步目標完成首次同步。同步閒置時，使用者可直接按 Add 新增項目。Calendar 採本機時區的 Gregorian 行事曆，週一為首日，以英文顯示每日筆記、筆記活動和到期待辦。每日筆記由 FFI 開啟或在 Unfiled 建立。
- 看板與待辦變更沿用既有的同步暫停及存檔流程，成功寫入後由核心套用五秒延遲同步排程。

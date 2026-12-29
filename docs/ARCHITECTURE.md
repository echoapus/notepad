# 筆記 App 架構文件

> 來源：`RFP.md` 與設計討論｜更新日期：2026-12-21｜用途：個人自用
>
> 目錄：1 概述｜2 設計決定｜3 介面與編輯體驗｜4 分層架構｜5 資料結構｜6 關鍵流程｜7 macOS 介面｜8 風險與對策｜9 驗收重點｜10 iOS／iPadOS｜11 開發與發佈｜12 變更紀錄｜13 Windows

---

## 1. 概述

HamsterNut 是一款跨 macOS、iOS／iPadOS 與 Windows 的 Markdown 筆記 App。

- **平台**：macOS、iOS／iPadOS（見第 10 節）、Windows（2026-12-20 恢復開發，見第 13 節）
- **核心**：Rust，所有邏輯只寫一次
- **介面**：Apple 平台使用 SwiftUI，Windows 使用 Tauri 2 與 Leptos
  - 編輯模式：原始 Markdown 加語法上色，搭配格式指令與快捷鍵
  - 預覽模式：按按鈕切換，顯示渲染後的結果
- **資料**：純 `.md` 檔，使用者擁有自己的檔案
- **同步**：WebDAV，支援自動三方合併；macOS 與 Windows 另支援本機資料夾同步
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
| 鑰匙圈套件範圍 | macOS 與 Windows 使用 `keyring`（Windows 預設啟用 `windows-native-keyring-store`）；iOS 使用 `keyring-core` 與 `apple-native-keyring-store` 的受保護儲存區；其他平台回傳「不支援」 | 各支援平台使用系統帳密儲存區 |

### 2.2 編輯與介面

| 項目 | 決定 | 理由 |
|---|---|---|
| 編輯模式 | 原始 Markdown＋語法上色＋格式指令與快捷鍵 | 好讀、好操作，不用記 Markdown 語法 |
| 介面語言 | macOS、iOS、Windows、共用預覽、Rust 錯誤訊息與 CLI 輸出使用英文。App 顯示名稱為 `HamsterNut` | 各平台的 App 標籤、選單、預設名稱與日期顯示一致 |
| 看板 | 一般 Markdown 筆記以 front matter 的 `kanban: true` 標記。欄是 `##` 標題，卡片是欄內的頂層待辦項目。新看板的初始欄名可自訂，預設為 `To Do`、`In Progress`、`Done` | 沿用筆記的編輯、儲存與同步流程 |
| 行事曆與每日筆記 | 每日筆記以 front matter 的 `daily: YYYY-MM-DD` 標記。行事曆顯示筆記活動及每日筆記 | 沿用筆記的編輯、儲存、同步與三方合併。各平台介面見 3.8、10.2 與第 13 章 |
| 預覽模式 | 按按鈕切換；Rust 把 Markdown 轉成 HTML，放進 webview 顯示 | App 與 CLI 共用 HTML／CSS |
| 流程圖／Mermaid | 用 Mermaid，在預覽用的 webview 裡直接渲染 | 不需要額外的渲染流程 |
| Code box | 程式碼區塊以方框顯示、依程式語言上色、語言標籤、複製按鈕 | 寫技術筆記時容易閱讀 |
| 主視窗 | 兩欄（筆記清單＋編輯區）＋分頁；macOS／Windows 採筆記本樹狀列表，iOS 採平面列表；限制行寬置中；狀態提示僅在需要注意時出現 | 見 3.4 |
| 外觀 | 淺色／深色／跟隨系統＋可選配色主題 | 見 3.5 |
| 設定頁 | macOS 分頁為 `Sync`、`Appearance`、`Editor`、`Notes Folder`；iOS 為單頁分區；Windows 分頁為 `Appearance`、`Editor`、`Notes Folder`、`Sync` | 見 3.6、10、13 |
| HTML／PDF 匯出 | 三個平台均可匯出 HTML。macOS 與 Windows 使用列印對話框存成 PDF，iOS 使用分享面板 | 見 6.3、6.3.2 |
| 快速切換筆記 | macOS／Windows 提供 `Quick Open…`（⌘O／Ctrl+O）；依標題比對排序並開在分頁 | 鍵盤可快速找到筆記 |

### 2.3 資料與儲存

| 項目 | 決定 | 理由 |
|---|---|---|
| 儲存格式 | 純 `.md`＋本機 SQLite 索引 | 檔案可攜；索引可重建 |
| Vault | 一個筆記資料夾。macOS 由使用者選擇，可在設定中更換；iOS 固定為 `Documents/Notes`，Windows 預設為 `%USERPROFILE%\Documents\Notepad`，可在設定中更換 | 簡單；對應一組同步設定 |
| 筆記檔名 | ULID，例如 `01JE8Z3KXQ7M2T5V9B4N6R8WCD.md`；建立後永不改變 | 不重複、含建立時間可排序；改標題不影響同步 |
| 標題與建立時間 | 存在檔案開頭的 front matter（`title`、`created`） | 檔案系統的建立時間在同步後不可靠 |
| 筆記本 | App 內的分類，不對應實體資料夾：新筆記建在 Vault 根目錄，舊筆記可留在原資料夾，位置不影響分組；front matter 的 `notebook` 記筆記本 ULID；每個筆記本是 `.notebooks/<ULID>.md` 一個小檔（見 5.3） | 改名只改一個檔案；搬移只改一篇筆記的一行；同步衝突最少（參考 Joplin） |
| 標籤 | 暫不做；之後在 front matter 加 `tags` | 先解決筆記本 |
| 換行與編碼 | 一律 UTF-8（不加 BOM）＋LF；讀到 CRLF 或 BOM 時自動轉換 | 避免三方合併把每一行都當成有修改 |
| 圖片存放 | `assets/<筆記ULID>/<檔名>.<副檔名>` | 預設使用 ULID，亦可用日期時間或筆記標題；刪除筆記時可一起處理 |
| 未使用的圖片 | 設定中的 `Clean Up Unused Images…` 列出清單，確認後移到垃圾桶 | 不會在編輯途中誤刪 |
| 刪除與救回 | Vault 內建 `.trash/` 並參與同步。macOS 與 Windows 可救回或逐筆永久刪除，超過 30 天的項目啟動時自動清理 | 防止誤刪經同步擴散 |

### 2.4 同步

| 項目 | 決定 | 理由 |
|---|---|---|
| 同步方式 | WebDAV；macOS 與 Windows 另支援 `Local Folder` | 支援遠端伺服器與本機資料夾 |
| 衝突處理 | 自動三方合併，同一段衝突時另存衝突副本。缺少共同基準時，內容相同則記為已同步，內容不同則另存衝突副本 | 保留兩端的不同內容，避免切換遠端後為相同檔案建立副本 |
| 衝突提示 | 需要注意時顯示狀態提示＋手動合併，不做左右比對畫面 | 最簡單；個人使用很少衝突 |
| 同步頻率 | 停止輸入 5 秒後；定期檢查遠端（預設 5 分鐘，可在設定改為 1–60 分鐘）；另可手動 | 及時又不浪費流量 |
| 同步中的文字編輯 | 三平台文字編輯器可繼續輸入、格式化與復原；同步期間延後自動儲存，結束後以編輯器已儲存版本、草稿、磁碟版本三方合併，乾淨合併再條件式寫入，衝突保留草稿。輸入法組字結束後才套用磁碟內容；iOS 背景或離開畫面時在 Application Support 暫存延後儲存的草稿，啟動時復原。macOS 看板沿用同一流程，同步期間可繼續編輯，合併遠端變更後清除看板的復原紀錄。其他平台的看板，以及每日筆記建立等 Vault 修改仍受同步鎖保護 | 避免輸入中斷與覆蓋已同步內容 |
| 大量刪除告警 | 刪除的檔案數與其占已同步檔案的比例都達到門檻時先暫停，分別顯示本機與遠端缺少的檔案數，讓使用者選擇還原、繼續刪除或暫停本次同步。兩項門檻皆可設定，預設為 1 個檔案與 30%。已同步檔案數排除 `.trash/`，移動不計入刪除。確認綁定缺少檔案的路徑與所在端，範圍變動且仍達兩項門檻時重新詢問；選擇還原時只要範圍變動就重新詢問 | 防止遠端或本機被清空時把刪除擴散到另一端，也避免舊確認套用到新的刪除範圍 |
| 帳密存放 | macOS 與 iOS 使用系統鑰匙圈（`service = "notepad"`、`account = "webdav:<username>@<url>"`）；Windows 使用 Windows Credential Manager（同一邏輯 account 經小寫 `%xx` 編碼以保留大小寫區別，編碼後超過 513 位元組上限時回傳明確錯誤） | 安全儲存帳密 |

### 2.5 開發與範圍

| 項目 | 決定 | 理由 |
|---|---|---|
| 程式碼結構 | 單一 git repo（見第 11 章） | 核心與介面維持一致 |
| 安裝方式 | macOS 下載 ad-hoc 簽章的 CI 建置，iOS／iPadOS 由 Xcode 簽署 App，Windows 以 NSIS 安裝程式交付，由 CI 手動觸發建置（見 11.4） | 個人自用 |
| 暫不做 | 端對端加密、iOS 快速切換筆記、Android | 第一版不需要 |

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
| 插入 | 圖片 | 選檔、貼上、拖入或選取照片 → 視設定縮圖、寫入 `assets/<筆記ULID>/` → 插入百分比編碼的相對 Markdown 圖片路徑 | — |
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
| Tab 鍵 | 在 code box 裡按 Tab 插入縮排，不會跳出編輯器；⇧Tab 減少縮排。macOS 在清單項目按 Tab 將整行縮排成下一層，⇧Tab 退回上一層 |
| Enter 鍵 | 啟用 Continue Lists on Return 時，換行保留上一行的縮排 |
| 自動補齊 | 啟用 Continue Lists on Return 時，在開頭圍欄後按 Enter，自動補上結尾圍欄並把游標放在中間 |

**預覽模式**

| 項目 | 行為 |
|---|---|
| 外觀 | 和編輯模式相同的圓角方框與上色主題 |
| 語言標籤 | 方框左上角 |
| `Copy` 按鈕 | 方框右上角，一鍵複製整段程式碼 |
| 長行 | 水平捲動，不自動換行 |

- 編輯和預覽用同一個 `syntect` 上色結果，兩邊的顏色一致
- 支援 `syntect` 內建的常用語言（Rust、Python、JavaScript、C#、Shell、JSON、YAML、SQL 等），Swift 使用自製語法（`core/crates/codehl/syntaxes/`）
- ` ```mermaid ` 不是一般的 code box：編輯時用專屬底色，預覽時畫成流程圖

### 3.4 主視窗（macOS）

兩欄版面由左側筆記本樹狀列表與右側編輯區組成。開啟兩個以上的分頁時，標籤顯示在編輯區上方。

```
┌────────────────────────┬───────────────────────────────────────────────┐
│ Notes            ⇅  ✎  │ [Meeting Notes ×] [Project Plan ×]            │
│ Search                 │                      [Outline] [👁] […]      │
│ Calendar  Kanban       │                                               │
│ ▾ Pinned           (1) │        # Meeting Notes                        │
│   Meeting Notes  12/18 │                                               │
│ ▾ Work             (2) │        Start with the Rust core.              │
│   Meeting Notes  12/18 │                                               │
│   Project Plan   12/17 │                                               │
│ ▸ Unfiled          (0) │                                               │
│                        │                                               │
│ 🗑 Trash               │                                               │
└────────────────────────┴───────────────────────────────────────────────┘
```

**左欄**
- 左欄採暖色背景。標題固定為 `Notes`，選單提供新增筆記本、`Sort By`、新增看板及在 Finder 顯示 Vault。樹狀列表依筆記本標題排序，有釘選筆記時在頂端顯示 `Pinned`，底端固定為 `Unfiled`。各筆記本顯示筆記數及展開狀態，筆記列顯示圖示、標題及本機短修改日期。釘選筆記同時出現在原筆記本及 `Pinned`，各組內依選取的標題、建立時間或修改時間排序。收合 ID 以 JSON 儲存於 UserDefaults，新筆記本預設展開。
- 點擊筆記本切換展開狀態並選取筆記本，點擊筆記開啟分頁並選取其筆記本。各處的 `New Note` 與 `New Kanban Board` 都在所選筆記本建立，未選筆記本時建立於 `Unfiled`。切換 Vault 或移除所選筆記本時清除選取。
- `Search` 以約 200 毫秒防抖搜尋所有筆記的標題與正文，暫時以平面命中列表取代樹狀列表並顯示摘要。新結果完成前保留上一批命中與摘要，僅在目前查詢完成且無命中時顯示 `No notes match`。⌘⇧F 聚焦搜尋，清除搜尋會回到樹狀列表。
- 筆記右鍵選單提供新增筆記或看板、改名、釘選、`Move to Notebook…`、在 Finder 顯示及移到垃圾桶。筆記本右鍵選單提供新增筆記、改名、合併與刪除，合併和刪除均須確認。刪除筆記本會將其筆記移到垃圾桶。筆記可拖曳到其他筆記本或 `Unfiled`，沿用移動筆記的儲存與同步流程。
- 樹狀列表使用 SwiftUI List 與 DisclosureGroup，支援方向鍵及 VoiceOver 的筆記本數量、展開與選取狀態，筆記列可用 Tab／空白鍵操作。
- 標題依系統語系排序，不分大小寫
- 搜尋框下方固定顯示 `Calendar`、`Kanban` 圖示捷徑（見 3.8）。底部固定顯示 `Trash` 與同步狀態圖示：正常、同步中、需要處理、未開啟各有不同圖示，停留時顯示狀態與上次同步時間，點擊開啟 `Settings → Sync`。同步超過約 0.5 秒時，圖示旁顯示 `Connecting…`、`Checking…` 或完成百分比（依檔案與資料夾數計算）；進度 15 秒沒有變化時改為橘色 `Waiting…`。停留提示與設定頁顯示完整進度及停留秒數。可用 ⌘＋\ 收合整個左欄。

**分頁標籤**
- 從筆記列表點筆記：如果已經開著就切過去，沒開就開新分頁
- ⌘＋W 關閉分頁，⌘＋⇧T 重開剛關掉的分頁
- 可以拖拉調整分頁順序；關閉 App 再開啟時，恢復上次開著的分頁
- 每個分頁記住自己的捲動位置，以及目前是編輯或預覽模式

**編輯區**
- 限制行寬，置中顯示（約 40 個中文字／80 個英文字寬），設定裡可以關閉
- 文字依視窗內的編輯區寬度換行，短筆記也填滿可視區；切換筆記後等版面配置完成，再恢復捲動位置
- Code box、表格、圖片可以比文字寬。編輯器首行上方留約 34 pt。
- 編輯與預覽右上角共用無分隔線的一列控制項，包括 `Outline`、編輯／預覽切換與 `More Actions`。看板筆記以同款圖示切換 `Kanban`／`Edit`／`Preview`。
- `More Actions` 收納插入（僅編輯模式）、改名、釘選、HTML／PDF 匯出、列印及已啟用同步時的 `Sync Now`，並顯示全文與選取字數及最後儲存時間。左右兩處改名前都先存檔，若有衝突則保留草稿。
- 標題欄置於正文上方，與正文共用置中欄寬，長標題自動換行。視窗標題顯示目前分頁的名稱。新建的 `Untitled Note` 選取標題；Return 提交並將游標移到正文開頭，失去焦點也會提交，Esc 取消。改名沿用先存草稿的流程，同步期間仍可編輯，筆記正在搬移或改名時停用。切換分頁、關閉分頁、更換筆記資料夾或結束 App 前也會先提交。結束 App 時若仍有改名失敗的標題草稿，顯示 `Quit without saving?` 讓使用者取消或確認捨棄。正文第一個標題與筆記標題相同時省略額外標題，預覽亦同。
- `More Actions → Show Note Properties`／`Hide Note Properties` 切換目前開啟的筆記屬性。預設以文字屬性折疊已閉合的 front matter，游標、選取及一般編輯限於正文。編輯器、UTF-16 位置、條件儲存與同步合併都使用完整原文。
- 未開啟筆記時顯示倉鼠插圖及 `New Note`。Vault 無筆記時顯示 `Nothing stashed yet`，其餘顯示 `No note open`。

**狀態提示（編輯區底部）**
- 只在同步失敗、離線、發現衝突、因大量刪除暫停同步，或筆記資料夾位於垃圾桶時顯示。點選提示可重試、查看衝突清單、處理待確認的刪除（見 3.7），或開啟 `Settings → Notes Folder`。

**筆記資料夾消失**
- 啟動時找不到筆記資料夾，會說明原因並顯示 `Choose Notes Folder` 畫面，不自動建立空資料夾。補回後須重新開啟 App 或重新選擇資料夾。
- 執行期間資料夾消失時停止同步並顯示相同畫面。新增、變更及切回 App 時重新檢查，補回後自動重新連線。
- 未存的文字與標題在下次開啟資料夾時寫回原筆記；原筆記不存在或已變更時，文字另存新筆記，只改標題的則捨棄。寫入失敗的內容留在記憶體，下次選擇資料夾時再試。仍有未存內容時，結束 App 前先詢問。

### 3.5 外觀主題

- 淺色／深色預設跟隨系統，設定裡可以固定成其中一種
- 另外提供幾組可選的配色主題（例如 Solarized、Nord），每組都包含淺色和深色版本
- 一個主題同時決定三件事的配色，保持一致：
  1. 編輯模式的 Markdown 語法上色
  2. Code box 的程式語言上色（`syntect` 主題）
  3. 預覽模式的 CSS
- 主題定義放在 Rust 核心（`theme` 模組），App 讀取同一份設定
- Default 淺色使用榛棕色，深色使用倉鼠橘。Apple App 透過共用資產目錄設定強調色，Windows 配合使用同一組暖色介面配色。核心主題測試涵蓋 Default 主題定義的文字與背景，對比至少為 4.5:1。
- 共用 Markdown 預覽內文預設 17 px、行高 1.85。macOS 編輯器預設 16 pt，行距選項為 1.6。iOS 預設 17 pt，內文行高約為字級的 1.8 倍。Windows 編輯器與上色覆層共用 16 px 字級、1.8 行高及約 80ch 的置中欄寬。已儲存的字級與行距設定優先。

### 3.6 設定頁（macOS）

| 分頁 | 項目 |
|---|---|
| `Sync` | 選擇 Off／WebDAV／Local Folder、連線設定、測試連線、登出、同步狀態；啟用同步後另有上次同步時間、同步週期、大量刪除門檻與立即同步 |
| `Appearance` | 配色主題、淺色／深色／跟隨系統、編輯器字型、字級、行距、行寬限制開關、預覽字型、字級及行寬 |
| `Editor` | 筆記預設開啟模式、Tab 寬度、自動儲存間隔、預設程式語言、輸入與貼上輔助、智慧引號、智慧破折號、拼字檢查、圖片縮小與檔名、看板設定 |
| `Notes Folder` | 目前位置、更換位置、`Back Up…`（見 5.7）、清理未使用的圖片、清空垃圾桶、`Reset HamsterNut…` |

三平台在 `Settings → Appearance`（iOS 為 Appearance 區段）提供獨立於編輯器的 `Preview Font`（System 預設／Serif／Monospace）、`Preview Font Size`（預設 17 px）及 `Preview Width`（Narrow 36em／Medium 預設 80ch／Wide 60em／Full）。iOS 的 Medium 保留既有閱讀欄寬 728 px（含左右邊距）。macOS 的 Medium 在預設字級下與編輯器預設欄寬相同（內文約 635 px），切換模式時左邊界不動。核心產生共用 CSS，套用至預覽與 HTML／PDF 匯出。

三平台在 `Settings → Editor`（iOS 為 Editor 區段）提供持久化設定。`Auto-Pair Brackets and Quotes` 預設開啟，成對插入括號、雙引號與反引號，可包住選取文字、越過相同結尾字元或以 Backspace 刪除剛插入的空配對；組字期間及字母或數字後的引號、反引號不自動配對。`Continue Lists on Return` 預設開啟，延續清單、待辦與引用標記，關閉時 Return 插入一般換行。`Typewriter Mode` 預設關閉，開啟時於輸入及移動游標時將游標所在行維持在可視區中央附近。

`Paste URLs as Links` 預設開啟，貼上單一 HTTP／HTTPS 網址時，將單行且非網址的選取文字包成 Markdown 連結。`Paste Web Content as` 預設 Markdown，使用 Rust 核心的 htmd 轉換剪貼簿 HTML；Plain Text 或轉換失敗、結果為空時使用剪貼簿純文字。HTML 內圖片保留原始網址。若無可貼上的文字，且剪貼簿另有圖片資料，沿用圖片匯入流程。貼上沿用各平台的文字編輯、復原及隱藏 front matter 保護流程；Windows 在非同步轉換回傳後確認原編輯目標仍有效。

三平台的 `Images` 區段提供 `Resize Large Images`（Off／1600 px／2400 px，預設 2400 px），以最長邊為上限，只縮小圖片。Apple（macOS／iOS）另提供 `Convert HEIC, TIFF and BMP to JPEG or PNG`（預設開啟，`@AppStorage("convertImagesForWindows")`）；開啟時，靜態 HEIC／HEIF／TIFF／BMP 即使未超過尺寸上限或 `Resize Large Images` 設為 `Off`，也會轉存為已轉正的 JPEG（品質 0.85，含透明通道時轉存 PNG）並移除中繼資料；關閉時僅於超過尺寸上限時縮小，否則保留原檔。Apple 使用 ImageIO，Windows 在 WASM 介面使用 WebView 的 ImageBitmap 與 Canvas；PNG 保留透明度，縮小的照片以 JPEG（品質 0.85）儲存，套用原始方向並移除中繼資料。GIF、SVG、WebP、動畫及多頁 TIFF 保留原檔，縮小或轉換失敗亦使用原檔。`Image File Names` 提供 Random（ULID，預設）、Date and Time（本地時間 `yyyy-MM-dd HH-mm-ss`）、Note Title；核心在 Vault 鎖內清理建議檔名、限制長度並以數字尾碼去重。圖片路徑以百分比編碼插入 Markdown。 `Clean Up Unused Images…` 與單張圖片移入垃圾桶僅處理檔名為 ULID 的圖片。Date and Time／Note Title 命名的圖片仍會隨筆記移入垃圾桶並正常同步。

- WebDAV：輸入伺服器網址、帳號、密碼；按 `Test Connection` 確認
- 設定同步目標後顯示 `Encryption` 區段，可啟用、解鎖、變更密碼、停用加密、接續中斷的轉換或忘記本機金鑰。啟用及停用時暫停自動同步，完成後恢復。
- 登出時一併刪除系統帳密儲存區裡的密碼
- `Reset HamsterNut…`（macOS）：確認後先存檔，移除目前同步帳號的 WebDAV 密碼並清除所有設定，然後結束 App，下次開啟回到選擇資料夾畫面。筆記檔案與同步端的資料不動；存檔或移除密碼失敗時不重設。筆記資料夾無法使用而有未存內容時，由使用者取消或確認捨棄

### 3.7 衝突提示

```
狀態提示（有待處理事項時）：                ⚠ 1 conflict   ← 點一下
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

### 3.8 左欄捷徑與 Trash（macOS）

搜尋框下方依序顯示 `Calendar`、`Kanban` 圖示按鈕。空間足夠時顯示文字，空間不足時只顯示圖示；各按鈕有工具提示、鍵盤操作及輔助使用名稱，選取時使用強調色與左欄選取底色。底部固定顯示 `Trash` 與同步狀態圖示。

| 捷徑 | 行為 |
|---|---|
| `Calendar` | 右側開啟「Calendar」分頁（同一時間只有一個），顯示月曆 |
| `Kanban` | 清除搜尋，樹狀列表只顯示看板筆記（`kanban: true`）及其筆記本，沿用 `Sort By`。再次點擊恢復完整樹狀列表。使用篩選圖示，與開啟分頁的 `Calendar` 區分 |
| `Trash` | 列出已刪除的筆記，可還原或永久刪除 |

**Calendar**
- 月曆：上方英文月份切換（如「‹ December 2026 ›」）與「Today」按鈕；週一開始；今天加框
- 每一天最多兩個小點：每日筆記（強調色）、當天建立或修改的筆記（灰色）
- 日期以本機時區計算：建立日期取 front matter `created` 換算成本機日期；修改日期取檔案修改時間
- 點某一天，月曆下方列出：
  1. 每日筆記：有就顯示並可開啟；沒有就顯示建立每日筆記按鈕
  2. 當天建立的筆記、當天修改的筆記（同一篇只列一次，標示建立或修改；已列為每日筆記的不再重複）
- 每日筆記是一般筆記：標題為日期（`2026-12-13`）、front matter `daily: 2026-12-13`、放在「Unfiled」。同一天有多篇時開啟建立時間最早的那篇

---

## 4. 分層架構

```
┌─────────────────────────────────────────────────────────────────┐
│ ① 介面層                                                        │
│   macOS：SwiftUI、NSTextView、WKWebView                           │
│   iOS：SwiftUI、UITextView、WKWebView                             │
│   Windows：Tauri 2、Leptos、WebView2                             │
├─────────────────────────────────────────────────────────────────┤
│ ② 綁定層                                                        │
│   core/ffi（UniFFI 0.33）→ Swift 綁定；Windows 直接連結          │
├─────────────────────────────────────────────────────────────────┤
│ ③ Rust 核心                                                      │
│   vault ─ markdown ─ highlight ─ codehl ─ format ─ theme ─ stats │
│   index ─ merge ─ sync ─ kanban ─ todo（每日筆記）               │
│   ＋ 預覽資源：preview.html / style.css / mermaid.min.js          │
├─────────────────────────────────────────────────────────────────┤
│ ④ 外部服務                                                       │
│                      WebDAV │ 本機資料夾                        │
└─────────────────────────────────────────────────────────────────┘
```

### 4.1 Rust 核心模組

| 模組 | 負責 | 主要套件 |
|---|---|---|
| `frontmatter` | 找出 front matter 的範圍、解析單行 YAML 值；其他模組共用 | — |
| `vault` | 讀寫筆記與 `assets/`；ULID 檔名；front matter 的 `title`、`created`、`notebook`、`pinned`；UTF-8＋LF 正規化與原子寫入；筆記本（`.notebooks/`）；垃圾桶（移入、救回、逐筆永久刪除、30 天清理）；找出未使用的圖片；監看檔案變更；ZIP 備份 | `ulid`（`std`）、`time`、`notify`、`percent-encoding`、`pulldown-cmark`、`zip`（`deflate-flate2`）、`flate2` |
| `index` | SQLite：筆記清單、標題、單行正文摘要、建立時間、修改時間、雜湊值、同步狀態、看板／每日筆記標記、所屬筆記本；可刪除重建 | `rusqlite` 0.44（`bundled`）、`time` |
| `todo` | 辨識每日筆記（`daily: YYYY-MM-DD`）及驗證日期 | — |
| `kanban` | 辨識看板筆記、解析與編輯欄及卡片、擷取卡片連結；保留原始 Markdown | `pulldown-cmark` |
| `merge` | 三方合併文字；產生衝突副本標題 `<title> (conflict YYYY-MM-DD)`，由 FFI 辨識 | `diffy` |
| `sync` | `RemoteStorage` trait；`LocalDirRemote`、`WebDavRemote`；同步引擎（`.notepad/base/`、journal 讓中斷後可接續）；單檔純大小寫更名；排程（5 秒延遲、可設定的週期）；`Credentials` 帳密存取 | `reqwest`、`rustls` 0.23.49（`ring`）、`quick-xml`、`httpdate`、`serde_json`、`keyring`（macOS、Windows）、`keyring-core` ＋ `apple-native-keyring-store`（iOS） |
| `markdown` | Markdown 轉 HTML（略過 front matter，支援 wiki 連結）；` ```mermaid ` → `<pre class="mermaid">`；code box（語言標籤＋複製按鈕，交給 `codehl` 上色）；相對路徑改成 `vault://`；原始 HTML 一律跳脫、`javascript:` 連結失效 | `pulldown-cmark` |
| `highlight` | 編輯模式上色區段與 code box 範圍，位置用 **UTF-16**；code box 內容交給 `codehl` | `pulldown-cmark`（`into_offset_iter`） |
| `codehl` | 依程式語言上色：上色區段（編輯）或 HTML（預覽）；語言清單 | `syntect`（`default-fancy`，純 Rust） |
| `format` | 浮動格式列及格式選單指令（切換式、最小替換範圍）；游標所在位置的格式狀態 | —（使用 `highlight` 的位置換算） |
| `theme` | 6 個 TOML 主題（default／solarized／nord × 淺／深）：Markdown 上色顏色、`syntect` 主題、預覽 CSS 變數 | `serde`、`toml` |
| `stats` | 字數統計（中文以字計、英文以詞計） | `unicode-segmentation` |
| `ffi` | 對外 API（`NotepadCore` 物件與獨立函式），規格見 `docs/FFI.md`；剪貼簿 HTML 轉 Markdown；`bindgen` 功能才編譯 `uniffi-bindgen`（只在 Mac 產生 Swift 綁定時用） | `uniffi` 0.33、`htmd` 0.8 |

預覽資源（`resources/`）：`preview.html`（`data-theme="light"`、`/*THEME_VARS*/`、`<!--BODY-->` 三個替換點；CSP 以 SHA-256 允許內嵌腳本，改腳本必須更新雜湊）、`style.css`（含 `@media print`）、`mermaid.min.js`（Mermaid 11.17.2，版本與雜湊見 `resources/README.md`）、`themes/*.toml`。由 App 與 CLI 共用，打包在 App 裡。

### 4.1.1 測試用 CLI（`core/cli`，執行檔 `notepad`）

| 類別 | 指令 |
|---|---|
| 資料 | `new <vault> <title> [notebook-id]`、`list <vault>`、`notebook <vault> [list\|new <title>\|rename <id> <title>\|rm <id>]`、`rename <vault> <id> <title>`、`rm <vault> <id>`、`trash <vault> [list\|restore <id>\|empty\|purge]`、`unused-images <vault> [--trash]` |
| 同步 | `sync <vault> <remote-dir>`（本機資料夾當遠端）、`sync-webdav <vault> <url> <user>`（密碼從環境變數 `NOTEPAD_WEBDAV_PASSWORD` 讀取） |
| 渲染 | `render <file.md> [-o out.html] [--theme <name>] [--dark] [--resources <dir>]`（輸出可直接用瀏覽器開啟的單一 HTML）、`highlight <file.md> [--theme <name>] [--dark]`、`stats <file.md> [start end]`、`format <file.md> <start> <end> <command> [arg]`、`themes [--resources <dir>]` |

CLI 的說明、輸出標籤及錯誤訊息使用英文。

### 4.2 模組相依關係

```
sync ──► merge ──► vault
  │                  ▲
  └────► index ──────┘
index ──► kanban、todo（每日筆記）
markdown ──► codehl、theme
highlight ──► codehl、theme
format ──► highlight（UTF-16 位置換算）
theme ··► codehl（僅測試）
vault、markdown、highlight、format、stats、todo、kanban ──► frontmatter（不相依其他模組）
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
├── 工作/                                  ← 使用者自行建立的資料夾（不影響分組，見 5.4）
│   └── 01JE7X…….md
├── assets/                                ← 圖片／附件
│   ├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD/         ← 依筆記 ULID 分資料夾
│   │   └── 01JE8Z5P…….png                  ← 圖片預設用 ULID 命名
│   └── 01JE9A0B1C2D3E4F5G6H7J8K9M/
├── .trash/                                ← 垃圾桶（會同步；30 天自動清空）
│   ├── 01JE7Y…….md                         ← 被刪除的筆記
│   └── assets/01JE7Y……/                     ← 連同它的圖片
└── .notepad/                              ← App 內部資料（不同步，可刪除重建）
    ├── index.sqlite                       ← schema v6，索引與同步狀態
    └── base/                              ← 上次同步的版本（三方合併用）
```

SQLite 索引只是快取：schema 版本較舊時直接重建，不做移轉；版本較新時回報錯誤。開啟索引時執行 `PRAGMA quick_check`，若 SQLite 回報 `SQLITE_CORRUPT`、`SQLITE_NOTADB` 或完整性檢查失敗，在 Vault 鎖內關閉並移除 `index.sqlite` 及其 `-wal`、`-shm`、`-journal` 檔案，再從 Vault 重建。已持有 Vault 鎖的呼叫端使用 `Index::open_locked`。忙碌、權限或 I/O 錯誤直接回報；不清除 `.notepad/base/` 及其他同步狀態。

列表刷新沿用路徑與修改時間相符的索引項目，其餘筆記逐檔讀取並更新 SQLite。沒有索引項目的檔案每次刷新時都會重新讀取。修改時間未變的內容或權限變更可能要到開啟筆記時才會發現。非 UTF-8、無法讀取及重複 ID 的檔案略過並以 Vault 相對路徑和原因回報；掃描中消失的檔案視為不存在。筆記本定義亦略過非 UTF-8 或無法讀取的檔案。相同 ID 以路徑層數最少者優先，同層數依路徑排序。索引與讀取、儲存、改名、移入垃圾桶共用此規則；若勝出的檔案無法讀取，其他副本也不會被選為操作目標。移入垃圾桶時若仍有同 ID 副本，保留共用圖片目錄。macOS 左欄及 iOS 筆記列表顯示可點開的略過檔案提示，macOS 可在 Finder 顯示該檔案。已略過的檔案修正或移除後，下次刷新即生效。

未使用圖片檢查、刪除或合併筆記本需要完整讀取所有筆記，遇到問題檔案時以含檔案路徑的錯誤中止。同步依路徑及位元組逐檔處理，非 UTF-8 檔案與重複 ID 副本均照常同步。讀取存在的本機檔案失敗時，同步中止並回報含路徑的錯誤，已完成的檔案保留同步結果。同步更新索引時遵守相同的 ID 選擇規則，無法解析的筆記不建立索引項目。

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
- `todo: true` 為一般自訂欄位，原樣保留
- `daily: YYYY-MM-DD`：該日的每日筆記（頂層 front matter 鍵，值可加引號與行尾 `#` 註解，見 3.8）
- `pinned: true`：釘選的筆記，列表中排在最前（頂層 front matter 鍵）
- 不認得的欄位原樣保留（例如其他 App 寫入的 `tags`）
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

### 5.4 資料夾裡的筆記

- 資料夾不對應筆記本。放在一般資料夾（不含 `assets/` 與 `.` 開頭的保留資料夾）裡的 `.md` 照常列出；front matter 沒有 `notebook` 時歸在 `Unfiled`，檔案留在原位
- App 新增的筆記一律建在根目錄
- `.notebooks/` 裡只有 front matter、內文空白的 `<ULID>.md` 才是筆記本

### 5.5 刪除與垃圾桶

- 刪除筆記：把 `.md` 和 `assets/<筆記ULID>/` 一起移到 `.trash/`，並記錄原本的路徑和刪除時間；所屬筆記本記在筆記的 front matter，跟著筆記一起進垃圾桶
- 救回：移回原本的位置；原位置的資料夾已不存在時放回 Vault 根目錄；原筆記本已刪除時顯示在「Unfiled」
- 逐筆永久刪除（macOS／Windows）：在 Vault 鎖內移除指定的垃圾桶筆記與隨附圖片，與清空垃圾桶共用操作日誌及永久刪除紀錄。獨立移入垃圾桶的未使用圖片由清空垃圾桶或到期清理處理
- 30 天自動清空：App 啟動時檢查
- `.trash/` 會同步，其他裝置也會收到移到垃圾桶的項目，可在 macOS 或 Windows 救回

### 5.6 清理未使用的圖片

- macOS 設定中的 `Clean Up Unused Images…` 會掃描每則筆記的 `assets/<筆記ULID>/`，列出沒有被引用且檔名為 ULID 的圖片
- 使用者確認後移到 `.trash/`（仍可救回）

### 5.7 備份

- macOS 與 Windows 的 `Settings → Notes Folder → Back Up…` 把整個 Vault 存成一個 ZIP，預設檔名 `HamsterNut-Backup-YYYY-MM-DD-HHMM.zip`。包含筆記、使用者資料夾、`assets/`、`.notebooks/`、`.trash/`；不含 `.notepad/`、系統檔案、符號連結與帳密
- 文字以 Deflate 最高等級壓縮，PNG、JPEG 等已壓縮的圖片直接存入。檔名為 UTF-8，修改時間以備份當下的時差換算成本地時間
- 開始前等同步結束並存檔。只在列出檔案與讀取筆記時取得 Vault 鎖，確保筆記用到的圖片都在清單內；讀取時也等進行中的同步結束；macOS 壓縮期間可以繼續編輯與同步；Windows 備份完成後恢復編輯與自動同步。之後有圖片等檔案被移走或刪除時，備份失敗並請使用者重試
- 先寫到目的地旁的暫存檔，逐一讀回檢查 CRC 後才取代目的檔。不接受 Vault 內的目的地，避免備份被同步或包進下一次備份
- 還原：解壓縮後在 macOS 以 `Change Location…` 或 Windows 以 `Change Notes Folder…` 選擇該資料夾。重新連接原本的同步時沒有共同基準，不會推斷刪除：備份後刪除的筆記會重新出現，內容不同的筆記另存衝突副本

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
1. 列出遠端檔案與 ETag（WebDAV 每個資料夾一次 PROPFIND）
2. 比對本機、遠端與 base/，把每個檔案分類：
   ├─ 兩邊都沒改 ─► 略過，不發請求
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

- 時機：App 開啟、切回前景（macOS 至少間隔 60 秒）、存檔 5 秒後、定期（預設每 5 分鐘，可設定）、手動選 `Sync Now`（macOS 位於 `More Actions`）
- `.notepad/sync-etags` 記錄每個檔案上次同步的遠端 ETag 與內容雜湊。遠端清單的 ETag 相同、雜湊符合 base/、本機內容也等於 base/ 時直接略過；其他情況都先以 GET（附 `If-None-Match`）重新確認遠端，再傳輸。上傳後記下伺服器回傳的強 ETag；伺服器沒有回傳，或清單沒有提供相同的 ETag 時，該檔案照樣以 GET 確認。同步中途失敗也會保存已取得的 ETag
- 同一時間只跑一個同步；同步中又有新修改時，結束後再跑一次
- 比對與合併前一律先轉成 UTF-8＋LF，避免換行差異造成假衝突
- 因為檔名永不改變，改標題在同步上只是一般的內容修改；刪除則是「移到 `.trash/`」，同步上就是檔案搬移
- 筆記本檔案（`.notebooks/*.md`）兩邊都改且三方合併衝突時**不另存衝突副本**（副本會變成多一個空的筆記本），改成保留本機版本並上傳，以最後同步的裝置為準
- 改筆記本名稱和搬移筆記改的是不同檔案，兩台裝置同時做也不會衝突
- 在 macOS、iOS 與 Windows 上，同步會對路徑逐字元套用單字元大寫對映（展開為多字元者如 `ß`、`ᾀ` 保留原字元）後再轉小寫，藉此檢查本機、遠端與 `.notepad/base/` 的所有路徑與上層資料夾（保留 `K`／`K`、`σ`／`ς`、`ᾀ`／`ᾈ` 等大小寫別名碰撞，同時維持 `straße` 與 `strasse` 區別）。單一檔案的上層路徑拼法完全相同，且基準只有一個舊檔名時，僅本機更名會請遠端搬移檔案，再更新基準（需遠端接受純大小寫搬移）；僅遠端更名會更新本機及基準；兩端都已使用同一個新檔名時只更新基準。更名依當前清單判定，本機與基準的中斷更名可從含目標檔名的暫存檔復原；若目的地已被佔用，保留暫存檔並中止。重新列出路徑後再合併內容，更名不計為刪除。資料夾更名、同端有多種拼法、一端已刪除、無法辨認唯一舊名或新名，以及新檔名的十六進位編碼超過 200 位元組時，仍以 `paths differ only by case` 錯誤中止同步

#### 6.4.1 同步加密

同步加密是可選的端對端加密功能，預設關閉，可於既有明文遠端上隨時啟用或停用。

- **威脅模型**：僅將 WebDAV 伺服器視為不可信。本機 Vault 維持明文 `.md` 檔案；上傳至遠端的檔案內容、檔名與資料夾結構一律加密，伺服器無法讀取檔案內容、檔名或資料夾名稱，但仍可看到金鑰檔中的狀態、KDF 參數與金鑰 ID，以及遠端物件數量、大小與變更時間。
- **演算法與參數**（`core/crates/sync/src/crypto.rs`，使用 `ring` 0.17、`argon2` 0.6、`zeroize`）：
  - **密碼派生 KEK**：採用 Argon2id（`m = 64 MiB` 即 `65536 KiB`、`t = 3`、`p = 1`、輸出 32 位元組、16 位元組隨機鹽值）。參數記錄在金鑰檔中，日後可調整。建立或更改密碼時須至少 12 個字元（Unicode scalar values）；解鎖時不限制長度。
  - **主金鑰（Master Key）**：32 位元組隨機值（`ring::rand::SystemRandom`），以 KEK 透過 ChaCha20-Poly1305（`ring::aead`）搭配 12 位元組隨機 nonce 封裝，AAD 為 `b"hamsternut key v1"`。主金鑰型別在 drop 時自動歸零（`zeroize`），不輸出至日誌或 `Debug`。
  - **子金鑰**：由主金鑰透過 HKDF-SHA256（`ring::hkdf`）派生，分別以 `b"hamsternut content v1"` 取得內容根金鑰，以 `b"hamsternut name v1"` 取得檔名金鑰。
  - **檔案內容格式**：`b"HNE1"`（4 位元組檔頭）｜32 位元組隨機鹽值｜ChaCha20-Poly1305 密文與認證標籤。每次寫入以 `HKDF(content root, salt)` 產生專屬單檔金鑰，因此 nonce 固定為 12 個 `0x00` 位元組仍屬安全；AAD 為明文相對路徑（UTF-8），可防止遠端檔案被調包到其他路徑。
  - **密碼片語產生**：`generate_passphrase()` 產生 6 個隨機單字或 24 個無歧義字元，提供至少 120 位元熵。
  - **抗量子特性**：所有對稱金鑰（KEK、主金鑰、子金鑰、單檔金鑰）皆為 256 位元，可抵抗量子搜尋攻擊（約具 128 位元安全性）；全程不使用非對稱公開金鑰演算法。
- **金鑰檔與遠端配置**：
  - 遠端根目錄放置金鑰檔 `hamsternut-key.json`，格式為 JSON，包含 `version`（`1`）、`state`（`"active"`｜`"encrypting"`｜`"decrypting"`）、`key_id`（16 位元組隨機十六進位字串）、`kdf`（`alg: "argon2id"`、`m_kib`、`t`、`p`、`salt` 的 Base64）、`nonce`（Base64）與 `wrapped_key`（Base64）。
  - 所有加密物件皆放在 `hamsternut-encrypted/` 底下；空資料夾以「結尾含 `/` 的路徑」對應成零長度的加密標記物件保存。
  - `EncryptedRemote<R>` 包裝既有的 `RemoteStorage`，透傳密文的 ETag，並將 `identity()` 設為 `<原 identity>#enc:<key_id>`，使加密狀態或金鑰變更時自動重設同步基準。
- **檔名加密（確定性、可逆、扁平化）**：
  - 將明文相對路徑以 `0x00` 補齊至 32 位元組的倍數。
  - 合成 nonce 取自 `HMAC-SHA256(name key, padded path)` 的前 12 位元組，再以 `ChaCha20-Poly1305(name key, nonce, padded)` 加密。
  - 將 `nonce || ciphertext` 轉為小寫、無補字元的 RFC4648 Base32 字串；若長度超過 200 字元，每 200 字元切段並以 `/` 連接（僅為避開長度上限，皆位於 `hamsternut-encrypted/` 之下）。
  - 解密時反向還原並去除尾端 `0x00`。相同路徑永遠對應相同的加密名稱。
- **在既有遠端啟用與停用（步驟與可續傳）**：
  - **啟用**：先寫入 `state = "encrypting"` 的 `hamsternut-key.json` → 將本機所有檔案加密上傳至 `hamsternut-encrypted/` → 刪除遠端上除 `hamsternut-key.json` 與 `hamsternut-encrypted/` 外的所有明文檔案 → 將金鑰檔 `state` 更新為 `"active"`。任一步驟中斷時，重跑即可接續完成。
  - **停用**：須先驗證密碼 → 將金鑰檔 `state` 設為 `"decrypting"` → 上傳明文檔案 → 刪除 `hamsternut-encrypted/` → 刪除 `hamsternut-key.json`。中斷後同樣可重跑續傳。
- **其他裝置的偵測與中止**：每次同步前都會先讀取遠端的 `hamsternut-key.json`。只要該檔存在，且本機沒有已解鎖的主金鑰，或本機記錄的 `key_id` 與遠端不符，同步會立即以鎖定錯誤（`EncryptionLocked`）中止，絕不覆寫或上傳明文。啟用流程先寫入 `hamsternut-key.json`，其他裝置看到後便會停止同步。
- **金鑰儲存位置**：解鎖後的主金鑰存於系統帳密儲存區（`Credentials`，`service = "notepad"`），帳號名稱為 `"encryption:<webdav account>"`。使用者可僅在本機移除主金鑰（`forget_sync_encryption_key`），不影響遠端資料。
- **忘記密碼的後果**：沒有密碼救援機制。一旦忘記加密密碼，遠端已加密的同步資料將無法復原（裝置上既有的本機明文檔案不受影響）。

---

## 7. macOS 介面

使用 SwiftUI 和 NSTextView 編輯筆記；TextKit 2 繪製 code box，WKWebView 顯示預覽，透過 UniFFI 呼叫 Rust 核心。

---

## 8. 風險與對策

| 風險 | 對策 |
|---|---|
| 上色效能 | 延遲合併輸入；必要時只重新解析修改段落 |
| UTF-8／UTF-16 位置換算 | 核心統一輸出 UTF-16 位置，測試涵蓋中文與 emoji |
| 三方合併誤判 | 條件儲存保護外部修改；以核心測試涵蓋合併情境 |
| 大量刪除擴散 | 達到檔案數與比例門檻時暫停同步，確認範圍變動時重新詢問 |
| Vault 備份與復原 | 筆記以純 Markdown 保存；使用者應定期備份 Vault |

---

## 9. 驗收重點

平台操作與安裝步驟維護於各平台 README。涉及既有 Vault 的同步、衝突處理或刪除時，先以 Vault 副本驗證並保留原始資料備份。

---

## 10. iOS／iPadOS

### 10.1 App 與資料

`apps/ios/` 使用 SwiftUI、UIKit 及 XcodeGen，以 Swift 5 語言模式編譯（見 11.1）。iPhone 和 iPad 使用同一個 App，最低支援 iOS／iPadOS 17。Vault 位於 App 的 `Documents/Notes`，可從「檔案」App 存取。啟動時清理超過 30 天的垃圾桶項目。

### 10.2 介面

- iPhone 和 iPad 共用兩欄 `NavigationSplitView`，iPhone 窄版面在列表與筆記間切換。App 記住上次開啟的筆記。
- 左欄使用共用暖色配色與單一平面列表。標題選單切換 `All Notes`、各筆記本與 `Unfiled`，並提供筆記本新增、改名及刪除。所選筆記本消失時回到 `All Notes`。右上角 `More` 收納 `Calendar`、`Kanban` 篩選及 `Settings`。右下角 `New Note` 在所選筆記本或 `Unfiled` 建立 `Untitled Note`，開啟後聚焦並選取標題。可下拉同步，列表底部只在同步離線、失敗、暫停或有衝突時顯示通往設定的提示。一般同步狀態與同步進度在設定中顯示。
- 筆記釘選優先，其餘依修改時間新到舊。筆記列顯示標題、修改日期（`Today`、`Yesterday` 或當地短日期）與單行摘要，VoiceOver 亦讀出筆記本。標題列下方的 `Search` 欄跨筆記本搜尋標題與排除 front matter 的正文，空白分詞採 AND、不區分大小寫，支援單字中文。搜尋依核心相關性排序，並在新結果完成前保留上一批命中與摘要。送出查詢會收起鍵盤，清除後回到原篩選。窄版列表隱藏導覽列，寬版保留系統側欄切換按鈕。筆記列可向右滑釘選或取消釘選，向左滑刪除、改名或搬移。操作提示與搬移面板由列表持有。
- 筆記導覽列沿用筆記底色，省略可見標題及分隔線，保留輔助使用與返回記錄的標題。眼睛與鉛筆按鈕切換預覽和編輯，`More Actions` 以省略號收納釘選、改名、HTML／PDF 匯出及其他筆記操作，匯出時原位顯示進度。看板筆記保留看板與文字切換，欄與卡片採暖色配色。
- 編輯器在正文上方固定顯示 27 pt 粗體標題欄，支援動態字級。Return 提交，等改名流程結束後再聚焦正文開頭；離開標題欄也會提交。改名先協調既有存檔流程，同步或編輯鎖定時停用。標題草稿由編輯器控制器持有，改名成功、重新載入或解決衝突時清除，延後提交時會核對磁碟上的原標題。正文第一個標題相同時，編輯與預覽省略額外標題。
- `More Actions → Show Note Properties`／`Hide Note Properties` 切換原文屬性。UITextView 保留含前置資料的完整文字，依 UTF-16 正文起點限制選取與編輯。載入、存檔、合併與復原草稿皆使用完整原文。
- 編輯和預覽的內文左右各留 24 pt，上方留 16 pt。寬版 iPad 將內文置中，編輯器及 Medium 預覽的內文寬度上限為 680 pt，預覽可另行調整行寬。鍵盤格式列採無分隔線的主題配色，所有按鈕至少 44 × 44 pt，依序顯示粗體、斜體、H1 至 H3、待辦、項目符號、編號、連結及其餘指令，並保留 wiki 連結建議和收起鍵盤按鈕。
- 筆記列表的 `More → Calendar` 以週一為首日，按本機日期顯示建立或修改的筆記及每日筆記標記，兩種標記有不同形狀及輔助使用說明。選定日期可開啟既有每日筆記，或在 `Unfiled` 建立；同日多篇時選建立時間最早的一篇。建立每日筆記遵守同步及 Vault 操作鎖定。
- 採單篇筆記畫面。圖片可在預覽中顯示；編輯時可貼上、拖入、選檔或從照片圖庫插入圖片。目前 iOS 介面沒有垃圾桶管理或直接列印功能。

### 10.3 iOS 平台差異

| 項目 | iOS／iPadOS |
|---|---|
| 編輯器 | SwiftUI 包裝 `UITextView`，用文字屬性套用上色與程式碼區塊背景，鍵盤上方的 `inputAccessoryView` 提供可橫向捲動的格式工具列 |
| 預覽 | WKWebView，與 macOS 共用預覽資源、頁面組合、連結判斷及 `VaultSchemeHandler` |
| 綁定 | 與 macOS 共用 UniFFI 產生的 Swift 綁定，Rust 函式庫使用對應的 iOS XCFramework slice |
| 同步 | 共用 `SyncController` 與 `SyncSettings`；回到前景時啟動，進入背景時停止排程 |
| 同步加密 | 設定同步目標後顯示 `Encryption` 區段，提供狀態、密碼解鎖及忘記本機金鑰；啟用、停用、變更密碼及接續轉換由桌面版處理 |
| 鑰匙圈 | `apple-native-keyring-store` 的受保護儲存區，由 `keyring-core` 存取 WebDAV 密碼 |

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
│   │   ├── frontmatter/
│   │   ├── vault/
│   │   ├── markdown/
│   │   ├── highlight/
│   │   ├── codehl/
│   │   ├── format/
│   │   ├── theme/
│   │   ├── stats/
│   │   ├── index/
│   │   ├── kanban/
│   │   ├── todo/           ← 每日筆記
│   │   ├── merge/
│   │   └── sync/
│   ├── ffi/                 ← 對外 API（UniFFI 0.33）；bin uniffi-bindgen（需 bindgen 功能）
│   └── cli/                 ← 開發與檢查用命令列工具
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
│   │       └── Shortcuts/   ← Calendar，以及與 iOS 共用的行事曆與日期邏輯
│   │           ├── CalendarDays.swift  ← 行事曆每天的內容，與 iOS 共用
│   │           └── VaultDates.swift    ← 日期邏輯，與 iOS 共用
│   ├── ios/                 ← iPhone／iPad App，共用 macOS 的綁定、同步、預覽頁組合、色碼解析及上述兩個 Shortcuts 檔案
│   │   ├── project.yml      ← XcodeGen 專案設定
│   │   └── Notepad/         ← AppModel、平面筆記清單、Calendar 畫面、Editor/、Preview/、設定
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
| macOS and iOS apps | `macos-15` | 以 `apps/macos/scripts/build-core.sh` 建置 Rust 核心、UniFFI Swift 綁定及 XCFramework，再用 XcodeGen 產生兩個 App 的 Xcode 專案。建置 macOS Release（`arm64`、ad-hoc 簽章），直接上傳 `HamsterNut-macOS.zip`，保留 14 天。iOS App 與 `NotepadTests` 只為模擬器編譯，CI 不會執行 iOS 測試 |
| Windows app and installer | `windows-latest` | 執行 Windows workspace 格式檢查、原生與 wasm32 Clippy、工作區測試及 `cargo tauri build`，再上傳 NSIS 安裝程式，於 **Actions → Build** 保留 14 天。 |

- 公開儲存庫使用標準 GitHub 託管 runner（含 macOS）不計分鐘數。[GitHub Actions 計費](https://docs.github.com/en/billing/concepts/product-billing/github-actions)

### 11.4 安裝方式

**macOS（僅限 Apple Silicon）**

1. 登入 GitHub 帳號，在 **Actions → Build** 開啟成功的執行紀錄，從 **Artifacts** 下載 `HamsterNut-macOS.zip`。也可試用 `gh run download <run-id>`，此指令通常會自動解壓縮 ZIP。如果 CLI 無法下載直接上傳的產物，請從 GitHub 執行頁下載。[GitHub CLI 手冊](https://cli.github.com/manual/gh_run_download)、[CLI 相容性追蹤](https://github.com/cli/cli/issues/13012)
2. 若下載的是 ZIP，解壓縮一次。把 `HamsterNut.app` 移到「應用程式」（`/Applications`）。
3. CI 產物採 ad-hoc 簽章，尚未經 Apple 公證。在終端機清除該 App 的隔離屬性，再從 Finder 開啟。

   ```sh
   xattr -dr com.apple.quarantine /Applications/HamsterNut.app
   ```

**iOS／iPadOS**

CI 只編譯模擬器版本，真機安裝須在 Mac 上用 Xcode 建置。在 `Notepad` 的 **Signing & Capabilities** 選擇 **Personal Team**。Personal Team 簽署描述檔 7 天後到期，屆時從 Xcode 重新建置並安裝。操作步驟見 [iOS 建置說明](../apps/ios/README.md)。[Apple 帳號與 Personal Team 說明](https://developer.apple.com/help/account/basics/about-your-developer-account)

App Store、TestFlight 與 macOS 公證需加入 Apple Developer Program（US$99／年）。[Apple Developer Program](https://developer.apple.com/programs/)

**Windows**

發行版 0.1.2-Beta 包含 macOS 版與 Windows 安裝程式，可從[發行頁面](https://github.com/echoapus/notepad/releases)下載 `HamsterNut_0.1.2_x64-setup.exe`。安裝程式未簽章，SmartScreen 可能顯示警告。CI 會在每次手動執行時建置 Windows 版，並於 **Actions → Build** 保留 NSIS 安裝程式 14 天；Windows 版已於 2026-12-22 通過初步實機驗收。從原始碼建置的方式見 [Windows README](../apps/windows/README.md)。

---

## 12. 變更紀錄

| 日期 | 變更 |
|---|---|
| 2026-12-17 | 更新 Default 主題配色、編輯器與預覽排版；新增筆記摘要索引欄位。 |
| 2026-12-18 | macOS（Calendar、Kanban）與 Windows（Todo、Calendar、Kanban）的捷徑移至左欄搜尋框下方的固定圖示捷徑列。 |
| 2026-12-18 | Windows 合併外觀及同步設定至單一 `Settings` 對話框，以分頁切換並記住本次工作階段的選擇。 |
| 2026-12-18 | 三平台新增自動成對括號與引號、Return 清單延續、打字機模式設定；Windows 顯示 Editor 分頁。 |
| 2026-12-18 | 三平台新增貼上網址為 Markdown 連結及網頁內容轉 Markdown 的設定，共用 Rust HTML 轉換；macOS 保留無文字時的剪貼簿圖片匯入。 |
| 2026-12-18 | 三平台新增圖片縮小及檔名設定，共用核心的安全檔名與去重邏輯；iOS 新增圖片選檔、照片圖庫、貼上和拖入，Windows 新增圖片貼上與拖入。 |
| 2026-12-18 | Apple 預覽新增原始圖片格式的 MIME 類型，iOS 改善圖片選檔及拖入的格式辨識，Windows 防止非圖片檔案拖入編輯器時觸發頁面導覽。 |
| 2026-12-18 | 三平台新增獨立預覽字型、字級及行寬設定，HTML／PDF 匯出沿用預覽設定。 |
| 2026-12-18 | macOS 與 Windows 左欄改為可展開的筆記本樹狀列表，加入釘選群組、記住收合狀態、筆記拖曳搬移及鍵盤導覽。 |
| 2026-12-19 | macOS 移除 Todo 捷徑、分頁及行事曆的到期待辦，`todo: true` 筆記維持一般筆記；iOS 與 Windows 的 Todo 不變。 |
| 2026-12-19 | macOS 看板在同步期間可繼續編輯，沿用文字編輯器延後儲存與同步後合併的流程。 |
| 2026-12-19 | 看板搬移或刪除卡片時只處理卡片及其縮排內容，後面的小標與段落留在原處（各平台共用）。同步執行緒異常中止時回報失敗，不再停在同步中。 |
| 2026-12-19 | macOS 筆記資料夾位於垃圾桶時警告並停止同步；同步期間可改標題及建立每日筆記；切回 App 觸發的同步至少間隔 60 秒；清單支援 Tab 縮排；在看板最後一欄新增的卡片依設定自動打勾；看板與預覽載入時使用主題背景；Quick Open 顯示無結果提示與 `Cancel`；移除沒有內容的 Help 選項與重複的切換分頁選項。 |
| 2026-12-19 | macOS 切換分頁、切換模式、關閉分頁、更換筆記資料夾及結束 App 前先儲存編輯中的標題；啟動時找不到筆記資料夾則請使用者重新選擇，不自動建立；行事曆筆記清單沿用側欄排序；點擊垃圾桶警告開啟 Notes Folder 設定。 |
| 2026-12-19 | macOS 執行期間筆記資料夾消失時停止同步並顯示選擇資料夾畫面；新增、變更及切回 App 時重新檢查，資料夾補回後自動重新連線。未存的文字在下次開啟資料夾時寫回原筆記，原筆記不存在或已變更則另存新筆記。 |
| 2026-12-19 | macOS 存檔時若整個筆記資料夾不見，改顯示找不到資料夾，不再當成筆記被刪除；資料夾補回後自動關閉該訊息。側欄選取列取得焦點時，文字與圖示改用強調色上的前景色（淺色模式白字、深色模式深色字）。 |
| 2026-12-19 | macOS 在 `Settings → Notes Folder` 新增 `Reset HamsterNut…`：確認後先存檔，移除 WebDAV 密碼並清除所有設定，然後結束 App，下次開啟回到選擇資料夾畫面。筆記檔案與同步端的資料不動；存檔或移除密碼失敗時不重設。 |
| 2026-12-19 | macOS 左欄底部拿掉 `More`，直接顯示 `Trash`。 |
| 2026-12-19 | macOS 介面調整：行事曆清單改用主題色並對齊、每日筆記不重複列出；長標題換行；視窗標題顯示目前分頁；搜尋結果標出關鍵字；看板卡片標示有子項目；同步關閉時隱藏相關設定；Medium 預覽與編輯器欄寬一致。 |
| 2026-12-19 | 各平台共用：預覽的待辦勾選框放大並對齊、子項目縮排加深；編輯器為 `[[筆記連結]]` 上色；新增 Swift 語法上色；搜尋摘要去掉 Markdown 符號。 |
| 2026-12-19 | 移除 Linux 版 App：刪除 `.deb` 建置、Tauri 的 Linux 分支、Secret Service 帳密儲存與 `check_webdav_password`。Rust 核心仍在 Ubuntu CI 測試。 |
| 2026-12-19 | Windows 版暫停開發，程式與 CI 建置凍結。 |
| 2026-12-19 | 全面更新文件：移除過時說法、測試數量與已被取代的變更紀錄。 |
| 2026-12-19 | 移除舊版相容程式：資料夾轉筆記本、索引原地升級、預覽字級沿用及中文衝突標題。修正 iOS 關閉筆記後編輯器可能無法釋放、macOS 看板復原記錄的循環參照；清除沒有使用的程式。 |
| 2026-12-19 | 縮小 macOS App：Release 移除符號表，Rust 核心啟用 LTO。 |
| 2026-12-19 | 合併重複的程式：各 Rust 模組共用 `frontmatter`；macOS 與 iOS 共用預覽頁組合、連結判斷、行事曆分組、色碼解析與 WebDAV 設定檢查。分隔線後有空白的 front matter 在格式工具列也能正確辨識。 |
| 2026-12-19 | macOS 左欄底部新增同步狀態圖示。 |
| 2026-12-20 | 同步時顯示連線、檢查遠端、完成百分比與停滯提示：macOS 在左欄底部與設定頁，iOS 在設定頁。 |
| 2026-12-20 | 同步以遠端清單的 ETag 略過沒有變更的檔案，不再逐一詢問伺服器；上傳後記下新 ETag，中途失敗也保留已取得的 ETag，避免重複下載。 |
| 2026-12-20 | macOS 在 `Settings → Notes Folder` 新增 `Back Up…`，把整個 Vault 存成 ZIP。 |
| 2026-12-20 | 修正問題 Markdown 檔案及 SQLite 索引損毀導致 Vault 無法開啟或刷新；略過檔案提示、重複 ID 選擇規則及同步讀取錯誤處理。 |
| 2026-12-20 | 恢復 Windows 版開發（版本 0.1.1），並重新啟用 CI 的 `windows` 建置工作。 |
| 2026-12-21 | iOS 與 Windows 移除 Todo 畫面及行事曆的到期待辦，iOS 移除 Widget。各平台保留 Markdown 待辦清單格式、筆記活動及每日筆記；`todo: true` 為一般自訂欄位。 |
| 2026-12-21 | Windows 補齊看板最後一欄自動完成設定、預覽外部連結、ZIP 備份、同步進度及停滯提示、筆記資料夾選擇與記憶，以及圖片 Markdown 空替代文字。新增未存草稿復原、編輯器尋找與取代、未使用圖片清理、code box 背景與語言選擇，以及編輯器設定與重置。 |
| 2026-12-21 | 三平台版本更新至 0.1.2；發行版 0.1.2-Beta 包含 macOS 版與 Windows 安裝程式。 |
| 2026-12-22 | macOS、iOS／iPadOS 與 Windows 通過初步實機驗收；更新文件狀態。 |
| 2026-12-23 | 新增可選的同步加密設計。 |
| 2026-12-23 | 新增同步加密設定介面：macOS 與 Windows 提供完整管理功能，iOS 提供狀態、解鎖及忘記本機金鑰。 |

---

## 13. Windows

Windows 版是 `apps/windows/` 的獨立 Cargo workspace，使用 WebView2。於 2026-12-20 恢復開發，CI 會在每次手動執行時建置 Windows 版，並於 **Actions → Build** 保留 NSIS 安裝程式 14 天；Windows 版已於 2026-12-22 通過初步實機驗收。

- `src-tauri/` 以 Rust library 方式直接呼叫 `notepad-ffi`，沿用 [FFI 契約](FFI.md)。Windows 的 Vault 預設開在 `%USERPROFILE%\Documents\Notepad`，可透過 `Settings → Notes Folder → Change Notes Folder…` 選擇資料夾。後端將路徑存於 App 設定目錄，換庫前停止同步排程並等待同步完成、提交標題與正文、停止舊 Vault 的監看，開啟新 Vault 後恢復分頁與同步。已記住的資料夾在啟動時找不到，顯示訊息並等待使用者選擇位置。左欄 `More → Show Notes Folder` 使用 Explorer 開啟目前筆記資料夾。檔案作業透過 Tauri 背景執行緒執行。
- `ui/` 以 Trunk 建置 Leptos CSR（`wasm32-unknown-unknown`）。介面透過 Tauri invoke 與後端交換 `api/` 的 serde 資料，編輯範圍以 UTF-16 表示。各 Vault 的分頁順序及模式儲存在 WebView 的 localStorage。後端條件儲存比較最近讀取的磁碟內容，Vault 監看事件會重新整理清單並提示處理仍有本機編輯的衝突。
- 編輯器的輸入區與上色圖層預設只顯示正文。`More actions → Show Note Properties`／`Hide Note Properties` 切換完整原文，分頁、條件儲存及合併一律使用完整 Markdown。正文上方的標題欄沿用改名流程，Enter 提交並聚焦正文，失去焦點（包括切換至預覽或看板）也會提交，Esc 還原。空白標題草稿會還原為目前標題，關閉分頁或 App 繼續依原有流程儲存。選擇 `Use disk version` 會一併捨棄標題草稿。新筆記選取標題，正文的第一個標題相同時，編輯與預覽均省略額外標題。
- 正文有未儲存變更時，以約 250 毫秒的間隔將筆記 ID、最後確認的磁碟內容、目前文字及可能正在寫入的版本序列化成 JSON，透過 Tauri 後端原子寫入 App 資料目錄中的 `drafts/`（依 Vault 路徑及筆記 ID 區分）。存檔或捨棄草稿後移除檔案。啟動或更換 Vault 時，在還原分頁與同步前先執行草稿復原：以核心三方合併與條件式儲存比對最新磁碟文字；衝突或原筆記已刪除時建立 `(Unsaved Edits)` 副本，原筆記本不存在時放入 `Unfiled`。
- 編輯器透過 Ctrl+F 顯示尋找列、F3／Shift+F3 尋找下一個／上一個、Ctrl+H 顯示取代列、Esc 關閉；提供區分大小寫、取代與全部取代。搜尋範圍為目前顯示的 Markdown 文字，位置使用 UTF-16，取代沿用原編輯、復原與 autosave 流程。上色層依核心的 `code_boxes` 範圍繪製背景與邊框，插入 code block 時可從核心語言清單選擇 fence token（含無語言），游標位於既有區塊時可直接修改開頭圍欄的語言 token。
- 預覽在 iframe 載入 Tauri 的 `notepad` 自訂 scheme（`http://notepad.localhost`）。共用 HTML、CSS 與 Mermaid，保留內嵌腳本的 CSP 雜湊。本機圖片經過相對路徑檢查及解析符號連結後的 Vault 範圍檢查。內部筆記連結維持原有開啟分頁流程；外部連結由後端驗證 scheme，只接受 HTTP、HTTPS、mailto，透過 Windows ShellExecuteW 開啟預設瀏覽器或郵件程式。
- App 提供筆記本、分頁、Markdown 編輯與預覽、主題、垃圾桶、wiki 連結與反向連結、HTML 匯出及預覽列印。
- 支援 WebDAV 與本機資料夾同步。設定儲存在 WebView localStorage，WebDAV 密碼由核心存入 Windows Credential Manager。設定可調整自動同步、週期與大量刪除門檻。
- 設定同步目標後顯示 `Encryption` 區段，可啟用、解鎖、變更密碼、停用加密、接續中斷的轉換或忘記本機金鑰。啟用及停用時暫停自動同步，完成後恢復。
- `Settings` 採單一對話框，分頁依序為 `Appearance`（主題、外觀、編輯器字型、字級、行距、行寬限制、預覽字型、字級及行寬）、`Editor`（預設開啟模式、Tab 寬度、自動儲存延遲、智慧引號及破折號、拼字檢查、輸入輔助、圖片及看板設定）、`Notes Folder`（目前位置、選擇資料夾、ZIP 備份、未使用圖片清理及重置設定）與 `Sync`（同步設定、測試連線、儲存、登出及同步狀態）。左右鍵切換分頁，Tab 進入所選面板；本次工作階段記住上次選取的分頁。切換分頁保留同步草稿，關閉後重新開啟則載入已儲存的同步設定。
- 編輯器預設系統字型、16 px、Loose（1.6）行距、限制 80 字元寬度、Tab 四個空白、自動儲存延遲一秒、Edit 模式，智慧引號、智慧破折號與拼字檢查預設關閉。行距可選 1.0／1.3／1.6，最大行寬 60 至 140（每 10 字元）、Tab 1 至 8、自動儲存延遲 0.5 至 10 秒（每 0.5 秒）。`Reset All Settings…` 確認後提交草稿、停止同步並登出、清空 WebView 設定、忘記選擇的筆記資料夾並結束 App。
- `Clean Up Unused Images…` 先儲存分頁再呼叫核心掃描未使用圖片，列出路徑供勾選；確認後在存檔及同步鎖保護下呼叫核心 `trash_unused_images` 再次驗證並移入垃圾桶。
- `Back Up…` 使用 Tauri 原生儲存對話框選擇 ZIP 位置，等待同步與存檔完成後在背景呼叫核心 `backup`，顯示備份檔案數或錯誤。插入本機圖片預設產生空替代文字的 Markdown（`![](assets/…)`）。
- 啟動時先載入本機筆記，再嘗試同步。左欄 `More → Sync Now` 或 Ctrl+Shift+S 可立即同步，自動同步由核心排程。手動同步和關閉前先存檔。關閉視窗時，分頁存檔成功後最多等待 10 秒讓同步完成，再次要求關閉可略過剩餘等待。自動同步期間暫停 autosave，完成後以 Vault 監看和條件式存檔流程重新比對開啟的分頁。
- 同步狀態列於同步中、失敗、離線、發現衝突或有待確認的刪除時顯示。同步中每 500 毫秒透過後端讀取核心 `sync_progress()`，顯示連線、遠端檔案清點與完成百分比；設定頁顯示詳細項目數，15 秒無進展時顯示 `Waiting…` 與持續時間。上次同步時間可在 `Settings → Sync` 查看。大量刪除時暫停排程，顯示兩端缺少的檔案數，並將確認指紋原值傳回核心。衝突副本與原始筆記可由清單開啟。
- 左欄標題為 `Notes`，頂端選單提供新增筆記本、排序、新增看板及開啟筆記資料夾。與 macOS 相同，樹狀列表依筆記本標題排列，`Pinned` 位於頂端（有釘選時），`Unfiled` 固定於底部。筆記列顯示圖示、標題及本機短修改日期，各組依標題、建立日期或修改日期排序。收合 ID 儲存於 localStorage。全文搜尋以相關性排序的平面命中摘要取代樹狀列表，清除搜尋回到樹狀列表。搜尋框下方依序固定顯示 `Calendar`、`Kanban` 圖示捷徑，Kanban 點擊後清除搜尋並切換看板篩選。新增筆記與看板使用所選筆記本，未選筆記本時歸入 `Unfiled`。筆記本管理透過右鍵選單，筆記可拖曳至筆記本或 `Unfiled`，沿用既有移動命令。樹狀列表使用 ARIA tree 語意與 roving tabindex，支援方向鍵、Enter 及 Shift+F10。底部 `More` 收納 `Trash`、`Settings`、`Show Notes Folder` 與 `Sync Now`，展開狀態儲存於 localStorage。
- 開啟至少兩個分頁才顯示分頁列，Calendar 也計入。側邊欄開關隨時可用。編輯區右上角提供 `Outline`、模式切換與 `More actions`，選單收納插入、格式、HTML 匯出、列印、釘選、字數與儲存狀態。仍有未存草稿時可用 `Save Now`，磁碟變更提示保留草稿處理選項。
- 滑鼠或鍵盤選取文字約 150 毫秒後，在編輯區上方中央顯示浮動格式列。可按 Tab 移入格式列。輸入、捲動、按 Esc、焦點離開編輯區、切換模式或分頁以及開始組字時會關閉格式列。文字欄置中，上色覆層與輸入區共用排版。未開啟筆記時顯示倉鼠插圖及 `New Note`。
- Calendar 捷徑開啟可隨工作階段還原的分頁。Kanban 筆記預設以看板開啟，可切換到 Markdown 編輯。欄與卡片的變更由 FFI 純函式產生，再依畫面使用的筆記版本做條件儲存。`Mark Cards Complete in the Last Column` 預設開啟，儲存在 Editor 設定中，控制移動卡片及新增至最後一欄的完成狀態。
- Calendar 採本機時區的 Gregorian 行事曆，週一為首日，以英文顯示每日筆記及筆記活動。每日筆記由 FFI 開啟或在 `Unfiled` 建立。
- 看板變更與每日筆記建立沿用既有的同步暫停及存檔流程，成功寫入後由核心套用五秒延遲同步排程。

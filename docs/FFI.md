# FFI 規格（Rust 核心 ↔ Swift）

`core/ffi`（crate `notepad-ffi`，函式庫 `notepad_ffi`）用 **UniFFI 0.33 proc-macro**（`#[uniffi::export]`、`#[derive(uniffi::Record/Enum/Object/Error)]`，`uniffi::setup_scaffolding!()`）對外提供 API。Swift 綁定由 `uniffi-bindgen` 產生；**Swift 端只依賴本文件列出的名稱**。

命名：Rust 用 snake_case，UniFFI 產生的 Swift 名稱為 lowerCamelCase（`create_note` → `createNote`，`sel_start` → `selStart`）；Record → `struct`，Enum → `enum`，Object → `class`，Error → `enum ...: Error`，callback interface → `protocol`。

**所有文字位置一律是 UTF-16 code unit**（與 `NSString`／`NSRange` 相同），型別 `u32`（Swift `UInt32`）。

介面使用平面筆記列表；標題欄位位於正文上方。編輯器預設隱藏並保護已閉合的 front matter，可由 `More Actions → Show Note Properties` 顯示，並以 `Hide Note Properties` 收起。編輯與預覽的筆記操作收納於 `More`／`More Actions`，格式選取時顯示浮動格式列；各平台狀態提示只在需要注意時出現。

---

## 1. 錯誤

```rust
#[derive(uniffi::Error, thiserror::Error, Debug)]
pub enum CoreError {
    NotFound { message: String },      // 筆記、筆記本、垃圾桶項目不存在
    InvalidInput { message: String },  // 不合法的標題、筆記本名稱、範圍；刪除非空的筆記本
    Io { message: String },
    Sync { message: String },          // 同步失敗（網路、遠端、衝突處理）
    Auth { message: String },          // 401/403、找不到密碼
    MassDeletion {
        message: String,
        deleted: u32,
        total: u32,
        local_missing: u32,
        remote_missing: u32,
        fingerprint: u64,
    },
    Unsupported { message: String },   // 例如未支援平台上存取鑰匙圈
}
```

所有可能失敗的函式回傳 `Result<T, CoreError>`（Swift：`throws`）。核心內建錯誤訊息使用英文。

未確認的刪除範圍同時達到 `DeletionLimit` 的檔案數與比例門檻時，核心回傳 `MassDeletion`。`total` 是已同步檔案數（排除 `.trash/`），`deleted` 是其中任一端缺少的檔案數（排除移動）。`local_missing` 與 `remote_missing` 分別計算僅本機或僅遠端缺少的檔案，兩端都缺少的路徑只計入 `deleted`。Swift 對應為 `CoreError.MassDeletion(message:deleted:total:localMissing:remoteMissing:fingerprint:)`，其中 `fingerprint` 為 `UInt64`。

## 2. Vault（`NotepadCore` 物件）

```rust
#[derive(uniffi::Object)]
pub struct NotepadCore { /* Vault + Index（Mutex）+ 自動同步狀態 */ }

#[uniffi::export]
impl NotepadCore {
    #[uniffi::constructor]
    pub fn open(vault_path: String) -> Result<Arc<Self>, CoreError>;   // 不存在的資料夾會建立；會先執行一次性的資料夾移轉（ARCHITECTURE 5.4）
    pub fn vault_path(&self) -> String;

    // 筆記本（ARCHITECTURE 5.3）。notebook 參數一律是筆記本 ULID；"" = Unfiled（未分類）
    pub fn list_vault(&self, order: TreeOrder) -> Result<VaultListing, CoreError>;               // 同一次快照的筆記本（依名稱）與所有筆記（依 order）；Swift 依 notebook 欄位分組並呈現平面列表
    pub fn create_notebook(&self, title: String) -> Result<NotebookInfo, CoreError>;              // 名稱重複（不分大小寫）或空白時 InvalidInput
    pub fn rename_notebook(&self, id: String, title: String) -> Result<NotebookInfo, CoreError>;  // 只改 .notebooks/<id>.md 的 title
    pub fn delete_notebook(&self, id: String, notes: Vec<String>) -> Result<(), CoreError>;       // 在同一個 vault 鎖內：筆記本目前的筆記全部在 notes（使用者確認過的清單）裡時，先移到垃圾桶再刪除筆記本；否則 InvalidInput，什麼都不改
    pub fn merge_notebook(&self, from: String, into: String) -> Result<NotebookInfo, CoreError>;  // from 的筆記全部改成 into，再刪除 from；回傳 into

    // 筆記
    pub fn create_note(&self, title: String, notebook: String) -> Result<NoteSummary, CoreError>;  // 檔案一律建在根目錄
    pub fn read_note(&self, id: String) -> Result<NoteDocument, CoreError>;
    pub fn save_note(&self, id: String, text: String) -> Result<NoteSummary, CoreError>;        // 寫入並更新索引、標記待同步
    pub fn save_note_if_unchanged(&self, id: String, text: String, expected: String) -> Result<NoteDocument, CoreError>; // 僅在磁碟內容符合 expected 時寫入，回傳實際儲存內容；內容已變更時回 Io，訊息以 "This note was modified elsewhere." 開頭
    pub fn rename_note(&self, id: String, title: String) -> Result<NoteSummary, CoreError>;     // 只改 front matter 的 title
    pub fn set_note_pinned(&self, id: String, pinned: bool) -> Result<NoteSummary, CoreError>; // 只改 front matter 的 pinned；取消釘選時移除該行
    pub fn move_note(&self, id: String, notebook: String) -> Result<NoteSummary, CoreError>;    // 只改 front matter 的 notebook；檔案不動；筆記本不存在時 NotFound
    pub fn delete_note(&self, id: String) -> Result<(), CoreError>;                              // 移到垃圾桶（連同圖片）

    // Wiki 連結、筆記預覽與匯出（ARCHITECTURE 6.3.1、6.3.2）
    pub fn render_note_preview(&self, id: String, markdown: String, theme_id: String) -> Result<PreviewContent, CoreError>; // markdown 可傳入未儲存的內容；依來源筆記解析 wiki 連結
    pub fn backlinks(&self, id: String) -> Result<Vec<NoteSummary>, CoreError>;                 // 解析後指向此筆記的其他現存筆記，依標題、ID 排序
    pub fn search_notes(&self, query: String, limit: u32) -> Result<Vec<SearchHit>, CoreError>; // 搜尋標題與正文（排除 front matter），標題命中優先、再依修改時間排序；Swift：searchNotes(query:limit:)
    pub fn resolve_wiki_link(&self, from_id: String, title: String) -> Result<Option<String>, CoreError>; // 回傳目標筆記的 ULID；找不到目標時為 None
    pub fn export_html(&self, id: String, theme_id: String) -> Result<String, CoreError>;        // 將已儲存的筆記匯出為含樣式與可內嵌圖片的完整 HTML 文件
    pub fn export_html_with_style(&self, id: String, theme_id: String, style: PreviewStyle) -> Result<String, CoreError>; // 同上，套用預覽字型、字級與行寬；Swift：exportHtmlWithStyle(id:themeId:style:)

    // 圖片
    pub fn add_asset(&self, note_id: String, bytes: Vec<u8>, ext: String) -> Result<String, CoreError>;        // 回傳 Markdown 用的相對路徑
    pub fn add_asset_from_path(&self, note_id: String, path: String) -> Result<String, CoreError>;
    pub fn add_asset_named(&self, note_id: String, bytes: Vec<u8>, ext: String, preferred_base: Option<String>) -> Result<String, CoreError>; // Swift：addAssetNamed(noteId:bytes:ext:preferredBase:)
    // preferred_base 為無副檔名的建議檔名；核心清理非法字元與保留名稱、限制 80 字元、避免重名；None 或空值使用 ULID。回傳未編碼的 Vault 相對路徑，介面插入 Markdown 時需百分比編碼。
    pub fn unused_images(&self) -> Result<Vec<String>, CoreError>;                               // 相對路徑
    pub fn trash_unused_images(&self, paths: Vec<String>) -> Result<(), CoreError>;

    // 垃圾桶
    pub fn list_trash(&self) -> Result<Vec<TrashEntry>, CoreError>;
    pub fn restore_note(&self, id: String) -> Result<NoteSummary, CoreError>;
    pub fn purge_trashed_note(&self, id: String) -> Result<(), CoreError>;                     // 永久刪除一則垃圾桶筆記及隨附圖片；垃圾桶內沒有此筆記時為 NotFound
    pub fn empty_trash(&self) -> Result<u32, CoreError>;
    pub fn purge_trash(&self) -> Result<u32, CoreError>;                                         // 清掉超過 30 天的；App 啟動時呼叫

    // 衝突副本（標題以「(conflict YYYY-MM-DD)」結尾的筆記；亦相容舊版標題含「(衝突 YYYY-MM-DD)」）
    pub fn conflicts(&self) -> Result<Vec<ConflictInfo>, CoreError>;

    // 檔案監看：外部程式修改 Vault 時通知（例如其他編輯器）
    pub fn start_watching(&self, listener: Box<dyn VaultListener>) -> Result<(), CoreError>;
    pub fn stop_watching(&self);
}

#[derive(uniffi::Record)] pub struct NotebookInfo { pub id: String, pub title: String, pub created: String, pub note_count: u32 }
#[derive(uniffi::Record)] pub struct VaultListing { pub notebooks: Vec<NotebookInfo>, pub notes: Vec<NoteSummary> }
#[derive(uniffi::Record)] pub struct NoteSummary { pub id: String, pub title: String, pub notebook: String, pub path: String, pub created: String, pub modified_unix: i64, pub is_kanban: bool, pub is_todo: bool, pub daily: String, pub is_pinned: bool, pub excerpt: String }   // excerpt：索引中的首行正文純文字摘要，最多 80 個 Unicode 字元，空白正文及看板為 ""；is_pinned：front matter 有 `pinned: true`； is_todo：front matter 有 `todo: true`；daily：front matter `daily` 的 YYYY-MM-DD，不是每日筆記或格式不對時為 ""；notebook：筆記本 ULID；沒有或指向不存在的筆記本時為 ""（Unfiled）；is_kanban：front matter 有 `kanban: true`；path：相對 Vault 的檔案路徑（外部建立的 .md 不一定是 <id>.md）
#[derive(uniffi::Record)] pub struct SearchHit { pub note: NoteSummary, pub snippet: String } // 約 80 字元的單行正文摘要
#[derive(uniffi::Record)] pub struct NoteDocument { pub summary: NoteSummary, pub text: String }   // text：完整檔案內容（含 front matter）
#[derive(uniffi::Enum)]   pub enum TreeOrder { Title, Created, Modified }
#[derive(uniffi::Record)] pub struct TrashEntry { pub id: String, pub title: String, pub original_notebook: String, pub deleted_unix: i64 }   // original_notebook：筆記本 ULID，"" = Unfiled 或已刪除
#[derive(uniffi::Record)] pub struct ConflictInfo { pub copy: NoteSummary, pub original: Option<NoteSummary> }

#[uniffi::export(callback_interface)]
pub trait VaultListener: Send + Sync { fn on_vault_changed(&self, paths: Vec<String>); }
```

## 3. 同步

```rust
#[derive(uniffi::Enum)]
pub enum SyncTarget {
    None,
    LocalDir { path: String },                       // 本機資料夾（Local Folder）
    WebDav { url: String, username: String },         // 密碼從系統帳密儲存區讀取（service = "notepad"，邏輯 account = "webdav:<username>@<url>"）
}

#[derive(uniffi::Enum)]
pub enum DeletionPolicy {
    Ask,
    Allow { fingerprint: u64 },
    Restore { fingerprint: u64 },
}

#[derive(uniffi::Record)]
pub struct DeletionLimit { pub percent: u32, pub min_files: u32 }

#[derive(uniffi::Record)]
pub struct SyncReport { pub uploaded: u32, pub downloaded: u32, pub merged: u32, pub conflicts: u32, pub deleted: u32, pub finished_unix: i64 }

#[uniffi::export(callback_interface)]
pub trait SyncListener: Send + Sync {
    fn on_sync_started(&self);
    fn on_sync_finished(&self, report: SyncReport);
    fn on_sync_failed(&self, error: CoreError);
}

#[uniffi::export]
impl NotepadCore {
    pub fn sync_now(&self, target: SyncTarget, deletions: DeletionPolicy, limit: DeletionLimit) -> Result<SyncReport, CoreError>;  // 同步執行（Swift 在背景 Task 呼叫）
    pub fn start_auto_sync(&self, target: SyncTarget, interval_minutes: u32, limit: DeletionLimit, listener: Box<dyn SyncListener>) -> Result<(), CoreError>;  // 編輯後 5 秒＋每 interval_minutes 分鐘（限 1–1440）；一律用 Ask
    pub fn notify_edited(&self);       // 每次 save_note 後呼叫（save_note 內部也會呼叫）
    pub fn trigger_sync(&self);        // 手動（由介面的 `More`／`More Actions` 觸發）
    pub fn stop_auto_sync(&self);
}

#[uniffi::export] pub fn store_webdav_password(url: String, username: String, password: String) -> Result<(), CoreError>;
#[uniffi::export] pub fn has_webdav_password(url: String, username: String) -> bool;
#[uniffi::export] pub fn remove_webdav_password(url: String, username: String) -> Result<(), CoreError>;
#[uniffi::export] pub fn test_webdav(url: String, username: String, password: String) -> Result<(), CoreError>;   // 設定頁 Test Connection
```

Swift 預設傳入 `DeletionLimit(percent: 30, minFiles: 1)`。核心將 `percent` 限制在 1–100，`min_files` 至少為 1。缺少的檔案數須同時滿足 `deleted >= min_files` 與 `deleted * 100 >= total * percent` 才達門檻。

Swift 平時傳入 `.ask`。使用者確認繼續刪除或還原時，將 `MassDeletion` 的指紋傳入 `.allow(fingerprint:)` 或 `.restore(fingerprint:)`。指紋由缺少檔案的路徑及所在端決定。範圍變動且仍達兩項門檻時，核心會回傳含最新數量和指紋的 `MassDeletion` 重新確認。任一項低於門檻時，`.allow` 照常同步。`.restore` 的指紋過期且仍有缺少的檔案時，不論是否達到門檻，一律重新確認，避免還原變成刪除。

WebDAV 密碼存取（`store_webdav_password`、`has_webdav_password`、`remove_webdav_password` 以及 `SyncTarget::WebDav` 讀取密碼）在各平台對應相同的邏輯名稱（`service = "notepad"`、`account = "webdav:<username>@<url>"`）：macOS 使用系統鑰匙圈（`keyring`）、iOS 使用 `keyring-core` 搭配 `apple-native-keyring-store` 受保護儲存區；Windows 使用 Windows Credential Manager（`keyring` 預設啟用 `windows-native-keyring-store`），因 Windows 比對 target name 不分大小寫，核心會將邏輯 account 中的大寫、非 ASCII 與特殊字元以小寫 `%xx` 編碼後儲存，以保留大小寫區別；若編碼後超過 Windows 的 513 位元組上限，Windows 上會回傳 `CoreError::InvalidInput`（`has_webdav_password` 回傳 `false`）。Linux 使用 `keyring` 的 zbus Secret Service 儲存區，無法存取鑰匙圈時回傳含安裝及解鎖提示的 `CoreError::Io`。找不到帳密時回傳 `CoreError::Auth`（`has_webdav_password` 回傳 `false`）；其他平台上，回傳 `Result` 的函式回傳 `CoreError::Unsupported`，`has_webdav_password` 回傳 `false`。

Rust 呼叫端另可使用 `check_webdav_password(url: String, username: String) -> Result<(), CoreError>`，沿用同一帳號查詢並保留錯誤資訊，供 Linux 在留空密碼時區分帳密不存在與無法存取鑰匙圈。

在 macOS、iOS 與 Windows 上，同步會對路徑逐字元套用單字元大寫對映（展開為多字元者如 `ß`、`ᾀ` 保留原字元）後再轉小寫，藉此檢查本機、遠端與 `.notepad/base` 的所有路徑與上層資料夾（使 `K`／`K`、`σ`／`ς`、`ᾀ`／`ᾈ` 等碰撞，同時維持 `straße` 與 `strasse` 區別）。在不區分大小寫的檔案系統上，上層路徑拼法相同且能從當前清單及基準辨認唯一舊名與新名時，可同步單一檔案的純大小寫更名，無須額外的同步狀態。資料夾純大小寫更名與無法解析的路徑碰撞仍會回傳 `CoreError::Sync` 並中止同步（見 `ARCHITECTURE.md` 6.4）。

## 4. 編輯器

`html_to_markdown(html: String) -> String`（Swift：`htmlToMarkdown(html:)`）使用 htmd 將剪貼簿的 HTML 轉為 Markdown，移除 script／style，圖片保留原始網址，表格轉為 GFM 表格或一般文字。轉換失敗時回傳空字串；介面在結果為空時貼上純文字格式。

`body_start_utf16(text: String) -> u32`（Swift：`bodyStartUtf16(text:)`）回傳完整原文中 front matter 結束後的 UTF-16 位置，包含結束分隔線的換行（LF 或 CRLF）。只有 front matter 時回傳原文結尾的位置；沒有閉合區塊時回傳 0。

同步期間的編輯器三方合併使用 `merge_note_text(base, local, remote) -> NoteTextMerge`（Swift：`mergeNoteText(base:local:remote:)`）。`NoteTextMerge` 有 `text: String`、`conflicted: bool`（Swift `Bool`）；三個輸入都是完整筆記文字，含 front matter。沿用同步引擎的 `notepad_merge`，先正規化 UTF-8 文字的 BOM 與換行；衝突時 `text` 含 diff3 標記，介面不得寫入此文字，須保留本機草稿並顯示既有衝突提示。

```rust
// 語法上色：樣式已依主題解析好，Swift 只負責套用
#[uniffi::export] pub fn highlight(text: String, theme_id: String) -> HighlightResult;

#[derive(uniffi::Record)] pub struct HighlightResult { pub spans: Vec<StyledSpan>, pub code_boxes: Vec<CodeBoxRange> }
#[derive(uniffi::Record)] pub struct StyledSpan {
    pub start: u32, pub end: u32,          // UTF-16
    pub kind: SpanKind,
    pub color: Option<String>,             // "#RRGGBB"
    pub background: Option<String>,
    pub bold: bool, pub italic: bool, pub underline: bool, pub strikethrough: bool,
    pub monospace: bool,
    pub font_scale: f32,                   // 1.0 = 一般；標題 > 1.0
}
#[derive(uniffi::Enum)] pub enum SpanKind { Heading, SyntaxMarker, Strong, Emphasis, Strikethrough, InlineCode, CodeBlock, CodeToken, MermaidBlock, LinkText, LinkUrl, ListMarker, TaskMarker, Blockquote, Table, TablePipe, FrontMatter, HorizontalRule }
#[derive(uniffi::Record)] pub struct CodeBoxRange {
    pub start: u32, pub end: u32, // 區塊視覺範圍，UTF-16
    pub language: Option<String>, pub is_mermaid: bool, pub background: String, pub border: String,
    pub content_start: u32, pub content_end: u32, // 本文半開範圍；未閉合區塊可超過視覺 end
    pub closing_fence_start: Option<u32>, // 結尾圍欄第一個符號；未閉合為 None
}

// 格式工具列
#[uniffi::export] pub fn apply_format(text: String, sel_start: u32, sel_end: u32, command: FormatCommand) -> TextEdit;
#[uniffi::export] pub fn format_state(text: String, cursor: u32) -> FormatStateInfo;

#[derive(uniffi::Enum)] pub enum FormatCommand {
    Bold, Italic, Strikethrough, InlineCode,
    Heading { level: u8 },                 // 0 = 取消
    BulletList, NumberedList, TaskList, Quote, Link,
    Table { rows: u8, cols: u8 },
    CodeBlock { language: String },
    Mermaid,
}
#[derive(uniffi::Record)] pub struct TextEdit { pub start: u32, pub end: u32, pub new_text: String, pub sel_start: u32, pub sel_end: u32 }
#[derive(uniffi::Record)] pub struct FormatStateInfo { pub bold: bool, pub italic: bool, pub strikethrough: bool, pub inline_code: bool, pub heading: u8, pub list: Option<ListType>, pub quote: bool }
#[derive(uniffi::Enum)]   pub enum ListType { Bullet, Numbered, Task }

// code box 語言選單
#[uniffi::export] pub fn list_languages() -> Vec<LanguageOption>;
#[derive(uniffi::Record)] pub struct LanguageOption { pub name: String, pub token: String }   // token：寫在 ``` 後面的字

// 字數
#[derive(uniffi::Record)] pub struct OutlineItem { pub level: u8, pub title: String, pub utf16_offset: u32 }
#[uniffi::export] pub fn note_outline(markdown: String) -> Vec<OutlineItem>;   // 依序列出標題；位置是原文（含 front matter）的 UTF-16 位置
#[uniffi::export] pub fn word_stats(text: String) -> WordStats;
#[uniffi::export] pub fn word_stats_range(text: String, start: u32, end: u32) -> WordStats;
#[derive(uniffi::Record)] pub struct WordStats { pub total: u32, pub cjk: u32, pub words: u32, pub chars: u32 }
```

## 5. 預覽與主題

```rust
#[uniffi::export] pub fn render_preview(markdown: String, theme_id: String) -> PreviewContent;
#[derive(uniffi::Record)] pub struct PreviewContent { pub body_html: String, pub theme_css: String, pub data_theme: String }   // data_theme："light" / "dark"
#[derive(uniffi::Record)] pub struct PreviewStyle { pub font: String, pub font_size: f64, pub width: String }
#[uniffi::export] pub fn preview_style_css(style: PreviewStyle) -> String; // Swift：previewStyleCss(style:)，搭配 PreviewStyle(font:fontSize:width:)

#[uniffi::export] pub fn list_themes() -> Vec<ThemeInfo>;
#[derive(uniffi::Record)] pub struct ThemeInfo { pub id: String, pub family: String, pub display_name: String, pub dark: bool }
#[uniffi::export] pub fn resolve_theme(family: String, dark: bool) -> String;   // 回傳 theme_id；找不到時回傳 default
#[uniffi::export] pub fn editor_colors(theme_id: String) -> EditorPalette;
#[derive(uniffi::Record)] pub struct EditorPalette { pub background: String, pub foreground: String, pub selection: String, pub cursor: String }
```

Swift 端組預覽頁：讀 App bundle 內的 `preview.html`，把 `/*THEME_VARS*/` 換成 `theme_css`、`<!--BODY-->` 換成可見筆記標題與 `body_html`、`<html data-theme>` 設成 `data_theme`；`style.css`、`mermaid.min.js` 以相對路徑從 bundle 載入（`mermaid.min.js` 只在頁面有 `pre.mermaid` 時由內嵌腳本動態載入）（不改動內嵌腳本，CSP 雜湊才有效）。`vault://` 由 `WKURLSchemeHandler` 對應到 Vault 資料夾。

`PreviewStyle` 的 `font` 為 `system`／`serif`／`monospace`，`font_size` 為 CSS px（10–34，預設 17），`width` 為 `narrow`／`medium`／`wide`／`full`，iOS 的 Medium 傳入 `medium-ios`（728 px 含邊距）。核心將設定轉為固定 CSS 規則；未知選項回到 System／Medium，非有限字級回到 17。App 將 `preview_style_css` 接在主題 CSS 後，HTML 匯出及列印也使用同一組規則。

`render_note_preview`、`backlinks`、`resolve_wiki_link`、`export_html` 與 `export_html_with_style` 都要求傳入仍在 Vault 內的筆記 ID。ID 格式錯誤時回傳 `InvalidInput`，找不到筆記時回傳 `NotFound`。`render_note_preview` 把已解析的 wiki 連結輸出為 `notepad-note:<ULID>`。獨立的 `render_preview` 將 wiki 連結顯示為未解析的文字標籤。

## 6. 執行緒

- `NotepadCore` 是 `Send + Sync`；內部以 `Mutex` 保護 Vault／Index
- 會碰檔案或網路的函式（`sync_now`、`test_webdav`、`list_vault` 等）Swift 端在背景 `Task` 呼叫
- callback（`VaultListener`、`SyncListener`）在背景執行緒觸發；Swift 端自行切回 `MainActor`

## 7. 建置（Apple Silicon Mac 與 CI）

`apps/macos/scripts/build-core.sh` 建置下列 ARM64 目標，並在需要時補裝 Rust 工具鏈目標。

| 平台 | Rust 目標 |
|---|---|
| macOS | `aarch64-apple-darwin` |
| iOS 真機 | `aarch64-apple-ios` |
| iOS 模擬器 | `aarch64-apple-ios-sim` |

腳本從 macOS 靜態函式庫執行一次 UniFFI Swift 綁定產生器。`apps/macos/` 與 `apps/ios/` 共用 `apps/macos/Notepad/Generated/notepad_ffi.swift`，並連結 `apps/macos/Frameworks/NotepadFFI.xcframework` 裡對應的 slice。每個 slice 含靜態函式庫、`notepad_ffiFFI.h` 與 `module.modulemap`。

本機與 GitHub Actions 都使用這支腳本產生綁定及 XCFramework。兩個 App 以 Swift 5 語言模式編譯，需 Xcode 15.3 以上。CI 建置範圍見 [架構文件 11.3](ARCHITECTURE.md#113-github-actions-ci)。

iOS 透過 `keyring-core` 和 `apple-native-keyring-store` 的受保護儲存區使用系統鑰匙圈。WebDAV 密碼函式與 macOS 使用相同 FFI 契約。

## 8. 看板（Kanban）

看板是一篇一般筆記：front matter 有 `kanban: true`；每個 `## 標題` 是一欄，欄內每個頂層待辦項目（`- [ ] `、`- [x] `、`- [X] `，行首無縮排）是一張卡片。卡片後面接著、直到下一張卡片或下一欄之前的所有行（縮排的子項、空行、其他文字）都屬於該卡片，隨卡片一起移動。第一個 `## ` 之前的內容（front matter、前言）原樣保留。沒有修改時，解析再輸出必須與原文逐位元組相同。

連結一律相對 Vault 根目錄（與預覽的 `vault://` 規則一致），例如 `[規格](specs/%E7%99%BB%E5%85%A5.md)`。

```rust
#[derive(uniffi::Record)] pub struct KanbanBoard { pub columns: Vec<KanbanColumn> }
#[derive(uniffi::Record)] pub struct KanbanColumn { pub title: String, pub cards: Vec<KanbanCard> }
#[derive(uniffi::Record)] pub struct KanbanCard { pub text: String, pub done: bool, pub links: Vec<String> }
// text：卡片第一行去掉「- [ ] 」；links：text 內 Markdown 連結的原始 href（依出現順序，交給 resolve_note_link）

// 純函式：輸入整篇筆記文字，回傳修改後的整篇文字（front matter 不動）。
// 欄／卡片索引從 0 起；超出範圍、或 card_text／title 含換行時回 InvalidInput。
#[uniffi::export] pub fn kanban_parse(text: String) -> Option<KanbanBoard>;            // 不是看板時回 None
#[uniffi::export] pub fn kanban_add_card(text: String, column: u32, card_text: String) -> Result<String, CoreError>;   // 加在欄尾，未完成
#[uniffi::export] pub fn kanban_edit_card(text: String, column: u32, index: u32, card_text: String) -> Result<String, CoreError>;  // 只換第一行文字，保留勾選狀態與後續行
#[uniffi::export] pub fn kanban_delete_card(text: String, column: u32, index: u32) -> Result<String, CoreError>;
#[uniffi::export] pub fn kanban_set_card_done(text: String, column: u32, index: u32, done: bool) -> Result<String, CoreError>;
#[uniffi::export] pub fn kanban_move_card(text: String, from_column: u32, from_index: u32, to_column: u32, to_index: u32, auto_done: bool) -> Result<String, CoreError>;
// to_index：移除來源卡片後，在目標欄的插入位置（可等於卡片數＝欄尾）。
// auto_done：移入最後一欄時打勾；從最後一欄移到其他欄時取消勾選；同欄內移動不變。
#[uniffi::export] pub fn kanban_add_column(text: String, title: String) -> Result<String, CoreError>;   // 加在最後
#[uniffi::export] pub fn kanban_rename_column(text: String, column: u32, title: String) -> Result<String, CoreError>;
#[uniffi::export] pub fn kanban_delete_column(text: String, column: u32) -> Result<String, CoreError>;  // 連同卡片一起刪除（Swift 先確認）
#[uniffi::export] pub fn kanban_move_column(text: String, from: u32, to: u32) -> Result<String, CoreError>;

#[uniffi::export]
impl NotepadCore {
    pub fn create_board(&self, title: String, notebook: String, columns: Vec<String>) -> Result<NoteSummary, CoreError>;
    pub fn resolve_note_link(&self, href: String) -> Option<NoteSummary>;   // 接受相對 Vault 路徑或 vault:// 網址（百分比編碼、可含 #片段）；不是現存筆記回 None
    pub fn note_link(&self, note_id: String) -> Result<String, CoreError>;  // 回傳 `[標題](路徑)`，標題中的 [ ] 跳脫、路徑百分比編碼
}
```

`columns` 為空陣列時使用預設的 `To Do`、`In Progress`、`Done` 三欄。自訂欄名會去除首尾空白，空白或含換行的欄名會回傳 `InvalidInput`。

## 9. 待辦清單與每日筆記

格式見 `docs/ARCHITECTURE.md` 5.7（獨立待辦清單與待辦筆記）與 10.2、13（行事曆介面）。純函式接受獨立待辦或待辦筆記的完整 Markdown，回傳修改後的完整文字（front matter 不動）。沒有修改的部分逐位元組保留。

```rust
#[derive(uniffi::Record)] pub struct TodoItem { pub text: String, pub done: bool, pub due: String }
// text：項目第一行去掉勾選標記與結尾最後一個合法的「 📅 YYYY-MM-DD」（📅 前須為 ASCII 空白）；due：YYYY-MM-DD，沒有為 ""

// index：項目索引，依出現順序從 0 起算；超出範圍回 InvalidInput。
// item_text：去除首尾空白後不可空白、不可含換行，結尾也不可帶有「 📅 YYYY-MM-DD」到期日標記（請改用到期日欄位設定），否則回 InvalidInput。
// due："" 或合法的 YYYY-MM-DD 日期（例如 2026-02-30 不合法），否則回 InvalidInput。
#[uniffi::export] pub fn todo_parse(text: String) -> Option<Vec<TodoItem>>;   // 沒有頂層 `todo: true` 回 None；沒有項目回空陣列
#[uniffi::export] pub fn todo_add(text: String, item_text: String, due: String) -> Result<String, CoreError>;   // 未完成；加在最後一個項目之後，沒有項目時加在本文最後，必要時以空行分隔 HTML 區塊。無法插入有效項目時回 InvalidInput
#[uniffi::export] pub fn todo_edit(text: String, index: u32, item_text: String) -> Result<String, CoreError>;  // 只換文字，保留勾選、到期日與清單項目的後續行
#[uniffi::export] pub fn todo_set_done(text: String, index: u32, done: bool) -> Result<String, CoreError>;
#[uniffi::export] pub fn todo_set_due(text: String, index: u32, due: String) -> Result<String, CoreError>;     // 只替換最後一個到期日標記（原本沒有則加在行尾）；"" 只移除最後一個標記，若剩餘第一行仍以「 📅 YYYY-MM-DD」結尾則將該 📅 前的 ASCII 空白轉成 U+00A0 以保留項目文字
#[uniffi::export] pub fn todo_delete(text: String, index: u32) -> Result<String, CoreError>;                   // 連同該清單項目的後續行（不影響項目外的獨立程式碼區塊）

#[uniffi::export]
impl NotepadCore {
    pub fn read_todos(&self) -> Result<String, CoreError>;
    pub fn save_todos_if_unchanged(&self, text: String, expected: String) -> Result<String, CoreError>;
    pub fn create_todo_list(&self, title: String, notebook: String) -> Result<NoteSummary, CoreError>;  // front matter 加 `todo: true`，本文空白
    pub fn open_daily_note(&self, date: String, notebook: String) -> Result<NoteSummary, CoreError>;
    // date：YYYY-MM-DD，不合法回 InvalidInput。已有 `daily: <date>` 的筆記時回傳建立時間最早的那篇（不改動任何檔案）；
    // 沒有時建立標題為 date、front matter 加 `daily: <date>` 的筆記，放在 notebook（"" = Unfiled）。
}
```

- Swift 使用 `readTodos()` 取得獨立待辦檔案 `.todos/todo.md` 的全文。檔案不存在時回傳空清單模板 `"---\ntodo: true\n---\n"`，讀取不建立檔案。
- 使用純函式修改文字後，呼叫 `saveTodosIfUnchanged(text:expected:)`，其中 `expected` 為編輯前取得的完整文字。比較時正規化 BOM 與換行；若已被其他裝置或程式改寫，回傳 `Io`，訊息以 "This todo list was modified elsewhere." 開頭（Swift 依此前綴重讀重試）。無法解析為待辦清單的輸入回傳 `InvalidInput`。成功時在 Vault 鎖內原子寫入並回傳實際儲存的正規化文字，觸發自動同步排程。
- `VaultListener.on_vault_changed` 可回報相對路徑 `.todos/todo.md` 或 `.todos` 資料夾的變更；Swift 的 `onVaultChanged(paths:)` 可沿用現有的 Vault 重新載入機制，在 `vaultRevision` 變更時呼叫 `readTodos()` 更新清單。如有未儲存編輯，依條件儲存結果處理合併。同步無法自動合併時，另一版本存成 Vault 根目錄的衝突筆記「Standalone Todo (conflict YYYY-MM-DD)」（移除 `todo: true`），可在 `Sync Conflicts` 手動合併。
- 獨立待辦不出現在 `list_vault` 或筆記索引，因此也不會成為筆記搜尋、反向連結、wiki 連結、垃圾桶或行事曆筆記活動的一部分。
- 既有待辦清單筆記與每日筆記都是一般筆記，可透過 `list_vault` 列出、搬至任何筆記本及在一般分頁編輯。
- iOS／Windows 沿用 `list_vault` 的 `is_todo`、`read_note`、`todo_parse` 及一般條件儲存；建立待辦筆記時仍可用 `create_todo_list`，自動建立清單時傳入標題 `Todo` 和筆記本 `""`（Unfiled）。macOS 改用獨立待辦 API。
- macOS 與 iOS 行事曆用 `NoteSummary.created`、`modified_unix`、`daily` 與待辦的 `due` 在本機時區分組；沒有當日筆記時，以 `open_daily_note` 在 `""` 筆記本建立。iOS App 在前景用 `todo_set_done` 與 `save_note_if_unchanged` 套用 Widget 的待處理操作，Widget 只讀寫 App Group。

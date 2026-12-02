# FFI 規格（Rust 核心 ↔ Swift）

`core/ffi`（crate `notepad-ffi`，函式庫 `notepad_ffi`）用 **UniFFI 0.32 proc-macro**（`#[uniffi::export]`、`#[derive(uniffi::Record/Enum/Object/Error)]`，`uniffi::setup_scaffolding!()`）對外提供 API。Swift 綁定由 `uniffi-bindgen` 產生；**Swift 端只依賴本文件列出的名稱**。

命名：Rust 用 snake_case，UniFFI 產生的 Swift 名稱為 lowerCamelCase（`create_note` → `createNote`，`sel_start` → `selStart`）；Record → `struct`，Enum → `enum`，Object → `class`，Error → `enum ...: Error`，callback interface → `protocol`。

**所有文字位置一律是 UTF-16 code unit**（與 `NSString`／`NSRange` 相同），型別 `u32`（Swift `UInt32`）。

---

## 1. 錯誤

```rust
#[derive(uniffi::Error, thiserror::Error, Debug)]
pub enum CoreError {
    NotFound { message: String },      // 筆記、資料夾、垃圾桶項目不存在
    InvalidInput { message: String },  // 不合法的標題、資料夾名稱、範圍
    Io { message: String },
    Sync { message: String },          // 同步失敗（網路、遠端、衝突處理）
    Auth { message: String },          // 401/403、找不到密碼
    Unsupported { message: String },   // 例如 Linux 上存取鑰匙圈
}
```

所有可能失敗的函式回傳 `Result<T, CoreError>`（Swift：`throws`）。

## 2. Vault（`NotepadCore` 物件）

```rust
#[derive(uniffi::Object)]
pub struct NotepadCore { /* Vault + Index（Mutex）+ 自動同步狀態 */ }

#[uniffi::export]
impl NotepadCore {
    #[uniffi::constructor]
    pub fn open(vault_path: String) -> Result<Arc<Self>, CoreError>;   // 不存在的資料夾會建立
    pub fn vault_path(&self) -> String;

    // 樹狀列表（依 order 排序；不含 assets/、.trash/、.notepad/）
    pub fn tree(&self, order: TreeOrder) -> Result<FolderNode, CoreError>;

    // 筆記
    pub fn create_note(&self, title: String, folder: String) -> Result<NoteSummary, CoreError>;  // folder：相對路徑，"" = 根目錄
    pub fn read_note(&self, id: String) -> Result<NoteDocument, CoreError>;
    pub fn save_note(&self, id: String, text: String) -> Result<NoteSummary, CoreError>;        // 寫入並更新索引、標記待同步
    pub fn save_note_if_unchanged(&self, id: String, text: String, expected: String) -> Result<NoteDocument, CoreError>; // 僅在磁碟內容符合 expected 時寫入，回傳實際儲存內容
    pub fn rename_note(&self, id: String, title: String) -> Result<NoteSummary, CoreError>;     // 只改 front matter 的 title
    pub fn move_note(&self, id: String, folder: String) -> Result<NoteSummary, CoreError>;      // 檔名不變，只換資料夾
    pub fn delete_note(&self, id: String) -> Result<(), CoreError>;                              // 移到垃圾桶（連同圖片）

    // 資料夾
    pub fn create_folder(&self, parent: String, name: String) -> Result<String, CoreError>;    // 回傳相對路徑；名稱自動合法化
    pub fn rename_folder(&self, path: String, new_name: String) -> Result<String, CoreError>;
    pub fn delete_folder(&self, path: String) -> Result<(), CoreError>;                         // 只允許空資料夾，否則 InvalidInput
    pub fn move_folder(&self, path: String, new_parent: String) -> Result<String, CoreError>;   // 回傳新的相對路徑；不可移到自己的子資料夾

    // 圖片
    pub fn add_asset(&self, note_id: String, bytes: Vec<u8>, ext: String) -> Result<String, CoreError>;        // 回傳 Markdown 用的相對路徑
    pub fn add_asset_from_path(&self, note_id: String, path: String) -> Result<String, CoreError>;
    pub fn unused_images(&self) -> Result<Vec<String>, CoreError>;                               // 相對路徑
    pub fn trash_unused_images(&self, paths: Vec<String>) -> Result<(), CoreError>;

    // 垃圾桶
    pub fn list_trash(&self) -> Result<Vec<TrashEntry>, CoreError>;
    pub fn restore_note(&self, id: String) -> Result<NoteSummary, CoreError>;
    pub fn empty_trash(&self) -> Result<u32, CoreError>;
    pub fn purge_trash(&self) -> Result<u32, CoreError>;                                         // 清掉超過 30 天的；App 啟動時呼叫

    // 衝突副本（標題含「(衝突 YYYY-MM-DD)」的筆記）
    pub fn conflicts(&self) -> Result<Vec<ConflictInfo>, CoreError>;

    // 檔案監看：外部程式修改 Vault 時通知（例如其他編輯器）
    pub fn start_watching(&self, listener: Box<dyn VaultListener>) -> Result<(), CoreError>;
    pub fn stop_watching(&self);
}

#[derive(uniffi::Record)] pub struct NoteSummary { pub id: String, pub title: String, pub folder: String, pub path: String, pub created: String, pub modified_unix: i64 }   // path：相對 Vault 的檔案路徑（外部建立的 .md 不一定是 <id>.md）
#[derive(uniffi::Record)] pub struct NoteDocument { pub summary: NoteSummary, pub text: String }   // text：完整檔案內容（含 front matter）
#[derive(uniffi::Record)] pub struct FolderNode { pub name: String, pub path: String, pub folders: Vec<FolderNode>, pub notes: Vec<NoteSummary> }
#[derive(uniffi::Enum)]   pub enum TreeOrder { Title, Created }
#[derive(uniffi::Record)] pub struct TrashEntry { pub id: String, pub title: String, pub original_folder: String, pub deleted_unix: i64 }
#[derive(uniffi::Record)] pub struct ConflictInfo { pub copy: NoteSummary, pub original: Option<NoteSummary> }

#[uniffi::export(callback_interface)]
pub trait VaultListener: Send + Sync { fn on_vault_changed(&self, paths: Vec<String>); }
```

## 3. 同步

```rust
#[derive(uniffi::Enum)]
pub enum SyncTarget {
    None,
    LocalDir { path: String },                       // 測試用
    WebDav { url: String, username: String },         // 密碼從鑰匙圈讀取（account = "webdav:<username>@<url>"）
}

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
    pub fn sync_now(&self, target: SyncTarget) -> Result<SyncReport, CoreError>;            // 同步執行（Swift 在背景 Task 呼叫）
    pub fn start_auto_sync(&self, target: SyncTarget, listener: Box<dyn SyncListener>) -> Result<(), CoreError>;  // 5 秒延遲＋5 分鐘週期
    pub fn notify_edited(&self);       // 每次 save_note 後呼叫（save_note 內部也會呼叫）
    pub fn trigger_sync(&self);        // 手動（點狀態列）
    pub fn stop_auto_sync(&self);
}

#[uniffi::export] pub fn store_webdav_password(url: String, username: String, password: String) -> Result<(), CoreError>;
#[uniffi::export] pub fn has_webdav_password(url: String, username: String) -> bool;
#[uniffi::export] pub fn remove_webdav_password(url: String, username: String) -> Result<(), CoreError>;
#[uniffi::export] pub fn test_webdav(url: String, username: String, password: String) -> Result<(), CoreError>;   // 設定頁「測試連線」
```

## 4. 編輯器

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
#[uniffi::export] pub fn word_stats(text: String) -> WordStats;
#[uniffi::export] pub fn word_stats_range(text: String, start: u32, end: u32) -> WordStats;
#[derive(uniffi::Record)] pub struct WordStats { pub total: u32, pub cjk: u32, pub words: u32, pub chars: u32 }
```

## 5. 預覽與主題

```rust
#[uniffi::export] pub fn render_preview(markdown: String, theme_id: String) -> PreviewContent;
#[derive(uniffi::Record)] pub struct PreviewContent { pub body_html: String, pub theme_css: String, pub data_theme: String }   // data_theme："light" / "dark"

#[uniffi::export] pub fn list_themes() -> Vec<ThemeInfo>;
#[derive(uniffi::Record)] pub struct ThemeInfo { pub id: String, pub family: String, pub display_name: String, pub dark: bool }
#[uniffi::export] pub fn resolve_theme(family: String, dark: bool) -> String;   // 回傳 theme_id；找不到時回傳 default
#[uniffi::export] pub fn editor_colors(theme_id: String) -> EditorPalette;
#[derive(uniffi::Record)] pub struct EditorPalette { pub background: String, pub foreground: String, pub selection: String, pub cursor: String }
```

Swift 端組預覽頁：讀 App bundle 內的 `preview.html`，把 `/*THEME_VARS*/` 換成 `theme_css`、`<!--BODY-->` 換成 `body_html`、`<html data-theme>` 設成 `data_theme`；`style.css`、`mermaid.min.js` 以相對路徑從 bundle 載入（不改動內嵌腳本，CSP 雜湊才有效）。`vault://` 由 `WKURLSchemeHandler` 對應到 Vault 資料夾。

## 6. 執行緒

- `NotepadCore` 是 `Send + Sync`；內部以 `Mutex` 保護 Vault／Index
- 會碰檔案或網路的函式（`sync_now`、`test_webdav`、`tree` 等）Swift 端在背景 `Task` 呼叫
- callback（`VaultListener`、`SyncListener`）在背景執行緒觸發；Swift 端自行切回 `MainActor`

## 7. 建置（Mac）

```
apps/macos/scripts/build-core.sh
  1. cargo build -p notepad-ffi --release --target aarch64-apple-darwin
  2. cargo run -p notepad-ffi --features bindgen --bin uniffi-bindgen -- generate --metadata-no-deps --library <lib> --language swift --out-dir apps/macos/Notepad/Generated
  3. 產生 ARM64 NotepadFFI.xcframework（含 notepad_ffiFFI.h 與 module.modulemap）
```

## 變更紀錄

| 日期 | 變更 |
|---|---|
| 2026-12-02 | 初版 |
| 2026-12-02 | `NoteSummary` 新增 `path`；新增 `move_folder`（S1 回饋） |

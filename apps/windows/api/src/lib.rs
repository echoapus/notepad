use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PreviewStyle {
    pub font: String,
    pub font_size: u32,
    pub width: String,
}

impl Default for PreviewStyle {
    fn default() -> Self {
        Self {
            font: "system".into(),
            font_size: 17,
            width: "medium".into(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    NotFound,
    InvalidInput,
    Io,
    Conflict,
    Unsupported,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct NoteSummary {
    pub id: String,
    pub title: String,
    pub notebook: String,
    pub path: String,
    pub created: String,
    pub modified_unix: i64,
    pub is_kanban: bool,
    pub is_todo: bool,
    pub daily: String,
    pub is_pinned: bool,
    pub excerpt: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SearchHit {
    pub note: NoteSummary,
    pub snippet: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NoteDocument {
    pub summary: NoteSummary,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NoteTextMerge {
    pub text: String,
    pub conflicted: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NotebookInfo {
    pub id: String,
    pub title: String,
    pub created: String,
    pub note_count: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct VaultListing {
    pub notebooks: Vec<NotebookInfo>,
    pub notes: Vec<NoteSummary>,
    pub skipped: Vec<SkippedFile>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkippedFile {
    pub path: String,
    pub reason: SkipReason,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    NotUtf8,
    Unreadable,
    Duplicate,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeOrder {
    Title,
    Created,
    Modified,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TrashEntry {
    pub id: String,
    pub title: String,
    pub original_notebook: String,
    pub deleted_unix: i64,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanKind {
    Heading,
    SyntaxMarker,
    Strong,
    Emphasis,
    Strikethrough,
    InlineCode,
    CodeBlock,
    CodeToken,
    MermaidBlock,
    LinkText,
    LinkUrl,
    ListMarker,
    TaskMarker,
    Blockquote,
    Table,
    TablePipe,
    FrontMatter,
    HorizontalRule,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StyledSpan {
    pub start: u32,
    pub end: u32,
    pub kind: SpanKind,
    pub color: Option<String>,
    pub background: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub monospace: bool,
    pub font_scale: f32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodeBoxRange {
    pub start: u32,
    pub end: u32,
    pub language: Option<String>,
    pub is_mermaid: bool,
    pub background: String,
    pub border: String,
    pub content_start: u32,
    pub content_end: u32,
    pub closing_fence_start: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HighlightResult {
    pub spans: Vec<StyledSpan>,
    pub code_boxes: Vec<CodeBoxRange>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatCommand {
    Bold,
    Italic,
    Strikethrough,
    InlineCode,
    Heading { level: u8 },
    BulletList,
    NumberedList,
    TaskList,
    Quote,
    Link,
    Table { rows: u8, cols: u8 },
    CodeBlock { language: String },
    Mermaid,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TextEdit {
    pub start: u32,
    pub end: u32,
    pub new_text: String,
    pub sel_start: u32,
    pub sel_end: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListType {
    Bullet,
    Numbered,
    Task,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct FormatStateInfo {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub inline_code: bool,
    pub heading: u8,
    pub list: Option<ListType>,
    pub quote: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OutlineItem {
    pub level: u8,
    pub title: String,
    pub utf16_offset: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WordStats {
    pub total: u32,
    pub cjk: u32,
    pub words: u32,
    pub chars: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ThemeInfo {
    pub id: String,
    pub family: String,
    pub display_name: String,
    pub dark: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EditorPalette {
    pub background: String,
    pub foreground: String,
    pub selection: String,
    pub cursor: String,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SyncTarget {
    #[default]
    None,
    LocalDir {
        path: String,
    },
    WebDav {
        url: String,
        username: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeletionPolicy {
    Ask,
    Allow { fingerprint: String },
    Restore { fingerprint: String },
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct DeletionLimit {
    pub percent: u32,
    pub min_files: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PendingDeletion {
    pub deleted: u32,
    pub total: u32,
    pub local_missing: u32,
    pub remote_missing: u32,
    // JavaScript numbers cannot round-trip every u64 through Tauri IPC.
    pub fingerprint: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum SyncFailure {
    Offline,
    Message(String),
    MassDeletion(PendingDeletion),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SyncReport {
    pub uploaded: u32,
    pub downloaded: u32,
    pub merged: u32,
    pub conflicts: u32,
    pub deleted: u32,
    pub finished_unix: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ConflictInfo {
    pub copy: NoteSummary,
    pub original: Option<NoteSummary>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum SyncEvent {
    Started,
    Finished(SyncReport),
    Failed(SyncFailure),
}

#[derive(Clone, Deserialize, Serialize)]
pub struct ScheduledSync {
    pub generation: u32,
    pub event: SyncEvent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KanbanColumn {
    pub title: String,
    pub cards: Vec<KanbanCard>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KanbanCard {
    pub text: String,
    pub done: bool,
    pub links: Vec<String>,
    pub has_details: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoardEdit {
    AddColumn {
        title: String,
    },
    RenameColumn {
        column: u32,
        title: String,
    },
    DeleteColumn {
        column: u32,
    },
    MoveColumn {
        from: u32,
        to: u32,
    },
    AddCard {
        column: u32,
        text: String,
    },
    EditCard {
        column: u32,
        index: u32,
        text: String,
    },
    DeleteCard {
        column: u32,
        index: u32,
    },
    SetCardDone {
        column: u32,
        index: u32,
        done: bool,
    },
    MoveCard {
        from_column: u32,
        from_index: u32,
        to_column: u32,
        to_index: u32,
    },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TodoItem {
    pub text: String,
    pub done: bool,
    pub due: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TodoSource {
    pub document: NoteDocument,
    pub items: Vec<TodoItem>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TodoEdit {
    Text { text: String },
    Done { done: bool },
    Due { due: String },
    Delete,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TodoUndo {
    pub id: String,
    pub before: String,
    pub after: String,
}

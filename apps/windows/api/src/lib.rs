use serde::{Deserialize, Serialize};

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

#[derive(Clone, Debug, Deserialize, Serialize)]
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
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct NoteDocument {
    pub summary: NoteSummary,
    pub text: String,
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

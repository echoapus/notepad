use notepad_format::{Command, ListKind};
use notepad_highlight::{Span, StyleKind};
use notepad_merge::MergeResult;
use notepad_theme::EditorColors;

use crate::{count_u32, preview::theme_by_id};

#[uniffi::export]
pub fn html_to_markdown(html: String) -> String {
    let options = htmd::options::Options {
        bare_pre_as_code_block: true,
        nesting_depth_limit: htmd::options::NestingDepthLimit::Error(256),
        ..Default::default()
    };
    htmd::HtmlToMarkdown::builder()
        .options(options)
        .skip_tags(vec!["script", "style"])
        .build()
        .convert(html)
        .unwrap_or_default()
}

#[derive(uniffi::Record)]
pub struct NoteTextMerge {
    pub text: String,
    pub conflicted: bool,
}

#[uniffi::export]
pub fn merge_note_text(base: String, local: String, remote: String) -> NoteTextMerge {
    match notepad_merge::merge(&base, &local, &remote) {
        MergeResult::Clean(text) => NoteTextMerge {
            text,
            conflicted: false,
        },
        MergeResult::Conflict { text } => NoteTextMerge {
            text,
            conflicted: true,
        },
    }
}

#[derive(uniffi::Record)]
pub struct HighlightResult {
    pub spans: Vec<StyledSpan>,
    pub code_boxes: Vec<CodeBoxRange>,
}

#[derive(uniffi::Record)]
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

#[derive(uniffi::Enum, PartialEq, Eq)]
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

#[derive(uniffi::Record)]
pub struct CodeBoxRange {
    pub start: u32,
    pub end: u32,
    pub language: Option<String>,
    pub is_mermaid: bool,
    pub background: String,
    pub border: String,
    /// UTF-16 offset of the first source line after the opening fence.
    pub content_start: u32,
    /// UTF-16 offset of the closing line start or the raw end of an unclosed block.
    pub content_end: u32,
    /// UTF-16 offset of the first closing delimiter, if present.
    pub closing_fence_start: Option<u32>,
}

#[uniffi::export]
pub fn highlight(text: String, theme_id: String) -> HighlightResult {
    let theme = theme_by_id(&theme_id);
    let colors = &theme.editor;
    let highlight = notepad_highlight::highlight(&text, theme);
    HighlightResult {
        spans: highlight
            .spans
            .into_iter()
            .map(|span| style_span(span, colors))
            .collect(),
        code_boxes: highlight
            .code_boxes
            .into_iter()
            .map(|code_box| {
                let (background, border) = if code_box.is_mermaid {
                    (&colors.mermaid_bg, &colors.mermaid_border)
                } else {
                    (&colors.code_block_bg, &colors.code_block_border)
                };
                CodeBoxRange {
                    start: code_box.start,
                    end: code_box.end,
                    language: code_box.language,
                    is_mermaid: code_box.is_mermaid,
                    background: background.clone(),
                    border: border.clone(),
                    content_start: code_box.content_start,
                    content_end: code_box.content_end,
                    closing_fence_start: code_box.closing_fence_start,
                }
            })
            .collect(),
    }
}

fn style_span(span: Span, colors: &EditorColors) -> StyledSpan {
    let mut styled = StyledSpan {
        start: span.start,
        end: span.end,
        kind: SpanKind::SyntaxMarker,
        color: None,
        background: None,
        bold: false,
        italic: false,
        underline: false,
        strikethrough: false,
        monospace: false,
        font_scale: 1.0,
    };
    let (kind, color) = match span.style {
        StyleKind::Heading(level) => {
            styled.bold = true;
            styled.font_scale = 1.0 + 0.1 * f32::from(7 - level);
            (SpanKind::Heading, Some(colors.heading.clone()))
        }
        StyleKind::SyntaxMarker => (SpanKind::SyntaxMarker, Some(colors.syntax_marker.clone())),
        StyleKind::Strong => {
            styled.bold = true;
            (SpanKind::Strong, Some(colors.strong.clone()))
        }
        StyleKind::Emphasis => {
            styled.italic = true;
            (SpanKind::Emphasis, Some(colors.emphasis.clone()))
        }
        StyleKind::Strikethrough => {
            styled.strikethrough = true;
            (SpanKind::Strikethrough, Some(colors.strikethrough.clone()))
        }
        StyleKind::InlineCode => {
            styled.monospace = true;
            styled.background = Some(colors.inline_code_bg.clone());
            (SpanKind::InlineCode, Some(colors.inline_code_fg.clone()))
        }
        StyleKind::CodeBlock => {
            styled.monospace = true;
            styled.background = Some(colors.code_block_bg.clone());
            (SpanKind::CodeBlock, Some(colors.code_block_fg.clone()))
        }
        StyleKind::CodeToken(style) => {
            styled.monospace = true;
            styled.bold = style.bold;
            styled.italic = style.italic;
            styled.underline = style.underline;
            let foreground = notepad_codehl::Color {
                a: 255,
                ..style.foreground
            };
            (SpanKind::CodeToken, Some(foreground.to_hex()))
        }
        StyleKind::MermaidBlock => {
            styled.monospace = true;
            styled.background = Some(colors.mermaid_bg.clone());
            (SpanKind::MermaidBlock, Some(colors.code_block_fg.clone()))
        }
        StyleKind::LinkText => (SpanKind::LinkText, Some(colors.link_text.clone())),
        StyleKind::LinkUrl => (SpanKind::LinkUrl, Some(colors.link_url.clone())),
        StyleKind::ListMarker => (SpanKind::ListMarker, Some(colors.list_marker.clone())),
        StyleKind::TaskMarker { .. } => (SpanKind::TaskMarker, Some(colors.list_marker.clone())),
        StyleKind::Blockquote => {
            styled.italic = true;
            (SpanKind::Blockquote, Some(colors.blockquote.clone()))
        }
        StyleKind::Table => {
            styled.monospace = true;
            (SpanKind::Table, None)
        }
        StyleKind::TablePipe => (SpanKind::TablePipe, Some(colors.table_pipe.clone())),
        StyleKind::FrontMatter => {
            styled.font_scale = 0.9;
            (SpanKind::FrontMatter, Some(colors.front_matter.clone()))
        }
        StyleKind::HorizontalRule => (
            SpanKind::HorizontalRule,
            Some(colors.horizontal_rule.clone()),
        ),
    };
    styled.kind = kind;
    styled.color = color;
    styled
}

#[derive(uniffi::Enum)]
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

impl From<FormatCommand> for Command {
    fn from(command: FormatCommand) -> Self {
        match command {
            FormatCommand::Bold => Self::Bold,
            FormatCommand::Italic => Self::Italic,
            FormatCommand::Strikethrough => Self::Strikethrough,
            FormatCommand::InlineCode => Self::InlineCode,
            FormatCommand::Heading { level } => Self::Heading(level),
            FormatCommand::BulletList => Self::BulletList,
            FormatCommand::NumberedList => Self::NumberedList,
            FormatCommand::TaskList => Self::TaskList,
            FormatCommand::Quote => Self::Quote,
            FormatCommand::Link => Self::Link,
            FormatCommand::Table { rows, cols } => Self::Table {
                rows: usize::from(rows),
                cols: usize::from(cols),
            },
            FormatCommand::CodeBlock { language } => Self::CodeBlock { lang: language },
            FormatCommand::Mermaid => Self::Mermaid,
        }
    }
}

#[derive(uniffi::Record)]
pub struct TextEdit {
    pub start: u32,
    pub end: u32,
    pub new_text: String,
    pub sel_start: u32,
    pub sel_end: u32,
}

#[derive(uniffi::Record)]
pub struct FormatStateInfo {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub inline_code: bool,
    pub heading: u8,
    pub list: Option<ListType>,
    pub quote: bool,
}

#[derive(uniffi::Enum)]
pub enum ListType {
    Bullet,
    Numbered,
    Task,
}

#[uniffi::export]
pub fn apply_format(
    text: String,
    sel_start: u32,
    sel_end: u32,
    command: FormatCommand,
) -> TextEdit {
    let edit = notepad_format::apply(&text, sel_start..sel_end, command.into());
    TextEdit {
        start: edit.range.start,
        end: edit.range.end,
        new_text: edit.new_text,
        sel_start: edit.new_selection.start,
        sel_end: edit.new_selection.end,
    }
}

#[uniffi::export]
pub fn format_state(text: String, cursor: u32) -> FormatStateInfo {
    let state = notepad_format::format_state(&text, cursor);
    FormatStateInfo {
        bold: state.bold,
        italic: state.italic,
        strikethrough: state.strikethrough,
        inline_code: state.inline_code,
        heading: state.heading,
        list: state.list.map(|kind| match kind {
            ListKind::Bullet => ListType::Bullet,
            ListKind::Numbered => ListType::Numbered,
            ListKind::Task => ListType::Task,
        }),
        quote: state.quote,
    }
}

#[derive(uniffi::Record)]
pub struct LanguageOption {
    pub name: String,
    pub token: String,
}

#[uniffi::export]
pub fn list_languages() -> Vec<LanguageOption> {
    notepad_codehl::list_languages()
        .into_iter()
        .filter_map(|language| {
            let token = language.tokens.into_iter().find(|token| {
                !token.is_empty() && !token.contains(char::is_whitespace) && !token.contains('`')
            })?;
            Some(LanguageOption {
                name: language.name,
                token,
            })
        })
        .collect()
}

#[derive(uniffi::Record)]
pub struct WordStats {
    pub total: u32,
    pub cjk: u32,
    pub words: u32,
    pub chars: u32,
}

impl From<notepad_stats::Stats> for WordStats {
    fn from(stats: notepad_stats::Stats) -> Self {
        Self {
            total: count_u32(stats.total),
            cjk: count_u32(stats.cjk_chars),
            words: count_u32(stats.words),
            chars: count_u32(stats.chars),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct OutlineItem {
    pub level: u8,
    pub title: String,
    pub utf16_offset: u32,
}

#[uniffi::export]
pub fn note_outline(markdown: String) -> Vec<OutlineItem> {
    notepad_markdown::headings(&markdown)
        .into_iter()
        .map(|heading| OutlineItem {
            level: heading.level,
            title: heading.title,
            utf16_offset: heading.utf16_offset,
        })
        .collect()
}

#[uniffi::export]
pub fn body_start_utf16(text: String) -> u32 {
    let end = notepad_stats::front_matter_end_byte(&text);
    count_u32(text[..end].encode_utf16().count())
}

#[uniffi::export]
pub fn word_stats(text: String) -> WordStats {
    notepad_stats::count(&text).into()
}

#[uniffi::export]
pub fn word_stats_range(text: String, start: u32, end: u32) -> WordStats {
    notepad_stats::count_range_utf16(&text, start as usize, end as usize).into()
}

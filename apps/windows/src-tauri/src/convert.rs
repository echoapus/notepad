use notepad_ffi as ffi;
use notepad_windows_api as api;

pub(crate) fn core_error(error: ffi::CoreError) -> api::Error {
    use api::ErrorKind;
    use ffi::CoreError;

    let kind = match &error {
        CoreError::NotFound { .. } => ErrorKind::NotFound,
        CoreError::InvalidInput { .. } => ErrorKind::InvalidInput,
        CoreError::EncryptionLocked { .. } => ErrorKind::EncryptionLocked,
        CoreError::WrongPassword { .. } => ErrorKind::WrongPassword,
        CoreError::Unsupported { .. } => ErrorKind::Unsupported,
        CoreError::Io { message } if message.starts_with("This note was modified elsewhere.") => {
            ErrorKind::Conflict
        }
        _ => ErrorKind::Io,
    };
    api::Error {
        kind,
        message: error.to_string(),
    }
}

pub(crate) trait Convert<T> {
    fn convert(self) -> T;
}

impl Convert<ffi::PreviewStyle> for api::PreviewStyle {
    fn convert(self) -> ffi::PreviewStyle {
        ffi::PreviewStyle {
            font: self.font,
            font_size: f64::from(self.font_size),
            width: self.width,
        }
    }
}

macro_rules! record {
    ($source:ident => $target:ident, $name:ident { $($field:ident),+ $(,)? }) => {
        impl Convert<$target::$name> for $source::$name {
            fn convert(self) -> $target::$name {
                let $source::$name { $($field),+ } = self;
                $target::$name { $($field),+ }
            }
        }
    };
}

macro_rules! enumeration {
    ($source:ident => $target:ident, $name:ident { $($variant:ident $({ $($field:ident),+ })?),+ $(,)? }) => {
        impl Convert<$target::$name> for $source::$name {
            fn convert(self) -> $target::$name {
                match self {
                    $($source::$name::$variant $({ $($field),+ })? =>
                        $target::$name::$variant $({ $($field),+ })?,)+
                }
            }
        }
    };
}

record!(ffi => api, NoteSummary {
    id, title, notebook, path, created, modified_unix, is_kanban, daily, is_pinned, excerpt,
});
impl Convert<api::SearchHit> for ffi::SearchHit {
    fn convert(self) -> api::SearchHit {
        api::SearchHit {
            note: self.note.convert(),
            snippet: self.snippet,
        }
    }
}
record!(ffi => api, NotebookInfo { id, title, created, note_count });
record!(ffi => api, TrashEntry { id, title, original_notebook, deleted_unix });
record!(ffi => api, EditorPalette { background, foreground, selection, cursor });
record!(ffi => api, ThemeInfo { id, family, display_name, dark });
record!(ffi => api, TextEdit { start, end, new_text, sel_start, sel_end });
record!(ffi => api, OutlineItem { level, title, utf16_offset });
record!(ffi => api, WordStats { total, cjk, words, chars });
record!(ffi => api, CodeBoxRange {
    start, end, language, is_mermaid, background, border, content_start, content_end,
    closing_fence_start,
});
enumeration!(ffi => api, SkipReason { NotUtf8, Unreadable, Duplicate });
enumeration!(api => ffi, TreeOrder { Title, Created, Modified });
enumeration!(api => ffi, FormatCommand {
    Bold, Italic, Strikethrough, InlineCode, Heading { level }, BulletList, NumberedList,
    TaskList, Quote, Link, Table { rows, cols }, CodeBlock { language }, Mermaid,
});
enumeration!(ffi => api, ListType { Bullet, Numbered, Task });
enumeration!(ffi => api, SpanKind {
    Heading, SyntaxMarker, Strong, Emphasis, Strikethrough, InlineCode, CodeBlock, CodeToken,
    MermaidBlock, LinkText, LinkUrl, ListMarker, TaskMarker, Blockquote, Table, TablePipe,
    FrontMatter, HorizontalRule,
});

impl Convert<api::NoteDocument> for ffi::NoteDocument {
    fn convert(self) -> api::NoteDocument {
        api::NoteDocument {
            summary: self.summary.convert(),
            text: self.text,
        }
    }
}

impl Convert<api::SkippedFile> for ffi::SkippedFile {
    fn convert(self) -> api::SkippedFile {
        api::SkippedFile {
            path: self.path,
            reason: self.reason.convert(),
        }
    }
}

impl Convert<api::VaultListing> for ffi::VaultListing {
    fn convert(self) -> api::VaultListing {
        api::VaultListing {
            notebooks: self.notebooks.into_iter().map(Convert::convert).collect(),
            notes: self.notes.into_iter().map(Convert::convert).collect(),
            skipped: self.skipped.into_iter().map(Convert::convert).collect(),
        }
    }
}

impl Convert<api::StyledSpan> for ffi::StyledSpan {
    fn convert(self) -> api::StyledSpan {
        api::StyledSpan {
            start: self.start,
            end: self.end,
            kind: self.kind.convert(),
            color: self.color,
            background: self.background,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strikethrough: self.strikethrough,
            monospace: self.monospace,
            font_scale: self.font_scale,
        }
    }
}

impl Convert<api::HighlightResult> for ffi::HighlightResult {
    fn convert(self) -> api::HighlightResult {
        api::HighlightResult {
            spans: self.spans.into_iter().map(Convert::convert).collect(),
            code_boxes: self.code_boxes.into_iter().map(Convert::convert).collect(),
        }
    }
}

impl Convert<api::FormatStateInfo> for ffi::FormatStateInfo {
    fn convert(self) -> api::FormatStateInfo {
        api::FormatStateInfo {
            bold: self.bold,
            italic: self.italic,
            strikethrough: self.strikethrough,
            inline_code: self.inline_code,
            heading: self.heading,
            list: self.list.map(Convert::convert),
            quote: self.quote,
        }
    }
}

record!(ffi => api, SyncReport {
    uploaded, downloaded, merged, conflicts, deleted, finished_unix,
});

impl Convert<api::ConflictInfo> for ffi::ConflictInfo {
    fn convert(self) -> api::ConflictInfo {
        api::ConflictInfo {
            copy: self.copy.convert(),
            original: self.original.map(Convert::convert),
        }
    }
}

record!(ffi => api, KanbanCard { text, done, links, has_details });

impl Convert<api::KanbanColumn> for ffi::KanbanColumn {
    fn convert(self) -> api::KanbanColumn {
        api::KanbanColumn {
            title: self.title,
            cards: self.cards.into_iter().map(Convert::convert).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_listing_preserves_skipped_paths_and_reasons() {
        let listing: api::VaultListing = ffi::VaultListing {
            notebooks: Vec::new(),
            notes: Vec::new(),
            skipped: vec![
                ffi::SkippedFile {
                    path: "bad.md".into(),
                    reason: ffi::SkipReason::NotUtf8,
                },
                ffi::SkippedFile {
                    path: ".notebooks/book.md".into(),
                    reason: ffi::SkipReason::Unreadable,
                },
                ffi::SkippedFile {
                    path: "folder/copy.md".into(),
                    reason: ffi::SkipReason::Duplicate,
                },
            ],
        }
        .convert();
        assert_eq!(
            listing
                .skipped
                .iter()
                .map(|file| (file.path.as_str(), file.reason))
                .collect::<Vec<_>>(),
            [
                ("bad.md", api::SkipReason::NotUtf8),
                (".notebooks/book.md", api::SkipReason::Unreadable),
                ("folder/copy.md", api::SkipReason::Duplicate),
            ]
        );
    }
}

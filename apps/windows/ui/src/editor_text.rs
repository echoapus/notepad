use std::borrow::Cow;

/// The textarea and overlay share a view of the complete Markdown document.
pub(crate) struct EditorText<'a> {
    header: &'a str,
    body: &'a str,
    header_units: u32,
    normalize_newlines: bool,
}

impl<'a> EditorText<'a> {
    pub(crate) fn new(text: &'a str, show_properties: bool) -> Self {
        let start = if show_properties { 0 } else { body_start(text) };
        let (header, body) = text.split_at(start);
        Self {
            header,
            body,
            header_units: utf16_len(header),
            normalize_newlines: body.contains('\r'),
        }
    }

    pub(crate) fn visible(&self) -> Cow<'a, str> {
        // HTML textareas normalize line endings. Use the same text in the overlay.
        if self.normalize_newlines {
            Cow::Owned(self.body.replace("\r\n", "\n").replace('\r', "\n"))
        } else {
            Cow::Borrowed(self.body)
        }
    }

    pub(crate) fn join(&self, visible: &str) -> String {
        let separator = if !visible.is_empty() && self.needs_separator() {
            "\n"
        } else {
            ""
        };
        format!("{}{separator}{visible}", self.header)
    }

    pub(crate) fn needs_separator(&self) -> bool {
        !self.header.is_empty() && !self.header.ends_with('\n')
    }

    pub(crate) fn to_full(&self, visible: u32) -> u32 {
        if !self.normalize_newlines {
            return self.header_units + visible;
        }
        let mut offset = visible;
        let mut scanned = 0;
        let mut units = 0;
        for (byte, _) in self.body.match_indices("\r\n") {
            units += utf16_len(&self.body[scanned..byte]);
            if units >= offset {
                break;
            }
            offset += 1;
            scanned = byte;
        }
        self.header_units + offset
    }

    pub(crate) fn to_visible(&self, full: u32) -> u32 {
        let offset = full.saturating_sub(self.header_units);
        if !self.normalize_newlines {
            return offset;
        }
        let mut removed = 0;
        let mut scanned = 0;
        let mut units = 0;
        for (byte, _) in self.body.match_indices("\r\n") {
            units += utf16_len(&self.body[scanned..byte]);
            if units >= offset {
                break;
            }
            removed += 1;
            scanned = byte;
        }
        offset - removed
    }
}

pub(crate) fn utf16_len(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

fn body_start(text: &str) -> usize {
    // Match the delimiter rules in notepad_stats::front_matter_end_byte.
    let Some((first, rest)) = text.split_once('\n') else {
        return 0;
    };
    if first.trim_end_matches([' ', '\t', '\r']) != "---" {
        return 0;
    }
    let mut end = first.len() + 1;
    for line in rest.split_inclusive('\n') {
        end += line.len();
        if matches!(
            line.trim_end_matches(['\n', '\r', ' ', '\t']),
            "---" | "..."
        ) {
            return end;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::{utf16_len, EditorText};

    #[test]
    fn preserves_header_and_maps_utf16_across_crlf() {
        let header = "--- \r\ntitle: 中文 🐹\r\n...\t\r\n";
        let full = format!("{header}字🐹\r\n第二\r\n最後");
        let mapping = EditorText::new(&full, false);
        let start = utf16_len(header);
        assert_eq!(mapping.visible(), "字🐹\n第二\n最後");
        assert_eq!(mapping.join("替換🐹"), format!("{header}替換🐹"));
        assert_eq!(mapping.to_full(3), start + 3);
        assert_eq!(mapping.to_full(7), start + 9);
        assert_eq!(mapping.to_visible(start + 9), 7);
        assert_eq!(mapping.to_visible(start - 1), 0);
        let raw = EditorText::new(&full, true);
        assert_eq!(raw.to_full(0), 0);
        assert_eq!(raw.to_visible(start), start - 3);
    }

    #[test]
    fn joins_empty_body_with_or_without_a_final_newline() {
        for header in ["---\ntitle: Note\n---", "---\ntitle: Note\n---\n"] {
            let mapping = EditorText::new(header, false);
            assert!(mapping.visible().is_empty());
            assert_eq!(mapping.join(""), header);
            assert_eq!(mapping.join("Body"), "---\ntitle: Note\n---\nBody");
        }
    }

    #[test]
    fn leaves_malformed_headers_visible() {
        for text in [
            "---",
            "---\ntitle: Note\n--",
            " ---\ntitle: Note\n---\nBody",
        ] {
            let mapping = EditorText::new(text, false);
            assert_eq!(mapping.visible(), text);
            assert_eq!(mapping.to_full(0), 0);
            assert_eq!(mapping.join("Replacement"), "Replacement");
        }
    }
}

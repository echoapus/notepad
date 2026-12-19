//! Front matter boundaries and single-line YAML values, shared by every crate that reads notes.

/// Split a note into the lines between its front matter delimiters and the body after them.
/// The first line must be `---`; a later `---` or `...` line closes the block.
pub fn split(text: &str) -> Option<(&str, &str)> {
    let (first, rest) = text.split_once('\n')?;
    if first.trim_end_matches(['\r', ' ', '\t']) != "---" {
        return None;
    }
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        if matches!(
            line.trim_end_matches(['\n', '\r', ' ', '\t']),
            "---" | "..."
        ) {
            return Some((&rest[..start], &rest[offset..]));
        }
    }
    None
}

/// Byte offset of the body; 0 without front matter.
pub fn end_byte(text: &str) -> usize {
    split(text).map_or(0, |(_, body)| text.len() - body.len())
}

// shortcut: single-line YAML scalars, use a YAML parser when supporting multiline metadata.
pub fn scalar(value: &str) -> Option<String> {
    let value = value.trim();
    let tail = |text: &str| {
        text.trim().is_empty()
            || (text.starts_with([' ', '\t']) && text.trim_start().starts_with('#'))
    };
    if let Some(value) = value.strip_prefix('"') {
        let mut chars = value.chars();
        let mut result = String::new();
        while let Some(ch) = chars.next() {
            match ch {
                '"' => return tail(chars.as_str()).then_some(result),
                '\\' => result.push(match chars.next()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    '"' => '"',
                    '\\' => '\\',
                    'u' => {
                        let mut code = 0;
                        for _ in 0..4 {
                            code = code * 16 + chars.next()?.to_digit(16)?;
                        }
                        char::from_u32(code)?
                    }
                    _ => return None,
                }),
                _ => result.push(ch),
            }
        }
        None
    } else if let Some(mut value) = value.strip_prefix('\'') {
        let mut result = String::new();
        while let Some((head, rest)) = value.split_once('\'') {
            result.push_str(head);
            if let Some(rest) = rest.strip_prefix('\'') {
                result.push('\'');
                value = rest;
            } else {
                return tail(rest).then_some(result);
            }
        }
        None
    } else if value.starts_with('#') {
        Some(String::new())
    } else {
        let comment = value
            .match_indices('#')
            .find(|(i, _)| value[..*i].ends_with(char::is_whitespace));
        Some(
            value[..comment.map_or(value.len(), |(i, _)| i)]
                .trim_end()
                .to_owned(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_closed_front_matter_only() {
        let text = "--- \r\ntitle: a\r\n... \r\n內文";
        assert_eq!(split(text), Some(("title: a\r\n", "內文")));
        assert_eq!(end_byte(text), text.len() - "內文".len());
        assert_eq!(split("---\n---"), Some(("", "")));
        for text in ["", "---", "---\ntitle: a\n", "\n---\n---\n", "----\n---\n"] {
            assert_eq!(split(text), None);
            assert_eq!(end_byte(text), 0);
        }
    }

    #[test]
    fn reads_quoted_values_and_comments() {
        for (value, expected) in [
            (" plain # note", Some("plain")),
            (r#" "a\"\u4E2D" # note"#, Some("a\"中")),
            (" 'it''s'", Some("it's")),
            (" # only a comment", Some("")),
            (" \"a\"#note", None),
            (" \"open", None),
        ] {
            assert_eq!(scalar(value).as_deref(), expected, "{value}");
        }
    }
}

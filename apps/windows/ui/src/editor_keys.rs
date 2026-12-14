use notepad_windows_api::TextEdit;

pub(crate) fn byte_offset(text: &str, offset: u32) -> Option<usize> {
    let mut remaining = offset as usize;
    for (byte, ch) in text.char_indices() {
        if remaining == 0 {
            return Some(byte);
        }
        remaining = remaining.checked_sub(ch.len_utf16())?;
    }
    (remaining == 0).then_some(text.len())
}

fn units(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}

fn edit(start: u32, end: u32, replacement: String, sel_start: u32, sel_end: u32) -> TextEdit {
    TextEdit {
        start,
        end,
        new_text: replacement,
        sel_start,
        sel_end,
    }
}

fn insert(start: u32, end: u32, text: String) -> TextEdit {
    let cursor = start + units(&text);
    edit(start, end, text, cursor, cursor)
}

pub(crate) fn key_edit(
    text: &str,
    start: u32,
    end: u32,
    key: &str,
    shift: bool,
) -> Option<TextEdit> {
    let start_byte = byte_offset(text, start)?;
    let end_byte = byte_offset(text, end)?;
    let before = &text[..start_byte];
    let line = before.rsplit('\n').next()?;
    let line_start = start - units(line);
    let fence = open_fence(&before[..before.len() - line.len()]);
    if key == "Tab" && fence.is_some() {
        if start == end && !shift {
            return Some(insert(start, end, "    ".into()));
        }
        // A selection ending just after a newline excludes the following line.
        let last_byte = if start != end && text[..end_byte].ends_with('\n') {
            end_byte - 1
        } else {
            text[end_byte..]
                .find('\n')
                .map_or(text.len(), |remaining| end_byte + remaining)
        };
        let selected = &text[start_byte - line.len()..last_byte];
        let mut replacement = String::new();
        let mut first_delta = 0;
        let mut total_delta = 0;
        for (index, source) in selected.split('\n').enumerate() {
            if index > 0 {
                replacement.push('\n');
            }
            let delta = if shift {
                let stripped = source.strip_prefix('\t').unwrap_or_else(|| {
                    let count = source
                        .bytes()
                        .take(4)
                        .take_while(|byte| *byte == b' ')
                        .count();
                    &source[count..]
                });
                replacement.push_str(stripped);
                -((source.len() - stripped.len()) as i32)
            } else {
                replacement.push_str("    ");
                replacement.push_str(source);
                4
            };
            if index == 0 {
                first_delta = delta;
            }
            total_delta += delta;
        }
        let replacement_end = line_start + units(selected);
        let sel_start = if start != end && start == line_start {
            start
        } else {
            start.saturating_add_signed(first_delta).max(line_start)
        };
        let sel_end = end.saturating_add_signed(total_delta).max(sel_start);
        return Some(edit(
            line_start,
            replacement_end,
            replacement,
            sel_start,
            sel_end,
        ));
    }
    if key != "Enter" || shift {
        return None;
    }
    if fence.is_some() {
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        return Some(insert(start, end, format!("\n{}", &line[..indent])));
    }
    if start != end || text[end_byte..].chars().next().is_some_and(|ch| ch != '\n') {
        return None;
    }
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let (indent, body) = line.split_at(indent);
    let (marker, rest) = list_prefix(body)?;
    if rest.trim().is_empty() {
        Some(insert(line_start, end, String::new()))
    } else {
        Some(insert(start, end, format!("\n{indent}{marker}")))
    }
}

fn open_fence(lines: &str) -> Option<(char, usize)> {
    let mut fence = None;
    for line in lines.lines() {
        let line = line.trim_start_matches(' ');
        if let Some(mark @ ('`' | '~')) = line.chars().next() {
            let count = line.chars().take_while(|ch| *ch == mark).count();
            if count >= 3 {
                if let Some((opening, width)) = fence {
                    if mark == opening && count >= width && line[count..].trim().is_empty() {
                        fence = None;
                    }
                } else {
                    fence = Some((mark, count));
                }
            }
        }
    }
    fence
}

fn list_prefix(line: &str) -> Option<(String, &str)> {
    for marker in ["- ", "* ", "+ ", "> "] {
        if let Some(rest) = line.strip_prefix(marker) {
            if marker != "> " {
                for task in ["[ ] ", "[x] ", "[X] "] {
                    if let Some(body) = rest.strip_prefix(task) {
                        return Some((format!("{marker}[ ] "), body));
                    }
                }
            }
            return Some((marker.into(), rest));
        }
    }
    let count = line.bytes().take_while(u8::is_ascii_digit).count();
    let (number, tail) = line.split_at(count);
    let number = number.parse::<u32>().ok()?.checked_add(1)?;
    for suffix in [". ", ") "] {
        if let Some(rest) = tail.strip_prefix(suffix) {
            return Some((format!("{number}{suffix}"), rest));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{byte_offset, key_edit};

    #[test]
    fn list_continuation_keeps_utf16_offsets_and_resets_task_marker() {
        let text = "- [x] 🐈";
        let cursor = text.encode_utf16().count() as u32;
        let edit = key_edit(text, cursor, cursor, "Enter", false).unwrap();
        assert_eq!(edit.start, cursor);
        assert_eq!(edit.new_text, "\n- [ ] ");
        assert!(byte_offset(text, cursor - 1).is_none());
    }
}

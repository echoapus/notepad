//! Line-based parsing and editing of Markdown todo-list notes and daily note metadata.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

#[cfg(test)]
mod tests;

pub const TEMPLATE: &str = "---\ntodo: true\n---\n";

const DUE_PREFIX: &str = " 📅 ";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("This note is not a todo list.")]
    NotTodoList,
    #[error("Todo item index is out of range.")]
    OutOfRange,
    #[error("Todo item text cannot be empty.")]
    EmptyText,
    #[error("Todo item text cannot contain line breaks.")]
    Multiline,
    #[error("Item text cannot end with a due marker (📅 YYYY-MM-DD); use the due date field.")]
    TrailingDueMarker,
    #[error("Invalid date format. Use YYYY-MM-DD.")]
    InvalidDate,
    #[error("Close the open code block before adding a todo item.")]
    OpenFence,
    #[error("Close the open HTML block before adding a todo item.")]
    OpenHtmlBlock,
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    pub text: String,
    pub done: bool,
    pub due: Option<String>,
}

struct ItemSpan {
    start: usize,
    first_content_end: usize,
    block_end: usize,
    done: bool,
    due_start: Option<usize>,
}

struct Scanned {
    spans: Vec<ItemSpan>,
    top_level_fence_at_end: bool,
}

struct PendingItem {
    start: usize,
    end: usize,
    first_content_end: usize,
    done: bool,
    due_start: Option<usize>,
    content_end: usize,
}

pub fn daily_template(date: &str) -> Result<String> {
    if !valid_date(date) {
        return Err(Error::InvalidDate);
    }
    Ok(format!("---\ndaily: {date}\n---\n"))
}

pub fn is_todo_list(text: &str) -> bool {
    front_matter(text).is_some_and(|(header, _)| has_todo_flag(header))
}

pub fn daily_date(text: &str) -> Option<String> {
    let (header, _) = front_matter(text)?;
    front_matter_scalar(header, "daily").filter(|value| valid_date(value))
}

pub fn valid_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        s[0..4].parse::<u32>(),
        s[5..7].parse::<u32>(),
        s[8..10].parse::<u32>(),
    ) else {
        return false;
    };
    if year == 0 || !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = matches!((year % 4, year % 100, year % 400), (0, 1.., _) | (_, _, 0));
            if leap {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    day <= max_day
}

pub fn parse(text: &str) -> Option<Vec<Item>> {
    let spans = scan(text)?.spans;
    Some(
        spans
            .into_iter()
            .map(|span| {
                let text_end = span.due_start.unwrap_or(span.first_content_end);
                let due = span
                    .due_start
                    .map(|s| text[s + DUE_PREFIX.len()..span.first_content_end].to_owned());
                Item {
                    text: text[span.start + 6..text_end].to_owned(),
                    done: span.done,
                    due,
                }
            })
            .collect(),
    )
}

pub fn add(text: &str, item_text: &str, due: Option<&str>) -> Result<String> {
    let scanned = scan(text).ok_or(Error::NotTodoList)?;
    let item_text = validate_item_text(item_text)?;
    validate_due(due)?;
    let expected_count = scanned.spans.len() + 1;
    let insert_at = scanned
        .spans
        .last()
        .map_or(text.len(), |last| last.block_end);

    let before = &text[..insert_at];
    let after = &text[insert_at..];
    let newline = if before.ends_with("\r\n") {
        "\r\n"
    } else if before.ends_with('\n') {
        "\n"
    } else if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let build = |blank_separator: bool| {
        let line = format_insertion(before, newline, item_text, due, blank_separator);
        let mut output = String::with_capacity(text.len() + line.len());
        output.push_str(before);
        output.push_str(&line);
        output.push_str(after);
        output
    };

    let output = build(false);
    let reparsed = scan(&output).ok_or(Error::NotTodoList)?;
    if reparsed.spans.len() == expected_count {
        return Ok(output);
    }

    // CommonMark type-6/7 HTML blocks (such as `<div>...</div>`) only end at a blank line.
    if scanned.spans.is_empty() && !scanned.top_level_fence_at_end {
        let separated = build(true);
        let reparsed = scan(&separated).ok_or(Error::NotTodoList)?;
        if reparsed.spans.len() == expected_count {
            return Ok(separated);
        }
    }

    if scanned.top_level_fence_at_end {
        Err(Error::OpenFence)
    } else {
        Err(Error::OpenHtmlBlock)
    }
}

pub fn edit(text: &str, index: usize, item_text: &str) -> Result<String> {
    let spans = scan(text).ok_or(Error::NotTodoList)?.spans;
    let item_text = validate_item_text(item_text)?;
    let span = spans.get(index).ok_or(Error::OutOfRange)?;
    let text_end = span.due_start.unwrap_or(span.first_content_end);
    let mut output = text.to_owned();
    output.replace_range(span.start + 6..text_end, item_text);
    Ok(output)
}

pub fn set_done(text: &str, index: usize, done: bool) -> Result<String> {
    let spans = scan(text).ok_or(Error::NotTodoList)?.spans;
    let span = spans.get(index).ok_or(Error::OutOfRange)?;
    let mut output = text.to_owned();
    if span.done != done {
        output.replace_range(span.start + 3..span.start + 4, if done { "x" } else { " " });
    }
    Ok(output)
}

pub fn set_due(text: &str, index: usize, due: Option<&str>) -> Result<String> {
    let spans = scan(text).ok_or(Error::NotTodoList)?.spans;
    validate_due(due)?;
    let span = spans.get(index).ok_or(Error::OutOfRange)?;
    let mut output = text.to_owned();
    if let Some(date) = due {
        let replace_start = span.due_start.unwrap_or(span.first_content_end);
        let replacement = format!("{DUE_PREFIX}{date}");
        output.replace_range(replace_start..span.first_content_end, &replacement);
    } else if let Some(due_start) = span.due_start {
        output.replace_range(due_start..span.first_content_end, "");
        // Escape a newly exposed trailing marker so reparsing keeps it as task text.
        if let Some(rel) = trailing_due_start(&text[span.start + 6..due_start]) {
            let escape_pos = span.start + 6 + rel;
            output.replace_range(escape_pos..escape_pos + 1, "\u{00A0}");
        }
    }
    Ok(output)
}

pub fn delete(text: &str, index: usize) -> Result<String> {
    let spans = scan(text).ok_or(Error::NotTodoList)?.spans;
    let span = spans.get(index).ok_or(Error::OutOfRange)?;
    let mut output = text.to_owned();
    output.replace_range(span.start..span.block_end, "");
    Ok(output)
}

fn front_matter(text: &str) -> Option<(&str, &str)> {
    let (first, rest) = text.split_once('\n')?;
    if first.trim_end_matches(['\r', ' ', '\t']) != "---" {
        return None;
    }
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        if matches!(line_text(line).trim_end_matches([' ', '\t']), "---" | "...") {
            return Some((&rest[..line_start], &rest[offset..]));
        }
    }
    None
}

fn front_matter_scalar(header: &str, target: &str) -> Option<String> {
    let mut found = None;
    for line in header.split_inclusive('\n') {
        if let Some((key, value)) = line_text(line).split_once(':') {
            if key == target {
                found = scalar(value);
            }
        }
    }
    found
}

fn has_todo_flag(header: &str) -> bool {
    front_matter_scalar(header, "todo").is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

// Single-line YAML scalar parsing consistent with notepad-vault front matter.
fn scalar(value: &str) -> Option<String> {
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

fn line_text(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
}

fn validate_item_text(text: &str) -> Result<&str> {
    if text.contains(['\n', '\r']) {
        return Err(Error::Multiline);
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(Error::EmptyText);
    }
    if trailing_due_start(trimmed).is_some() {
        return Err(Error::TrailingDueMarker);
    }
    Ok(trimmed)
}

fn validate_due(due: Option<&str>) -> Result<()> {
    if due.is_some_and(|date| !valid_date(date)) {
        return Err(Error::InvalidDate);
    }
    Ok(())
}

fn format_insertion(
    before: &str,
    newline: &str,
    item_text: &str,
    due: Option<&str>,
    blank_separator: bool,
) -> String {
    let mut line = String::new();
    if !before.is_empty() && !before.ends_with('\n') {
        line.push_str(newline);
    }
    if blank_separator
        && !before.is_empty()
        && !before.ends_with("\n\n")
        && !before.ends_with("\n\r\n")
    {
        line.push_str(newline);
    }
    line.push_str("- [ ] ");
    line.push_str(item_text);
    if let Some(date) = due {
        line.push_str(DUE_PREFIX);
        line.push_str(date);
    }
    line.push_str(newline);
    line
}

fn scan(text: &str) -> Option<Scanned> {
    let (header, body) = front_matter(text)?;
    if !has_todo_flag(header) {
        return None;
    }
    let body_offset = text.len() - body.len();
    let mut spans = Vec::new();
    let mut top_level_fence_at_end = false;
    let mut container_depth = 0usize;
    let mut active_item: Option<PendingItem> = None;

    for (event, range) in Parser::new_ext(body, Options::ENABLE_TASKLISTS).into_offset_iter() {
        match event {
            Event::Start(Tag::BlockQuote(_) | Tag::List(_)) => {
                container_depth += 1;
            }
            Event::Start(Tag::Item) => {
                if container_depth == 1
                    && (range.start == 0 || body.as_bytes()[range.start - 1] == b'\n')
                {
                    let start = body_offset + range.start;
                    let end = body_offset + range.end;
                    let first_line = text[start..end].split_inclusive('\n').next().unwrap_or("");
                    if let Some(done) = task_prefix(first_line) {
                        let content = line_text(first_line);
                        let first_content_end = start + content.len();
                        let due_start = find_due_start(content, start);
                        active_item = Some(PendingItem {
                            start,
                            end,
                            first_content_end,
                            done,
                            due_start,
                            content_end: first_content_end,
                        });
                    }
                }
                container_depth += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_)) => {
                container_depth = container_depth.saturating_sub(1);
            }
            Event::End(TagEnd::Item) => {
                container_depth = container_depth.saturating_sub(1);
                if container_depth == 1 {
                    if let Some(item) = active_item.take() {
                        let block_end =
                            trim_trailing_blank_lines(text, item.start, item.end, item.content_end);
                        spans.push(ItemSpan {
                            start: item.start,
                            first_content_end: item.first_content_end,
                            block_end,
                            done: item.done,
                            due_start: item.due_start,
                        });
                    }
                }
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => {
                if container_depth == 0 && range.end == body.len() {
                    top_level_fence_at_end = true;
                }
                if let Some(item) = active_item.as_mut() {
                    item.content_end = item.content_end.max(body_offset + range.end);
                }
            }
            _ => {
                if let Some(item) = active_item.as_mut() {
                    item.content_end = item.content_end.max(body_offset + range.end);
                }
            }
        }
    }

    Some(Scanned {
        spans,
        top_level_fence_at_end,
    })
}

fn trim_trailing_blank_lines(text: &str, start: usize, end: usize, min_end: usize) -> usize {
    let mut trimmed = start;
    let mut offset = start;
    for line in text[start..end].split_inclusive('\n') {
        offset += line.len();
        if offset <= min_end || !line_text(line).bytes().all(|b| b == b' ' || b == b'\t') {
            trimmed = offset;
        }
    }
    trimmed
}

fn task_prefix(line: &str) -> Option<bool> {
    if line.starts_with("- [ ] ") {
        Some(false)
    } else if line.starts_with("- [x] ") || line.starts_with("- [X] ") {
        Some(true)
    } else {
        None
    }
}

fn trailing_due_start(text: &str) -> Option<usize> {
    let suffix_len = DUE_PREFIX.len() + 10;
    if text.len() < suffix_len {
        return None;
    }
    let rel = text.len() - suffix_len;
    if !text.is_char_boundary(rel) {
        return None;
    }
    let date = text[rel..].strip_prefix(DUE_PREFIX)?;
    valid_date(date).then_some(rel)
}

fn find_due_start(content: &str, line_start: usize) -> Option<usize> {
    trailing_due_start(&content[6..]).map(|rel| line_start + 6 + rel)
}

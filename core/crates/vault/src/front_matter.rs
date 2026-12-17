use std::time::SystemTime;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

pub fn normalize(text: &str) -> String {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

pub fn timestamp(at: SystemTime) -> String {
    OffsetDateTime::from(at)
        .to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .expect("system date fits RFC3339")
}

pub(crate) struct FrontMatter<'a> {
    pub title: Option<String>,
    pub created: Option<String>,
    pub notebook: Option<String>,
    pub pinned: bool,
    header: &'a str,
    pub body: &'a str,
}

impl<'a> FrontMatter<'a> {
    pub fn parse(text: &'a str) -> Self {
        let mut parsed = Self {
            title: None,
            created: None,
            notebook: None,
            pinned: false,
            header: "",
            body: text,
        };
        if let Some((_, header)) = text
            .split_once('\n')
            .filter(|(first, _)| first.trim_end_matches([' ', '\t']) == "---")
        {
            let mut offset = 0;
            for line in header.split_inclusive('\n') {
                if matches!(line.trim_end_matches(['\n', ' ', '\t']), "---" | "...") {
                    parsed.header = &header[..offset];
                    parsed.body = &header[offset + line.len()..];
                    for field in parsed.header.lines() {
                        match field.split_once(':') {
                            Some(("title", value)) => parsed.title = scalar(value),
                            Some(("notebook", value)) => {
                                parsed.notebook = scalar(value).filter(|value| !value.is_empty());
                            }
                            Some(("pinned", value)) => {
                                parsed.pinned = scalar(value)
                                    .is_some_and(|value| value.eq_ignore_ascii_case("true"));
                            }
                            Some(("created", value)) => {
                                parsed.created = scalar(value)
                                    .filter(|value| OffsetDateTime::parse(value, &Rfc3339).is_ok());
                            }
                            _ => {}
                        }
                    }
                    break;
                }
                offset += line.len();
            }
        }
        parsed
    }

    pub fn with_body(mut self, body: &'a str) -> Self {
        self.body = body;
        self
    }

    pub fn serialize(&self, title: &str, created: &str) -> String {
        self.serialize_with(title, created, None)
    }

    /// `notebook`: `None` keeps the existing lines, `Some("")` removes them, `Some(id)` sets the field.
    pub fn serialize_with(&self, title: &str, created: &str, notebook: Option<&str>) -> String {
        let mut result = String::from("---\n");
        let mut has_title = false;
        let mut has_created = false;
        for line in self.header.split_inclusive('\n') {
            match line.split_once(':').map(|(key, _)| key) {
                Some("title") => {
                    if !has_title {
                        result.push_str(&format!("title: {}\n", quote(title)));
                        has_title = true;
                    }
                }
                Some("created") => {
                    if !has_created {
                        if line
                            .split_once(':')
                            .and_then(|(_, value)| scalar(value))
                            .as_deref()
                            == Some(created)
                        {
                            result.push_str(line);
                        } else {
                            result.push_str(&format!("created: {created}\n"));
                        }
                        has_created = true;
                    }
                }
                Some("notebook") if notebook.is_some() => {}
                _ => result.push_str(line),
            }
        }
        if !has_title {
            result.push_str(&format!("title: {}\n", quote(title)));
        }
        if !has_created {
            result.push_str(&format!("created: {created}\n"));
        }
        if let Some(notebook) = notebook.filter(|notebook| !notebook.is_empty()) {
            result.push_str(&format!("notebook: {}\n", quote(notebook)));
        }
        result.push_str("---\n");
        result.push_str(self.body);
        result
    }
}

fn quote(value: &str) -> String {
    if !value.is_empty()
        && value.trim() == value
        && !value
            .chars()
            .any(|c| c.is_control() || ":#\"'\\[]{}&,*!|>%@`".contains(c))
        && !value.starts_with(|ch: char| ch.is_ascii_digit() || "-+?.".contains(ch))
        && ![
            "true", "false", "null", "~", "yes", "no", "on", "off", "y", "n",
        ]
        .iter()
        .any(|keyword| value.eq_ignore_ascii_case(keyword))
    {
        return value.to_owned();
    }
    let mut quoted = String::from("\"");
    for ch in value.chars() {
        match ch {
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            '"' | '\\' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            ch if ch.is_control() => quoted.push_str(&format!("\\u{:04X}", ch as u32)),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

// shortcut: single-line YAML scalars, use a YAML parser when supporting multiline metadata.
fn scalar(value: &str) -> Option<String> {
    let value = value.trim();
    let tail = |text: &str| text.trim().is_empty() || text.trim_start().starts_with('#');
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

pub fn note_text(text: &str, fallback_title: &str, created: &str, title: &str) -> (String, String) {
    let text = normalize(text);
    let parsed = FrontMatter::parse(&text);
    let original = parsed
        .title
        .clone()
        .unwrap_or_else(|| heading(parsed.body).unwrap_or(fallback_title).to_owned());
    let updated = parsed.serialize(title, parsed.created.as_deref().unwrap_or(created));
    (original, updated)
}

pub(crate) fn heading(body: &str) -> Option<&str> {
    Parser::new(body)
        .into_offset_iter()
        .find_map(|(event, range)| {
            if matches!(
                event,
                Event::Start(Tag::Heading {
                    level: HeadingLevel::H1,
                    ..
                })
            ) {
                return atx_h1_text(&body[range]);
            }
            None
        })
}

fn atx_h1_text(source: &str) -> Option<&str> {
    let line = source.lines().next()?.trim_start().strip_prefix('#')?;
    if !line.starts_with([' ', '\t']) {
        return None;
    }
    let line = line.trim_end();
    let unclosed = line.trim_end_matches('#');
    let title = if unclosed.ends_with([' ', '\t']) {
        unclosed
    } else {
        line
    };
    Some(title.trim()).filter(|title| !title.is_empty())
}

pub(crate) fn body_excerpt(text: &str, title: &str) -> String {
    let body = FrontMatter::parse(text).body;
    let options = Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH;
    let mut text = String::new();
    let mut heading_source = None;
    let mut skipped_title = false;

    for (event, range) in Parser::new_ext(body, options).into_offset_iter() {
        match event {
            Event::Start(Tag::Heading { .. }) if text.trim().is_empty() => {
                text.clear();
                heading_source = Some(&body[range]);
                continue;
            }
            Event::Text(part) | Event::Code(part) => {
                text.push_str(&part);
                continue;
            }
            Event::SoftBreak | Event::HardBreak if heading_source.is_some() => {
                text.push('\n');
                continue;
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::Start(
                Tag::Heading { .. } | Tag::List(_) | Tag::BlockQuote(_) | Tag::CodeBlock(_),
            )
            | Event::End(
                TagEnd::Paragraph | TagEnd::Item | TagEnd::CodeBlock | TagEnd::Heading(_),
            ) => {}
            _ => continue,
        }

        let source = heading_source.take();
        if let Some(line) = text.lines().find(|line| !line.trim().is_empty()) {
            // An external note can use the raw H1 (including inline formatting) as its title.
            if !skipped_title
                && source.is_some_and(|source| {
                    atx_h1_text(source) == Some(title)
                        || text.split_whitespace().eq(title.split_whitespace())
                })
            {
                skipped_title = true;
            } else {
                let mut collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
                if let Some((end, _)) = collapsed.char_indices().nth(80) {
                    collapsed.truncate(end);
                    collapsed.truncate(collapsed.trim_end().len());
                }
                return collapsed;
            }
        }
        text.clear();
    }
    String::new()
}

/// Replace only the `notebook` line of existing front matter (`""` removes it).
pub(crate) fn replace_notebook(text: &str, notebook: &str) -> Option<String> {
    let value = (!notebook.is_empty()).then(|| quote(notebook));
    replace_field(text, "notebook", value.as_deref())
}

/// Replace only one line of existing front matter (`None` removes it), keeping every other
/// byte. `None` when the text has no front matter.
pub(crate) fn replace_field(text: &str, key: &str, value: Option<&str>) -> Option<String> {
    let parsed = FrontMatter::parse(text);
    if parsed.body.len() == text.len() {
        return None;
    }
    let start = parsed.header.as_ptr() as usize - text.as_ptr() as usize;
    let end = start + parsed.header.len();
    let mut header: String = parsed
        .header
        .split_inclusive('\n')
        .filter(|line| line.split_once(':').map(|(name, _)| name) != Some(key))
        .collect();
    if let Some(value) = value {
        header.push_str(&format!("{key}: {value}\n"));
    }
    Some(format!("{}{header}{}", &text[..start], &text[end..]))
}

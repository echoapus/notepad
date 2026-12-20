//! Line-based editing of Markdown kanban boards.

use std::borrow::Cow;

use pulldown_cmark::{CodeBlockKind, Event, LinkType, Parser, Tag};

#[cfg(test)]
mod tests;

pub const TEMPLATE: &str = "---\nkanban: true\n---\n## To Do\n\n## In Progress\n\n## Done\n";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("This note is not a kanban board.")]
    NotBoard,
    #[error("Column or card index is out of range.")]
    OutOfRange,
    #[error("Column titles and card text cannot contain line breaks.")]
    Multiline,
    #[error("Column title cannot be empty.")]
    EmptyTitle,
    #[error("Close the open code block before adding or moving columns or cards.")]
    OpenFence,
}

type Result<T> = std::result::Result<T, Error>;

pub fn template(columns: &[&str]) -> Result<String> {
    if columns.is_empty() {
        return Ok(TEMPLATE.to_owned());
    }

    let mut text = String::from("---\nkanban: true\n---");
    for (index, title) in columns.iter().enumerate() {
        single_line(title)?;
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::EmptyTitle);
        }
        if index > 0 {
            text.push('\n');
        }
        text.push_str("\n## ");
        text.push_str(title);
    }
    text.push('\n');
    Ok(text)
}

pub struct Board<'a> {
    preamble: &'a str,
    fence_at_end: bool,
    pub columns: Vec<Column<'a>>,
}

pub struct Column<'a> {
    header: Block<'a>,
    pub cards: Vec<Card<'a>>,
    trailing: &'a str,
}

pub struct Card<'a>(Block<'a>);

struct Block<'a> {
    first: Cow<'a, str>,
    rest: &'a str,
    /// Text after a card that is not part of its list item. It stays in the column when
    /// the card is moved or deleted.
    tail: Cow<'a, str>,
}

impl<'a> Block<'a> {
    fn new(first: impl Into<Cow<'a, str>>) -> Self {
        Self {
            first: first.into(),
            rest: "",
            tail: "".into(),
        }
    }

    fn replace_text(&mut self, prefix_len: usize, text: &str) {
        let ending = &self.first[line_text(&self.first).len()..];
        self.first = format!("{}{text}{ending}", &self.first[..prefix_len]).into();
    }

    fn write_to(&self, output: &mut String) {
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&self.first);
        output.push_str(self.rest);
        if !self.tail.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&self.tail);
    }
}

impl<'a> Column<'a> {
    pub fn title(&self) -> &str {
        line_text(&self.header.first)[3..].trim()
    }

    fn card_mut(&mut self, index: usize) -> Result<&mut Card<'a>> {
        self.cards.get_mut(index).ok_or(Error::OutOfRange)
    }

    fn insert_card(&mut self, index: usize, card: Card<'a>) {
        if self.cards.is_empty()
            && self.header.rest.is_empty()
            && self.header.tail.is_empty()
            && !self.trailing.is_empty()
        {
            if let Some(first_blank) = self
                .trailing
                .split_inclusive('\n')
                .next()
                .filter(|line| line.ends_with('\n'))
            {
                let rest = &self.trailing[first_blank.len()..];
                if rest.is_empty() {
                    self.header.tail = if first_blank.ends_with("\r\n") {
                        Cow::Borrowed("\r\n")
                    } else {
                        Cow::Borrowed("\n")
                    };
                } else {
                    self.header.tail = Cow::Borrowed(first_blank);
                    self.trailing = rest;
                }
            }
        }
        self.cards.insert(index, card);
    }

    /// Removes a card, leaving the text that follows it with the preceding block.
    fn remove_card(&mut self, index: usize) -> Card<'a> {
        let mut card = self.cards.remove(index);
        let tail = std::mem::take(&mut card.0.tail);
        if !tail.is_empty() {
            let previous = match index.checked_sub(1) {
                Some(previous) => &mut self.cards[previous].0,
                None => &mut self.header,
            };
            let previous = previous.tail.to_mut();
            if !previous.is_empty() && !previous.ends_with('\n') {
                previous.push('\n');
            }
            previous.push_str(&tail);
        }
        card
    }
}

impl Card<'_> {
    pub fn text(&self) -> &str {
        &line_text(&self.0.first)[6..]
    }

    pub fn done(&self) -> bool {
        self.0.first.as_bytes()[3] != b' '
    }

    /// The card has nested lines that `text` leaves out.
    pub fn has_details(&self) -> bool {
        self.0
            .rest
            .split_inclusive('\n')
            .any(|line| !is_blank_line(line))
    }

    pub fn links(&self) -> Vec<String> {
        Parser::new(line_text(&self.0.first))
            .filter_map(|event| match event {
                Event::Start(Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url,
                    ..
                }) => Some(dest_url.into_string()),
                _ => None,
            })
            .collect()
    }

    fn set_done(&mut self, done: bool) {
        if self.done() != done {
            self.0
                .first
                .to_mut()
                .replace_range(3..4, if done { "x" } else { " " });
        }
    }
}

pub fn is_board(text: &str) -> bool {
    board_body(text).is_some()
}

fn board_body(text: &str) -> Option<&str> {
    let (header, body) = notepad_frontmatter::split(text)?;
    header
        .lines()
        .filter_map(|line| line.split_once(':'))
        .any(|(key, value)| key.trim() == "kanban" && value.trim().eq_ignore_ascii_case("true"))
        .then_some(body)
}

fn line_text(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| line.strip_suffix('\n'))
        .unwrap_or(line)
}

fn is_blank_line(line: &str) -> bool {
    line_text(line)
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t'))
}

/// Length of the part of `rest` that belongs to the card. `item_len` is where its list item ends.
/// Trailing blank lines stay in `tail` so they remain at their position rather than moving with the card.
fn card_rest_len(rest: &str, item_len: usize) -> usize {
    let end = if item_len == 0 || rest[..item_len].ends_with('\n') {
        item_len
    } else {
        rest[item_len..]
            .find('\n')
            .map_or(rest.len(), |newline| item_len + newline + 1)
    };
    split_trailing_blanks(&rest[..end]).0.len()
}

fn single_line(text: &str) -> Result<()> {
    if text.contains(['\n', '\r']) {
        Err(Error::Multiline)
    } else {
        Ok(())
    }
}

/// Splits `text` into its content and any trailing blank lines.
fn split_trailing_blanks(text: &str) -> (&str, &str) {
    let mut split = text.len();
    for line in text.split_inclusive('\n').rev() {
        if is_blank_line(line) {
            split -= line.len();
        } else {
            break;
        }
    }
    text.split_at(split)
}

impl<'a> Board<'a> {
    pub fn parse(text: &'a str) -> Option<Self> {
        let body = board_body(text)?;
        let mut fences = Vec::new();
        let mut items = Vec::new();
        for (event, range) in Parser::new(body).into_offset_iter() {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(_))) => fences.push(range),
                Event::Start(Tag::Item) => items.push(range),
                _ => {}
            }
        }
        let mut fences = fences.into_iter().peekable();
        let mut board = Self {
            preamble: "",
            fence_at_end: false,
            columns: Vec::new(),
        };
        let body_offset = text.len() - body.len();
        let mut offset = body_offset;
        let mut rest_start = 0;
        // End of the current card's list item. Text the parser sees differently stays with the card.
        let mut item_end = text.len();
        for line in body.split_inclusive('\n') {
            let start = offset;
            offset += line.len();
            let body_start = start - body_offset;
            while fences.peek().is_some_and(|range| range.end <= body_start) {
                fences.next();
            }
            if let Some(range) = fences.peek() {
                board.fence_at_end |= range.end == body.len();
                if range.contains(&body_start) {
                    continue;
                }
            }

            if line.starts_with("## ") {
                board.set_rest(
                    &text[rest_start..start],
                    item_end.saturating_sub(rest_start),
                );
                board.finalize_last_column();
                board.columns.push(Column {
                    header: Block::new(line),
                    cards: Vec::new(),
                    trailing: "",
                });
            } else if !board.columns.is_empty()
                && (line.starts_with("- [ ] ")
                    || line.starts_with("- [x] ")
                    || line.starts_with("- [X] "))
            {
                board.set_rest(
                    &text[rest_start..start],
                    item_end.saturating_sub(rest_start),
                );
                if let Some(column) = board.columns.last_mut() {
                    column.cards.push(Card(Block::new(line)));
                }
                item_end = items
                    .binary_search_by_key(&body_start, |range| range.start)
                    .map_or(text.len(), |item| body_offset + items[item].end);
            } else {
                continue;
            }
            rest_start = offset;
        }
        board.set_rest(&text[rest_start..], item_end.saturating_sub(rest_start));
        board.finalize_last_column();
        Some(board)
    }

    fn set_rest(&mut self, rest: &'a str, item_len: usize) {
        match self.columns.last_mut() {
            Some(column) => match column.cards.last_mut() {
                Some(card) => {
                    let (own, tail) = rest.split_at(card_rest_len(rest, item_len.min(rest.len())));
                    card.0.rest = own;
                    card.0.tail = tail.into();
                }
                None => column.header.rest = rest,
            },
            None => self.preamble = rest,
        }
    }

    fn finalize_last_column(&mut self) {
        let Some(column) = self.columns.last_mut() else {
            return;
        };
        let last = match column.cards.last_mut() {
            Some(card) => &mut card.0,
            None => &mut column.header,
        };
        match last.tail {
            Cow::Borrowed(tail) if !tail.is_empty() => {
                let (content, trailing) = split_trailing_blanks(tail);
                last.tail = Cow::Borrowed(content);
                column.trailing = trailing;
            }
            _ if last.tail.is_empty() => {
                let (content, trailing) = split_trailing_blanks(last.rest);
                last.rest = content;
                column.trailing = trailing;
            }
            _ => {}
        }
    }

    pub fn into_text(self) -> Result<String> {
        let mut output = self.preamble.to_owned();
        for column in &self.columns {
            column.header.write_to(&mut output);
            for card in &column.cards {
                card.0.write_to(&mut output);
            }
            if !column.trailing.is_empty() {
                if !output.is_empty() && !output.ends_with('\n') {
                    output.push('\n');
                }
                output.push_str(column.trailing);
            }
        }
        // A fence reaching EOF may swallow a structural line if an edit puts it after the fence.
        if self.fence_at_end {
            let parsed = Board::parse(&output).ok_or(Error::NotBoard)?;
            let expected = self.columns.iter().map(|column| column.cards.len());
            let actual = parsed.columns.iter().map(|column| column.cards.len());
            if !expected.eq(actual) {
                return Err(Error::OpenFence);
            }
        }
        Ok(output)
    }

    fn column_mut(&mut self, index: usize) -> Result<&mut Column<'a>> {
        self.columns.get_mut(index).ok_or(Error::OutOfRange)
    }

    pub fn add_card(&mut self, column: usize, text: &str) -> Result<()> {
        single_line(text)?;
        let column = self.column_mut(column)?;
        let index = column.cards.len();
        column.insert_card(index, Card(Block::new(format!("- [ ] {text}\n"))));
        Ok(())
    }

    pub fn edit_card(&mut self, column: usize, index: usize, text: &str) -> Result<()> {
        single_line(text)?;
        self.column_mut(column)?
            .card_mut(index)?
            .0
            .replace_text(6, text);
        Ok(())
    }

    pub fn delete_card(&mut self, column: usize, index: usize) -> Result<()> {
        let column = self.column_mut(column)?;
        if index >= column.cards.len() {
            return Err(Error::OutOfRange);
        }
        column.remove_card(index);
        Ok(())
    }

    pub fn set_card_done(&mut self, column: usize, index: usize, done: bool) -> Result<()> {
        self.column_mut(column)?.card_mut(index)?.set_done(done);
        Ok(())
    }

    pub fn move_card(
        &mut self,
        from_column: usize,
        from_index: usize,
        to_column: usize,
        to_index: usize,
        auto_done: bool,
    ) -> Result<()> {
        let last = self.columns.len().saturating_sub(1);
        let from_len = self.column_mut(from_column)?.cards.len();
        let to_len = self.column_mut(to_column)?.cards.len();
        if from_index >= from_len || to_index > to_len - (from_column == to_column) as usize {
            return Err(Error::OutOfRange);
        }

        if from_column == to_column && from_index == to_index {
            return Ok(());
        }

        let mut card = self.columns[from_column].remove_card(from_index);
        if auto_done && from_column != to_column && (from_column == last || to_column == last) {
            card.set_done(to_column == last);
        }
        self.columns[to_column].insert_card(to_index, card);
        Ok(())
    }

    pub fn add_column(self, title: &str) -> Result<String> {
        single_line(title)?;
        let check_columns = self.fence_at_end.then_some(self.columns.len() + 1);
        let mut output = self.into_text()?;
        if !output.ends_with('\n') {
            output.push('\n');
        }
        if !output.ends_with("\n\n") && !output.ends_with("\n\r\n") {
            output.push('\n');
        }
        output.push_str(&format!("## {title}\n"));
        if let Some(expected) = check_columns {
            let parsed = Board::parse(&output).ok_or(Error::NotBoard)?;
            if parsed.columns.len() != expected {
                return Err(Error::OpenFence);
            }
        }
        Ok(output)
    }

    pub fn rename_column(&mut self, column: usize, title: &str) -> Result<()> {
        single_line(title)?;
        self.column_mut(column)?.header.replace_text(3, title);
        Ok(())
    }

    pub fn delete_column(&mut self, column: usize) -> Result<()> {
        if column >= self.columns.len() {
            return Err(Error::OutOfRange);
        }
        self.columns.remove(column);
        Ok(())
    }

    pub fn move_column(&mut self, from: usize, to: usize) -> Result<()> {
        if from >= self.columns.len() || to >= self.columns.len() {
            return Err(Error::OutOfRange);
        }
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
        Ok(())
    }
}

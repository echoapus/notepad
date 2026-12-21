//! Daily note front matter parsing and date validation.

use notepad_frontmatter::{scalar, split};

#[cfg(test)]
mod tests;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Invalid date format. Use YYYY-MM-DD.")]
    InvalidDate,
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn daily_template(date: &str) -> Result<String> {
    if !valid_date(date) {
        return Err(Error::InvalidDate);
    }
    Ok(format!("---\ndaily: {date}\n---\n"))
}

pub fn daily_date(text: &str) -> Option<String> {
    let (header, _) = split(text)?;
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

fn front_matter_scalar(header: &str, target: &str) -> Option<String> {
    header
        .lines()
        .filter_map(|line| line.split_once(':'))
        .rfind(|(key, _)| *key == target)
        .and_then(|(_, value)| scalar(value))
}

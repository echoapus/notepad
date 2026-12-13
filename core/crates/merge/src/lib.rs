//! Three-way Markdown merge and conflict-copy text.

use std::time::SystemTime;

use notepad_vault::{normalize, note_text, timestamp};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MergeResult {
    Clean(String),
    Conflict {
        /// Merged text with diff3 conflict markers.
        text: String,
    },
}

pub fn merge(base: &str, local: &str, remote: &str) -> MergeResult {
    match diffy::merge(&normalize(base), &normalize(local), &normalize(remote)) {
        Ok(text) => MergeResult::Clean(text),
        Err(text) => MergeResult::Conflict { text },
    }
}

pub fn conflict_title(original: &str, date: &str) -> String {
    format!("{original} (conflict {date})")
}

pub fn conflict_text(text: &str, fallback_title: &str, at: SystemTime) -> String {
    let created = timestamp(at);
    let (title, _) = note_text(text, fallback_title, &created, fallback_title);
    let (date, _) = created.split_once('T').expect("RFC3339 date");
    let title = conflict_title(&title, date);
    note_text(text, fallback_title, &created, &title).1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_non_overlapping_unicode_changes() {
        assert_eq!(
            merge("甲\n分隔\n乙\n", "甲😃\n分隔\n乙\n", "甲\n分隔\n新乙\n"),
            MergeResult::Clean("甲😃\n分隔\n新乙\n".into()),
        );
    }

    #[test]
    fn reports_same_line_conflict() {
        assert_eq!(
            merge("甲\n", "乙\n", "丙\n"),
            MergeResult::Conflict {
                text: "<<<<<<< ours\n乙\n||||||| original\n甲\n=======\n丙\n>>>>>>> theirs\n"
                    .into(),
            },
        );
    }

    #[test]
    fn ignores_bom_and_platform_newlines() {
        assert_eq!(
            merge("甲\r\n", "\u{feff}甲\r\n", "甲\n"),
            MergeResult::Clean("甲\n".into()),
        );
    }

    #[test]
    fn accepts_identical_changes() {
        assert_eq!(
            merge("原稿\n", "改稿 ✍️\r\n", "改稿 ✍️\n"),
            MergeResult::Clean("改稿 ✍️\n".into()),
        );
    }

    #[test]
    fn takes_the_changed_side() {
        let base = "甲\n";
        let changed = "乙\r";
        let expected = MergeResult::Clean("乙\n".into());
        assert_eq!(merge(base, base, changed), expected);
        assert_eq!(merge(base, changed, base), expected);
    }

    #[test]
    fn adds_suffix_to_existing_title() {
        assert_eq!(
            conflict_title("甲", "1970-01-01"),
            "甲 (conflict 1970-01-01)"
        );
        assert!(conflict_text("# 甲\n", "filename", std::time::UNIX_EPOCH)
            .contains("title: 甲 (conflict 1970-01-01)\n"));
    }
}

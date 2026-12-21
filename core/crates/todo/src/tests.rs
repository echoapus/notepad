use super::*;

#[test]
fn validates_calendar_dates_including_leap_years() {
    for valid in [
        "2024-02-29",
        "2000-02-29",
        "2026-01-31",
        "2026-04-30",
        "2026-12-31",
    ] {
        assert!(valid_date(valid), "{valid}");
    }
    for invalid in [
        "",
        "2026-02-29",
        "2026-02-30",
        "1900-02-29",
        "2026-13-01",
        "2026-00-10",
        "2026-01-00",
        "2026-04-31",
        "0000-01-01",
        "2026-1-01",
        "+026-01-01",
        "2026/01/01",
        "2026-01-é",
    ] {
        assert!(!valid_date(invalid), "{invalid}");
    }
}

#[test]
fn extracts_daily_date_from_front_matter() {
    for (text, expected) in [
        ("---\ndaily: 2026-12-13\n---\n", Some("2026-12-13")),
        (
            "---\ndaily: 2026-12-13 # journal\n---\n",
            Some("2026-12-13"),
        ),
        (
            "---\ndaily: \"2024-02-29\" # leap\n---\n",
            Some("2024-02-29"),
        ),
        (
            "---\ndaily: '2026-04-30'  # note\r\n...\r\n",
            Some("2026-04-30"),
        ),
        ("---\n  daily: 2026-12-13\n---\n", None),
        ("---\nmeta:\n  daily: 2026-12-13\n---\n", None),
        ("---\nnotes: |\n  daily: 2026-12-13\n---\n", None),
        ("---\ndaily: 2026-12-13#journal\n---\n", None),
        ("---\ndaily: \"2026-12-13\"#journal\n---\n", None),
        ("---\ndaily: \"2026-12-13\" extra\n---\n", None),
        ("---\ndaily: 2026-02-30\n---\n", None),
        ("---\ndaily: \"2026-12-13'\n---\n", None),
        ("---\ndaily: 2026-12-13\n正文\n", None),
        ("---\ntitle: 一般\n---\ndaily: 2026-12-13\n", None),
    ] {
        assert_eq!(daily_date(text).as_deref(), expected, "{text}");
    }
}

#[test]
fn builds_daily_template_and_rejects_invalid_dates() {
    assert_eq!(
        daily_template("2026-12-13").unwrap(),
        "---\ndaily: 2026-12-13\n---\n"
    );
    for bad_date in ["", "2026-02-30", "2026-13-01"] {
        assert!(matches!(daily_template(bad_date), Err(Error::InvalidDate)));
    }
}

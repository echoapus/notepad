use super::*;

const HEADER: &str = "---\ntodo: true\n---\n";

#[test]
fn requires_closed_front_matter_with_true_marker() {
    for text in [
        "- [ ] 沒有 front matter\n",
        "---\ntodo: false\n---\n- [ ] 任務\n",
        "---\ntodo: true\n- [ ] 沒關 front matter\n",
        "---\n---\ntodo: true\n- [ ] 在本文裡\n",
        "---\n  todo: true\n---\n- [ ] 縮排鍵不應成立\n",
        "---\nmeta:\n  todo: true\n---\n- [ ] 巢狀鍵不應成立\n",
        "---\nnotes: |\n  todo: true\n---\n- [ ] 區塊純量不應成立\n",
        "---\ntodo: true#notcomment\n---\n- [ ] 黏在一起不應成立\n",
        "---\ntodo: \"true\"#bad\n---\n- [ ] 引號後無空白註解\n",
        "---\ntodo: true\ntodo: false\n---\n- [ ] 後者覆蓋\n",
    ] {
        assert!(!is_todo_list(text), "{text}");
        assert!(parse(text).is_none(), "{text}");
        assert!(matches!(add(text, "新項目", None), Err(Error::NotTodoList)));
    }

    assert_eq!(parse(TEMPLATE), Some(Vec::new()));
    for valid in [
        "---\r\ntodo: TrUe  \r\n...\r\n- [ ] 任務",
        "---\ntodo: true # 清單註解\n---\n- [ ] 任務\n",
        "---\ntodo: \"true\" # 引號值\n---\n- [ ] 任務\n",
        "---\ntodo: 'TrUe'  # 單引號\n---\n- [ ] 任務\n",
    ] {
        assert!(is_todo_list(valid), "{valid}");
        assert_eq!(
            parse(valid),
            Some(vec![Item {
                text: "任務".into(),
                done: false,
                due: None,
            }]),
            "{valid}"
        );
    }
}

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
fn parses_items_due_dates_and_ignores_fences_and_indented_tasks() {
    let text = concat!(
        "---\ntitle: 待辦\ntodo: true\n---\n",
        "# 本週\n",
        "  - [ ] 縮排項目不應解析\n",
        "\t- [x] Tab 縮排不應解析\n",
        "> - [ ] 引用內不應解析\n",
        "- 一般項目\n  - [ ] 子項目不應解析\n",
        "```markdown\n- [ ] 在反引號程式碼區塊裡\n```\n",
        "~~~\n- [ ] 在波浪號程式碼區塊裡\n~~~\n",
        "````\n```\n- [ ] 在四個反引號裡\n````\n",
        "- [ ] 買牛奶 📅 2026-12-20\n",
        "  子項目\n",
        "- [x] 繳電話費\n",
        "- [X] 無效日期保留原文 📅 2026-02-30\n",
    );
    let items = parse(text).unwrap();
    assert_eq!(
        items,
        vec![
            Item {
                text: "買牛奶".into(),
                done: false,
                due: Some("2026-12-20".into()),
            },
            Item {
                text: "繳電話費".into(),
                done: true,
                due: None,
            },
            Item {
                text: "無效日期保留原文 📅 2026-02-30".into(),
                done: true,
                due: None,
            },
        ]
    );
}

#[test]
fn handles_list_contained_fences_and_standalone_code_blocks() {
    // An unclosed fence inside a list item ends at the next top-level item in CommonMark.
    let list_fence = format!("{HEADER}- [ ] A\n  ~~~\n  sample\n- [ ] B\n");
    let items = parse(&list_fence).unwrap();
    assert_eq!(
        items,
        vec![
            Item {
                text: "A".into(),
                done: false,
                due: None,
            },
            Item {
                text: "B".into(),
                done: false,
                due: None,
            },
        ]
    );
    assert_eq!(
        delete(&list_fence, 0).unwrap(),
        format!("{HEADER}- [ ] B\n")
    );

    let trailing_list_fence = format!("{HEADER}- [ ] A\n  ~~~\n  sample\n");
    let appended = add(&trailing_list_fence, "B", None).unwrap();
    assert_eq!(appended, list_fence);

    // A standalone fence indented one space is not part of the preceding list item.
    let standalone = format!("{HEADER}- [ ] A\n ```\n code\n ```\n");
    assert_eq!(
        delete(&standalone, 0).unwrap(),
        format!("{HEADER} ```\n code\n ```\n")
    );
    assert_eq!(
        add(&standalone, "B", None).unwrap(),
        format!("{HEADER}- [ ] A\n- [ ] B\n ```\n code\n ```\n")
    );

    // A properly indented fence belongs to the list item and is deleted with it.
    let nested_fence = format!("{HEADER}- [ ] A\n  ```\n  - [ ] 程式碼裡\n  ```\n- [ ] B\n");
    assert_eq!(parse(&nested_fence).unwrap().len(), 2);
    assert_eq!(
        delete(&nested_fence, 0).unwrap(),
        format!("{HEADER}- [ ] B\n")
    );

    // Trailing blank lines inside an unclosed list-contained fence stay inside the item (CRLF).
    let crlf_header = "---\r\ntodo: true\r\n---\r\n";
    let crlf_fence = format!("{crlf_header}- [ ] A\r\n  ~~~\r\n  sample\r\n  \r\n");
    let crlf_added = add(&crlf_fence, "B", None).unwrap();
    assert_eq!(
        crlf_added,
        format!("{crlf_header}- [ ] A\r\n  ~~~\r\n  sample\r\n  \r\n- [ ] B\r\n")
    );
    assert_eq!(parse(&crlf_added).unwrap().len(), 2);
    assert_eq!(delete(&crlf_fence, 0).unwrap(), crlf_header);
    assert_eq!(
        delete(&crlf_added, 0).unwrap(),
        format!("{crlf_header}- [ ] B\r\n")
    );

    // Blank lines after a closed list-contained fence remain outside the item.
    let crlf_closed = format!("{crlf_header}- [ ] A\r\n  ~~~\r\n  sample\r\n  ~~~\r\n  \r\n");
    assert_eq!(
        add(&crlf_closed, "B", None).unwrap(),
        format!("{crlf_header}- [ ] A\r\n  ~~~\r\n  sample\r\n  ~~~\r\n- [ ] B\r\n  \r\n")
    );
    assert_eq!(
        delete(&crlf_closed, 0).unwrap(),
        format!("{crlf_header}  \r\n")
    );
}

#[test]
fn preserves_unchanged_bytes_across_crlf_and_non_task_content() {
    let text = concat!(
        "---\r\ntitle: 待辦\r\ntodo: true\r\n---\r\n",
        "# 標題\r\n前言\r\n\r\n",
        "- [X] 買牛奶 📅 2026-12-20\r\n",
        "  子說明\r\n\r\n",
        "```\r\n- [ ] 忽略\r\n```\r\n",
        "- [ ] 寄信",
    );
    assert_eq!(set_done(text, 0, true).unwrap(), text);
    assert_eq!(edit(text, 0, "買牛奶").unwrap(), text);
    assert_eq!(set_due(text, 0, Some("2026-12-20")).unwrap(), text);
    assert_eq!(set_due(text, 1, None).unwrap(), text);
}

#[test]
fn adds_items_with_and_without_existing_items_or_trailing_newlines() {
    // Empty body with trailing newline
    let added = add(TEMPLATE, "買牛奶", Some("2026-12-20")).unwrap();
    assert_eq!(added, format!("{HEADER}- [ ] 買牛奶 📅 2026-12-20\n"));

    // Empty body without trailing newline after front matter
    let no_nl = "---\ntodo: true\n---";
    assert_eq!(
        add(no_nl, "第一項", None).unwrap(),
        "---\ntodo: true\n---\n- [ ] 第一項\n"
    );

    // Non-empty body without items and without trailing newline
    let prose = format!("{HEADER}備註");
    assert_eq!(
        add(&prose, "第一項", None).unwrap(),
        format!("{HEADER}備註\n- [ ] 第一項\n")
    );

    // Inserts right after last item block (including continuation), before trailing prose
    let with_footer = format!("{HEADER}- [ ] 甲\n  附註\n\n## 尾段\n");
    assert_eq!(
        add(&with_footer, "  乙  ", Some("2026-12-25")).unwrap(),
        format!("{HEADER}- [ ] 甲\n  附註\n- [ ] 乙 📅 2026-12-25\n\n## 尾段\n")
    );

    // Existing item without trailing newline and CRLF preservation
    let crlf = "---\r\ntodo: true\r\n---\r\n- [ ] 甲";
    assert_eq!(
        add(crlf, "乙", None).unwrap(),
        "---\r\ntodo: true\r\n---\r\n- [ ] 甲\r\n- [ ] 乙\r\n"
    );
}

#[test]
fn edits_text_while_keeping_done_due_and_continuation_lines() {
    let text = format!("{HEADER}- [X] 買牛奶 📅 2026-12-20\n  全脂\n\t兩瓶\n- [ ] 寄信\n");
    let edited = edit(&text, 0, "買豆漿").unwrap();
    assert_eq!(
        edited,
        format!("{HEADER}- [X] 買豆漿 📅 2026-12-20\n  全脂\n\t兩瓶\n- [ ] 寄信\n")
    );
    let edited = edit(&edited, 1, "回信").unwrap();
    assert_eq!(
        edited,
        format!("{HEADER}- [X] 買豆漿 📅 2026-12-20\n  全脂\n\t兩瓶\n- [ ] 回信\n")
    );
}

#[test]
fn toggles_done_state_and_preserves_uppercase_marker() {
    let text = format!("{HEADER}- [ ] 甲\n- [X] 乙\n");
    let checked = set_done(&text, 0, true).unwrap();
    assert_eq!(checked, format!("{HEADER}- [x] 甲\n- [X] 乙\n"));
    assert_eq!(set_done(&checked, 1, true).unwrap(), checked);
    let unchecked = set_done(&checked, 1, false).unwrap();
    assert_eq!(unchecked, format!("{HEADER}- [x] 甲\n- [ ] 乙\n"));
}

#[test]
fn sets_replaces_and_clears_due_dates() {
    let text = format!("{HEADER}- [ ] 甲\r\n- [x] 乙 📅 2026-12-20\r\n");
    let set = set_due(&text, 0, Some("2026-12-25")).unwrap();
    assert_eq!(
        set,
        format!("{HEADER}- [ ] 甲 📅 2026-12-25\r\n- [x] 乙 📅 2026-12-20\r\n")
    );
    let replaced = set_due(&set, 1, Some("2024-02-29")).unwrap();
    assert_eq!(
        replaced,
        format!("{HEADER}- [ ] 甲 📅 2026-12-25\r\n- [x] 乙 📅 2024-02-29\r\n")
    );
    let cleared = set_due(&replaced, 0, None).unwrap();
    assert_eq!(
        cleared,
        format!("{HEADER}- [ ] 甲\r\n- [x] 乙 📅 2024-02-29\r\n")
    );
    let cleared = set_due(&cleared, 1, None).unwrap();
    assert_eq!(cleared, format!("{HEADER}- [ ] 甲\r\n- [x] 乙\r\n"));
}

#[test]
fn rejects_trailing_due_marker_in_text_and_preserves_text_on_set_due() {
    let text = format!("{HEADER}- [ ] 甲\n");
    for suffix in ["Renew 📅 2026-12-20", "Renew 📅 2026-12-20  "] {
        assert!(matches!(
            add(&text, suffix, None),
            Err(Error::TrailingDueMarker)
        ));
        assert!(matches!(
            add(&text, suffix, Some("2026-12-25")),
            Err(Error::TrailingDueMarker)
        ));
        assert!(matches!(
            edit(&text, 0, suffix),
            Err(Error::TrailingDueMarker)
        ));
    }

    // Non-trailing, invalid-date, or non-ASCII-space markers are treated as ordinary text.
    let added = add(&text, "Renew 📅 2026-12-20 備註", None).unwrap();
    let added = add(&added, "Renew 📅 2026-02-30", None).unwrap();
    let added = add(&added, "Renew\u{00A0}📅 2026-12-20", None).unwrap();
    let parsed = parse(&added).unwrap();
    assert_eq!(parsed[1].text, "Renew 📅 2026-12-20 備註");
    assert_eq!(parsed[1].due, None);
    assert_eq!(parsed[2].text, "Renew 📅 2026-02-30");
    assert_eq!(parsed[2].due, None);
    assert_eq!(parsed[3].text, "Renew\u{00A0}📅 2026-12-20");
    assert_eq!(parsed[3].due, None);

    // Clearing removes only the last marker and escapes an exposed earlier marker with U+00A0.
    let double = format!("{HEADER}- [ ] Renew 📅 2026-12-20 📅 2026-12-25\n");
    let parsed = parse(&double).unwrap();
    assert_eq!(parsed[0].text, "Renew 📅 2026-12-20");
    assert_eq!(parsed[0].due.as_deref(), Some("2026-12-25"));
    let cleared = set_due(&double, 0, None).unwrap();
    let expected = format!("{HEADER}- [ ] Renew\u{00A0}📅 2026-12-20\n");
    assert_eq!(cleared, expected);
    let reparsed = parse(&cleared).unwrap();
    assert_eq!(reparsed.len(), 1);
    assert_eq!(reparsed[0].text, "Renew\u{00A0}📅 2026-12-20");
    assert_eq!(reparsed[0].due, None);
    assert_eq!(set_due(&cleared, 0, None).unwrap(), cleared);

    // Replacing swaps only the last marker and preserves the full task text.
    let replaced = set_due(&double, 0, Some("2026-12-31")).unwrap();
    let expected = format!("{HEADER}- [ ] Renew 📅 2026-12-20 📅 2026-12-31\n");
    assert_eq!(replaced, expected);
    let reparsed = parse(&replaced).unwrap();
    assert_eq!(reparsed.len(), 1);
    assert_eq!(reparsed[0].text, "Renew 📅 2026-12-20");
    assert_eq!(reparsed[0].due.as_deref(), Some("2026-12-31"));

    // Setting a due date after clearing appends a marker without disturbing the escaped text.
    let reset = set_due(&cleared, 0, Some("2026-12-31")).unwrap();
    let expected = format!("{HEADER}- [ ] Renew\u{00A0}📅 2026-12-20 📅 2026-12-31\n");
    assert_eq!(reset, expected);
    let reparsed = parse(&reset).unwrap();
    assert_eq!(reparsed[0].text, "Renew\u{00A0}📅 2026-12-20");
    assert_eq!(reparsed[0].due.as_deref(), Some("2026-12-31"));

    // Three consecutive markers (CRLF): clearing escapes only the newly exposed trailing marker.
    let triple = format!("{HEADER}- [ ] Renew 📅 2026-12-10 📅 2026-12-20 📅 2026-12-25\r\n");
    let cleared = set_due(&triple, 0, None).unwrap();
    let expected = format!("{HEADER}- [ ] Renew 📅 2026-12-10\u{00A0}📅 2026-12-20\r\n");
    assert_eq!(cleared, expected);
    let reparsed = parse(&cleared).unwrap();
    assert_eq!(reparsed[0].text, "Renew 📅 2026-12-10\u{00A0}📅 2026-12-20");
    assert_eq!(reparsed[0].due, None);

    // Invalid-date markers before a valid due date stay unescaped when clearing.
    let invalid_then_valid = format!("{HEADER}- [ ] Renew 📅 2026-02-30 📅 2026-12-25\n");
    let cleared = set_due(&invalid_then_valid, 0, None).unwrap();
    assert_eq!(cleared, format!("{HEADER}- [ ] Renew 📅 2026-02-30\n"));
    let reparsed = parse(&cleared).unwrap();
    assert_eq!(reparsed[0].text, "Renew 📅 2026-02-30");
    assert_eq!(reparsed[0].due, None);
}

#[test]
fn deletes_item_along_with_indented_continuation_lines() {
    let text = concat!(
        "---\ntodo: true\n---\n",
        "- [ ] 整理照片\n",
        "  子項目一\n",
        "\t- [ ] 縮排子待辦\n",
        "\n",
        "- [ ] 保留項目",
    );
    let after_first = delete(text, 0).unwrap();
    assert_eq!(after_first, format!("{HEADER}\n- [ ] 保留項目"));
    let after_second = delete(&after_first, 0).unwrap();
    assert_eq!(after_second, format!("{HEADER}\n"));
}

#[test]
fn rejects_invalid_inputs_and_open_fences() {
    let text = format!("{HEADER}- [ ] 甲\n");
    assert!(matches!(edit(&text, 1, "乙"), Err(Error::OutOfRange)));
    assert!(matches!(set_done(&text, 1, true), Err(Error::OutOfRange)));
    assert!(matches!(set_due(&text, 1, None), Err(Error::OutOfRange)));
    assert!(matches!(delete(&text, 1), Err(Error::OutOfRange)));

    for blank in ["", "  \t "] {
        assert!(matches!(add(&text, blank, None), Err(Error::EmptyText)));
        assert!(matches!(edit(&text, 0, blank), Err(Error::EmptyText)));
    }
    for multi in ["甲\n乙", "甲\r乙"] {
        assert!(matches!(add(&text, multi, None), Err(Error::Multiline)));
        assert!(matches!(edit(&text, 0, multi), Err(Error::Multiline)));
    }
    for bad_date in ["", "2026-02-30", "2026-13-01"] {
        assert!(matches!(
            add(&text, "乙", Some(bad_date)),
            Err(Error::InvalidDate)
        ));
        assert!(matches!(
            set_due(&text, 0, Some(bad_date)),
            Err(Error::InvalidDate)
        ));
        assert!(matches!(daily_template(bad_date), Err(Error::InvalidDate)));
    }

    let open_fence = format!("{HEADER}```\n未關閉");
    assert!(matches!(
        add(&open_fence, "乙", None),
        Err(Error::OpenFence)
    ));
    let tilde_fence = format!("{HEADER}~~~\n未關閉\n");
    assert!(matches!(
        add(&tilde_fence, "乙", None),
        Err(Error::OpenFence)
    ));
    let closed_fence = format!("{open_fence}\n```");
    assert_eq!(
        add(&closed_fence, "乙", None).unwrap(),
        format!("{closed_fence}\n- [ ] 乙\n")
    );
}

#[test]
fn handles_html_blocks_before_first_task() {
    let html_lf = format!("{HEADER}<div>\ncontent\n</div>\n");
    let added = add(&html_lf, "乙", None).unwrap();
    assert_eq!(
        added,
        format!("{HEADER}<div>\ncontent\n</div>\n\n- [ ] 乙\n")
    );
    assert_eq!(
        parse(&added).unwrap(),
        vec![Item {
            text: "乙".into(),
            done: false,
            due: None,
        }]
    );

    let html_no_nl = format!("{HEADER}<div>\ncontent\n</div>");
    assert_eq!(
        add(&html_no_nl, "乙", None).unwrap(),
        format!("{HEADER}<div>\ncontent\n</div>\n\n- [ ] 乙\n")
    );

    let html_crlf = "---\r\ntodo: true\r\n---\r\n<div>\r\ncontent\r\n</div>\r\n";
    assert_eq!(
        add(html_crlf, "乙", None).unwrap(),
        "---\r\ntodo: true\r\n---\r\n<div>\r\ncontent\r\n</div>\r\n\r\n- [ ] 乙\r\n"
    );

    let html_separated = format!("{HEADER}<div>\ncontent\n</div>\n\n");
    assert_eq!(
        add(&html_separated, "乙", None).unwrap(),
        format!("{HEADER}<div>\ncontent\n</div>\n\n- [ ] 乙\n")
    );

    // Unclosed type-1/2 HTML blocks cannot be closed by a blank line and must not report OpenFence.
    for unclosed_html in [
        format!("{HEADER}<!-- unclosed\n"),
        format!("{HEADER}<pre>\nunclosed\n"),
    ] {
        assert!(
            matches!(add(&unclosed_html, "乙", None), Err(Error::OpenHtmlBlock)),
            "{unclosed_html}"
        );
    }
}

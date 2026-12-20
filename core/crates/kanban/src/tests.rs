use super::*;

const HEADER: &str = "---\nkanban: true\n---\n";

#[test]
fn template_uses_default_or_trimmed_custom_columns() {
    assert_eq!(template(&[]).unwrap(), TEMPLATE);
    assert_eq!(
        template(&["To Do", "In Progress", "Done"]).unwrap(),
        TEMPLATE
    );
    let text = template(&["  排程 ", "\t已發佈"]).unwrap();
    assert_eq!(text, format!("{HEADER}## 排程\n\n## 已發佈\n"));
    let board = Board::parse(&text).unwrap();
    assert_eq!(board.columns.len(), 2);
    assert_eq!(board.columns[0].title(), "排程");
    assert_eq!(board.columns[1].title(), "已發佈");
}

#[test]
fn template_rejects_blank_or_multiline_titles() {
    for title in ["", " \t"] {
        assert!(matches!(template(&["有效", title]), Err(Error::EmptyTitle)));
    }
    for title in ["一\n二", "一\r二", "一\n"] {
        assert!(matches!(template(&["有效", title]), Err(Error::Multiline)));
    }
}

#[test]
fn round_trips_preamble_column_notes_and_fenced_code() {
    let text = concat!(
        "---\n  kanban: TrUe  \n## metadata\n...\n",
        "前言\n\n~~~markdown\n## not a column\n~~~\n",
        "## 工作  \n欄說明\n\n",
        "- [ ] [規格](specs/%E7%99%BB%E5%85%A5.md) [第二份](a.md) ![圖](image.png)\n",
        "  - 子項\n\n",
        "````\n## x\n```\n- [ ] y\n````\n",
        "- [X] 已完成\n補充",
    );
    let board = Board::parse(text).unwrap();
    assert_eq!(board.columns.len(), 1);
    let column = &board.columns[0];
    assert_eq!(column.title(), "工作");
    assert_eq!(column.cards.len(), 2);
    assert_eq!(
        column.cards[0].links(),
        ["specs/%E7%99%BB%E5%85%A5.md", "a.md"]
    );
    assert!(!column.cards[0].done());
    assert!(column.cards[1].done());
    assert_eq!(board.into_text().unwrap(), text);
}

#[test]
fn requires_closed_front_matter_with_true_marker() {
    for text in [
        "## 工作\n- [ ] 任務",
        "---\nkanban: false\n---\n## 工作",
        "---\nkanban: true\n## 工作",
        "---\n---\nkanban: true\n## 工作",
    ] {
        assert!(Board::parse(text).is_none(), "{text}");
        assert!(!is_board(text));
    }
    let text = "---\r\nkanban: TRUE\r\n...\r\n## 工作\r\n- [ ] 內容";
    let board = Board::parse(text).unwrap();
    assert_eq!(board.columns[0].title(), "工作");
    assert_eq!(board.into_text().unwrap(), text);
}

#[test]
fn adds_edits_checks_and_deletes_cards() {
    let text = format!("{HEADER}## 待辦\n欄說明\n- [X] 原文\n  - 子項");
    let mut board = Board::parse(&text).unwrap();
    board.edit_card(0, 0, "修訂").unwrap();
    board.set_card_done(0, 0, true).unwrap();
    assert!(board.columns[0].cards[0].done());
    board.add_card(0, "新卡").unwrap();
    let text = board.into_text().unwrap();
    assert_eq!(
        text,
        format!("{HEADER}## 待辦\n欄說明\n- [X] 修訂\n  - 子項\n- [ ] 新卡\n")
    );

    let mut board = Board::parse(&text).unwrap();
    board.set_card_done(0, 0, false).unwrap();
    board.set_card_done(0, 1, true).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## 待辦\n欄說明\n- [ ] 修訂\n  - 子項\n- [x] 新卡\n")
    );
    let mut board = Board::parse(&text).unwrap();
    board.delete_card(0, 0).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## 待辦\n欄說明\n- [ ] 新卡\n")
    );
}

#[test]
fn moves_cards_with_subitems_after_an_unterminated_last_line() {
    let text =
        format!("{HEADER}## 待辦\n- [ ] 搬移\n  - 子項\n\n- [ ] 保留\n## 完成\n- [x] 已完成");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(0, 0, 1, 1, true).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## 待辦\n\n- [ ] 保留\n## 完成\n- [x] 已完成\n- [x] 搬移\n  - 子項\n")
    );
}

#[test]
fn leaves_headings_and_paragraphs_in_place_when_cards_move_or_go() {
    let text = format!(
        "{HEADER}## 待辦\n- [ ] 甲\n  - 子項\n\n  說明\n### 小標\n段落\n\n- [ ] 乙\n\n另一段\n## 完成\n"
    );
    assert_eq!(Board::parse(&text).unwrap().into_text().unwrap(), text);

    let mut board = Board::parse(&text).unwrap();
    board.move_card(0, 0, 1, 0, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!(
            "{HEADER}## 待辦\n### 小標\n段落\n\n- [ ] 乙\n\n另一段\n## 完成\n- [ ] 甲\n  - 子項\n\n  說明\n"
        )
    );

    let mut board = Board::parse(&text).unwrap();
    board.delete_card(0, 1).unwrap();
    board.delete_card(0, 0).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## 待辦\n### 小標\n段落\n\n\n另一段\n## 完成\n")
    );
}

#[test]
fn applies_auto_done_only_when_crossing_the_last_column() {
    let text =
        format!("{HEADER}## 待辦\n- [X] 已勾選\n## 進行中\n## 完成\n- [ ] 未勾選\n- [x] 已完成");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(2, 0, 2, 1, true).unwrap();
    assert!(!board.columns[2].cards[1].done());
    board.move_card(2, 0, 0, 0, true).unwrap();
    assert!(!board.columns[0].cards[0].done());
    board.move_card(0, 1, 1, 0, true).unwrap();
    assert!(board.columns[1].cards[0].done());
    board.move_card(1, 0, 2, 0, false).unwrap();
    board.move_card(2, 0, 1, 0, false).unwrap();
    assert!(board.columns[1].cards[0].done());
    board.move_card(2, 0, 1, 0, false).unwrap();
    board.move_card(1, 0, 2, 0, false).unwrap();
    assert!(!board.columns[2].cards[0].done());
}

#[test]
fn adds_renames_moves_and_deletes_columns() {
    let text = format!("{HEADER}前言\n## 甲\n欄說明\n- [ ] 卡片\n## 乙");
    let mut board = Board::parse(&text).unwrap();
    board.move_column(1, 0).unwrap();
    board.rename_column(0, "完成").unwrap();
    let text = board.add_column("封存").unwrap();
    assert_eq!(
        text,
        format!("{HEADER}前言\n## 完成\n## 甲\n欄說明\n- [ ] 卡片\n\n## 封存\n")
    );
    let mut board = Board::parse(&text).unwrap();
    board.delete_column(1).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}前言\n## 完成\n## 封存\n")
    );
}

#[test]
fn rejects_out_of_range_edits_without_changing_the_board() {
    let text = format!("{HEADER}## 欄\n- [ ] 卡");
    let mut board = Board::parse(&text).unwrap();
    for result in [
        board.add_card(1, "卡"),
        board.edit_card(0, 1, "卡"),
        board.delete_card(0, 1),
        board.set_card_done(0, 1, true),
        board.move_card(1, 0, 0, 0, false),
        board.move_card(0, 1, 0, 0, false),
        board.move_card(0, 0, 1, 0, false),
        board.move_card(0, 0, 0, 1, false),
        board.rename_column(1, "欄"),
        board.delete_column(1),
        board.move_column(0, 1),
    ] {
        assert!(matches!(result, Err(Error::OutOfRange)));
    }
    assert_eq!(board.into_text().unwrap(), text);
}

#[test]
fn rejects_newlines_in_card_text_and_column_titles() {
    for input in ["一\n二", "一\r二"] {
        let mut board = Board::parse(TEMPLATE).unwrap();
        board.add_card(0, "卡").unwrap();
        for result in [
            board.add_card(0, input),
            board.edit_card(0, 0, input),
            board.rename_column(0, input),
        ] {
            assert!(matches!(result, Err(Error::Multiline)));
        }
        assert!(matches!(board.add_column(input), Err(Error::Multiline)));
    }
}

#[test]
fn refuses_to_put_new_markers_inside_an_open_fence() {
    let text = format!("{HEADER}## 欄\n- [ ] 卡\n\n~~~\n## 程式碼");
    let mut board = Board::parse(&text).unwrap();
    assert_eq!(board.columns.len(), 1);
    assert_eq!(Board::parse(&text).unwrap().into_text().unwrap(), text);
    assert!(matches!(board.add_column("新欄"), Err(Error::OpenFence)));
    board = Board::parse(&text).unwrap();
    board.add_card(0, "新卡").unwrap();
    assert!(matches!(board.into_text(), Err(Error::OpenFence)));

    let closed = format!("{text}\n~~~");
    let mut board = Board::parse(&closed).unwrap();
    board.add_card(0, "新卡").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{closed}\n- [ ] 新卡\n")
    );
}

#[test]
fn card_details_ignore_text_outside_the_item() {
    let board = Board::parse(
        "---\nkanban: true\n---\n## To Do\n\n- [ ] plain\n- [ ] nested\n    - child\n- [ ] last\n\nloose paragraph\n",
    )
    .unwrap();
    let details: Vec<bool> = board.columns[0]
        .cards
        .iter()
        .map(Card::has_details)
        .collect();
    assert_eq!(details, [false, true, false]);
}

#[test]
fn preserves_column_separator_blank_line_when_adding_and_moving_cards() {
    let text = format!("{HEADER}## A\n- [ ] one\n\n## B\n");
    let mut board = Board::parse(&text).unwrap();
    board.add_card(0, "two").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n- [ ] two\n\n## B\n")
    );

    let empty = format!("{HEADER}## A\n\n## B\n");
    let mut board = Board::parse(&empty).unwrap();
    board.add_card(0, "one").unwrap();
    let with_one = board.into_text().unwrap();
    assert_eq!(with_one, format!("{HEADER}## A\n\n- [ ] one\n\n## B\n"));

    let mut board = Board::parse(&with_one).unwrap();
    board.add_card(0, "two").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n\n- [ ] one\n- [ ] two\n\n## B\n")
    );

    let text = format!("{HEADER}## A\n- [ ] one\n\n## B\n- [ ] two");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(1, 0, 0, 1, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n- [ ] two\n\n## B\n")
    );

    let text = format!("{HEADER}## A\n\n## B\n- [ ] one\n");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(1, 0, 0, 0, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n\n- [ ] one\n\n## B\n")
    );
}

#[test]
fn does_not_add_or_accumulate_blank_lines_across_edits() {
    let tight = format!("{HEADER}## A\n- [ ] one\n## B\n");
    let mut board = Board::parse(&tight).unwrap();
    board.add_card(0, "two").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n- [ ] two\n## B\n")
    );

    let tight_empty = format!("{HEADER}## A\n## B\n");
    let mut board = Board::parse(&tight_empty).unwrap();
    board.add_card(0, "one").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n## B\n")
    );

    let mut text = TEMPLATE.to_owned();
    let settled = format!("{HEADER}## To Do\n\n\n## In Progress\n\n\n## Done\n");
    for iteration in 0..3 {
        let mut board = Board::parse(&text).unwrap();
        board.add_card(0, "task").unwrap();
        text = board.into_text().unwrap();
        let expected_after_add = if iteration == 0 {
            format!("{HEADER}## To Do\n\n- [ ] task\n\n## In Progress\n\n## Done\n")
        } else {
            format!("{HEADER}## To Do\n\n- [ ] task\n\n## In Progress\n\n\n## Done\n")
        };
        assert_eq!(text, expected_after_add);

        let mut board = Board::parse(&text).unwrap();
        board.move_card(0, 0, 1, 0, false).unwrap();
        text = board.into_text().unwrap();
        assert_eq!(
            text,
            format!("{HEADER}## To Do\n\n\n## In Progress\n\n- [ ] task\n\n## Done\n")
        );

        let mut board = Board::parse(&text).unwrap();
        board.delete_card(1, 0).unwrap();
        text = board.into_text().unwrap();
        assert_eq!(text, settled);
    }

    let loose = format!("{HEADER}## A\n- [ ] one\n\n- [ ] two\n\n## B\n- [ ] three\n\n## C\n");
    let mut board = Board::parse(&loose).unwrap();
    board.move_card(0, 0, 1, 1, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n\n- [ ] two\n\n## B\n- [ ] three\n- [ ] one\n\n## C\n")
    );
}

#[test]
fn preserves_continuations_tails_code_blocks_and_unmodified_bytes() {
    let text = concat!(
        "---\nkanban: true\n---\n",
        "## A\n",
        "- [ ] one\n",
        "  - sub\n\n",
        "loose paragraph\n\n",
        "```\n## not a column\n```\n\n",
        "## B\n",
        "- [ ] last",
    );
    assert_eq!(Board::parse(text).unwrap().into_text().unwrap(), text);

    let mut board = Board::parse(text).unwrap();
    board.add_card(0, "two").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        concat!(
            "---\nkanban: true\n---\n",
            "## A\n",
            "- [ ] one\n",
            "  - sub\n\n",
            "loose paragraph\n\n",
            "```\n## not a column\n```\n",
            "- [ ] two\n\n",
            "## B\n",
            "- [ ] last",
        )
    );
}

#[test]
fn does_not_delete_user_authored_blank_lines_on_move_or_delete() {
    let text = format!("{HEADER}## A\n- [ ] one\n \t\n\n- [ ] two\n\n## B\n");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(0, 1, 1, 0, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n \t\n\n\n## B\n- [ ] two\n")
    );

    let mut board = Board::parse(&text).unwrap();
    board.delete_card(0, 1).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n \t\n\n\n## B\n")
    );
}

#[test]
fn keeps_inter_card_blank_lines_in_place_without_adding_heading_separator() {
    let text = format!("{HEADER}## A\n- [ ] one\n\n- [ ] two\n## B\n");
    let mut board = Board::parse(&text).unwrap();
    board.move_card(0, 0, 0, 1, false).unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n\n- [ ] two\n- [ ] one\n## B\n")
    );
}

#[test]
fn treats_only_ascii_spaces_and_tabs_as_blank_lines() {
    let empty_with_nbsp = format!("{HEADER}## A\n\u{00A0}\n## B\n");
    let mut board = Board::parse(&empty_with_nbsp).unwrap();
    board.add_card(0, "one").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n\u{00A0}\n- [ ] one\n## B\n")
    );

    let card_with_nbsp = format!("{HEADER}## A\n- [ ] one\n\u{00A0}\n## B\n");
    let mut board = Board::parse(&card_with_nbsp).unwrap();
    assert!(board.columns[0].cards[0].has_details());
    board.add_card(0, "two").unwrap();
    assert_eq!(
        board.into_text().unwrap(),
        format!("{HEADER}## A\n- [ ] one\n\u{00A0}\n- [ ] two\n## B\n")
    );
}

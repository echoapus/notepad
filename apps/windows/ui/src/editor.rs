use std::collections::{BTreeMap, BTreeSet};

use js_sys::{Date, Uint8Array};
use leptos::html::{self, Textarea};
use leptos::prelude::*;
use notepad_windows_api::{
    FormatCommand, FormatStateInfo, HighlightResult, ListType, NoteSummary, OutlineItem,
    PreviewStyle, StyledSpan, TextEdit, WordStats,
};
use serde_json::json;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{ClipboardEvent, FocusEvent, HtmlTextAreaElement, KeyboardEvent};

use crate::bridge::{
    self, delay, invoke, io_error, print_preview, replace_merged_text, replace_text, reveal_offset,
    show_preview_heading,
};
use crate::editor_keys::{
    byte_offset, in_inline_code, key_edit, link_edit, link_paste, link_query, link_titles,
    open_fence, pair_edit,
};
use crate::editor_text::{utf16_len, EditorText};
use crate::sidebar::focus_left;
use crate::state::{App, DiskChange, ImageFileNames, Mode, TitleDraft};
use crate::sync_view::modal;

#[derive(Clone, PartialEq)]
struct LinkCompletion {
    start: u32,
    titles: Vec<String>,
    selected: usize,
}

#[component]
pub(crate) fn Editor(app: App, id: String) -> impl IntoView {
    let note_id = StoredValue::new(id);
    let tab = move || {
        app.tabs.with(|tabs| {
            tabs.iter()
                .find(|tab| note_id.with_value(|id| tab.summary.id == *id))
                .cloned()
        })
    };
    let text = Memo::new(move |_| tab().map(|tab| tab.text).unwrap_or_default());
    let preview = Memo::new(move |_| tab().is_some_and(|tab| tab.mode == Mode::Preview));
    let deleted =
        Memo::new(move |_| tab().is_some_and(|tab| matches!(tab.disk, Some(DiskChange::Deleted))));
    let properties = Memo::new(move |_| tab().is_some_and(|tab| tab.show_properties));
    let title = Memo::new(move |_| tab().map(|tab| tab.summary.title).unwrap_or_default());
    let title_input = NodeRef::<html::Input>::new();
    let focused_title = RwSignal::new(None::<String>);
    let first_heading = RwSignal::new(None::<String>);
    let textarea = NodeRef::<Textarea>::new();
    let updating_dom = RwSignal::new(false);
    let displayed_text = StoredValue::new(String::new());
    let pending_selection = StoredValue::new(None::<(bool, u32, u32)>);
    let overlay = NodeRef::<html::Pre>::new();
    let spans = RwSignal::new(None::<(String, String, HighlightResult)>);
    let find_open = RwSignal::new(false);
    let replace_open = RwSignal::new(false);
    let find_query = RwSignal::new(String::new());
    let replacement = RwSignal::new(String::new());
    let match_case = RwSignal::new(false);
    let find_input = NodeRef::<html::Input>::new();
    let languages = RwSignal::new(Vec::<(String, String)>::new());
    let language_picker = RwSignal::new(false);
    let language_target = StoredValue::new(None::<(String, u32)>);
    let code_language =
        RwSignal::new(crate::bridge::load::<String>("notepad.code-language").unwrap_or_default());
    let preview_page: RwSignal<Option<(String, PreviewStyle)>> = RwSignal::new(None);
    let preview_ready = RwSignal::new(false);
    let backlinks = RwSignal::new(Vec::<NoteSummary>::new());
    let cursor = RwSignal::new((0_u32, 0_u32));
    let format = RwSignal::new(FormatStateInfo::default());
    let leave_editor = RwSignal::new(false);
    let composing = RwSignal::new(false);
    let inserted_pair = StoredValue::new(None::<(u32, String)>);
    let links = RwSignal::new(None::<LinkCompletion>);
    let print_on_load = RwSignal::new(false);
    let floating_format = RwSignal::new(false);
    let selection_revision = RwSignal::new(0_u32);
    let pending_save = Memo::new(move |_| {
        tab()
            .filter(|tab| tab.dirty() && tab.disk.is_none())
            .map(|tab| tab.edit)
    });
    let overdue_save = RwSignal::new(None::<u64>);
    Effect::new(move |_| {
        overdue_save.set(None);
        if let Some(edit) = pending_save.get() {
            spawn_local(async move {
                delay(2000).await;
                if pending_save.try_get_untracked() == Some(Some(edit)) {
                    overdue_save.set(Some(edit));
                }
            });
        }
    });
    let hide_format = move || {
        selection_revision.update(|revision| *revision = revision.wrapping_add(1));
        floating_format.set(false);
    };
    let settle_selection = move || {
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        let range = selection(&editor);
        if range.0 == range.1 || composing.get_untracked() || untrack(|| app.editor_locked()) {
            hide_format();
            return;
        }
        hide_format();
        let revision = selection_revision.get_untracked();
        spawn_local(async move {
            delay(150).await;
            if selection_revision.try_get_untracked() == Some(revision)
                && preview.try_get_untracked() == Some(false)
                && composing.try_get_untracked() == Some(false)
                && !untrack(|| app.editor_locked())
                && links.with_untracked(Option::is_none)
                && document().active_element().as_ref()
                    == Some(editor.unchecked_ref::<web_sys::Element>())
                && selection(&editor) == range
            {
                floating_format.set(true);
            }
        });
    };
    // 按 Esc 關閉的那個 `[[`，離開它之前不再自動開啟
    let dismissed_link = RwSignal::new(None::<u32>);

    Effect::new(move |_| {
        let full = text.get();
        if composing.get() {
            return;
        }
        let Some(editor) = textarea.get() else {
            return;
        };
        let shown = editor.has_attribute("data-note-properties");
        let mapping = EditorText::new(&full, shown);
        let value = mapping.visible();
        let previous = displayed_text.get_value();
        displayed_text.set_value(full.clone());
        let old_value = editor.value();
        let pending = pending_selection
            .get_value()
            .filter(|(target, _, _)| *target == shown);
        if pending.is_some() {
            pending_selection.set_value(None);
        }
        if old_value == value && pending.is_none() {
            return;
        }
        inserted_pair.set_value(None);
        hide_format();
        links.set(None);
        dismissed_link.set(None);
        let (start, end) = selection(&editor);
        let top = editor.scroll_top();
        let left = editor.scroll_left();
        let (start, end) = if let Some((_, start, end)) = pending {
            (mapping.to_visible(start), mapping.to_visible(end))
        } else if shown {
            // Keep a body selection relative to the body if a merge changes the header.
            let old_body = EditorText::new(&previous, false);
            let new_body = EditorText::new(&full, false);
            let old_raw = EditorText::new(&previous, true);
            let old_start = old_body.to_full(0);
            let restore = |offset| {
                let full_offset = old_raw.to_full(offset);
                let restored = if full_offset >= old_start {
                    new_body.to_full(old_body.to_visible(full_offset))
                } else {
                    full_offset.min(new_body.to_full(0))
                };
                mapping.to_visible(restored)
            };
            (restore(start), restore(end))
        } else {
            (start, end)
        };
        if old_value != value {
            updating_dom.set(true);
            if old_value.is_empty() {
                editor.set_value(&value);
            } else {
                replace_merged_text(&editor, utf16_len(&old_value), &value);
            }
            updating_dom.set(false);
        }
        let length = utf16_len(&value);
        let range = (start.min(length), end.min(length));
        let _ = editor.set_selection_range(range.0, range.1);
        cursor.set(range);
        editor.set_scroll_top(top);
        editor.set_scroll_left(left);
        if let Some(layer) = overlay.get_untracked() {
            layer.set_scroll_top(top);
            layer.set_scroll_left(left);
        }
    });

    Effect::new(move |_| {
        let Some(input) = title_input.get() else {
            return;
        };
        let draft = tab().and_then(|tab| tab.title_draft);
        let value = draft.map_or_else(|| title.get(), |draft| draft.value);
        if focused_title.with(Option::is_none) && input.value() != value {
            input.set_value(&value);
        }
    });

    Effect::new(move |_| {
        let value = text.get();
        if preview.get() {
            return;
        }
        spawn_local(async move {
            delay(65).await;
            let current = || {
                text.try_get_untracked().as_deref() == Some(value.as_str())
                    && preview.try_get_untracked() == Some(false)
            };
            if !current() {
                return;
            }
            let result = invoke::<Vec<OutlineItem>>("note_outline", json!({ "text": value })).await;
            if current() {
                match result {
                    Ok(items) => first_heading.set(items.into_iter().next().map(|item| item.title)),
                    Err(error) => app.report(error),
                }
            }
        });
    });

    Effect::new(move |_| {
        let value = text.get();
        let theme_id = app.theme_id.get();
        if !preview.get() {
            spawn_local(async move {
                delay(65).await;
                if text.try_get_untracked().as_deref() != Some(value.as_str())
                    || preview.try_get_untracked() != Some(false)
                {
                    return;
                }
                let result = invoke::<HighlightResult>(
                    "highlight",
                    json!({ "text": value, "theme_id": theme_id }),
                )
                .await;
                if text.try_get_untracked().as_deref() == Some(value.as_str())
                    && preview.try_get_untracked() == Some(false)
                    && app.theme_id.get_untracked() == theme_id
                {
                    match result {
                        Ok(result) => spans.set(Some((value, theme_id, result))),
                        Err(error) => app.report(error),
                    }
                }
            });
        }
    });

    Effect::new(move |_| {
        preview.track();
        hide_format();
    });

    Effect::new(move |_| {
        if !preview.get() {
            print_on_load.set(false);
            preview_ready.set(false);
            preview_page.set(None);
            return;
        }
        let value = text.get();
        let theme_id = app.theme_id.get();
        let style = app.preview_style.get();
        let display_title = title.get();
        let revision = app.listing_revision.get();
        let is_deleted = deleted.get();
        let id = (!is_deleted).then(|| note_id.get_value());
        spawn_local(async move {
            let current = || {
                preview.try_get_untracked() == Some(true)
                    && deleted.try_get_untracked() == Some(is_deleted)
                    && text.try_get_untracked().as_deref() == Some(value.as_str())
                    && app.theme_id.get_untracked() == theme_id
                    && app.preview_style.get_untracked() == style
                    && title.try_get_untracked().as_ref() == Some(&display_title)
                    && app.listing_revision.get_untracked() == revision
            };
            delay(90).await;
            if !current() {
                return;
            }
            let result = bridge::render_preview(
                id,
                value.clone(),
                theme_id.clone(),
                display_title.clone(),
                style.clone(),
            )
            .await;
            if current() {
                match result {
                    Ok(url) => {
                        let page = (url, style);
                        if preview_page.with_untracked(|current| current.as_ref() != Some(&page)) {
                            preview_ready.set(false);
                            preview_page.set(Some(page));
                        }
                    }
                    Err(error) => app.report(error),
                }
            }
        });
    });

    Effect::new(move |_| {
        if deleted.get() {
            backlinks.set(Vec::new());
            return;
        }
        let previewing = preview.get();
        let revision = app.listing_revision.get();
        let id = note_id.get_value();
        spawn_local(async move {
            let current = || {
                preview.try_get_untracked() == Some(previewing)
                    && deleted.try_get_untracked() == Some(false)
                    && app.listing_revision.get_untracked() == revision
            };
            if !previewing {
                // 編輯中每次自動存檔都會更新，等停下來再掃描
                delay(1000).await;
                if !current() {
                    return;
                }
            }
            let result = bridge::backlinks(id).await;
            if current() {
                backlinks.set(result.unwrap_or_default());
            }
        });
    });

    Effect::new(move |_| {
        let value = text.get();
        let range = cursor.get();
        let shown = properties.get();
        let position = EditorText::new(&value, shown).to_full(range.0);
        if preview.get() {
            return;
        }
        spawn_local(async move {
            delay(65).await;
            let current = || {
                text.try_get_untracked().as_deref() == Some(value.as_str())
                    && cursor.try_get_untracked() == Some(range)
                    && properties.try_get_untracked() == Some(shown)
                    && preview.try_get_untracked() == Some(false)
            };
            if !current() {
                return;
            }
            let result = invoke("format_state", json!({ "text": value, "cursor": position })).await;
            if current() {
                match result {
                    Ok(value) => format.set(value),
                    Err(error) => app.report(error),
                }
            }
        });
    });

    let find_next = move |backward: bool| {
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        let matches = find_matches(
            &editor.value(),
            &find_query.get_untracked(),
            match_case.get_untracked(),
        );
        let (start, end) = selection(&editor);
        let found = if backward {
            matches
                .iter()
                .rev()
                .find(|range| range.1 <= start)
                .or_else(|| matches.last())
        } else {
            matches
                .iter()
                .find(|range| range.0 >= end)
                .or_else(|| matches.first())
        };
        if let Some(&(start, end)) = found {
            if let Some(layer) = overlay.get_untracked() {
                reveal_offset(&editor, &layer, start);
            }
            let _ = editor.set_selection_range(start, end);
            cursor.set((start, end));
        }
    };
    let replace_matches = move |all: bool| {
        if app.editor_locked() || composing.get_untracked() {
            return;
        }
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        let value = editor.value();
        let matches = find_matches(
            &value,
            &find_query.get_untracked(),
            match_case.get_untracked(),
        );
        let replacement = replacement.get_untracked();
        let (start, end, new_text) = if all {
            let Some(&(first, _)) = matches.first() else {
                return;
            };
            let last = matches.last().unwrap().1;
            let result = replace_all_text(&value, &matches, &replacement);
            (first, last, result)
        } else {
            let (start, end) = selection(&editor);
            if !matches.contains(&(start, end)) {
                find_next(false);
                return;
            }
            (start, end, replacement)
        };
        let caret = start + utf16_len(&new_text);
        note_id.with_value(|id| {
            apply_edit(
                app,
                id,
                &editor,
                TextEdit {
                    start,
                    end,
                    new_text,
                    sel_start: caret,
                    sel_end: caret,
                },
            )
        });
        if !all {
            find_next(false);
        }
    };
    Effect::new(move |_| {
        if find_open.get() {
            if let Some(input) = find_input.get() {
                let _ = input.focus();
                input.select();
            }
        }
    });
    // The overlay uses the same layout as the textarea, including wrapped code lines.
    Effect::new(move |_| {
        let result = spans.get();
        let value = text.get();
        let theme = app.theme_id.get();
        let shown = properties.get();
        app.editor_prefs.track();
        app.font_size.track();
        let Some(layer) = overlay.get() else {
            return;
        };
        let mapping = EditorText::new(&value, shown);
        let boxes = result
            .filter(|(highlighted, id, _)| highlighted == &value && id == &theme)
            .map(|(_, _, result)| {
                result
                    .code_boxes
                    .into_iter()
                    .map(|code| {
                        json!({
                            "start": mapping.to_visible(code.start),
                            "end": mapping.to_visible(code.end),
                            "background": code.background,
                            "border": code.border,
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        bridge::draw_code_boxes(&layer, &serde_json::to_string(&boxes).unwrap_or_default());
    });
    let sync_scroll = move || {
        if let (Some(editor), Some(layer)) = (textarea.get_untracked(), overlay.get_untracked()) {
            layer.set_scroll_top(editor.scroll_top());
            layer.set_scroll_left(editor.scroll_left());
        }
    };
    let center_caret = move || {
        if app
            .editor_prefs
            .with_untracked(|prefs| prefs.typewriter_mode)
            && !composing.get_untracked()
        {
            if let (Some(editor), Some(layer)) = (textarea.get_untracked(), overlay.get_untracked())
            {
                bridge::center_caret(&editor, &layer);
            }
        }
    };
    Effect::new(move |_| {
        if app.editor_prefs.with(|prefs| prefs.typewriter_mode) {
            center_caret();
        }
    });
    let update_cursor = move || {
        if let Some(editor) = textarea.get_untracked() {
            cursor.set(selection(&editor));
            center_caret();
        }
    };
    // `opening`：剛改了文字；只移動游標時更新或關閉已開啟的清單，不會新開
    let update_links = move |opening: bool| {
        if !opening && links.with_untracked(Option::is_none) {
            return;
        }
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        let value = editor.value();
        let (start, end) = selection(&editor);
        let query =
            (start == end && !composing.get_untracked() && !untrack(|| app.editor_locked()))
                .then(|| link_query(&value, start))
                .flatten();
        let Some((start, query)) = query else {
            dismissed_link.set(None);
            links.set(None);
            return;
        };
        if dismissed_link.get_untracked() == Some(start) {
            return;
        }
        dismissed_link.set(None);
        let titles = app
            .listing
            .with_untracked(|listing| link_titles(&listing.notes, query));
        links.update(|links| {
            let selected = links
                .as_ref()
                .filter(|links| links.titles == titles)
                .map_or(0, |links| links.selected);
            *links = (!titles.is_empty()).then_some(LinkCompletion {
                start,
                titles,
                selected,
            });
        });
    };
    let insert_link = move |title: &str| {
        let Some(current) = links.get_untracked() else {
            return;
        };
        links.set(None);
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        if untrack(|| app.editor_locked()) {
            return;
        }
        let (caret, end) = selection(&editor);
        if caret != end || composing.get_untracked() {
            return;
        }
        if let Some(edit) = link_edit(&editor.value(), current.start, caret, title) {
            note_id.with_value(|id| apply_edit(app, id, &editor, edit));
            update_cursor();
        }
    };
    let apply = move |command: FormatCommand| {
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        if composing.get_untracked() || untrack(|| app.editor_locked()) || preview.get_untracked() {
            return;
        }
        let visible = editor.value();
        let (start, end) = selection(&editor);
        let id = note_id.get_value();
        let full = text.get_untracked();
        let shown = editor.has_attribute("data-note-properties");
        let mapping = EditorText::new(&full, shown);
        if mapping.visible() != visible {
            return;
        }
        // A closed header at EOF needs a separate line before any body formatting.
        let document = if mapping.needs_separator() {
            format!("{full}\n")
        } else {
            mapping.join(&visible)
        };
        let mapping = EditorText::new(&document, shown);
        let from = mapping.to_full(start);
        let to = mapping.to_full(end);
        let body_start = mapping.to_full(0);
        if floating_format.get_untracked() {
            // Return keyboard focus before hiding the button that invoked formatting.
            let _ = editor.focus();
        }
        hide_format();
        spawn_local(async move {
            match invoke::<TextEdit>(
                "apply_format",
                json!({
                    "text": document, "sel_start": from, "sel_end": to, "command": command,
                }),
            )
            .await
            {
                Ok(edit)
                    if app.active.get_untracked().as_deref() == Some(id.as_str())
                        && !app.show_trash.get_untracked()
                        && !untrack(|| app.editor_locked())
                        && preview.try_get_untracked() == Some(false)
                        && composing.try_get_untracked() == Some(false)
                        && textarea.get_untracked().is_some_and(|current| {
                            current.unchecked_ref::<web_sys::Element>()
                                == editor.unchecked_ref::<web_sys::Element>()
                        })
                        && text.try_get_untracked().as_ref() == Some(&full)
                        && editor.value() == visible
                        && selection(&editor) == (start, end)
                        && edit.start >= body_start =>
                {
                    let mapping = EditorText::new(&document, shown);
                    let edit = TextEdit {
                        start: mapping.to_visible(edit.start),
                        end: mapping.to_visible(edit.end),
                        sel_start: mapping.to_visible(edit.sel_start),
                        sel_end: mapping.to_visible(edit.sel_end),
                        new_text: edit.new_text,
                    };
                    apply_edit(app, &id, &editor, edit);
                    update_cursor();
                }
                Err(error) => app.report(error),
                _ => {}
            }
        });
    };

    let paste = move |event: ClipboardEvent| {
        if untrack(|| app.editor_locked()) {
            event.prevent_default();
            return;
        }
        if composing.get_untracked() {
            return;
        }
        let Some(editor) = textarea.get_untracked() else {
            return;
        };
        let Some(clipboard) = event.clipboard_data() else {
            return;
        };
        let plain = clipboard.get_data("text/plain").unwrap_or_default();
        let visible = editor.value();
        let (start, end) = selection(&editor);
        let prefs = app.editor_prefs.get_untracked();
        let link = prefs
            .paste_urls_as_links
            .then(|| link_paste(&visible, start, end, &plain))
            .flatten();
        let has_html = clipboard
            .types()
            .iter()
            .any(|kind| kind.as_string().as_deref() == Some("text/html"));
        if link.is_none() && plain.is_empty() && !has_html {
            let files = image_files(&clipboard);
            if !files.is_empty() {
                event.prevent_default();
                if !app.busy.get_untracked() {
                    insert_image_files(app, note_id.get_value(), &editor, files);
                }
                return;
            }
        }
        if link.is_none() && !has_html {
            return;
        }
        event.prevent_default();
        let id = note_id.get_value();
        let full = text.get_untracked();
        let shown = editor.has_attribute("data-note-properties");
        if EditorText::new(&full, shown).visible() != visible {
            app.report(io_error(
                "The editor changed while pasting. Please paste again.",
            ));
            return;
        }
        if let Some(edit) = link {
            apply_edit(app, &id, &editor, edit);
            update_cursor();
            return;
        }
        let html = clipboard.get_data("text/html").unwrap_or_default();
        let files = if plain.is_empty() {
            image_files(&clipboard)
        } else {
            Vec::new()
        };
        let target = editor.clone();
        let target_id = id.clone();
        let finish = move |replacement: String| {
            if replacement.is_empty() {
                return;
            }
            let replacement = replacement.replace("\r\n", "\n").replace('\r', "\n");
            let caret = start + utf16_len(&replacement);
            apply_edit(
                app,
                &target_id,
                &target,
                TextEdit {
                    start,
                    end,
                    new_text: replacement,
                    sel_start: caret,
                    sel_end: caret,
                },
            );
            update_cursor();
        };
        if !prefs.paste_web_content_as_markdown || html.is_empty() {
            if plain.is_empty() && !files.is_empty() && !app.busy.get_untracked() {
                insert_image_files(app, id, &editor, files);
                return;
            }
            finish(plain);
            return;
        }
        // The conversion crosses IPC. Check that the original edit target is still current.
        spawn_local(async move {
            let converted = invoke::<String>("html_to_markdown", json!({ "html": html }))
                .await
                .unwrap_or_default();
            if app.active.get_untracked().as_deref() == Some(id.as_str())
                && !app.show_trash.get_untracked()
                && !untrack(|| app.editor_locked())
                && preview.try_get_untracked() == Some(false)
                && composing.try_get_untracked() == Some(false)
                && textarea.get_untracked().is_some_and(|current| {
                    current.unchecked_ref::<web_sys::Element>()
                        == editor.unchecked_ref::<web_sys::Element>()
                })
                && text.try_get_untracked().as_ref() == Some(&full)
                && editor.has_attribute("data-note-properties") == shown
                && document().active_element().as_ref()
                    == Some(editor.unchecked_ref::<web_sys::Element>())
                && editor.value() == visible
                && selection(&editor) == (start, end)
            {
                if converted.trim().is_empty()
                    && plain.is_empty()
                    && !files.is_empty()
                    && !app.busy.get_untracked()
                {
                    insert_image_files(app, id, &editor, files);
                    return;
                }
                finish(if converted.trim().is_empty() {
                    plain
                } else {
                    converted
                });
            } else {
                app.report(io_error(
                    "The editor changed while pasting. Please paste again.",
                ));
            }
        });
    };

    let outline = RwSignal::new(Vec::<OutlineItem>::new());
    let outline_text = StoredValue::new(String::new());
    let show_outline = RwSignal::new(false);
    let outline_dialog = modal(show_outline);
    let open_outline = move || {
        let value = text.get_untracked();
        spawn_local(async move {
            match invoke("note_outline", json!({ "text": value })).await {
                Ok(items) if text.try_get_untracked().as_ref() == Some(&value) => {
                    outline_text.set_value(value);
                    let _ = outline.try_set(items);
                    let _ = show_outline.try_set(true);
                }
                Ok(_) => {}
                Err(error) => app.report(error),
            }
        });
    };
    let go_to_heading = move |index: usize, offset: u32| {
        // 先關閉，焦點還給原本的按鈕後再移到編輯區
        if let Some(dialog) = outline_dialog.get_untracked() {
            dialog.close();
        }
        show_outline.set(false);
        let value = text.get_untracked();
        if !outline_text.with_value(|outlined| *outlined == value) {
            return;
        }
        if preview.get_untracked() {
            show_preview_heading(index as u32);
        } else if let (Some(editor), Some(layer)) =
            (textarea.get_untracked(), overlay.get_untracked())
        {
            let mapping = EditorText::new(&value, editor.has_attribute("data-note-properties"));
            reveal_offset(&editor, &layer, mapping.to_visible(offset));
            update_cursor();
        }
    };

    let selection_tools = || {
        [
            ("Bold", "Ctrl+B", FormatCommand::Bold),
            ("Italic", "Ctrl+I", FormatCommand::Italic),
            (
                "Strikethrough",
                "Ctrl+Shift+X",
                FormatCommand::Strikethrough,
            ),
            ("Heading 1", "Ctrl+1", FormatCommand::Heading { level: 1 }),
            ("Heading 2", "Ctrl+2", FormatCommand::Heading { level: 2 }),
            ("Heading 3", "Ctrl+3", FormatCommand::Heading { level: 3 }),
            ("Inline Code", "Ctrl+Shift+E", FormatCommand::InlineCode),
            ("Bulleted List", "", FormatCommand::BulletList),
            ("Todo List", "", FormatCommand::TaskList),
            ("Link", "Ctrl+K", FormatCommand::Link),
        ]
    };
    let format_button = move |(label, shortcut, command): (
        &'static str,
        &'static str,
        FormatCommand,
    )| {
        let command_state = command.clone();
        view! {
            <button type="button" disabled=move || app.editor_locked() || composing.get()
                aria-pressed=move || format.with(|state| pressed(state, &command_state)).map(|value| value.to_string())
                title=shortcut
                on:click=move |_| apply(command.clone())>{label}</button>
        }
    };
    let selection_buttons = selection_tools()
        .into_iter()
        .map(format_button)
        .collect_view();
    let menu_format_buttons = move || {
        selection_tools()
            .into_iter()
            .chain([
                ("Numbered List", "", FormatCommand::NumberedList),
                ("Quote", "", FormatCommand::Quote),
                ("Body", "Ctrl+Alt+0", FormatCommand::Heading { level: 0 }),
                ("Heading 4", "", FormatCommand::Heading { level: 4 }),
                ("Heading 5", "", FormatCommand::Heading { level: 5 }),
                ("Heading 6", "", FormatCommand::Heading { level: 6 }),
            ])
            .map(format_button)
            .collect_view()
    };
    let current_box = move || {
        let value = text.get();
        let mapping = EditorText::new(&value, properties.get());
        let caret = mapping.to_full(cursor.get().0);
        spans.with(|result| {
            result
                .as_ref()
                .filter(|(highlighted, theme, _)| {
                    highlighted == &value && theme == &app.theme_id.get()
                })
                .and_then(|(_, _, result)| {
                    result
                        .code_boxes
                        .iter()
                        .find(|code| code.start <= caret && caret <= code.end)
                })
                .map(|code| {
                    (
                        mapping.to_visible(code.start),
                        if code.is_mermaid {
                            "mermaid".into()
                        } else {
                            code.language.clone().unwrap_or_default()
                        },
                    )
                })
        })
    };
    let choose_language = move |existing: bool| {
        if existing {
            let Some((start, language)) = untrack(current_box) else {
                return;
            };
            let Some(editor) = textarea.get_untracked() else {
                return;
            };
            language_target.set_value(Some((editor.value(), start)));
            code_language.set(language);
        } else {
            language_target.set_value(None);
            code_language.set(crate::bridge::load("notepad.code-language").unwrap_or_default());
        }
        language_picker.set(true);
        if languages.with_untracked(Vec::is_empty) {
            spawn_local(async move {
                match invoke("list_languages", json!({})).await {
                    Ok(items) => languages.set(items),
                    Err(error) => app.report(error),
                }
            });
        }
    };
    let insert_buttons = move || {
        [
            ("Table", "", FormatCommand::Table { rows: 2, cols: 2 }),
            ("Mermaid", "", FormatCommand::Mermaid),
        ]
        .into_iter()
        .map(format_button)
        .collect_view()
    };

    view! {
        <section class="note-panel" id="note-panel" role="tabpanel"
            aria-labelledby=note_id.with_value(|id| format!("tab-{id}"))
            style=move || app.palette.with(|palette| palette.as_ref().map(|palette| format!(
                "--editor-bg:{};--editor-fg:{};--selection:{};--caret:{}",
                palette.background, palette.foreground, palette.selection, palette.cursor,
            )))>
            <header class="editor-tools">
                <button type="button" on:click=move |_| open_outline()>"Outline"</button>
                <button type="button" hidden=move || preview.get() || current_box().is_none()
                    disabled=move || app.editor_locked() || composing.get()
                    on:click=move |_| choose_language(true)>"Code Block Language…"</button>
                <button type="button" hidden=move || preview.get() aria-keyshortcuts="Control+F"
                    on:click=move |_| find_open.set(true)>"Find"</button>
                <button type="button" aria-keyshortcuts="Control+P"
                    disabled=move || app.busy.get()
                    aria-pressed=move || preview.get().to_string()
                    on:click=move |_| {
                        hide_format();
                        print_on_load.set(false);
                        note_id.with_value(|id| app.toggle_preview(id));
                    }>
                    {move || if preview.get() { "Edit" } else if tab().is_some_and(|tab| tab.summary.is_kanban) { "Board" } else { "Preview" }}
                </button>
                <MoreActions app=app id=note_id.get_value() cursor=cursor>
                    <button type="button"
                        hidden=move || preview.get()
                        disabled=move || app.editor_locked() || composing.get()
                        on:click=move |_| {
                            hide_format();
                            links.set(None);
                            dismissed_link.set(None);
                            if let Some(editor) = textarea.get_untracked() {
                                let value = text.get_untracked();
                                let shown = properties.get_untracked();
                                let mapping = EditorText::new(&value, shown);
                                let (start, end) = selection(&editor);
                                pending_selection.set_value(Some((
                                    !shown, mapping.to_full(start), mapping.to_full(end),
                                )));
                            }
                            note_id.with_value(|id| {
                                app.update_tab(id, |tab| tab.show_properties = !tab.show_properties);
                            });
                        }>
                        {move || if properties.get() { "Hide Note Properties" } else { "Show Note Properties" }}
                    </button>
                    <div class="editor-action-section" role="group" aria-label="Insert"
                        hidden=move || preview.get()>
                        <span>"Insert"</span>
                        <label class="image-picker">
                            "Image"
                            <input type="file" accept="image/*,.svg,.apng,.heic,.heif" aria-label="Insert image"
                                disabled=move || app.busy.get() || composing.get()
                                on:change=move |event| insert_image(app, note_id.get_value(), textarea, &event)/>
                        </label>
                        {insert_buttons()}
                        <button type="button" disabled=move || app.editor_locked() || composing.get()
                            on:click=move |_| choose_language(false)>"Code Block…"</button>
                    </div>
                    <details class="editor-menu-format" hidden=move || preview.get()>
                        <summary>"Format"</summary>
                        <div class="editor-menu-grid">{menu_format_buttons()}</div>
                    </details>
                    <button type="button"
                        hidden=move || tab().is_some_and(|tab| tab.summary.is_kanban && !preview.get())
                        disabled=move || app.busy.get() || composing.get() || (preview.get() && (
                            !preview_ready.get() || preview_page.with(|page| page.as_ref()
                                .is_none_or(|(_, style)| *style != app.preview_style.get()))
                        ))
                        on:click=move |_| {
                            if preview.get_untracked() {
                                print_preview();
                            } else if note_id.with_value(|id| app.toggle_preview(id)) {
                                print_on_load.set(true);
                            }
                        }>"Print / Save as PDF"</button>
                </MoreActions>
            </header>
            <Show when=move || tab().is_some_and(|tab| tab.disk.is_some())>
                <div class="notice conflict" role="alert">
                    <span>{move || if deleted.get() {
                        "This note was deleted elsewhere. Keep mine saves a new note."
                    } else {
                        "This note was changed elsewhere."
                    }}</span>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| app.keep_mine(note_id.get_value())>"Keep mine"</button>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| app.use_disk(note_id.get_value())>
                        {move || if deleted.get() { "Discard draft" } else { "Use disk version" }}
                    </button>
                </div>
            </Show>
            <dialog node_ref=outline_dialog class="sync-dialog" aria-labelledby="outline-title"
                on:close=move |_| show_outline.set(false)>
                <h2 id="outline-title">"Outline"</h2>
                <Show when=move || outline.with(Vec::is_empty)><p>"No headings in this note."</p></Show>
                <ul class="quick-open-results" hidden=move || outline.with(Vec::is_empty)>
                    {move || outline.get().into_iter().enumerate().map(|(index, item)| {
                        let indent = format!("padding-left:{}px", 9 + 16 * u32::from(item.level.saturating_sub(1)));
                        let title = if item.title.trim().is_empty() { "Untitled Heading".to_owned() } else { item.title };
                        view! {
                            <li><button type="button" style=indent
                                aria-label=format!("{title}, heading level {}", item.level)
                                on:click=move |_| go_to_heading(index, item.utf16_offset)>
                                <span>{title.clone()}</span>
                            </button></li>
                        }
                    }).collect_view()}
                </ul>
                <div class="dialog-actions">
                    <button type="button" on:click=move |_| show_outline.set(false)>"Close"</button>
                </div>
            </dialog>
            <div class="editor" hidden=move || preview.get()
                on:focusout=move |event: FocusEvent| {
                    if focus_left(&event) {
                        hide_format();
                    }
                }>
                <div class="editor-column"
                    style=move || app.editor_prefs.with(|prefs| format!(
                        "--editor-family:{};--editor-line-spacing:{};--editor-tab-width:{};--editor-max-width:{}",
                        editor_font_css(&prefs.font_family), prefs.line_spacing, prefs.tab_width,
                        if prefs.limit_line_width { format!("calc({}ch + 2 * var(--editor-gutter) + 1rem)", prefs.max_line_width) } else { "none".into() }
                    ))
                    on:keydown=move |event: KeyboardEvent| {
                        if event.is_composing() || event.key_code() == 229 { return; }
                        let key = event.key().to_ascii_lowercase();
                        if event.ctrl_key() && !event.alt_key() && !event.meta_key() && matches!(key.as_str(), "f" | "h") {
                            if preview.get_untracked() { return; }
                            event.prevent_default();
                            event.stop_propagation();
                            replace_open.set(key == "h");
                            find_open.set(true);
                            if let Some(input) = find_input.get_untracked() {
                                let _ = input.focus();
                                input.select();
                            }
                        } else if key == "f3" {
                            if preview.get_untracked() { return; }
                            event.prevent_default();
                            event.stop_propagation();
                            if find_query.with_untracked(String::is_empty) {
                                find_open.set(true);
                            } else {
                                find_next(event.shift_key());
                            }
                        } else if key == "escape" && language_picker.get_untracked() {
                            event.prevent_default();
                            event.stop_propagation();
                            language_picker.set(false);
                            if let Some(editor) = textarea.get_untracked() { let _ = editor.focus(); }
                        } else if key == "escape" && find_open.get_untracked() {
                            event.prevent_default();
                            event.stop_propagation();
                            find_open.set(false);
                            if let Some(editor) = textarea.get_untracked() { let _ = editor.focus(); }
                        }
                    }>
                    <div class="find-bar" hidden=move || preview.get() || !find_open.get()>
                        <input node_ref=find_input type="search" aria-label="Find" placeholder="Find"
                            prop:value=move || find_query.get()
                            on:input=move |event| find_query.set(event_target_value(&event))
                            on:keydown=move |event: KeyboardEvent| {
                                if event.key() == "Enter" {
                                    event.prevent_default();
                                    find_next(event.shift_key());
                                }
                            }/>
                        <span role="status">{move || {
                            if !find_open.get() || find_query.with(String::is_empty) { return String::new(); }
                            let value = text.get();
                            let mapping = EditorText::new(&value, properties.get());
                            let count = find_matches(&mapping.visible(), &find_query.get(), match_case.get()).len();
                            format!("{count} {}", if count == 1 { "match" } else { "matches" })
                        }}</span>
                        <button type="button" on:click=move |_| find_next(true)>"Previous"</button>
                        <button type="button" on:click=move |_| find_next(false)>"Next"</button>
                        <label><input type="checkbox" prop:checked=move || match_case.get()
                            on:change=move |event| match_case.set(event_target_checked(&event))/>"Match Case"</label>
                        <button type="button" on:click=move |_| replace_open.update(|open| *open = !*open)>"Replace"</button>
                        <button type="button" on:click=move |_| {
                            find_open.set(false);
                            if let Some(editor) = textarea.get_untracked() { let _ = editor.focus(); }
                        }>"Close"</button>
                        <div class="replace-bar" hidden=move || !replace_open.get()>
                            <input aria-label="Replace with" placeholder="Replace with"
                                prop:value=move || replacement.get()
                                on:input=move |event| replacement.set(event_target_value(&event))/>
                            <button type="button" disabled=move || app.editor_locked()
                                on:click=move |_| replace_matches(false)>"Replace"</button>
                            <button type="button" disabled=move || app.editor_locked()
                                on:click=move |_| replace_matches(true)>"Replace All"</button>
                        </div>
                    </div>
                    <div class="find-bar" hidden=move || preview.get() || !language_picker.get()>
                        <label for="code-language">"Choose a Language"</label>
                        <select id="code-language" prop:value=move || code_language.get()
                            on:change=move |event| code_language.set(event_target_value(&event))>
                            <option value="">"Plain Text (No Language)"</option>
                            {move || {
                                let token = code_language.get();
                                if token.is_empty() || languages.with(|items| items.iter().any(|(_, known)| known == &token)) {
                                    None
                                } else {
                                    let label = token.clone();
                                    Some(view! { <option value=token selected=true>{label}</option> })
                                }
                            }}
                            {move || languages.get().into_iter().map(|(name, token)| view! {
                                <option value=token.clone() selected=move || code_language.get() == token>{name}</option>
                            }).collect_view()}
                        </select>
                        <button type="button" on:click=move |_| {
                            language_picker.set(false);
                            let language = code_language.get_untracked();
                            if let Err(error) = crate::bridge::store("notepad.code-language", &language) { app.report(error); }
                            if let Some((snapshot, start)) = language_target.get_value() {
                                if let Some(editor) = textarea.get_untracked() {
                                    if editor.value() == snapshot && !app.editor_locked() && !composing.get_untracked() {
                                        if let Some(edit) = language_token_edit(&snapshot, start, &language, selection(&editor)) {
                                            note_id.with_value(|id| apply_edit(app, id, &editor, edit));
                                        }
                                    }
                                }
                            } else {
                                apply(FormatCommand::CodeBlock { language });
                            }
                        }>{move || if language_picker.get() && language_target.with_value(Option::is_some) { "Apply" } else { "Insert" }}</button>
                        <button type="button" on:click=move |_| language_picker.set(false)>"Cancel"</button>
                    </div>
                    <input class="editor-title" type="text" node_ref=title_input
                        data-note-id=note_id.get_value()
                        prop:value=untrack(tab).map_or_else(String::new, |tab| {
                            tab.title_draft.map_or(tab.summary.title, |draft| draft.value)
                        })
                        aria-label="Note title" autocomplete="off" spellcheck=move || app.editor_prefs.with(|prefs| prefs.spell_check).to_string()
                        readonly=move || app.busy.get()
                        hidden=move || focused_title.with(Option::is_none)
                            && tab().is_some_and(|tab| tab.title_draft.is_none())
                            && first_heading.with(|heading| heading.as_ref() == Some(&title.get()))
                        on:focus=move |_| {
                            let original = tab().and_then(|tab| tab.title_draft)
                                .map_or_else(|| title.get_untracked(), |draft| draft.original);
                            focused_title.set(Some(original));
                        }
                        on:input=move |event| {
                            if let Some(original) = focused_title.get_untracked() {
                                let value = event_target_value(&event);
                                note_id.with_value(|id| app.update_tab(id, |tab| {
                                    tab.title_draft = Some(TitleDraft { original, value });
                                }));
                            }
                        }
                        on:blur=move |_| {
                            focused_title.set(None);
                            app.commit_title(note_id.get_value());
                        }
                        on:keydown=move |event: KeyboardEvent| {
                            if event.is_composing() || event.key_code() == 229 {
                                return;
                            }
                            match event.key().as_str() {
                                "Enter" => {}
                                "Escape" => {
                                    note_id.with_value(|id| app.update_tab(id, |tab| tab.title_draft = None));
                                    if let Some(input) = title_input.get_untracked() {
                                        input.set_value(&title.get_untracked());
                                    }
                                }
                                _ => return,
                            }
                            event.prevent_default();
                            event.stop_propagation();
                            if let Some(editor) = textarea.get_untracked() {
                                let _ = editor.focus();
                            }
                        }/>
                    <div class="editor-stack" class:typewriter=move || app.editor_prefs.with(|prefs| prefs.typewriter_mode)>
                        <pre aria-hidden="true" node_ref=overlay>
                            {move || {
                                let value = text.get();
                                let mapping = EditorText::new(&value, properties.get());
                                let theme_id = app.theme_id.get();
                                let pieces = spans.with(|current| match current {
                                    Some((highlighted, theme, spans)) if *highlighted == value && *theme == theme_id => {
                                        highlight_pieces(&mapping, &spans.spans)
                                    }
                                    _ => vec![(String::new(), mapping.visible().into_owned())],
                                });
                                pieces.into_iter().map(|(style, text)| view! { <span style=style>{text}</span> }).collect_view()
                            }}
                            "\u{200b}"
                        </pre>
                        // Remount when toggling properties so native undo cannot replay raw text in the body.
                        <For each=move || [properties.get()] key=|shown| *shown
                            children=move |shown| view! {
                                <textarea node_ref=textarea data-note-properties=shown.then_some("")
                                    aria-label="Markdown editor"
                                    aria-description="After selecting text, press Tab to reach formatting. Inside code blocks, Tab indents. Press Escape, then Tab to move focus."
                                    spellcheck=move || app.editor_prefs.with(|prefs| prefs.spell_check).to_string() wrap="soft"
                                    prop:value=EditorText::new(&text.get_untracked(), shown).visible().into_owned()
                                    readonly=move || app.editor_locked()
                                    on:paste=paste
                                    on:dragover=move |event: web_sys::DragEvent| {
                                        if !app.busy.get_untracked() && !composing.get_untracked()
                                            && event.data_transfer().is_some_and(|data| {
                                                data.types().iter().any(|kind| kind.as_string().as_deref() == Some("Files"))
                                            })
                                        {
                                            event.prevent_default();
                                        }
                                    }
                                    on:drop=move |event: web_sys::DragEvent| {
                                        let Some(data) = event.data_transfer() else { return; };
                                        if data.files().is_some_and(|list| list.length() > 0) {
                                            event.prevent_default();
                                        }
                                        let files = image_files(&data);
                                        if files.is_empty() { return; }
                                        if !app.busy.get_untracked() && !composing.get_untracked() {
                                            if let Some(editor) = textarea.get_untracked() {
                                                insert_image_files(app, note_id.get_value(), &editor, files);
                                            }
                                        }
                                    }
                                    on:compositionstart=move |_| {
                                        hide_format();
                                        composing.set(true);
                                        inserted_pair.set_value(None);
                                        links.set(None);
                                        app.start_composition(note_id.get_value());
                                    }
                                    on:compositionend=move |_| {
                                        if let Some(editor) = textarea.get_untracked() {
                                            note_id.with_value(|id| app.edit_visible(id.clone(), &editor.value(), shown));
                                        }
                                        composing.set(false);
                                        app.end_composition(&note_id.get_value());
                                        update_cursor();
                                        update_links(true);
                                    }
                                    on:scroll=move |_| { hide_format(); sync_scroll(); }
                                    on:select=move |_| {
                                        if textarea.get_untracked().is_some_and(|editor| {
                                            let (start, end) = selection(&editor);
                                            start == end
                                        }) {
                                            hide_format();
                                        }
                                        update_cursor();
                                        update_links(false);
                                    }
                                    on:pointerdown=move |_| hide_format()
                                    on:mouseup=move |_| { update_links(false); settle_selection(); }
                                    aria-controls="link-completions"
                                    aria-activedescendant=move || links.with(|links| links.as_ref().map(|links| format!("link-{}", links.selected)))
                                    on:focus=move |_| update_cursor()
                                    on:blur=move |_| links.set(None)
                                    on:click=move |_| { update_cursor(); update_links(false); }
                                    on:keyup=move |event: KeyboardEvent| {
                                        update_cursor();
                                        update_links(false);
                                        if !event.is_composing() && selection_key(&event.key(), event.shift_key(), event.ctrl_key()) {
                                            settle_selection();
                                        } else if textarea.get_untracked().is_some_and(|editor| {
                                            let (start, end) = selection(&editor);
                                            start == end
                                        }) {
                                            hide_format();
                                        }
                                    }
                                    on:input=move |event| {
                                        if updating_dom.get_untracked() {
                                            return;
                                        }
                                        hide_format();
                                        inserted_pair.set_value(None);
                                        let value = event_target_value(&event);
                                        note_id.with_value(|id| app.edit_visible(id.clone(), &value, shown));
                                        update_cursor();
                                        update_links(true);
                                        sync_scroll();
                                    }
                                    on:keydown=move |event: KeyboardEvent| {
                                        if event.is_composing() || event.key_code() == 229 || composing.get_untracked() || untrack(|| app.editor_locked()) {
                                            return;
                                        }
                                        let key = event.key();
                                        if key == "Escape" {
                                            hide_format();
                                        }
                                        let plain = !event.ctrl_key() && !event.alt_key() && !event.meta_key() && !event.shift_key();
                                        if let Some(current) = links.get_untracked().filter(|_| plain) {
                                            match key.as_str() {
                                                "ArrowDown" | "ArrowUp" => {
                                                    event.prevent_default();
                                                    let last = current.titles.len() - 1;
                                                    let selected = if key == "ArrowDown" {
                                                        last.min(current.selected + 1)
                                                    } else {
                                                        current.selected.saturating_sub(1)
                                                    };
                                                    links.set(Some(LinkCompletion { selected, ..current }));
                                                    return;
                                                }
                                                "Enter" | "Tab" => {
                                                    event.prevent_default();
                                                    insert_link(&current.titles[current.selected]);
                                                    return;
                                                }
                                                "Escape" => {
                                                    event.prevent_default();
                                                    dismissed_link.set(Some(current.start));
                                                    links.set(None);
                                                    return;
                                                }
                                                _ => {}
                                            }
                                        }
                                        if key == "Escape" {
                                            leave_editor.set(true);
                                            return;
                                        }
                                        let skip_tab = key == "Tab" && leave_editor.get_untracked();
                                        leave_editor.set(false);
                                        if skip_tab {
                                            return;
                                        }
                                        if let Some(command) = shortcut(&event) {
                                            event.prevent_default();
                                            if matches!(command, FormatCommand::CodeBlock { .. }) {
                                                choose_language(false);
                                            } else {
                                                apply(command);
                                            }
                                        } else if !event.meta_key() && ((!event.ctrl_key() && !event.alt_key()) || event.get_modifier_state("AltGraph")) {
                                            if let Some(editor) = textarea.get_untracked() {
                                                let (start, end) = selection(&editor);
                                                let value = editor.value();
                                                let prefs = app.editor_prefs.get_untracked();
                                                let smart = smart_edit(&value, start, end, &key, prefs.smart_quotes, prefs.smart_dashes);
                                                let pair = if prefs.auto_pair && smart.is_none() {
                                                    let caret = inserted_pair.with_value(|pair| {
                                                        pair.as_ref().filter(|(_, text)| text == &value).map(|(caret, _)| *caret)
                                                    });
                                                    pair_edit(&value, start, end, &key, caret)
                                                } else {
                                                    None
                                                };
                                                let inserted = pair.as_ref().is_some_and(|edit| {
                                                    edit.start == edit.end && edit.new_text.len() == 2
                                                });
                                                if let Some(edit) = smart.or(pair).or_else(|| key_edit(&value, start, end, &key, event.shift_key(), prefs.continue_lists, prefs.tab_width)) {
                                                    event.prevent_default();
                                                    inserted_pair.set_value(None);
                                                    note_id.with_value(|id| apply_edit(app, id, &editor, edit));
                                                    if inserted {
                                                        inserted_pair.set_value(Some((selection(&editor).0, editor.value())));
                                                    }
                                                    update_cursor();
                                                    update_links(true);
                                                }
                                            }
                                        }
                                    }/>
                            }/>
                        <div class="floating-format" role="group" aria-label="Format selection"
                            hidden=move || !floating_format.get() || app.editor_locked()
                            on:pointerdown=move |event| event.prevent_default()
                            on:keydown=move |event: KeyboardEvent| {
                                if event.key() == "Escape" {
                                    event.prevent_default();
                                    event.stop_propagation();
                                    if let Some(editor) = textarea.get_untracked() {
                                        let _ = editor.focus();
                                    }
                                    hide_format();
                                    leave_editor.set(true);
                                }
                            }>
                            {selection_buttons}
                        </div>
                        <ul id="link-completions" class="link-completions" role="listbox" aria-label="Link to note"
                            hidden=move || links.with(Option::is_none)>
                            {move || links.get().map(|links| links.titles.into_iter().enumerate().map(|(index, title)| {
                                let label = title.clone();
                                view! {
                                    <li id=format!("link-{index}") role="option" class:selected={index == links.selected}
                                        aria-selected={(index == links.selected).to_string()}
                                        on:mousedown=move |event| event.prevent_default()
                                        on:click=move |_| insert_link(&title)>{label}</li>
                                }
                            }).collect_view())}
                        </ul>
                    </div>
                </div>
            </div>
            <Show when=move || preview.get()>
                {move || preview_page.get().map(|page| {
                    let url = page.0.clone();
                    view! {
                        <iframe class="preview" title="Markdown preview" src=url
                            sandbox="allow-scripts allow-same-origin allow-modals" allow="clipboard-write"
                            on:load=move |_| {
                                if preview_page.with_untracked(|current| current.as_ref() == Some(&page)) {
                                    preview_ready.set(true);
                                    if page.1 == app.preview_style.get_untracked() && print_on_load.get_untracked() {
                                        print_on_load.set(false);
                                        print_preview();
                                    }
                                }
                            }/>
                    }
                })}
            </Show>
            <Show when=move || !backlinks.with(Vec::is_empty)>
                <details class="backlinks" open=move || preview.get()>
                    <summary>{move || format!("Linked from ({})", backlinks.with(Vec::len))}</summary>
                    <ul>
                        <For each=move || backlinks.get() key=|note| (note.id.clone(), note.title.clone())
                            children=move |note| {
                                let id = note.id;
                                let title = if note.title.is_empty() { "Untitled Note".to_owned() } else { note.title };
                                view! {
                                    <li>
                                        <button type="button" disabled=move || app.busy.get()
                                            on:click=move |_| app.open(id.clone())>{title}</button>
                                    </li>
                                }
                            }/>
                    </ul>
                </details>
            </Show>
            <footer class="status" hidden=move || {
                !tab().is_some_and(|tab| {
                    !tab.saving && pending_save.get() == Some(tab.edit)
                        && overdue_save.get() == Some(tab.edit) && !composing.get()
                })
            }>
                <span role="status">"Unsaved changes"</span>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| app.save_now(note_id.get_value())>"Save Now"</button>
            </footer>
        </section>
    }
}

#[component]
pub(crate) fn MoreActions(
    app: App,
    id: String,
    #[prop(optional)] cursor: Option<RwSignal<(u32, u32)>>,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    let note_id = StoredValue::new(id);
    let tab = move || {
        app.tabs.with(|tabs| {
            tabs.iter()
                .find(|tab| note_id.with_value(|id| tab.summary.id == *id))
                .cloned()
        })
    };
    let text = Memo::new(move |_| tab().map(|tab| tab.text).unwrap_or_default());
    let words = RwSignal::new(None::<(u32, bool)>);
    let open = RwSignal::new(false);
    let trigger = NodeRef::<html::Button>::new();
    let close = move || {
        open.set(false);
        if let Some(button) = trigger.get_untracked() {
            let _ = button.focus();
        }
    };

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let value = text.get();
        let range = cursor.map_or((0, 0), |cursor| cursor.get());
        let shown = tab().is_some_and(|tab| tab.show_properties);
        let selecting = range.0 != range.1 && tab().is_some_and(|tab| tab.mode == Mode::Edit);
        let mapping = EditorText::new(&value, shown);
        let selection = selecting.then(|| (mapping.to_full(range.0), mapping.to_full(range.1)));
        words.set(None);
        spawn_local(async move {
            delay(90).await;
            let current = || {
                open.try_get_untracked() == Some(true)
                    && text.try_get_untracked().as_deref() == Some(value.as_str())
                    && cursor.map_or(Some((0, 0)), |cursor| cursor.try_get_untracked())
                        == Some(range)
                    && untrack(tab).is_some_and(|tab| {
                        tab.show_properties == shown
                            && (range.0 != range.1 && tab.mode == Mode::Edit) == selecting
                    })
            };
            if !current() {
                return;
            }
            let result = invoke::<WordStats>(
                "word_stats",
                json!({ "text": value, "selection": selection }),
            )
            .await;
            if current() {
                match result {
                    Ok(result) => words.set(Some((result.total, selecting))),
                    Err(error) => app.report(error),
                }
            }
        });
    });

    view! {
        <div class="editor-more"
            on:focusout=move |event: FocusEvent| {
                if focus_left(&event) {
                    open.set(false);
                }
            }
            on:keydown=move |event: KeyboardEvent| {
                if event.key() == "Escape" && open.get_untracked() {
                    event.prevent_default();
                    event.stop_propagation();
                    close();
                }
            }>
            <button type="button" node_ref=trigger aria-controls="editor-actions"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|open| *open = !*open)>"More actions"</button>
            <div id="editor-actions" class="editor-action-panel" role="group" aria-label="More actions"
                hidden=move || !open.get()
                on:click=move |event: web_sys::MouseEvent| {
                    let on_button = event.target()
                        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
                        .is_some_and(|element| matches!(element.closest("button"), Ok(Some(_))));
                    if on_button && open.get_untracked() {
                        close();
                    }
                }>
                {children.map(|children| children())}
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| {
                        close();
                        app.export_html(note_id.get_value());
                    }>"Export HTML"</button>
                <button type="button" disabled=move || app.busy.get()
                    on:click=move |_| {
                        if let Some(tab) = untrack(tab) {
                            let id = tab.summary.id;
                            close();
                            app.mutate::<NoteSummary>(
                                "set_note_pinned",
                                json!({ "id": id, "pinned": !tab.summary.is_pinned }),
                                vec![id.clone()],
                            );
                        }
                    }>{move || if tab().is_some_and(|tab| tab.summary.is_pinned) { "Unpin Note" } else { "Pin Note" }}</button>
                <button type="button" hidden=move || !tab().is_some_and(|tab| tab.dirty() && !tab.saving && tab.disk.is_none())
                    disabled=move || app.busy.get()
                    on:click=move |_| {
                        close();
                        app.save_now(note_id.get_value());
                    }>"Save Now"</button>
                <div class="editor-action-info">
                    <div>{move || words.get().map(|(count, selecting)| {
                        if selecting { format!("{count} words selected") } else { format!("{count} words") }
                    })}</div>
                    <div>{move || tab().map(|tab| {
                        if tab.disk.is_some() { "Changed on disk".into() }
                        else if tab.saving { "Saving…".into() }
                        else if tab.dirty() { "Unsaved changes".into() }
                        else if let Some(time) = tab.saved {
                            let time = Date::new(&JsValue::from_f64(time)).to_locale_time_string("en");
                            format!("Saved · {}", String::from(time))
                        } else { "Saved".into() }
                    })}</div>
                </div>
            </div>
        </div>
    }
}

fn selection_key(key: &str, shift: bool, ctrl: bool) -> bool {
    (ctrl && key.eq_ignore_ascii_case("a"))
        || (shift
            && matches!(
                key,
                "ArrowLeft"
                    | "ArrowRight"
                    | "ArrowUp"
                    | "ArrowDown"
                    | "Home"
                    | "End"
                    | "PageUp"
                    | "PageDown"
            ))
}

fn editor_font_css(family: &str) -> String {
    if family.is_empty() {
        return "system-ui".into();
    }
    // Encode the family as a CSS string even when the user enters punctuation.
    let escaped: String = family
        .chars()
        .map(|ch| format!("\\{:x} ", ch as u32))
        .collect();
    format!("\"{escaped}\", system-ui")
}

fn find_matches(text: &str, query: &str, match_case: bool) -> Vec<(u32, u32)> {
    if query.is_empty() {
        return Vec::new();
    }
    let query = if match_case {
        query.to_owned()
    } else {
        query.chars().flat_map(char::to_lowercase).collect()
    };
    let mut matches = Vec::new();
    let mut offset = 0;
    let mut next = 0;
    for (byte, ch) in text.char_indices() {
        if byte >= next {
            let mut candidate = String::new();
            let mut length = 0;
            for character in text[byte..].chars() {
                if match_case {
                    candidate.push(character);
                } else {
                    candidate.extend(character.to_lowercase());
                }
                length += character.len_utf16() as u32;
                if candidate == query {
                    matches.push((offset, offset + length));
                    // Advance to the end of this match in the original string.
                    next = byte + byte_offset(&text[byte..], length).unwrap();
                    break;
                }
                if !query.starts_with(&candidate) {
                    break;
                }
            }
        }
        offset += ch.len_utf16() as u32;
    }
    matches
}

fn replace_all_text(text: &str, matches: &[(u32, u32)], replacement: &str) -> String {
    let Some(&(first, _)) = matches.first() else {
        return String::new();
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    let replacement: Vec<u16> = replacement.encode_utf16().collect();
    let mut result = Vec::new();
    let mut previous = first as usize;
    for &(from, to) in matches {
        result.extend_from_slice(&text[previous..from as usize]);
        result.extend_from_slice(&replacement);
        previous = to as usize;
    }
    String::from_utf16_lossy(&result)
}

fn language_token_edit(
    text: &str,
    box_start: u32,
    language: &str,
    selected: (u32, u32),
) -> Option<TextEdit> {
    let position = byte_offset(text, box_start)?;
    let line_start = text[..position].rfind('\n').map_or(0, |byte| byte + 1);
    let line = text[line_start..].split('\n').next()?;
    let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
    let fence = line[indent..].chars().next()?;
    if !matches!(fence, '`' | '~') {
        return None;
    }
    let width = line[indent..].chars().take_while(|ch| *ch == fence).count();
    if width < 3 {
        return None;
    }
    let after_fence = indent + width;
    let info = &line[after_fence..];
    let token = info.trim_start_matches([' ', '\t']);
    let token_start = line.len() - token.len();
    let token_end = token_start + token.find([' ', '\t']).unwrap_or(token.len());
    let (from, to) = if language.is_empty() {
        if token_start == token_end {
            return None;
        }
        (
            after_fence,
            if line[token_end..].trim().is_empty() {
                line.len()
            } else {
                token_end
            },
        )
    } else if token_start == token_end {
        (after_fence, line.len())
    } else {
        (token_start, token_end)
    };
    if &line[from..to] == language {
        return None;
    }
    let start = utf16_len(&text[..line_start + from]);
    let end = utf16_len(&text[..line_start + to]);
    let inserted = utf16_len(language);
    let delta = inserted as i32 - (end - start) as i32;
    let (sel_start, sel_end) = if selected.1 <= start {
        selected
    } else if selected.0 >= end {
        (
            selected.0.saturating_add_signed(delta),
            selected.1.saturating_add_signed(delta),
        )
    } else {
        (start + inserted, start + inserted)
    };
    Some(TextEdit {
        start,
        end,
        new_text: language.into(),
        sel_start,
        sel_end,
    })
}

fn smart_edit(
    text: &str,
    start: u32,
    end: u32,
    key: &str,
    quotes: bool,
    dashes: bool,
) -> Option<TextEdit> {
    if start != end || (!quotes && !dashes) || !matches!(key, "\"" | "'" | "-") {
        return None;
    }
    let before = &text[..byte_offset(text, start)?];
    let line = before.rsplit('\n').next().unwrap_or_default();
    if open_fence(&before[..before.len() - line.len()]).is_some()
        || line.trim_start().starts_with("```")
        || line.trim_start().starts_with("~~~")
        || in_inline_code(line)
    {
        return None;
    }
    let previous = before.chars().next_back();
    let mut from = start;
    let new_text = match key {
        "\"" | "'" if quotes => {
            let opening = previous.is_none_or(|ch| ch.is_whitespace() || "([{".contains(ch));
            match (key, opening) {
                ("\"", true) => "“",
                ("\"", false) => "”",
                ("'", true) => "‘",
                _ => "’",
            }
        }
        "-" if dashes
            && previous == Some('-')
            && !line
                .chars()
                .all(|ch| ch.is_whitespace() || matches!(ch, '|' | ':' | '-')) =>
        {
            from -= 1;
            "—"
        }
        _ => return None,
    };
    Some(TextEdit {
        start: from,
        end,
        new_text: new_text.into(),
        sel_start: from + 1,
        sel_end: from + 1,
    })
}

fn selection(editor: &HtmlTextAreaElement) -> (u32, u32) {
    let start = editor.selection_start().ok().flatten().unwrap_or(0);
    let end = editor.selection_end().ok().flatten().unwrap_or(start);
    (start, end)
}

fn apply_edit(app: App, id: &str, editor: &HtmlTextAreaElement, edit: TextEdit) {
    if edit.start != edit.end || !edit.new_text.is_empty() {
        replace_text(editor, edit.start, edit.end, &edit.new_text);
    }
    let _ = editor.set_selection_range(edit.sel_start, edit.sel_end);
    app.edit_visible(
        id.to_owned(),
        &editor.value(),
        editor.has_attribute("data-note-properties"),
    );
}

fn insert_image(app: App, id: String, textarea: NodeRef<Textarea>, event: &web_sys::Event) {
    let Some(input) = event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::HtmlInputElement>().ok())
    else {
        return;
    };
    let Some(file) = input.files().and_then(|files| files.get(0)) else {
        return;
    };
    input.set_value("");
    let Some(editor) = textarea.get_untracked() else {
        return;
    };
    insert_image_files(app, id, &editor, vec![file]);
}

fn image_extension(file: &web_sys::File) -> Option<String> {
    let name = file.name();
    if let Some((_, ext)) = name.rsplit_once('.') {
        let ext = ext.to_ascii_lowercase();
        if matches!(
            ext.as_str(),
            "png"
                | "apng"
                | "jpg"
                | "jpeg"
                | "gif"
                | "webp"
                | "svg"
                | "svgz"
                | "avif"
                | "bmp"
                | "ico"
                | "heic"
                | "heif"
                | "tif"
                | "tiff"
                | "jxl"
        ) {
            return Some(ext);
        }
    }
    let mime = file.type_();
    let ext = match mime.as_str() {
        "image/jpeg" => "jpg",
        "image/svg+xml" => "svg",
        "image/x-icon" | "image/vnd.microsoft.icon" => "ico",
        _ => mime.strip_prefix("image/")?,
    };
    (!ext.is_empty() && ext.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .then(|| ext.to_owned())
}

fn image_files(data: &web_sys::DataTransfer) -> Vec<web_sys::File> {
    let Some(files) = data.files() else {
        return Vec::new();
    };
    (0..files.length())
        .filter_map(|index| files.get(index))
        .filter(|file| image_extension(file).is_some())
        .collect()
}

fn image_markdown(path: &str) -> String {
    use std::fmt::Write;
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    format!("![]({encoded})")
}

fn insert_image_files(
    app: App,
    id: String,
    editor: &HtmlTextAreaElement,
    files: Vec<web_sys::File>,
) {
    let value = editor.value();
    let shown = editor.has_attribute("data-note-properties");
    let (start, end) = selection(editor);
    let prefs = app.editor_prefs.get_untracked();
    let title = app.tab(&id).map(|tab| tab.summary.title);
    app.run(move || async move {
        let start =
            byte_offset(&value, start).ok_or_else(|| io_error("Invalid text selection."))?;
        let end = byte_offset(&value, end).ok_or_else(|| io_error("Invalid text selection."))?;
        let mut links = Vec::new();
        for file in files {
            let ext = image_extension(&file)
                .ok_or_else(|| io_error("The image needs a supported file extension."))?;
            let resized = JsFuture::from(bridge::resize_image(
                &file,
                &ext,
                prefs.resize_large_images,
            ))
            .await
            .ok()
            .and_then(|value| value.dyn_into::<web_sys::File>().ok())
            .unwrap_or(file);
            let ext = image_extension(&resized).unwrap_or(ext);
            let buffer = JsFuture::from(resized.array_buffer())
                .await
                .map_err(|_| io_error("Could not read the selected image."))?;
            let bytes = Uint8Array::new(&buffer).to_vec();
            let preferred_base = match prefs.image_file_names {
                ImageFileNames::Random => None,
                ImageFileNames::NoteTitle => title.clone(),
                ImageFileNames::DateAndTime => {
                    let now = Date::new_0();
                    Some(format!(
                        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
                        now.get_full_year(),
                        now.get_month() + 1,
                        now.get_date(),
                        now.get_hours(),
                        now.get_minutes(),
                        now.get_seconds(),
                    ))
                }
            };
            let asset: String = invoke(
                "add_asset_named",
                json!({ "note_id": id, "bytes": bytes, "ext": ext, "preferred_base": preferred_base }),
            )
            .await?;
            links.push(image_markdown(&asset));
        }
        if let Some(tab) = app.tab(&id) {
            let mapping = EditorText::new(&tab.text, shown);
            let current = mapping.visible();
            let markdown = links.join("\n");
            let value = if current == value {
                format!("{}{markdown}{}", &value[..start], &value[end..])
            } else {
                format!("{current}\n\n{markdown}\n")
            };
            app.edit_visible(id, &value, shown);
        }
        Ok(())
    });
}

fn shortcut(event: &KeyboardEvent) -> Option<FormatCommand> {
    if !event.ctrl_key() {
        return None;
    }
    use FormatCommand::*;
    match (
        event.key().to_ascii_lowercase().as_str(),
        event.shift_key(),
        event.alt_key(),
    ) {
        ("b", false, false) => Some(Bold),
        ("i", false, false) => Some(Italic),
        ("x", true, false) => Some(Strikethrough),
        ("e", true, false) => Some(InlineCode),
        ("k", false, false) => Some(Link),
        ("c", true, false) => Some(CodeBlock {
            language: String::new(),
        }),
        ("0", false, true) => Some(Heading { level: 0 }),
        (key @ ("1" | "2" | "3"), false, false) => Some(Heading {
            level: key.parse().ok()?,
        }),
        _ => None,
    }
}

fn pressed(state: &FormatStateInfo, command: &FormatCommand) -> Option<bool> {
    Some(match command {
        FormatCommand::Bold => state.bold,
        FormatCommand::Italic => state.italic,
        FormatCommand::Strikethrough => state.strikethrough,
        FormatCommand::InlineCode => state.inline_code,
        FormatCommand::BulletList => state.list == Some(ListType::Bullet),
        FormatCommand::NumberedList => state.list == Some(ListType::Numbered),
        FormatCommand::TaskList => state.list == Some(ListType::Task),
        FormatCommand::Quote => state.quote,
        FormatCommand::Heading { level } => state.heading == *level,
        _ => return None,
    })
}

fn highlight_pieces(mapping: &EditorText<'_>, spans: &[StyledSpan]) -> Vec<(String, String)> {
    let text: Vec<_> = mapping.visible().encode_utf16().collect();
    let mut boundaries = BTreeMap::<usize, Vec<(usize, bool)>>::new();
    boundaries.entry(0).or_default();
    boundaries.entry(text.len()).or_default();
    for (index, span) in spans.iter().enumerate() {
        let start = mapping.to_visible(span.start) as usize;
        let end = mapping.to_visible(span.end) as usize;
        if start < end && end <= text.len() {
            boundaries.entry(start).or_default().push((index, true));
            boundaries.entry(end).or_default().push((index, false));
        }
    }
    let mut active = BTreeSet::<usize>::new();
    let mut start = 0;
    let mut pieces = Vec::new();
    for (end, changes) in boundaries {
        if end > start {
            let style = span_style(active.iter().map(|&index| &spans[index]));
            pieces.push((style, String::from_utf16_lossy(&text[start..end])));
        }
        for (index, added) in changes {
            if added {
                active.insert(index);
            } else {
                active.remove(&index);
            }
        }
        start = end;
    }
    pieces
}

fn span_style<'a>(spans: impl Iterator<Item = &'a StyledSpan>) -> String {
    let (mut color, mut background) = (None, None);
    let (mut bold, mut italic, mut underline, mut strike) = (false, false, false, false);
    for span in spans {
        color = span.color.as_deref().or(color);
        background = span.background.as_deref().or(background);
        bold |= span.bold;
        italic |= span.italic;
        underline |= span.underline;
        strike |= span.strikethrough;
    }
    // The overlay and textarea use the same advance widths.
    let mut style = String::new();
    if let Some(color) = color {
        style.push_str(&format!("color:{color};"));
    }
    if let Some(background) = background {
        style.push_str(&format!("background:{background};"));
    }
    if bold {
        style.push_str("text-shadow:0.4px 0 currentColor;");
    }
    if italic {
        style.push_str("font-style:italic;");
    }
    if underline || strike {
        style.push_str(match (underline, strike) {
            (true, true) => "text-decoration:underline line-through;",
            (true, false) => "text-decoration:underline;",
            _ => "text-decoration:line-through;",
        });
    }
    style
}

#[cfg(test)]
mod tests {
    use super::{image_markdown, selection_key};

    #[test]
    fn find_matches_use_utf16_and_do_not_overlap() {
        assert_eq!(
            super::find_matches("🐹 Rust rust RUST", "rust", false),
            vec![(3, 7), (8, 12), (13, 17)]
        );
        assert_eq!(
            super::find_matches("🐹 Rust rust RUST", "rust", true),
            vec![(8, 12)]
        );
        assert_eq!(
            super::find_matches("aaaa", "aa", true),
            vec![(0, 2), (2, 4)]
        );
        assert!(super::find_matches("abc", "", false).is_empty());
        let source = "🐹 Rust and rust!";
        let matches = super::find_matches(source, "rust", false);
        assert_eq!(super::replace_all_text(source, &matches, "Go"), "Go and Go");
    }

    #[test]
    fn code_language_changes_only_the_fence_token() {
        let text = "🐹\n``` rust extra\ncode\n```";
        let edit = super::language_token_edit(text, 3, "swift", (17, 17)).unwrap();
        assert_eq!((edit.start, edit.end), (7, 11));
        assert_eq!(edit.new_text, "swift");
        let remove = super::language_token_edit(text, 3, "", (17, 17)).unwrap();
        assert_eq!((remove.start, remove.end), (6, 11));
    }

    #[test]
    fn smart_punctuation_preserves_markdown_delimiters_and_code() {
        for text in ["-", "--", "| -", "| --- | :--", "`-", "~~~\n-", "~~~ -"] {
            let end = text.encode_utf16().count() as u32;
            assert!(super::smart_edit(text, end, end, "-", true, true).is_none());
        }
        for text in ["`code", "```rust", "~~~rust", "```\ncode"] {
            let end = text.encode_utf16().count() as u32;
            assert!(super::smart_edit(text, end, end, "\"", true, true).is_none());
            assert!(super::smart_edit(text, end, end, "'", true, true).is_none());
        }
        let edit = super::smart_edit("word-", 5, 5, "-", true, true).unwrap();
        assert_eq!((edit.start, edit.end, edit.new_text.as_str()), (4, 5, "—"));
        assert_eq!(
            super::smart_edit("word ", 5, 5, "\"", true, true)
                .unwrap()
                .new_text,
            "“"
        );
    }

    #[test]
    fn image_markdown_encodes_file_names() {
        assert_eq!(
            image_markdown("assets/id/圖片 (🐹)#%.png"),
            "![](assets/id/%E5%9C%96%E7%89%87%20%28%F0%9F%90%B9%29%23%25.png)"
        );
    }

    #[test]
    fn typing_does_not_reopen_selection_formatting() {
        assert!(!selection_key("A", true, false));
        assert!(!selection_key("ArrowLeft", false, false));
        assert!(!selection_key("Escape", false, false));
        assert!(selection_key("ArrowLeft", true, true));
        assert!(selection_key("End", true, false));
        assert!(selection_key("a", false, true));
    }
}

use std::collections::{BTreeMap, BTreeSet};

use js_sys::{Date, Uint8Array};
use leptos::html::{self, Textarea};
use leptos::prelude::*;
use notepad_windows_api::{
    FormatCommand, FormatStateInfo, HighlightResult, ListType, NoteSummary, OutlineItem,
    StyledSpan, TextEdit, WordStats,
};
use serde_json::json;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{HtmlTextAreaElement, KeyboardEvent};

use crate::bridge::{
    self, delay, invoke, io_error, print_preview, replace_merged_text, replace_text, reveal_offset,
    show_preview_heading,
};
use crate::editor_keys::{byte_offset, key_edit, link_edit, link_query, link_titles};
use crate::state::{App, DiskChange, Mode};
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
    let textarea = NodeRef::<Textarea>::new();
    let overlay = NodeRef::<html::Pre>::new();
    let spans = RwSignal::new(None::<(String, String, Vec<StyledSpan>)>);
    let preview_url = RwSignal::new(None::<String>);
    let backlinks = RwSignal::new(Vec::<NoteSummary>::new());
    let stats = RwSignal::new(0);
    let cursor = RwSignal::new(0);
    let format = RwSignal::new(FormatStateInfo::default());
    let leave_editor = RwSignal::new(false);
    let composing = RwSignal::new(false);
    let links = RwSignal::new(None::<LinkCompletion>);
    // 按 Esc 關閉的那個 `[[`，離開它之前不再自動開啟
    let dismissed_link = RwSignal::new(None::<u32>);

    Effect::new(move |_| {
        let value = text.get();
        if composing.get() {
            return;
        }
        let Some(editor) = textarea.get() else {
            return;
        };
        if editor.value() == value {
            return;
        }
        let (start, end) = selection(&editor);
        let top = editor.scroll_top();
        let left = editor.scroll_left();
        if editor.value().is_empty() {
            editor.set_value(&value);
        } else {
            let old_length = editor.value().encode_utf16().count() as u32;
            replace_merged_text(&editor, old_length, &value);
        }
        let length = value.encode_utf16().count() as u32;
        let _ = editor.set_selection_range(start.min(length), end.min(length));
        editor.set_scroll_top(top);
        editor.set_scroll_left(left);
    });

    Effect::new(move |_| {
        let value = text.get();
        let theme_id = app.theme_id.get();
        let stats_text = value.clone();
        spawn_local(async move {
            delay(90).await;
            let current = || text.try_get_untracked().as_deref() == Some(stats_text.as_str());
            if !current() {
                return;
            }
            let result = invoke::<WordStats>("word_stats", json!({ "text": stats_text })).await;
            if current() {
                match result {
                    Ok(result) => stats.set(result.total),
                    Err(error) => app.report(error),
                }
            }
        });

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
                        Ok(result) => spans.set(Some((value, theme_id, result.spans))),
                        Err(error) => app.report(error),
                    }
                }
            });
        }
    });

    Effect::new(move |_| {
        if !preview.get() {
            preview_url.set(None);
            return;
        }
        let value = text.get();
        let theme_id = app.theme_id.get();
        let revision = app.listing_revision.get();
        let is_deleted = deleted.get();
        let id = (!is_deleted).then(|| note_id.get_value());
        spawn_local(async move {
            let current = || {
                preview.try_get_untracked() == Some(true)
                    && deleted.try_get_untracked() == Some(is_deleted)
                    && text.try_get_untracked().as_deref() == Some(value.as_str())
                    && app.theme_id.get_untracked() == theme_id
                    && app.listing_revision.get_untracked() == revision
            };
            delay(90).await;
            if !current() {
                return;
            }
            let result = bridge::render_preview(id, value.clone(), theme_id.clone()).await;
            if current() {
                match result {
                    Ok(url)
                        if preview_url.with_untracked(|current| current.as_ref() != Some(&url)) =>
                    {
                        preview_url.set(Some(url));
                    }
                    Ok(_) => {}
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
        let position = cursor.get();
        if preview.get() {
            return;
        }
        spawn_local(async move {
            delay(65).await;
            let current = || {
                text.try_get_untracked().as_deref() == Some(value.as_str())
                    && cursor.try_get_untracked() == Some(position)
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

    let sync_scroll = move || {
        if let (Some(editor), Some(layer)) = (textarea.get_untracked(), overlay.get_untracked()) {
            layer.set_scroll_top(editor.scroll_top());
        }
    };
    let update_cursor = move || {
        if let Some(editor) = textarea.get_untracked() {
            cursor.set(editor.selection_start().ok().flatten().unwrap_or(0));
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
        if untrack(|| app.editor_locked()) || preview.get_untracked() {
            return;
        }
        let value = editor.value();
        let (start, end) = selection(&editor);
        let id = note_id.get_value();
        spawn_local(async move {
            match invoke::<TextEdit>(
                "apply_format",
                json!({
                    "text": value, "sel_start": start, "sel_end": end, "command": command,
                }),
            )
            .await
            {
                Ok(edit)
                    if app.active.get_untracked().as_deref() == Some(id.as_str())
                        && !app.show_trash.get_untracked()
                        && !untrack(|| app.editor_locked())
                        && preview.try_get_untracked() == Some(false)
                        && editor.value() == value
                        && selection(&editor) == (start, end) =>
                {
                    apply_edit(app, &id, &editor, edit);
                    update_cursor();
                }
                Err(error) => app.report(error),
                _ => {}
            }
        });
    };

    let outline = RwSignal::new(Vec::<OutlineItem>::new());
    let show_outline = RwSignal::new(false);
    let outline_dialog = modal(show_outline);
    let open_outline = move || {
        let value = text.get_untracked();
        spawn_local(async move {
            match invoke("note_outline", json!({ "text": value })).await {
                Ok(items) => {
                    let _ = outline.try_set(items);
                    let _ = show_outline.try_set(true);
                }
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
        if preview.get_untracked() {
            show_preview_heading(index as u32);
        } else if let (Some(editor), Some(layer)) =
            (textarea.get_untracked(), overlay.get_untracked())
        {
            reveal_offset(&editor, &layer, offset);
            update_cursor();
        }
    };

    let toolbar = [
        ("Bold", "Ctrl+B", FormatCommand::Bold),
        ("Italic", "Ctrl+I", FormatCommand::Italic),
        ("Strike", "Ctrl+Shift+X", FormatCommand::Strikethrough),
        ("Inline Code", "Ctrl+Shift+E", FormatCommand::InlineCode),
        ("Bullets", "", FormatCommand::BulletList),
        ("Numbers", "", FormatCommand::NumberedList),
        ("Tasks", "", FormatCommand::TaskList),
        ("Quote", "", FormatCommand::Quote),
        ("Link", "Ctrl+K", FormatCommand::Link),
        ("Table", "", FormatCommand::Table { rows: 2, cols: 2 }),
        (
            "Code Block",
            "Ctrl+Shift+C",
            FormatCommand::CodeBlock {
                language: String::new(),
            },
        ),
        ("Mermaid", "", FormatCommand::Mermaid),
    ];
    let toolbar_buttons = toolbar
        .into_iter()
        .map(|(label, shortcut, command)| {
            let command_state = command.clone();
            view! {
                <button type="button" disabled=move || app.editor_locked()
                    aria-pressed=move || format.with(|state| pressed(state, &command_state)).map(|value| value.to_string())
                    title=shortcut
                    on:click=move |_| apply(command.clone())>{label}</button>
            }
        })
        .collect_view();

    view! {
        <section class="note-panel" id="note-panel" role="tabpanel"
            aria-labelledby=note_id.with_value(|id| format!("tab-{id}"))
            style=move || app.palette.with(|palette| palette.as_ref().map(|palette| format!(
                "--editor-bg:{};--editor-fg:{};--selection:{};--caret:{}",
                palette.background, palette.foreground, palette.selection, palette.cursor,
            )))>
            <header class="editor-tools">
                <div class="format-tools" role="group" aria-label="Markdown formatting" hidden=move || preview.get()>
                    {toolbar_buttons}
                    <select aria-label="Heading style" disabled=move || app.editor_locked()
                        prop:value=move || format.with(|value| value.heading.to_string())
                        on:change=move |event| if let Ok(level) = event_target_value(&event).parse() {
                            apply(FormatCommand::Heading { level });
                        }>
                        <option value="0">"Body"</option>
                        <option value="1">"Heading 1"</option>
                        <option value="2">"Heading 2"</option>
                        <option value="3">"Heading 3"</option>
                        <option value="4">"Heading 4"</option>
                        <option value="5">"Heading 5"</option>
                        <option value="6">"Heading 6"</option>
                    </select>
                    <label class="image-picker">
                        "Image"
                        <input type="file" accept=".png,.apng,.jpg,.jpeg,.gif,.webp,.svg,.avif,.bmp,.ico" aria-label="Insert image"
                            disabled=move || app.busy.get()
                            on:change=move |event| insert_image(app, note_id.get_value(), textarea, &event)/>
                    </label>
                </div>
                <button type="button" class="outline-button" on:click=move |_| open_outline()>"Outline"</button>
                <button type="button" class="preview-toggle" aria-keyshortcuts="Control+P"
                    disabled=move || app.busy.get()
                    aria-pressed=move || preview.get().to_string()
                    on:click=move |_| { note_id.with_value(|id| app.toggle_preview(id)); }>
                    {move || if preview.get() { "Edit" } else if tab().is_some_and(|tab| tab.summary.is_kanban) { "Board" } else { "Preview" }}
                </button>
                <Show when=move || preview.get()>
                    <button type="button" disabled=move || preview_url.with(Option::is_none)
                        on:click=move |_| print_preview()>"Print / Save as PDF"</button>
                </Show>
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
            <div class="editor" hidden=move || preview.get()>
                <div class="editor-stack">
                    <pre aria-hidden="true" node_ref=overlay>
                        {move || {
                            let value = text.get();
                            let theme_id = app.theme_id.get();
                            let pieces = spans.with(|current| match current {
                                Some((highlighted, theme, spans)) if *highlighted == value && *theme == theme_id => {
                                    highlight_pieces(&value, spans)
                                }
                                _ => vec![(String::new(), value)],
                            });
                            pieces.into_iter().map(|(style, text)| view! { <span style=style>{text}</span> }).collect_view()
                        }}
                        "\u{200b}"
                    </pre>
                    <textarea node_ref=textarea aria-label="Markdown editor"
                        aria-description="Inside code blocks, Tab indents. Press Escape, then Tab to move focus."
                        spellcheck="false" wrap="soft" prop:value=move || text.get_untracked()
                        readonly=move || app.editor_locked()
                        on:compositionstart=move |_| {
                            composing.set(true);
                            links.set(None);
                            app.start_composition(note_id.get_value());
                        }
                        on:compositionend=move |_| {
                            if let Some(editor) = textarea.get_untracked() {
                                note_id.with_value(|id| app.edit(id.clone(), editor.value()));
                            }
                            composing.set(false);
                            app.end_composition(&note_id.get_value());
                            update_links(true);
                        }
                        on:scroll=move |_| sync_scroll()
                        on:select=move |_| { update_cursor(); update_links(false); }
                        aria-controls="link-completions"
                        aria-activedescendant=move || links.with(|links| links.as_ref().map(|links| format!("link-{}", links.selected)))
                        on:blur=move |_| links.set(None)
                        on:click=move |_| { update_cursor(); update_links(false); }
                        on:keyup=move |_| { update_cursor(); update_links(false); }
                        on:input=move |event| {
                            note_id.with_value(|id| app.edit(id.clone(), event_target_value(&event)));
                            update_cursor();
                            update_links(true);
                            sync_scroll();
                        }
                        on:keydown=move |event: KeyboardEvent| {
                            if event.is_composing() || untrack(|| app.editor_locked()) {
                                return;
                            }
                            let key = event.key();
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
                            let skip_tab = leave_editor.get_untracked() && key == "Tab";
                            leave_editor.set(false);
                            if skip_tab {
                                return;
                            }
                            if let Some(command) = shortcut(&event) {
                                event.prevent_default();
                                apply(command);
                            } else if !event.ctrl_key() && !event.alt_key() {
                                if let Some(editor) = textarea.get_untracked() {
                                    let (start, end) = selection(&editor);
                                    if let Some(edit) = key_edit(&editor.value(), start, end, &key, event.shift_key()) {
                                        event.prevent_default();
                                        note_id.with_value(|id| apply_edit(app, id, &editor, edit));
                                        update_cursor();
                                    }
                                }
                            }
                        }/>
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
            <Show when=move || preview.get()>
                {move || preview_url.get().map(|url| view! {
                    <iframe class="preview" title="Markdown preview" src=url
                        sandbox="allow-scripts allow-same-origin allow-modals" allow="clipboard-write"/>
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
            <footer class="status">
                <span>{move || format!("{} words", stats.get())}</span>
                <Show when=move || tab().is_some_and(|tab| tab.dirty() && !tab.saving && tab.disk.is_none())>
                    <button type="button" disabled=move || app.busy.get()
                        on:click=move |_| app.save_now(note_id.get_value())>"Save Now"</button>
                </Show>
                <span role="status">{move || {
                    tab().map(|tab| {
                        if tab.saving { "Saving…".into() }
                        else if tab.dirty() { "Unsaved changes".into() }
                        else if let Some(time) = tab.saved {
                            let time = Date::new(&JsValue::from_f64(time)).to_locale_time_string("en");
                            format!("Saved · {}", String::from(time))
                        } else { "Saved".into() }
                    }).unwrap_or_default()
                }}</span>
            </footer>
        </section>
    }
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
    app.edit(id.to_owned(), editor.value());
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
    let value = editor.value();
    let (start, end) = selection(&editor);
    app.run(move || async move {
        let name = file.name();
        let (_, ext) = name
            .rsplit_once('.')
            .ok_or_else(|| io_error("The image needs a file extension."))?;
        let start =
            byte_offset(&value, start).ok_or_else(|| io_error("Invalid text selection."))?;
        let end = byte_offset(&value, end).ok_or_else(|| io_error("Invalid text selection."))?;
        let buffer = JsFuture::from(file.array_buffer())
            .await
            .map_err(|_| io_error("Could not read the selected image."))?;
        let bytes = Uint8Array::new(&buffer).to_vec();
        let asset: String = invoke(
            "add_asset",
            json!({ "note_id": id, "bytes": bytes, "ext": ext }),
        )
        .await?;
        if app.tab(&id).is_some_and(|tab| tab.text == value) {
            app.edit(
                id,
                format!("{}![Image]({asset}){}", &value[..start], &value[end..]),
            );
        } else if let Some(tab) = app.tab(&id) {
            app.edit(id, format!("{}\n\n![Image]({asset})\n", tab.text));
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
        _ => return None,
    })
}

fn highlight_pieces(text: &str, spans: &[StyledSpan]) -> Vec<(String, String)> {
    let text: Vec<_> = text.encode_utf16().collect();
    let mut boundaries = BTreeMap::<usize, Vec<(usize, bool)>>::new();
    boundaries.entry(0).or_default();
    boundaries.entry(text.len()).or_default();
    for (index, span) in spans.iter().enumerate() {
        let (start, end) = (span.start as usize, span.end as usize);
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
    // Both layers share font size and monospace metrics so the caret stays aligned.
    let mut style = String::new();
    if let Some(color) = color {
        style.push_str(&format!("color:{color};"));
    }
    if let Some(background) = background {
        style.push_str(&format!("background:{background};"));
    }
    if bold {
        style.push_str("font-weight:bold;");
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

use std::collections::BTreeMap;

use js_sys::{Date, JSON};
use leptos::prelude::*;
use notepad_windows_api::NoteSummary;
use serde_json::json;
use wasm_bindgen::JsValue;

use crate::bridge::invoke;
use crate::state::{App, CALENDAR_TAB};
use crate::todo::{creation_order, creation_time, todo_checkbox, use_todos};

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

pub(crate) fn day_key(date: &Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.get_full_year(),
        date.get_month() + 1,
        date.get_date()
    )
}

fn at_time(milliseconds: f64) -> Date {
    Date::new(&JsValue::from_f64(milliseconds))
}

fn day_format() -> JsValue {
    JSON::parse(r#"{"weekday":"long","month":"long","day":"numeric","year":"numeric"}"#)
        .expect("valid date format")
}

fn local_date(year: u32, month: i32, day: i32) -> Date {
    let date = Date::new_with_year_month_day_hr(2000, 0, 1, 12);
    date.set_full_year_with_month_date(year, month, day);
    date
}

#[derive(Default, PartialEq)]
struct CalendarDays {
    daily: BTreeMap<String, NoteSummary>,
    activity: BTreeMap<String, Vec<(NoteSummary, &'static str)>>,
}

impl CalendarDays {
    fn from_notes(notes: &[NoteSummary]) -> Self {
        let mut days = Self::default();
        for note in notes {
            if !note.daily.is_empty()
                && days
                    .daily
                    .get(&note.daily)
                    .is_none_or(|other| creation_order(note, other).is_lt())
            {
                days.daily.insert(note.daily.clone(), note.clone());
            }

            let created = creation_time(note);
            let modified = day_key(&at_time(note.modified_unix as f64 * 1000.0));
            if created.is_finite() {
                let key = day_key(&at_time(created));
                let distinct = key != modified;
                days.activity
                    .entry(key)
                    .or_default()
                    .push((note.clone(), "Created"));
                if !distinct {
                    continue;
                }
            }
            days.activity
                .entry(modified)
                .or_default()
                .push((note.clone(), "Modified"));
        }
        days
    }
}

#[component]
pub(crate) fn Calendar(app: App) -> impl IntoView {
    let selected = app.calendar_date;
    let (todos, todo_disabled) = use_todos(app);
    let calendar_days = Memo::new(move |_| {
        app.listing
            .with(|listing| CalendarDays::from_notes(&listing.notes))
    });
    let displayed_month = Memo::new(move |_| {
        let date = at_time(selected.get());
        (date.get_full_year(), date.get_month() as i32)
    });
    let shift_month = move |offset: i32| {
        let date = at_time(selected.get_untracked());
        selected
            .set(local_date(date.get_full_year(), date.get_month() as i32 + offset, 1).get_time());
    };

    view! {
        <section class="note-panel shortcut-panel" id="note-panel" role="tabpanel"
            aria-labelledby=format!("tab-{CALENDAR_TAB}")>
            <div class="calendar">
                <header class="feature-actions">
                    <button type="button" aria-label="Previous Month" on:click=move |_| shift_month(-1)>"‹"</button>
                    <h2>{move || {
                        let (year, month) = displayed_month.get();
                        let options = JSON::parse(r#"{"month":"long","year":"numeric"}"#).expect("valid date format");
                        String::from(local_date(year, month, 1).to_locale_date_string("en-US-u-ca-gregory", &options))
                    }}</h2>
                    <button type="button" aria-label="Next Month" on:click=move |_| shift_month(1)>"›"</button>
                    <button type="button" class="calendar-today" on:click=move |_| selected.set(Date::now())>"Today"</button>
                </header>
                {move || {
                    let (year, month) = displayed_month.get();
                    let leading = (local_date(year, month, 1).get_day() + 6) % 7;
                    let length = local_date(year, month + 1, 0).get_date();
                    let today = day_key(&Date::new_0());
                    let notes = calendar_days.read();
                    let entries = todos.get();
                    let day_options = day_format();

                    view! {
                        <div class="calendar-grid" aria-label="Days of the month">
                            {WEEKDAYS.into_iter().map(|day| view! {
                                <abbr title=day>{&day[..3]}</abbr>
                            }).collect_view()}
                            {(0..leading).map(|_| view! { <span aria-hidden="true"></span> }).collect_view()}
                            {(1..=length).map(|day| {
                                let date = local_date(year, month, day as i32);
                                let timestamp = date.get_time();
                                let key = day_key(&date);
                                let is_today = key == today;
                                let daily = notes.daily.contains_key(&key);
                                let activity = notes.activity.contains_key(&key);
                                let due = entries.iter().any(|entry| entry.item.due == key && !entry.item.done);
                                let label = [
                                    String::from(date.to_locale_date_string("en-US-u-ca-gregory", &day_options)),
                                    if is_today { "Today".into() } else { String::new() },
                                    if daily { "Has a daily note".into() } else { String::new() },
                                    if activity { "Has note activity".into() } else { String::new() },
                                    if due { "Has open todos due".into() } else { String::new() },
                                ].into_iter().filter(|label| !label.is_empty()).collect::<Vec<_>>().join(", ");
                                view! {
                                    <button type="button" class:today=is_today aria-label=label
                                        aria-pressed=move || (key == day_key(&at_time(selected.get()))).to_string()
                                        on:click=move |_| selected.set(timestamp)>
                                        {day}
                                        <span class="calendar-dots" aria-hidden="true">
                                            {daily.then(|| view! { <i class="daily-dot"></i> })}
                                            {activity.then(|| view! { <i class="activity-dot"></i> })}
                                            {due.then(|| view! { <i class="due-dot"></i> })}
                                        </span>
                                    </button>
                                }
                            }).collect_view()}
                        </div>
                    }
                }}
                {move || {
                    let date = at_time(selected.get());
                    let selected_date = day_key(&date);
                    let notes = calendar_days.read();
                    let heading = String::from(date.to_locale_date_string("en-US-u-ca-gregory", &day_format()));
                    let daily_action = if notes.daily.contains_key(&selected_date) { "Open Daily Note" } else { "Create Daily Note" };
                    let activity = notes.activity.get(&selected_date).cloned().unwrap_or_default();
                    let due = todos.get().into_iter().filter(|entry| entry.item.due == selected_date).collect::<Vec<_>>();
                    view! {
                        <div class="calendar-details">
                            <h2>{heading}</h2>
                            <button type="button" disabled=move || app.busy.get()
                                on:click=move |_| {
                                    let date = selected_date.clone();
                                    app.run(move || async move {
                                        let note: NoteSummary = invoke("daily_note", json!({ "date": date })).await?;
                                        app.open_note(note.id).await
                                    });
                                }>{daily_action}</button>
                            {(!due.is_empty()).then(|| view! {
                                <h3>"Todos Due"</h3>
                                <ul class="todo-list">
                                    {due.into_iter().map(|entry| {
                                        let done = entry.item.done;
                                        let text = entry.item.text.clone();
                                        view! {
                                            <li class="todo-row" class:completed=done>
                                                <label class="feature-actions">
                                                    {todo_checkbox(app, todo_disabled, entry)}
                                                    <span>{text}</span>
                                                </label>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            })}
                            {(!activity.is_empty()).then(|| view! {
                                <h3>"Notes"</h3>
                                <ul class="calendar-notes">
                                    {activity.into_iter().map(|(note, label)| {
                                        let title = if note.title.is_empty() { "Untitled Note".into() } else { note.title };
                                        view! {
                                            <li>
                                                <button type="button" class="note-link" disabled=move || app.busy.get()
                                                    on:click=move |_| app.open(note.id.clone())>
                                                    <small>{label}</small> {title}
                                                </button>
                                            </li>
                                        }
                                    }).collect_view()}
                                </ul>
                            })}
                        </div>
                    }
                }}
            </div>
        </section>
    }
}

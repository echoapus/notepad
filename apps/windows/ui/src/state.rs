use std::collections::BTreeSet;
use std::future::Future;

use js_sys::{Date, Promise};
use leptos::prelude::*;
use notepad_windows_api::{
    DeletionPolicy, EditorPalette, Error, ErrorKind, NoteDocument, NoteSummary, NoteTextMerge,
    PreviewStyle, ThemeInfo, TrashEntry, TreeOrder, VaultListing,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wasm_bindgen::{prelude::Closure, JsCast, JsValue};
use wasm_bindgen_futures::{future_to_promise, spawn_local, JsFuture};

use crate::bridge::{
    decode, delay, export_html_to_downloads, focus_editor, focus_search, invoke, io_error,
    listen_close, listen_new_board, listen_shortcuts, listen_sync, listen_vault, load, store,
};
use crate::editor_text::EditorText;
use crate::prompt::Prompt;
use crate::sync::Sync;

const SESSION_KEY: &str = "notepad.tabs";
const THEME_KEY: &str = "notepad.theme";
const SORT_KEY: &str = "notepad.sort";
const EDITOR_PREFS_KEY: &str = "notepad.editor";
const FONT_SIZE_KEY: &str = "notepad.font-size";
const PREVIEW_STYLE_KEY: &str = "notepad.preview-style";
const SIDEBAR_KEY: &str = "notepad.sidebar-collapsed";

pub(crate) const MIN_FONT_SIZE: u32 = 10;
pub(crate) const MAX_FONT_SIZE: u32 = 32;
pub(crate) const MAX_PREVIEW_FONT_SIZE: u32 = 34;
const DEFAULT_FONT_SIZE: u32 = 16;

pub(crate) const CALENDAR_TAB: &str = "shortcut:calendar";

fn shortcut_title(id: &str) -> Option<&'static str> {
    match id {
        CALENDAR_TAB => Some("Calendar"),
        _ => None,
    }
}

fn blur_title(note_id: Option<&str>) {
    if let Some(title) = document()
        .active_element()
        .and_then(|element| element.dyn_into::<web_sys::HtmlInputElement>().ok())
        .filter(|input| {
            input
                .get_attribute("data-note-id")
                .is_some_and(|id| note_id.is_none_or(|note_id| id == note_id))
        })
    {
        let _ = title.blur();
    }
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    Edit,
    Preview,
    Board,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(untagged)]
enum SavedMode {
    Current(Mode),
    LegacyPreview(bool),
}

impl SavedMode {
    fn resolve(self, is_kanban: bool) -> Mode {
        match self {
            Self::Current(Mode::Board) if !is_kanban => Mode::Edit,
            Self::Current(mode) => mode,
            Self::LegacyPreview(_) if is_kanban => Mode::Board,
            Self::LegacyPreview(true) => Mode::Preview,
            Self::LegacyPreview(false) => Mode::Edit,
        }
    }
}

#[derive(Clone)]
pub(crate) enum DiskChange {
    Modified(String),
    Deleted,
}

enum SaveResult {
    Saved,
    Deferred,
    Failed,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct TitleDraft {
    pub original: String,
    pub value: String,
}

#[derive(Clone)]
pub(crate) struct Tab {
    pub summary: NoteSummary,
    pub text: String,
    pub base: String,
    pub disk: Option<DiskChange>,
    pub saved: Option<f64>,
    pub mode: Mode,
    pub saving: bool,
    pending_save: Option<String>,
    pub edit: u64,
    pub show_properties: bool,
    pub title_draft: Option<TitleDraft>,
}

impl Tab {
    fn new(document: NoteDocument, mode: Mode) -> Self {
        Self {
            summary: document.summary,
            text: document.text.clone(),
            base: document.text,
            disk: None,
            saved: None,
            mode,
            saving: false,
            pending_save: None,
            edit: 0,
            show_properties: false,
            title_draft: None,
        }
    }

    pub fn dirty(&self) -> bool {
        self.text != self.base
    }

    fn replace_from_disk(&mut self, document: NoteDocument) {
        self.summary = document.summary;
        self.base = document.text.clone();
        self.text = document.text;
        self.disk = None;
        self.title_draft = None;
        self.saved = None;
    }

    fn reconcile(&mut self, document: NoteDocument) {
        self.summary = document.summary;
        if document.text == self.base {
            self.disk = None;
        } else if !self.dirty() || document.text == self.text {
            self.base = document.text.clone();
            self.text = document.text;
            self.disk = None;
            self.saved = None;
        } else {
            self.disk = Some(DiskChange::Modified(document.text));
        }
        if self.mode == Mode::Board && !self.summary.is_kanban {
            self.mode = Mode::Edit;
        }
    }

    fn merge_remote(&mut self, document: NoteDocument, merged: String) {
        self.summary = document.summary;
        self.base = document.text;
        self.text = merged;
        self.disk = None;
    }

    fn shortcut(id: &str, title: &str) -> Self {
        let document = NoteDocument {
            summary: NoteSummary {
                id: id.into(),
                title: title.into(),
                ..NoteSummary::default()
            },
            text: String::new(),
        };
        Self::new(document, Mode::Edit)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct RecoveryDraft {
    id: String,
    title: String,
    notebook: String,
    base: String,
    text: String,
    pending: Option<String>,
}

impl RecoveryDraft {
    fn from_tab(tab: &Tab) -> Option<Self> {
        (tab.dirty() || tab.pending_save.is_some()).then(|| Self {
            id: tab.summary.id.clone(),
            title: tab.summary.title.clone(),
            notebook: tab.summary.notebook.clone(),
            base: tab.base.clone(),
            text: tab.text.clone(),
            pending: tab.pending_save.clone(),
        })
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Session {
    tabs: Vec<(String, SavedMode)>,
    active: Option<String>,
}

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct ThemePrefs {
    pub family: String,
    pub appearance: Appearance,
}

impl Default for ThemePrefs {
    fn default() -> Self {
        Self {
            family: "default".into(),
            appearance: Appearance::System,
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
pub(crate) enum ImageFileNames {
    Random,
    DateAndTime,
    NoteTitle,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct EditorPrefs {
    pub auto_pair: bool,
    pub kanban_auto_done: bool,
    pub continue_lists: bool,
    pub typewriter_mode: bool,
    pub paste_urls_as_links: bool,
    pub paste_web_content_as_markdown: bool,
    pub resize_large_images: u32,
    pub image_file_names: ImageFileNames,
    pub font_family: String,
    pub line_spacing: f64,
    pub limit_line_width: bool,
    pub max_line_width: u32,
    pub tab_width: u32,
    pub autosave_delay: f64,
    pub smart_quotes: bool,
    pub smart_dashes: bool,
    pub spell_check: bool,
    pub open_mode: Mode,
}

impl Default for EditorPrefs {
    fn default() -> Self {
        Self {
            auto_pair: true,
            kanban_auto_done: true,
            continue_lists: true,
            typewriter_mode: false,
            paste_urls_as_links: true,
            paste_web_content_as_markdown: true,
            resize_large_images: 2400,
            image_file_names: ImageFileNames::Random,
            font_family: String::new(),
            line_spacing: 1.6,
            limit_line_width: true,
            max_line_width: 80,
            tab_width: 4,
            autosave_delay: 1.0,
            smart_quotes: false,
            smart_dashes: false,
            spell_check: false,
            open_mode: Mode::Edit,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct App {
    pub vault_location: RwSignal<Option<String>>,
    pub listing: RwSignal<VaultListing>,
    pub listing_revision: RwSignal<u64>,
    pub trash: RwSignal<Vec<TrashEntry>>,
    pub show_trash: RwSignal<bool>,
    pub quick_open: RwSignal<bool>,
    pub prompt: RwSignal<Option<Prompt>>,
    pub font_size: RwSignal<u32>,
    pub preview_style: RwSignal<PreviewStyle>,
    pub editor_prefs: RwSignal<EditorPrefs>,
    pub sidebar_collapsed: RwSignal<bool>,
    pub selected_notebook_id: RwSignal<Option<String>>,
    closed_tabs: RwSignal<Vec<String>>,
    pub new_board_notebook: RwSignal<Option<String>>,
    pub calendar_date: RwSignal<f64>,
    pub tabs: RwSignal<Vec<Tab>>,
    pub active: RwSignal<Option<String>>,
    pub order: RwSignal<TreeOrder>,
    pub themes: RwSignal<Vec<ThemeInfo>>,
    pub prefs: RwSignal<ThemePrefs>,
    pub system_dark: RwSignal<bool>,
    pub theme_id: RwSignal<String>,
    pub palette: RwSignal<Option<EditorPalette>>,
    pub error: RwSignal<Option<String>>,
    pub warning: RwSignal<Option<String>>,
    pub exported_path: RwSignal<Option<String>>,
    pub busy: Signal<bool>,
    pub sync: Sync,
    pub working: RwSignal<bool>,
    pub sync_working: RwSignal<bool>,
    pub vault_working: RwSignal<bool>,
    pub ready: RwSignal<bool>,
    pub refreshing: RwSignal<bool>,
    closing: RwSignal<bool>,
    refresh_pending: RwSignal<bool>,
    serial: RwSignal<u64>,
    composing: RwSignal<BTreeSet<String>>,
    draft_queue: RwSignal<BTreeSet<String>>,
    draft_writing: RwSignal<bool>,
}

impl App {
    pub fn editor_locked(self) -> bool {
        self.closing.get()
            || self.working.get()
            || self.vault_working.get()
            || (self.busy.get() && !self.sync.running())
    }

    pub fn new() -> Self {
        let sync = Sync::new();
        let working = RwSignal::new(false);
        let sync_working = RwSignal::new(false);
        let vault_working = RwSignal::new(false);
        let closing = RwSignal::new(false);
        let mut preview_style: PreviewStyle = load(PREVIEW_STYLE_KEY).unwrap_or_default();
        preview_style.font_size = preview_style
            .font_size
            .clamp(MIN_FONT_SIZE, MAX_PREVIEW_FONT_SIZE);
        let mut editor_prefs: EditorPrefs = load(EDITOR_PREFS_KEY).unwrap_or_default();
        editor_prefs.line_spacing = editor_prefs.line_spacing.clamp(1.0, 1.6);
        editor_prefs.max_line_width = editor_prefs.max_line_width.clamp(60, 140);
        editor_prefs.tab_width = editor_prefs.tab_width.clamp(1, 8);
        editor_prefs.autosave_delay = editor_prefs.autosave_delay.clamp(0.5, 10.0);
        if editor_prefs.open_mode == Mode::Board {
            editor_prefs.open_mode = Mode::Edit;
        }
        Self {
            vault_location: RwSignal::new(None),
            listing: RwSignal::new(VaultListing::default()),
            listing_revision: RwSignal::new(0),
            trash: RwSignal::new(Vec::new()),
            show_trash: RwSignal::new(false),
            quick_open: RwSignal::new(false),
            prompt: RwSignal::new(None),
            font_size: RwSignal::new(
                load(FONT_SIZE_KEY)
                    .unwrap_or(DEFAULT_FONT_SIZE)
                    .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
            ),
            preview_style: RwSignal::new(preview_style),
            editor_prefs: RwSignal::new(editor_prefs),
            sidebar_collapsed: RwSignal::new(load(SIDEBAR_KEY).unwrap_or(false)),
            selected_notebook_id: RwSignal::new(None),
            closed_tabs: RwSignal::new(Vec::new()),
            new_board_notebook: RwSignal::new(None),
            calendar_date: RwSignal::new(Date::now()),
            tabs: RwSignal::new(Vec::new()),
            active: RwSignal::new(None),
            order: RwSignal::new(load(SORT_KEY).unwrap_or(TreeOrder::Title)),
            themes: RwSignal::new(Vec::new()),
            prefs: RwSignal::new(load(THEME_KEY).unwrap_or_default()),
            system_dark: RwSignal::new(false),
            theme_id: RwSignal::new(String::new()),
            palette: RwSignal::new(None),
            error: RwSignal::new(None),
            warning: RwSignal::new(None),
            exported_path: RwSignal::new(None),
            busy: Signal::derive(move || {
                closing.get()
                    || working.get()
                    || sync_working.get()
                    || vault_working.get()
                    || sync.auto_active.get()
            }),
            sync,
            working,
            sync_working,
            vault_working,
            ready: RwSignal::new(false),
            refreshing: RwSignal::new(false),
            closing,
            refresh_pending: RwSignal::new(false),
            serial: RwSignal::new(0),
            composing: RwSignal::new(BTreeSet::new()),
            draft_queue: RwSignal::new(BTreeSet::new()),
            draft_writing: RwSignal::new(false),
        }
    }

    pub fn start_composition(self, id: String) {
        self.composing.update(|notes| {
            notes.insert(id);
        });
    }

    pub fn end_composition(self, id: &str) {
        self.composing.update(|notes| {
            notes.remove(id);
        });
        self.refresh();
    }

    fn commit_composition(self) {
        if self.composing.with_untracked(BTreeSet::is_empty) {
            return;
        }
        if let Some(editor) = window()
            .document()
            .and_then(|document| {
                document
                    .query_selector("textarea[aria-label=\"Markdown editor\"]")
                    .ok()
                    .flatten()
            })
            .and_then(|element| element.dyn_into::<web_sys::HtmlTextAreaElement>().ok())
        {
            let _ = editor.blur();
            if let Some(id) = self.active.get_untracked() {
                // blur() can synchronously finish the composition.
                if self.composing.with_untracked(|notes| notes.contains(&id)) {
                    let show_properties = editor.has_attribute("data-note-properties");
                    self.edit_visible(id.clone(), &editor.value(), show_properties);
                    self.end_composition(&id);
                }
            }
        } else {
            self.composing.update(BTreeSet::clear);
            self.refresh();
        }
    }

    pub fn start(self) {
        let toggle_preview = Closure::<dyn FnMut() -> bool>::new(move || {
            if !self.busy.get_untracked() && !self.show_trash.get_untracked() {
                if let Some(id) = self.active.get_untracked() {
                    return self.toggle_preview(&id);
                }
            }
            false
        });
        let sync_now = Closure::<dyn FnMut()>::new(move || self.sync.request(self));
        let open_note = Closure::<dyn FnMut(String)>::new(move |id| {
            self.run(move || async move {
                match self.open_note(id).await {
                    Err(error) if error.kind == ErrorKind::NotFound => Ok(()),
                    result => result,
                }
            });
        });
        let quick_open = Closure::<dyn FnMut() -> bool>::new(move || {
            if !self.ready.get_untracked()
                || self.busy.get_untracked()
                || self.vault_location.with_untracked(Option::is_none)
                || self.show_trash.get_untracked()
                || self.quick_open.get_untracked()
            {
                return false;
            }
            self.quick_open.set(true);
            true
        });
        let run_command =
            Closure::<dyn FnMut(String)>::new(move |name: String| self.run_command(&name));
        let open_external = Closure::<dyn FnMut(String)>::new(move |url| {
            spawn_local(async move {
                if let Err(error) = invoke::<()>("open_external_link", json!({ "url": url })).await
                {
                    self.report(error);
                }
            });
        });
        listen_shortcuts(
            toggle_preview.as_ref().unchecked_ref(),
            sync_now.as_ref().unchecked_ref(),
            open_note.as_ref().unchecked_ref(),
            quick_open.as_ref().unchecked_ref(),
            run_command.as_ref().unchecked_ref(),
            open_external.as_ref().unchecked_ref(),
        );
        toggle_preview.forget();
        sync_now.forget();
        open_note.forget();
        quick_open.forget();
        run_command.forget();
        open_external.forget();

        if let Ok(Some(media)) = window().match_media("(prefers-color-scheme: dark)") {
            self.system_dark.set(media.matches());
            let listener_media = media.clone();
            let callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                self.system_dark.set(listener_media.matches());
            });
            if media
                .add_event_listener_with_callback("change", callback.as_ref().unchecked_ref())
                .is_ok()
            {
                callback.forget();
            }
        }
        Effect::new(move |_| {
            let prefs = self.prefs.get();
            let dark = match prefs.appearance {
                Appearance::System => self.system_dark.get(),
                Appearance::Light => false,
                Appearance::Dark => true,
            };
            spawn_local(async move {
                if let Err(error) = self.load_theme(prefs, dark).await {
                    self.report(error);
                }
            });
        });
        spawn_local(async move {
            let create_board = Closure::<dyn FnMut()>::new(move || {
                crate::kanban::new_board(self, self.selected_notebook());
            });
            if JsFuture::from(listen_new_board(create_board.as_ref().unchecked_ref()))
                .await
                .is_ok()
            {
                create_board.forget();
            } else {
                self.warning.set(Some(
                    "Could not register the New Kanban Board menu action.".into(),
                ));
            }
            let changed = Closure::<dyn FnMut(JsValue)>::new(move |_| self.refresh());
            let closing =
                Closure::<dyn FnMut(js_sys::Function) -> Promise>::new(move |on_flushed| {
                    future_to_promise(async move {
                        Ok(JsValue::from_bool(self.prepare_exit(on_flushed).await))
                    })
                });
            if JsFuture::from(listen_vault(changed.as_ref().unchecked_ref()))
                .await
                .is_ok()
            {
                changed.forget();
            } else {
                self.warning
                    .set(Some("Could not receive vault change events.".into()));
            }
            if JsFuture::from(listen_close(closing.as_ref().unchecked_ref()))
                .await
                .is_ok()
            {
                closing.forget();
            } else {
                self.warning.set(Some(
                    "Could not register save-on-close. Wait for Saved before exiting.".into(),
                ));
            }
            let sync_event = Closure::<dyn FnMut(JsValue)>::new(move |value| {
                if let Some(event) = decode(&value) {
                    self.sync.receive(self, event);
                }
            });
            if JsFuture::from(listen_sync(sync_event.as_ref().unchecked_ref()))
                .await
                .is_ok()
            {
                sync_event.forget();
                self.sync.can_listen.set(true);
            } else {
                self.warning
                    .set(Some("Could not receive automatic sync events.".into()));
            }
            match invoke::<Option<String>>("vault_location", json!({})).await {
                Ok(location) => self.vault_location.set(location),
                Err(error) => self.report(error),
            }
            match invoke::<Option<String>>("vault_warning", json!({})).await {
                Ok(Some(message)) => self.warning.set(Some(message)),
                Ok(None) => {}
                Err(error) => self.warning.set(Some(error.message)),
            }
            match invoke("list_themes", json!({})).await {
                Ok(themes) => self.themes.set(themes),
                Err(error) => self.report(error),
            }
            if self.vault_location.with_untracked(Option::is_some) {
                self.recover_drafts().await;
                self.restore_session().await;
                self.refresh_pending.set(false);
                if let Err(error) = self.reload().await {
                    self.report(error);
                }
            }
            self.ready.set(true);
            self.sync.request(self);
            if self.refresh_pending.get_untracked() {
                self.refresh();
            }
        });
    }

    async fn load_theme(self, prefs: ThemePrefs, dark: bool) -> Result<(), Error> {
        let theme_id: String = invoke(
            "resolve_theme",
            json!({ "family": prefs.family, "dark": dark }),
        )
        .await?;
        let palette = invoke("editor_colors", json!({ "theme_id": theme_id })).await?;
        let current = self.prefs.get_untracked();
        let current_dark = match current.appearance {
            Appearance::System => self.system_dark.get_untracked(),
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        if current.family == prefs.family && current_dark == dark {
            self.palette.set(Some(palette));
            self.theme_id.set(theme_id);
        }
        Ok(())
    }

    pub fn set_theme(self, update: impl FnOnce(&mut ThemePrefs)) {
        self.prefs.update(update);
        if let Err(error) = store(THEME_KEY, &self.prefs.get_untracked()) {
            self.report(error);
        }
    }

    pub fn set_order(self, order: TreeOrder) {
        self.order.set(order);
        if let Err(error) = store(SORT_KEY, &order) {
            self.report(error);
        }
        self.refresh();
    }

    pub fn set_font_size(self, size: u32) {
        let size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.font_size.set(size);
        if let Err(error) = store(FONT_SIZE_KEY, &size) {
            self.report(error);
        }
    }

    pub fn set_editor_prefs(self, update: impl FnOnce(&mut EditorPrefs)) {
        self.editor_prefs.update(update);
        if let Err(error) = store(EDITOR_PREFS_KEY, &self.editor_prefs.get_untracked()) {
            self.report(error);
        }
    }

    pub fn set_preview_style(self, update: impl FnOnce(&mut PreviewStyle)) {
        self.preview_style.update(|style| {
            update(style);
            style.font_size = style.font_size.clamp(MIN_FONT_SIZE, MAX_PREVIEW_FONT_SIZE);
        });
        if let Err(error) = store(PREVIEW_STYLE_KEY, &self.preview_style.get_untracked()) {
            self.report(error);
        }
    }

    pub fn reset_settings(self) {
        if !self.ready.get_untracked() || self.busy.get_untracked() {
            return;
        }
        self.commit_composition();
        self.working.set(true);
        spawn_local(async move {
            while self.refreshing.get_untracked() {
                delay(25).await;
            }
            let result = async {
                if !self.save_all_tabs().await {
                    return Err(io_error("Reset canceled. Some changes aren’t saved yet."));
                }
                if self.vault_location.with_untracked(Option::is_some) {
                    self.sync.stop_scheduler().await?;
                }
                self.sync.sign_out().await?;
                let storage = window()
                    .local_storage()
                    .ok()
                    .flatten()
                    .ok_or_else(|| io_error("Local preferences are unavailable."))?;
                storage
                    .clear()
                    .map_err(|_| io_error("Could not reset preferences."))?;
                invoke::<()>("reset_settings_and_quit", json!({})).await
            }
            .await;
            if let Err(error) = result {
                self.report(error);
                self.working.set(false);
                if self.vault_location.with_untracked(Option::is_some) {
                    self.sync.start_scheduler().await;
                }
            }
        });
    }

    pub fn toggle_sidebar(self) {
        let collapsed = !self.sidebar_collapsed.get_untracked();
        self.sidebar_collapsed.set(collapsed);
        if let Err(error) = store(SIDEBAR_KEY, &collapsed) {
            self.report(error);
        }
    }

    fn run_command(self, name: &str) {
        let size = self.font_size.get_untracked();
        match name {
            "font-larger" => self.set_font_size(size + 1),
            "font-smaller" => self.set_font_size(size - 1),
            "font-reset" => self.set_font_size(DEFAULT_FONT_SIZE),
            "toggle-sidebar" => self.toggle_sidebar(),
            _ if !self.ready.get_untracked() => {}
            "focus-search" => {
                if self.sidebar_collapsed.get_untracked() {
                    self.toggle_sidebar();
                }
                focus_search();
            }
            "new-note" => crate::sidebar::new_note(self, self.selected_notebook()),
            "new-board" => crate::kanban::new_board(self, self.selected_notebook()),
            "next-tab" => self.cycle_tab(true),
            "previous-tab" => self.cycle_tab(false),
            "close-tab" if !self.show_trash.get_untracked() => {
                if let Some(id) = self.active.get_untracked() {
                    self.close(id);
                }
            }
            "reopen-tab" => self.reopen_tab(),
            _ => {}
        }
    }

    fn cycle_tab(self, forward: bool) {
        let next = self.tabs.with_untracked(|tabs| {
            let active = self.active.get_untracked();
            let index = tabs
                .iter()
                .position(|tab| Some(&tab.summary.id) == active.as_ref())?;
            let step = if forward { 1 } else { tabs.len() - 1 };
            Some(tabs[(index + step) % tabs.len()].summary.id.clone())
        });
        if let Some(id) = next {
            self.select(id);
            focus_editor();
        }
    }

    fn reopen_tab(self) {
        if self.busy.get_untracked() {
            return;
        }
        while let Some(id) = self.closed_tabs.try_update(Vec::pop).flatten() {
            if self.tab(&id).is_some() {
                continue;
            }
            if id == CALENDAR_TAB {
                self.open_shortcut(CALENDAR_TAB);
                return;
            }
            // 關閉後被刪除的筆記略過，改開更早關閉的分頁
            let exists = self
                .listing
                .with_untracked(|listing| listing.notes.iter().any(|note| note.id == id));
            if exists {
                self.run(move || async move {
                    self.open_note(id).await?;
                    focus_editor();
                    Ok(())
                });
                return;
            }
        }
    }

    pub fn report(self, error: Error) {
        self.error.set(Some(error.message));
    }

    pub fn tab(self, id: &str) -> Option<Tab> {
        self.tabs
            .with_untracked(|tabs| tabs.iter().find(|tab| tab.summary.id == id).cloned())
    }

    pub fn update_tab(self, id: &str, update: impl FnOnce(&mut Tab)) {
        let before = self.tabs.with_untracked(|tabs| {
            tabs.iter()
                .find(|tab| tab.summary.id == id)
                .and_then(RecoveryDraft::from_tab)
        });
        self.tabs.update(|tabs| {
            if let Some(tab) = tabs.iter_mut().find(|tab| tab.summary.id == id) {
                update(tab);
            }
        });
        let after = self.tabs.with_untracked(|tabs| {
            tabs.iter()
                .find(|tab| tab.summary.id == id)
                .and_then(RecoveryDraft::from_tab)
        });
        if before != after {
            self.queue_draft(id.to_owned());
        }
    }

    fn queue_draft(self, id: String) {
        if self.draft_queue.with_untracked(|queue| queue.contains(&id)) {
            return;
        }
        self.draft_queue.update(|queue| {
            queue.insert(id.clone());
        });
        let location = self.vault_location.get_untracked();
        spawn_local(async move {
            delay(250).await;
            while self.draft_writing.get_untracked() {
                delay(25).await;
            }
            if self.vault_location.get_untracked() == location
                && self.draft_queue.try_update(|queue| queue.remove(&id)) == Some(true)
            {
                if let Err(error) = self.persist_draft(&id).await {
                    self.report(error);
                }
            }
        });
    }

    async fn persist_draft(self, id: &str) -> Result<(), Error> {
        let Some(location) = self.vault_location.get_untracked() else {
            return Ok(());
        };
        while self.draft_writing.get_untracked() {
            delay(25).await;
        }
        if self.vault_location.get_untracked().as_ref() != Some(&location) {
            return Ok(());
        }
        let draft = self.tab(id).as_ref().and_then(RecoveryDraft::from_tab);
        let encoded = draft
            .map(|draft| serde_json::to_string(&draft))
            .transpose()
            .map_err(|error| io_error(error.to_string()))?;
        self.draft_writing.set(true);
        let result = invoke(
            "write_draft",
            json!({ "location": location, "id": id, "draft": encoded }),
        )
        .await;
        self.draft_writing.set(false);
        result
    }

    async fn recover_drafts(self) {
        let drafts: Vec<String> = match invoke("read_drafts", json!({})).await {
            Ok(drafts) => drafts,
            Err(error) => {
                self.report(error);
                return;
            }
        };
        for encoded in drafts {
            let draft = match serde_json::from_str::<RecoveryDraft>(&encoded) {
                Ok(draft) => draft,
                Err(error) => {
                    self.report(io_error(format!("Could not read recovery draft. {error}")));
                    continue;
                }
            };
            if let Err(error) = self.recover_draft(&draft).await {
                self.report(error);
                // Keep a failed recovery available in the editor and on disk.
                let (document, disk) =
                    match invoke::<NoteDocument>("read_note", json!({ "id": draft.id })).await {
                        Ok(document) => {
                            let disk = (document.text != draft.base
                                && document.text != draft.text
                                && draft.pending.as_ref() != Some(&document.text))
                            .then(|| DiskChange::Modified(document.text.clone()));
                            (document, disk)
                        }
                        Err(error) => {
                            let document = NoteDocument {
                                summary: NoteSummary {
                                    id: draft.id.clone(),
                                    title: draft.title.clone(),
                                    notebook: draft.notebook.clone(),
                                    ..NoteSummary::default()
                                },
                                text: draft.base.clone(),
                            };
                            (
                                document,
                                (error.kind == ErrorKind::NotFound).then_some(DiskChange::Deleted),
                            )
                        }
                    };
                let mut tab = Tab::new(document, Mode::Edit);
                if tab.base != draft.text {
                    if draft.pending.as_ref() != Some(&tab.base) {
                        tab.base = draft.base;
                    }
                    tab.text = draft.text;
                    tab.disk = disk;
                }
                self.tabs.update(|tabs| tabs.push(tab));
            }
        }
    }

    async fn recover_draft(self, draft: &RecoveryDraft) -> Result<(), Error> {
        let remote = match invoke::<NoteDocument>("read_note", json!({ "id": draft.id })).await {
            Ok(document) => Some(document.text),
            Err(error) if error.kind == ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        let mut copy = remote.is_none();
        if let Some(remote) = remote {
            if remote != draft.text {
                let base = if draft.pending.as_ref() == Some(&remote) {
                    &remote
                } else {
                    &draft.base
                };
                let merged: NoteTextMerge = invoke(
                    "merge_note_text",
                    json!({
                        "base": base, "local": draft.text, "remote": remote
                    }),
                )
                .await?;
                copy = merged.conflicted;
                if !copy {
                    invoke::<NoteDocument>(
                        "save_note_if_unchanged",
                        json!({
                            "id": draft.id, "text": merged.text, "expected": remote
                        }),
                    )
                    .await?;
                }
            }
        }
        if copy {
            let title = format!("{} (Unsaved Edits)", draft.title);
            let created = invoke::<NoteSummary>(
                "create_note",
                json!({ "title": title, "notebook": draft.notebook }),
            )
            .await;
            let created = match created {
                Err(_) if !draft.notebook.is_empty() => {
                    invoke("create_note", json!({ "title": title, "notebook": "" })).await?
                }
                result => result?,
            };
            let original: NoteDocument = invoke("read_note", json!({ "id": created.id })).await?;
            invoke::<NoteDocument>(
                "save_note_if_unchanged",
                json!({
                    "id": created.id, "text": draft.text, "expected": original.text
                }),
            )
            .await?;
            invoke::<NoteSummary>("rename_note", json!({ "id": created.id, "title": title }))
                .await?;
        }
        invoke(
            "write_draft",
            json!({
                "location": self.vault_location.get_untracked(), "id": draft.id, "draft": null
            }),
        )
        .await
    }

    pub fn select(self, id: String) {
        self.commit_composition();
        if self
            .active
            .with_untracked(|active| active.as_ref() != Some(&id))
        {
            blur_title(None);
        }
        self.show_trash.set(false);
        self.active.set(Some(id));
        self.persist();
    }

    pub fn open(self, id: String) {
        self.run(move || async move { self.open_note(id).await });
    }

    pub async fn open_note(self, id: String) -> Result<(), Error> {
        self.open_note_in(id, self.editor_prefs.get_untracked().open_mode)
            .await
    }

    pub async fn open_note_in(self, id: String, requested: Mode) -> Result<(), Error> {
        if self.tab(&id).is_none() {
            let document: NoteDocument = invoke("read_note", json!({ "id": id })).await?;
            let mode = if document.summary.is_kanban {
                Mode::Board
            } else if requested == Mode::Preview {
                Mode::Preview
            } else {
                Mode::Edit
            };
            self.tabs.update(|tabs| tabs.push(Tab::new(document, mode)));
        }
        self.select(id);
        Ok(())
    }

    pub fn selected_notebook(self) -> String {
        self.selected_notebook_id
            .get_untracked()
            .unwrap_or_default()
    }

    pub fn open_shortcut(self, id: &'static str) {
        if !self.ready.get_untracked() || self.busy.get_untracked() {
            return;
        }
        if let Some(title) = shortcut_title(id) {
            if self.tab(id).is_none() {
                self.tabs.update(|tabs| tabs.push(Tab::shortcut(id, title)));
            }
            self.select(id.into());
        }
    }

    pub fn run<Fut>(self, operation: impl FnOnce() -> Fut + 'static)
    where
        Fut: Future<Output = Result<(), Error>> + 'static,
    {
        self.run_operation(self.working, operation);
    }

    pub fn run_sync<Fut>(self, operation: impl FnOnce() -> Fut + 'static)
    where
        Fut: Future<Output = Result<(), Error>> + 'static,
    {
        self.run_operation(self.sync_working, operation);
    }

    fn run_operation<Fut>(self, working: RwSignal<bool>, operation: impl FnOnce() -> Fut + 'static)
    where
        Fut: Future<Output = Result<(), Error>> + 'static,
    {
        if !self.ready.get_untracked()
            || self.busy.get_untracked()
            || self.vault_location.with_untracked(Option::is_none)
        {
            return;
        }
        working.set(true);
        self.error.set(None);
        spawn_local(async move {
            // Finish any reads of the old vault state before changing it.
            while self.refreshing.get_untracked() {
                delay(25).await;
            }
            if let Err(error) = operation().await {
                self.report(error);
            }
            self.refresh_pending.set(false);
            if let Err(error) = self.reload().await {
                self.report(error);
            }
            working.set(false);
            if self.refresh_pending.get_untracked() {
                self.refresh();
            }
        });
    }

    pub fn mutate<T: serde::de::DeserializeOwned + 'static>(
        self,
        command: &'static str,
        args: Value,
        affected: Vec<String>,
    ) {
        self.run(move || async move {
            if self.flush(affected).await {
                invoke::<T>(command, args).await?;
            }
            Ok(())
        });
    }

    pub fn edit_visible(self, id: String, visible: &str, show_properties: bool) {
        if let Some(tab) = self.tab(&id) {
            let mapping = EditorText::new(&tab.text, show_properties);
            if mapping.visible() != visible {
                self.edit(id, mapping.join(visible));
            }
        }
    }

    pub fn commit_title(self, id: String) {
        let Some(draft) = self.tab(&id).and_then(|tab| tab.title_draft) else {
            return;
        };
        if !self.busy.get_untracked() {
            self.run(move || async move { self.save_title(&id).await.map(|_| ()) });
            return;
        }
        // A blur during sync queues the same draft. Further typing or Escape supersedes it.
        spawn_local(async move {
            while self.busy.get_untracked() {
                delay(50).await;
            }
            if self.tab(&id).and_then(|tab| tab.title_draft).as_ref() == Some(&draft) {
                self.run(move || async move { self.save_title(&id).await.map(|_| ()) });
            }
        });
    }

    async fn save_title(self, id: &str) -> Result<bool, Error> {
        let Some(draft) = self.tab(id).and_then(|tab| tab.title_draft) else {
            return Ok(true);
        };
        let title = draft.value.trim();
        if title.is_empty() || title == draft.original {
            self.update_tab(id, |tab| tab.title_draft = None);
            if title.is_empty() {
                blur_title(Some(id));
            }
            return Ok(true);
        }
        if !self.flush(vec![id.to_owned()]).await {
            return Ok(false);
        }
        // The title can change on disk while the input is focused or sync is finishing.
        let mut document: NoteDocument = invoke("read_note", json!({ "id": id })).await?;
        if document.summary.title != title {
            if document.summary.title != draft.original {
                return Err(io_error(
                    "The note title changed elsewhere. Press Escape in the title field to restore it.",
                ));
            }
            invoke::<NoteSummary>("rename_note", json!({ "id": id, "title": title })).await?;
            document = invoke("read_note", json!({ "id": id })).await?;
        }
        self.update_tab(id, |tab| {
            tab.reconcile(document);
            tab.title_draft = None;
        });
        Ok(true)
    }

    pub fn edit(self, id: String, text: String) {
        if self.tab(&id).is_none_or(|tab| tab.text == text) {
            return;
        }
        self.serial.update(|serial| *serial += 1);
        let edit = self.serial.get_untracked();
        self.update_tab(&id, |tab| {
            tab.text = text;
            tab.edit = edit;
        });
        spawn_local(async move {
            delay((self.editor_prefs.get_untracked().autosave_delay * 1000.0) as u32).await;
            while let Some(tab) = self.tab(&id) {
                if tab.edit != edit || !tab.dirty() || tab.disk.is_some() {
                    break;
                }
                if !self.busy.get_untracked()
                    && !tab.saving
                    && !self.composing.with_untracked(|notes| notes.contains(&id))
                {
                    self.save(&id, None).await;
                    break;
                }
                delay(25).await;
            }
        });
    }

    pub fn save_now(self, id: String) {
        self.run(move || async move {
            self.flush(vec![id]).await;
            Ok(())
        });
    }

    pub fn export_html(self, id: String) {
        self.run(move || async move {
            self.exported_path.set(None);
            if self.flush(vec![id.clone()]).await {
                let path = export_html_to_downloads(
                    id,
                    self.theme_id.get_untracked(),
                    self.preview_style.get_untracked(),
                )
                .await?;
                self.exported_path.set(Some(path));
            }
            Ok(())
        });
    }

    async fn save(self, id: &str, keep_mine: Option<String>) -> SaveResult {
        if self.sync.core_running() {
            return SaveResult::Deferred;
        }
        while self.tab(id).is_some_and(|tab| tab.saving) {
            delay(25).await;
        }
        if self.sync.core_running() {
            return SaveResult::Deferred;
        }
        let Some(tab) = self.tab(id) else {
            return SaveResult::Saved;
        };
        let expected = match keep_mine {
            Some(expected) => expected,
            None if tab.disk.is_some() => return SaveResult::Failed,
            None if !tab.dirty() => {
                if self.draft_queue.with_untracked(|queue| queue.contains(id)) {
                    if let Err(error) = self.persist_draft(id).await {
                        self.report(error);
                    }
                }
                return SaveResult::Saved;
            }
            None => tab.base,
        };
        self.update_tab(id, |current| {
            current.saving = true;
            current.pending_save = Some(tab.text.clone());
        });
        if let Err(error) = self.persist_draft(id).await {
            self.report(error);
        }
        let result = invoke::<NoteDocument>(
            "save_note_if_unchanged",
            json!({ "id": id, "text": tab.text, "expected": expected }),
        )
        .await;
        self.update_tab(id, |tab| {
            tab.saving = false;
            tab.pending_save = None;
        });
        match result {
            Ok(document) => {
                self.update_tab(id, |current| {
                    if current.edit == tab.edit {
                        current.text = document.text.clone();
                    }
                    current.base = document.text;
                    current.summary = document.summary;
                    current.disk = None;
                    current.saved = Some(Date::now());
                });
                if let Err(error) = self.persist_draft(id).await {
                    self.report(error);
                }
                self.refresh();
                SaveResult::Saved
            }
            Err(error)
                if self.sync.core_running()
                    || (error.kind == ErrorKind::Io
                        && error.message.starts_with("Sync is in progress.")) =>
            {
                self.refresh();
                SaveResult::Deferred
            }
            Err(error) => {
                if matches!(error.kind, ErrorKind::Conflict | ErrorKind::NotFound) {
                    self.refresh();
                }
                self.report(error);
                SaveResult::Failed
            }
        }
    }

    pub async fn flush(self, ids: Vec<String>) -> bool {
        for _ in 0..3 {
            for id in &ids {
                loop {
                    match self.save(id, None).await {
                        SaveResult::Saved => break,
                        SaveResult::Deferred => {
                            while self.sync.core_running() {
                                delay(25).await;
                            }
                            if let Err(error) = self.reload().await {
                                self.report(error);
                                return false;
                            }
                            // Reload reconciles the disk with the latest in-memory text.
                        }
                        SaveResult::Failed => {
                            self.select(id.clone());
                            if self.error.get_untracked().is_none() {
                                self.error.set(Some(
                                    "Resolve the note’s disk change before continuing.".into(),
                                ));
                            }
                            return false;
                        }
                    }
                }
            }
            // An IME commit can dirty an earlier tab while another tab is saving.
            if ids
                .iter()
                .all(|id| self.tab(id).is_none_or(|tab| !tab.dirty()))
            {
                return true;
            }
        }
        if let Some(id) = ids
            .into_iter()
            .find(|id| self.tab(id).is_some_and(|tab| tab.dirty()))
        {
            self.select(id);
            if self.error.get_untracked().is_none() {
                self.error.set(Some(
                    "The note still has unsaved changes. Try again.".into(),
                ));
            }
        }
        false
    }

    pub async fn flush_tabs(self) -> bool {
        let ids = self
            .tabs
            .with_untracked(|tabs| tabs.iter().map(|tab| tab.summary.id.clone()).collect());
        self.flush(ids).await
    }

    async fn save_all_tabs(self) -> bool {
        let titles = self.tabs.with_untracked(|tabs| {
            tabs.iter()
                .filter(|tab| tab.title_draft.is_some())
                .map(|tab| tab.summary.id.clone())
                .collect::<Vec<_>>()
        });
        for id in titles {
            match self.save_title(&id).await {
                Ok(true) => {}
                Ok(false) => return false,
                Err(error) => {
                    self.select(id);
                    self.report(error);
                    return false;
                }
            }
        }
        if !self.flush_tabs().await {
            return false;
        }
        // Flush queued deletions for closed tabs before leaving the vault.
        loop {
            while self.draft_writing.get_untracked() {
                delay(25).await;
            }
            let Some(id) = self.draft_queue.try_update(BTreeSet::pop_first).flatten() else {
                return true;
            };
            if let Err(error) = self.persist_draft(&id).await {
                self.queue_draft(id);
                self.report(error);
                return false;
            }
        }
    }

    pub fn vault_action(self, backup: bool, message: RwSignal<Option<String>>) {
        if !self.ready.get_untracked()
            || self.working.get_untracked()
            || self.vault_working.get_untracked()
            || self.closing.get_untracked()
        {
            return;
        }
        self.commit_composition();
        self.vault_working.set(true);
        message.set(Some(
            if backup {
                "Preparing backup…"
            } else {
                "Preparing to change notes folder…"
            }
            .into(),
        ));
        spawn_local(async move {
            // An in-flight manual sync operation can restart the scheduler.
            while self.sync_working.get_untracked() {
                delay(25).await;
            }
            self.working.set(true);
            let result = self.perform_vault_action(backup).await;
            match result {
                Ok(text) => message.set(text),
                Err(error) => message.set(Some(error.message)),
            }
            if self.vault_location.with_untracked(Option::is_some) {
                if let Err(error) = self.reload().await {
                    self.report(error);
                }
                self.sync.start_scheduler().await;
            }
            self.working.set(false);
            self.vault_working.set(false);
            if self.refresh_pending.get_untracked() {
                self.refresh();
            }
        });
    }

    async fn perform_vault_action(self, backup: bool) -> Result<Option<String>, Error> {
        if self.vault_location.with_untracked(Option::is_some) {
            self.sync.stop_scheduler().await?;
            while untrack(|| self.sync.running())
                || self.sync_working.get_untracked()
                || self.refreshing.get_untracked()
            {
                delay(25).await;
            }
            self.reload().await?;
            if !self.save_all_tabs().await {
                return Err(io_error(if backup {
                    "Backup canceled. Some changes aren’t saved yet."
                } else {
                    "Folder change canceled. Some changes aren’t saved yet."
                }));
            }
        }
        if backup {
            let now = Date::new_0();
            let file_name = format!(
                "HamsterNut-Backup-{:04}-{:02}-{:02}-{:02}{:02}.zip",
                now.get_full_year(),
                now.get_month() + 1,
                now.get_date(),
                now.get_hours(),
                now.get_minutes()
            );
            return invoke(
                "backup_notes",
                json!({
                    "file_name": file_name,
                    "utc_offset_seconds": -60 * now.get_timezone_offset() as i32,
                }),
            )
            .await
            .map_err(|error| io_error(format!("Backup failed. {}", error.message)));
        }
        let location: Option<String> = invoke("change_notes_folder", json!({})).await?;
        if let Some(location) = location {
            if self
                .vault_location
                .with_untracked(|current| current.as_ref() != Some(&location))
            {
                self.vault_location.set(Some(location));
                self.tabs.set(Vec::new());
                self.active.set(None);
                self.closed_tabs.set(Vec::new());
                self.selected_notebook_id.set(None);
                self.show_trash.set(false);
                self.trash.set(Vec::new());
                self.listing.set(VaultListing::default());
                self.sync.reset_target_status();
                self.sync.conflicts.set(Vec::new());
                self.warning.set(invoke("vault_warning", json!({})).await?);
                self.recover_drafts().await;
                self.restore_session().await;
                self.reload().await?;
                self.sync.sync_saved_notes(DeletionPolicy::Ask).await;
            }
        }
        Ok(None)
    }

    async fn prepare_exit(self, on_flushed: js_sys::Function) -> bool {
        if !self.ready.get_untracked() {
            return true;
        }
        self.commit_composition();
        self.closing.set(true);
        // Local operations can still add a draft, such as when inserting an image.
        while self.working.get_untracked()
            || self.vault_working.get_untracked()
            || self.refreshing.get_untracked()
        {
            delay(25).await;
        }
        if self.vault_location.with_untracked(Option::is_none) {
            return true;
        }
        while untrack(|| self.sync.running())
            || self.sync_working.get_untracked()
            || self.working.get_untracked()
            || self.refreshing.get_untracked()
        {
            delay(25).await;
        }
        if let Err(error) = self.reload().await {
            self.report(error);
        }
        if !self.save_all_tabs().await {
            self.closing.set(false);
            self.refresh();
            return false;
        }
        debug_assert!(self
            .tabs
            .with_untracked(|tabs| tabs.iter().all(|tab| !tab.dirty())));
        let _ = on_flushed.call0(&JsValue::UNDEFINED);

        while self.sync_working.get_untracked() {
            delay(25).await;
        }
        if let Err(error) = self.sync.stop_scheduler().await {
            self.report(error);
            return true;
        }
        if self.sync.pending.with_untracked(Option::is_some) {
            return true;
        }
        self.sync.sync_saved_notes(DeletionPolicy::Ask).await;
        if !self.sync.show_deletions.get_untracked() {
            return true;
        }

        self.closing.set(false);
        self.refresh();
        false
    }

    pub fn close(self, id: String) {
        self.commit_composition();
        self.run(move || async move {
            if self.save_title(&id).await? && self.flush(vec![id.clone()]).await {
                let active = self
                    .active
                    .with_untracked(|active| active.as_ref() == Some(&id));
                self.remove_tab(&id);
                self.closed_tabs.update(|tabs| {
                    tabs.retain(|tab| *tab != id);
                    tabs.push(id);
                });
                if active {
                    focus_editor();
                }
            }
            Ok(())
        });
    }

    pub fn reorder(self, from: &str, to: &str) {
        self.tabs.update(|tabs| {
            let from = tabs.iter().position(|tab| tab.summary.id == from);
            let to = tabs.iter().position(|tab| tab.summary.id == to);
            if let (Some(from), Some(to)) = (from, to) {
                let tab = tabs.remove(from);
                tabs.insert(to, tab);
            }
        });
        self.persist();
    }

    pub fn toggle_preview(self, id: &str) -> bool {
        self.commit_composition();
        if shortcut_title(id).is_some() || self.busy.get_untracked() {
            return false;
        }
        let Some(tab) = self.tab(id) else {
            return false;
        };
        let mode = match tab.mode {
            Mode::Board | Mode::Preview => Mode::Edit,
            Mode::Edit if tab.summary.is_kanban => Mode::Board,
            Mode::Edit => Mode::Preview,
        };
        if mode == Mode::Board {
            let board_id = id.to_owned();
            self.run(move || async move {
                if self.flush(vec![board_id.clone()]).await {
                    self.update_tab(&board_id, |tab| {
                        if tab.summary.is_kanban {
                            tab.mode = Mode::Board;
                        }
                    });
                    self.persist();
                }
                Ok(())
            });
            // Start the board operation first so the blur queues any pending rename.
            blur_title(Some(id));
        } else {
            if tab.mode == Mode::Edit {
                blur_title(Some(id));
            }
            self.update_tab(id, |tab| tab.mode = mode);
            self.persist();
        }
        true
    }

    pub fn keep_mine(self, id: String) {
        let Some(tab) = self.tab(&id) else {
            return;
        };
        self.run(move || async move {
            match tab.disk {
                Some(DiskChange::Modified(expected)) => {
                    self.save(&id, Some(expected)).await;
                }
                Some(DiskChange::Deleted) => {
                    let summary: NoteSummary = invoke(
                        "create_note",
                        json!({ "title": tab.summary.title, "notebook": "" }),
                    )
                    .await?;
                    let new_id = summary.id;
                    let created: NoteDocument =
                        invoke("read_note", json!({ "id": new_id })).await?;
                    let document: NoteDocument = invoke(
                        "save_note_if_unchanged",
                        json!({
                            "id": new_id,
                            "text": tab.text,
                            "expected": created.text,
                        }),
                    )
                    .await?;
                    self.remove_tab(&id);
                    self.persist_draft(&id).await?;
                    let mut recovered = Tab::new(document, tab.mode);
                    recovered.title_draft = tab.title_draft;
                    self.tabs.update(|tabs| tabs.push(recovered));
                    self.select(new_id);
                }
                None => {}
            }
            Ok(())
        });
    }

    pub fn use_disk(self, id: String) {
        self.run(move || async move {
            match invoke::<NoteDocument>("read_note", json!({ "id": id })).await {
                Ok(document) => self.update_tab(&id, |tab| tab.replace_from_disk(document)),
                Err(error) if error.kind == ErrorKind::NotFound => self.remove_tab(&id),
                Err(error) => return Err(error),
            }
            self.persist_draft(&id).await?;
            Ok(())
        });
    }

    pub fn refresh(self) {
        self.refresh_pending.set(true);
        if self.refreshing.get_untracked()
            || self.busy.get_untracked()
            || !self.ready.get_untracked()
            || self.vault_location.with_untracked(Option::is_none)
        {
            return;
        }
        self.refreshing.set(true);
        spawn_local(async move {
            while self.refresh_pending.get_untracked() && !self.busy.get_untracked() {
                self.refresh_pending.set(false);
                if let Err(error) = self.reload().await {
                    self.report(error);
                }
            }
            self.refreshing.set(false);
        });
    }

    async fn reload(self) -> Result<(), Error> {
        let order = self.order.get_untracked();
        let mut result = match invoke::<VaultListing>("list_vault", json!({ "order": order })).await
        {
            Ok(listing) => {
                if self.order.get_untracked() == order {
                    if self.selected_notebook_id.with_untracked(|selection| {
                        selection.as_ref().is_some_and(|id| {
                            !id.is_empty() && !listing.notebooks.iter().any(|book| &book.id == id)
                        })
                    }) {
                        self.selected_notebook_id.set(None);
                    }
                    self.listing.set(listing);
                    self.listing_revision.update(|revision| *revision += 1);
                }
                Ok(())
            }
            Err(error) => Err(error),
        };
        match invoke("list_conflicts", json!({})).await {
            Ok(conflicts) => self.sync.conflicts.set(conflicts),
            Err(error) => result = result.and(Err(error)),
        }
        if self.show_trash.get_untracked() {
            match invoke("list_trash", json!({})).await {
                Ok(trash) => self.trash.set(trash),
                Err(error) => result = result.and(Err(error)),
            }
        }
        for snapshot in self.tabs.get_untracked() {
            if snapshot.saving || shortcut_title(&snapshot.summary.id).is_some() {
                continue;
            }
            let id = &snapshot.summary.id;
            if self.composing.with_untracked(|notes| notes.contains(id)) {
                continue;
            }
            let document = invoke::<NoteDocument>("read_note", json!({ "id": id })).await;
            let Some(current) = self.tab(id) else {
                continue;
            };
            // 讀檔期間可能開始組字；結束組字時會再重新載入
            if current.saving
                || current.base != snapshot.base
                || self.composing.with_untracked(|notes| notes.contains(id))
            {
                continue;
            }
            match document {
                Ok(document) if current.dirty() && document.text != current.base => {
                    let merged: Result<NoteTextMerge, Error> = invoke(
                        "merge_note_text",
                        json!({
                            "base": current.base.clone(),
                            "local": current.text.clone(),
                            "remote": document.text.clone(),
                        }),
                    )
                    .await;
                    let merged = match merged {
                        Ok(merged) => merged,
                        Err(error) => {
                            result = result.and(Err(error));
                            continue;
                        }
                    };
                    if !self.composing.with_untracked(|notes| notes.contains(id))
                        && self
                            .tab(id)
                            .is_some_and(|tab| tab.edit == current.edit && tab.base == current.base)
                    {
                        if merged.conflicted {
                            self.update_tab(id, |tab| {
                                tab.disk = Some(DiskChange::Modified(document.text));
                            });
                        } else {
                            self.update_tab(id, |tab| tab.merge_remote(document, merged.text));
                            self.save(id, None).await;
                        }
                    } else {
                        self.refresh_pending.set(true);
                    }
                }
                Ok(document) => {
                    self.update_tab(id, |tab| tab.reconcile(document));
                    if self
                        .tab(id)
                        .is_some_and(|tab| tab.dirty() && tab.disk.is_none())
                    {
                        self.save(id, None).await;
                    }
                }
                Err(error) if error.kind == ErrorKind::NotFound => {
                    if current.dirty() || current.title_draft.is_some() {
                        self.update_tab(id, |tab| tab.disk = Some(DiskChange::Deleted));
                    } else {
                        self.remove_tab(id);
                    }
                }
                Err(error) => result = result.and(Err(error)),
            }
        }
        result
    }

    fn remove_tab(self, id: &str) {
        if self
            .tab(id)
            .is_some_and(|tab| RecoveryDraft::from_tab(&tab).is_some())
        {
            self.queue_draft(id.to_owned());
        }
        if id == CALENDAR_TAB {
            self.calendar_date.set(Date::now());
        }
        let mut next = None;
        self.tabs.update(|tabs| {
            if let Some(index) = tabs.iter().position(|tab| tab.summary.id == id) {
                tabs.remove(index);
                next = tabs
                    .get(index)
                    .or_else(|| tabs.last())
                    .map(|tab| tab.summary.id.clone());
            }
        });
        if self
            .active
            .with_untracked(|active| active.as_deref() == Some(id))
        {
            self.active.set(next);
        }
        self.persist();
    }

    fn persist(self) {
        let session = Session {
            tabs: self.tabs.with_untracked(|tabs| {
                tabs.iter()
                    .map(|tab| (tab.summary.id.clone(), SavedMode::Current(tab.mode)))
                    .collect()
            }),
            active: self.active.get_untracked(),
        };
        let Some(location) = self.vault_location.get_untracked() else {
            return;
        };
        if let Err(error) = store(&format!("{SESSION_KEY}:{location}"), &session) {
            self.report(error);
        }
    }

    async fn restore_session(self) {
        let Some(location) = self.vault_location.get_untracked() else {
            return;
        };
        let session: Session = load(&format!("{SESSION_KEY}:{location}")).unwrap_or_default();
        let mut recovered = self.tabs.get_untracked();
        let mut tabs = Vec::new();
        for (id, saved_mode) in session.tabs {
            if let Some(index) = recovered.iter().position(|tab| tab.summary.id == id) {
                tabs.push(recovered.remove(index));
                continue;
            }
            if let Some(title) = shortcut_title(&id) {
                tabs.push(Tab::shortcut(&id, title));
                continue;
            }
            match invoke::<NoteDocument>("read_note", json!({ "id": id })).await {
                Ok(document) => {
                    let mode = saved_mode.resolve(document.summary.is_kanban);
                    tabs.push(Tab::new(document, mode));
                }
                Err(error) if error.kind == ErrorKind::NotFound => {}
                Err(error) => self.report(error),
            }
        }
        tabs.extend(recovered);
        let active = session
            .active
            .filter(|id| tabs.iter().any(|tab| &tab.summary.id == id))
            .or_else(|| tabs.first().map(|tab| tab.summary.id.clone()));
        self.tabs.set(tabs);
        self.active.set(active);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        shortcut_title, DiskChange, EditorPrefs, ImageFileNames, Mode, NoteDocument, NoteSummary,
        Session, Tab, TitleDraft, CALENDAR_TAB,
    };

    fn note(text: &str) -> NoteDocument {
        NoteDocument {
            summary: NoteSummary {
                id: "id".into(),
                title: "Note".into(),
                notebook: String::new(),
                path: "id.md".into(),
                created: String::new(),
                modified_unix: 0,
                is_kanban: false,
                daily: String::new(),
                is_pinned: false,
                excerpt: String::new(),
            },
            text: text.into(),
        }
    }

    #[test]
    fn recovery_draft_round_trip() {
        let mut tab = Tab::new(note("original 🐹"), Mode::Edit);
        tab.text = "unsaved\nedit".into();
        let draft = super::RecoveryDraft::from_tab(&tab).unwrap();
        let encoded = serde_json::to_string(&draft).unwrap();
        assert_eq!(
            serde_json::from_str::<super::RecoveryDraft>(&encoded).unwrap(),
            draft
        );
        tab.base = tab.text.clone();
        assert!(super::RecoveryDraft::from_tab(&tab).is_none());
    }

    #[test]
    fn editor_settings_defaults_and_partial_preferences() {
        let prefs: EditorPrefs =
            serde_json::from_str(r#"{"tab_width":8,"smart_quotes":true}"#).unwrap();
        assert_eq!(prefs.tab_width, 8);
        assert!(prefs.smart_quotes);
        assert_eq!(prefs.autosave_delay, 1.0);
        assert_eq!(prefs.line_spacing, 1.6);
        assert_eq!(prefs.max_line_width, 80);
        assert!(prefs.font_family.is_empty());
        assert!(prefs.limit_line_width);
        assert!(!prefs.smart_dashes && !prefs.spell_check);
        assert!(prefs.open_mode == Mode::Edit);

        let prefs: EditorPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.tab_width, 4);
        assert!(prefs.font_family.is_empty());
        assert_eq!(prefs.line_spacing, 1.6);
        assert_eq!(prefs.max_line_width, 80);
        assert_eq!(prefs.autosave_delay, 1.0);
        assert!(prefs.limit_line_width);
        assert!(!prefs.smart_quotes && !prefs.smart_dashes && !prefs.spell_check);
        assert!(prefs.open_mode == Mode::Edit);
    }

    #[test]
    fn existing_editor_preferences_get_default_image_settings() {
        let prefs: EditorPrefs = serde_json::from_str(r#"{"auto_pair":false}"#).unwrap();
        assert!(!prefs.auto_pair);
        assert!(prefs.kanban_auto_done);
        assert!(EditorPrefs::default().kanban_auto_done);
        let disabled: EditorPrefs = serde_json::from_str(r#"{"kanban_auto_done":false}"#).unwrap();
        assert!(!disabled.kanban_auto_done);
        assert_eq!(prefs.resize_large_images, 2400);
        assert!(matches!(prefs.image_file_names, ImageFileNames::Random));
    }

    #[test]
    fn restores_legacy_previews_and_phase_three_modes() {
        let session: Session = serde_json::from_str(
            r#"{"tabs":[["old",true],["board","board"],["shortcut:todo","edit"]],"active":"shortcut:todo"}"#,
        )
        .unwrap();
        assert!(session.tabs[0].1.resolve(false) == Mode::Preview);
        assert!(session.tabs[0].1.resolve(true) == Mode::Board);
        assert!(session.tabs[1].1.resolve(true) == Mode::Board);
        assert!(session.tabs[1].1.resolve(false) == Mode::Edit);
        assert_eq!(shortcut_title(&session.tabs[2].0), None);
        assert_eq!(session.active.as_deref(), Some("shortcut:todo"));
        assert_eq!(shortcut_title(CALENDAR_TAB), Some("Calendar"));
    }

    #[test]
    fn external_change_keeps_draft_and_recognizes_matching_disk_text() {
        let mut tab = Tab::new(note("original"), Mode::Edit);
        tab.text = "draft".into();
        tab.reconcile(note("external"));
        assert_eq!(tab.text, "draft");
        assert_eq!(tab.base, "original");
        assert!(matches!(tab.disk, Some(DiskChange::Modified(ref disk)) if disk == "external"));

        tab.reconcile(note("draft"));
        assert!(!tab.dirty());
        assert!(tab.disk.is_none());
    }

    #[test]
    fn use_disk_discards_body_and_title_drafts() {
        let mut tab = Tab::new(note("original"), Mode::Edit);
        tab.text = "draft".into();
        tab.title_draft = Some(TitleDraft {
            original: tab.summary.title.clone(),
            value: "Draft title".into(),
        });
        let mut disk = note("external");
        disk.summary.title = "Disk title".into();
        tab.reconcile(disk.clone());

        tab.replace_from_disk(disk);
        assert_eq!(tab.summary.title, "Disk title");
        assert_eq!(tab.text, "external");
        assert!(!tab.dirty());
        assert!(tab.disk.is_none());
        assert!(tab.title_draft.is_none());
    }

    #[test]
    fn clean_merge_uses_remote_as_next_save_baseline() {
        let mut tab = Tab::new(note("A\nB\nC\n"), Mode::Edit);
        tab.text = "A local\nB\nC\n".into();
        tab.merge_remote(note("A\nB\nC remote\n"), "A local\nB\nC remote\n".into());
        assert_eq!(tab.base, "A\nB\nC remote\n");
        assert_eq!(tab.text, "A local\nB\nC remote\n");
        assert!(tab.dirty());
    }

    #[test]
    fn body_input_and_undo_use_the_header_from_the_latest_merge() {
        use crate::editor_text::EditorText;

        let mut tab = Tab::new(note("---\ntitle: Old\n---\nBody"), Mode::Edit);
        tab.text.push_str(" draft");
        let before = EditorText::new(&tab.text, false).visible().into_owned();

        let remote = note("---\ntitle: 新 🐹\n---\nBody");
        tab.merge_remote(remote, "---\ntitle: 新 🐹\n---\nBody draft".into());
        let mapping = EditorText::new(&tab.text, false);
        assert_eq!(mapping.visible(), before);
        assert_eq!(mapping.join("Body"), tab.base);
    }

    #[test]
    fn rename_updates_the_base_before_the_next_edit() {
        let mut tab = Tab::new(note("---\ntitle: Original\n---\nBody"), Mode::Edit);
        let mut renamed = note("---\ntitle: Renamed\n---\nBody");
        renamed.summary.title = "Renamed".into();
        tab.reconcile(renamed.clone());

        assert_eq!(tab.summary.title, "Renamed");
        assert!(!tab.dirty());
        tab.text.push_str("\nDraft");
        tab.reconcile(renamed);
        assert!(tab.dirty());
        assert!(tab.disk.is_none());
    }
}

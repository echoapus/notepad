use std::sync::Arc;

use leptos::html::Dialog;
use leptos::prelude::*;

use crate::bridge::show_prompt;
use crate::state::App;

/// 取代瀏覽器的 prompt／confirm；同時最多一個。
#[derive(Clone)]
pub(crate) struct Prompt {
    title: String,
    message: String,
    /// 有值時顯示輸入欄，內容是預設文字；沒有值就是確認對話框。
    input: Option<String>,
    action: &'static str,
    submit: Arc<dyn Fn(String) + Send + Sync>,
}

impl App {
    /// `submit` 收到去除前後空白、非空的文字。
    pub fn ask(
        self,
        title: &str,
        default: &str,
        action: &'static str,
        submit: impl Fn(String) + Send + Sync + 'static,
    ) {
        self.show(Prompt {
            title: title.into(),
            message: String::new(),
            // 單行輸入欄會直接丟掉換行，先換成空白
            input: Some(default.replace("\r\n", " ").replace(['\r', '\n'], " ")),
            action,
            submit: Arc::new(submit),
        });
    }

    pub fn confirm(
        self,
        title: &str,
        message: impl Into<String>,
        action: &'static str,
        submit: impl Fn() + Send + Sync + 'static,
    ) {
        self.show(Prompt {
            title: title.into(),
            message: message.into(),
            input: None,
            action,
            submit: Arc::new(move |_| submit()),
        });
    }

    fn show(self, prompt: Prompt) {
        if self.prompt.with_untracked(Option::is_none) {
            self.prompt.set(Some(prompt));
        }
    }
}

#[component]
pub(crate) fn PromptDialog(app: App) -> impl IntoView {
    let dialog = NodeRef::<Dialog>::new();
    let value = RwSignal::new(String::new());
    let empty = RwSignal::new(false);
    let asks = move || {
        app.prompt
            .with(|prompt| prompt.as_ref().is_some_and(|prompt| prompt.input.is_some()))
    };
    let title = move || {
        app.prompt
            .with(|prompt| prompt.as_ref().map(|prompt| prompt.title.clone()))
    };
    Effect::new(move |_| {
        let input = app
            .prompt
            .with(|prompt| prompt.as_ref().map(|prompt| prompt.input.clone()));
        let Some(element) = dialog.get() else {
            return;
        };
        match input {
            Some(input) if !element.open() => {
                value.set(input.unwrap_or_default());
                empty.set(false);
                show_prompt(&element);
            }
            None if element.open() => element.close(),
            _ => {}
        }
    });

    view! {
        <dialog node_ref=dialog class="sync-dialog" aria-labelledby="prompt-title" aria-describedby="prompt-message"
            on:close=move |_| {
                if dialog.get_untracked().is_some_and(|element| !element.open()) {
                    app.prompt.set(None);
                }
            }>
            <h2 id="prompt-title">{title}</h2>
            <form on:submit=move |event| {
                event.prevent_default();
                if app.busy.get_untracked() {
                    return;
                }
                let Some(prompt) = app.prompt.get_untracked() else { return };
                let text = value.get_untracked().trim().to_owned();
                if prompt.input.is_some() && text.is_empty() {
                    empty.set(true);
                    return;
                }
                app.prompt.set(None);
                (prompt.submit)(text);
            }>
                <p id="prompt-message" class="prompt-message" hidden=asks>
                    {move || app.prompt.with(|prompt| prompt.as_ref().map(|prompt| prompt.message.clone()))}
                </p>
                <input type="text" autocomplete="off" aria-labelledby="prompt-title" aria-describedby="prompt-error"
                    hidden=move || !asks()
                    aria-invalid=move || empty.get().to_string()
                    prop:value=move || value.get()
                    on:input=move |event| {
                        value.set(event_target_value(&event));
                        empty.set(false);
                    }/>
                <p id="prompt-error" role="alert">{move || empty.get().then_some("Enter some text.")}</p>
                <div class="dialog-actions">
                    <button type="button" class="prompt-cancel"
                        on:click=move |_| app.prompt.set(None)>"Cancel"</button>
                    <button type="submit" disabled=move || app.busy.get()>
                        {move || app.prompt.with(|prompt| prompt.as_ref().map(|prompt| prompt.action))}
                    </button>
                </div>
            </form>
        </dialog>
    }
}

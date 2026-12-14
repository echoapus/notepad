use js_sys::{Promise, JSON};
use leptos::prelude::window;
use notepad_windows_api::{Error, ErrorKind};
use serde::{de::DeserializeOwned, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlTextAreaElement;

#[wasm_bindgen(inline_js = "
export async function invoke(command, args) {
    return window.__TAURI__.core.invoke(command, args);
}
export async function listenVault(callback) {
    await window.__TAURI__.event.listen('vault-changed', callback);
}
export async function listenClose(callback) {
    await window.__TAURI__.window.getCurrentWindow().onCloseRequested(async event => {
        if (!(await callback())) event.preventDefault();
    });
}
export function listenPreviewToggle(callback) {
    window.addEventListener('keydown', event => {
        if (!event.isComposing && event.ctrlKey && !event.altKey && !event.shiftKey &&
            !event.metaKey && event.key.toLowerCase() === 'p' && (event.repeat || callback())) {
            event.preventDefault();
        }
    });
    window.addEventListener('message', event => {
        const preview = document.querySelector('iframe.preview');
        if (preview && event.origin === 'http://notepad.localhost' &&
            event.source === preview.contentWindow && event.data === 'notepad:toggle-preview') {
            callback();
        }
    });
}
export function delay(ms) {
    return new Promise(resolve => setTimeout(resolve, ms));
}
export function replaceText(editor, start, end, text) {
    editor.focus();
    editor.setSelectionRange(start, end);
    if (text.length === 0) {
        if (start !== end && !document.execCommand('delete')) {
            editor.setRangeText(text);
        }
    } else if (!document.execCommand('insertText', false, text)) {
        editor.setRangeText(text);
    }
}
")]
extern "C" {
    #[wasm_bindgen(js_name = invoke)]
    fn tauri_invoke(command: &str, args: JsValue) -> Promise;
    #[wasm_bindgen(js_name = listenVault)]
    pub(crate) fn listen_vault(callback: &js_sys::Function) -> Promise;
    #[wasm_bindgen(js_name = listenClose)]
    pub(crate) fn listen_close(callback: &js_sys::Function) -> Promise;
    #[wasm_bindgen(js_name = listenPreviewToggle)]
    pub(crate) fn listen_preview_toggle(callback: &js_sys::Function);
    #[wasm_bindgen(js_name = delay)]
    fn js_delay(ms: u32) -> Promise;
    #[wasm_bindgen(js_name = replaceText)]
    pub(crate) fn replace_text(editor: &HtmlTextAreaElement, start: u32, end: u32, text: &str);
}

pub(crate) fn io_error(message: impl Into<String>) -> Error {
    Error {
        kind: ErrorKind::Io,
        message: message.into(),
    }
}

pub(crate) async fn invoke<T: DeserializeOwned>(
    command: &str,
    args: serde_json::Value,
) -> Result<T, Error> {
    let args =
        JSON::parse(&args.to_string()).map_err(|_| io_error("Could not encode the request."))?;
    let result = JsFuture::from(tauri_invoke(command, args))
        .await
        .map_err(|value| {
            decode(&value).unwrap_or_else(|| {
                io_error(
                    value
                        .as_string()
                        .unwrap_or_else(|| format!("Request failed: {command}")),
                )
            })
        })?;
    decode(&result).ok_or_else(|| io_error(format!("Invalid response: {command}")))
}

fn decode<T: DeserializeOwned>(value: &JsValue) -> Option<T> {
    if value.is_undefined() {
        return serde_json::from_str("null").ok();
    }
    serde_json::from_str(&JSON::stringify(value).ok()?.as_string()?).ok()
}

pub(crate) async fn delay(ms: u32) {
    let _ = JsFuture::from(js_delay(ms)).await;
}

pub(crate) fn load<T: DeserializeOwned>(key: &str) -> Option<T> {
    let value = window().local_storage().ok()??.get_item(key).ok()??;
    serde_json::from_str(&value).ok()
}

pub(crate) fn store(key: &str, value: &impl Serialize) -> Result<(), Error> {
    let storage = window()
        .local_storage()
        .ok()
        .flatten()
        .ok_or_else(|| io_error("Local preferences are unavailable."))?;
    let value =
        serde_json::to_string(value).map_err(|_| io_error("Could not encode preferences."))?;
    storage
        .set_item(key, &value)
        .map_err(|_| io_error("Could not save preferences."))
}

use js_sys::{Promise, JSON};
use leptos::prelude::window;
use notepad_windows_api::{
    DeletionLimit, DeletionPolicy, Error, ErrorKind, NoteSummary, PreviewStyle,
    SyncEncryptionStatus, SyncFailure, SyncTarget,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{HtmlDialogElement, HtmlPreElement, HtmlTextAreaElement};

#[wasm_bindgen(inline_js = "
export async function invoke(command, args) {
    return window.__TAURI__.core.invoke(command, args);
}
export async function listenVault(callback) {
    await window.__TAURI__.event.listen('vault-changed', callback);
}
export async function listenNewBoard(callback) {
    await window.__TAURI__.event.listen('new-kanban-board', () => {
        if (!document.querySelector('dialog[open]')) callback();
    });
}
export async function listenSync(callback) {
    await window.__TAURI__.event.listen('sync-event', event => callback(event.payload));
}
export async function listenClose(callback) {
    let skipSync;
    await window.__TAURI__.window.getCurrentWindow().onCloseRequested(async event => {
        if (skipSync) {
            event.preventDefault();
            skipSync();
            return;
        }
        let flushed = false;
        let skipRequested = false;
        let timer;
        const expedited = new Promise(resolve => {
            skipSync = () => {
                skipRequested = true;
                if (flushed) resolve(true);
            };
        });
        try {
            const prepared = callback(() => {
                flushed = true;
                if (skipRequested) skipSync();
                timer = setTimeout(skipSync, 10000);
            });
            if (!(await Promise.race([prepared, expedited]))) event.preventDefault();
        } catch (error) {
            event.preventDefault();
            console.error(error);
        } finally {
            clearTimeout(timer);
            if (event.isPreventDefault()) skipSync = undefined;
        }
    });
}
let quickOpenFocus;
export function restoreQuickOpenFocus(restore) {
    if (restore) quickOpenFocus?.focus();
    quickOpenFocus = undefined;
}
export function revealQuickOpenSelection() {
    requestAnimationFrame(() => document.querySelector(
        'dialog.quick-open .quick-open-results button.selected'
    )?.scrollIntoView({ block: 'nearest' }));
}
export function showPrompt(dialog) {
    dialog.showModal();
    // 等輸入欄與文字更新後再決定焦點；確認對話框預設停在 Cancel
    requestAnimationFrame(() => {
        const input = dialog.querySelector('input:not([hidden])');
        (input ?? dialog.querySelector('.prompt-cancel')).focus();
        input?.select();
    });
}
export function focusEditor() {
    requestAnimationFrame(() => {
        if (document.querySelector('dialog[open]')) return;
        document.querySelector('.tab.selected')?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        document.querySelector('.editor textarea')?.focus();
    });
}
export function focusNoteTitle(id) {
    requestAnimationFrame(() => {
        if (document.querySelector('dialog[open]')) return;
        const input = document.querySelector('.editor:not([hidden]) .editor-title:not([hidden])');
        if (input?.dataset.noteId === id) {
            input.focus();
            input.select();
        }
    });
}
export function focusSearch() {
    requestAnimationFrame(() => document.getElementById('sidebar-search')?.focus());
}
// 與 src-tauri/src/preview-shortcut.js 的對照表一致
function shortcutCommand(event) {
    const key = event.key.toLowerCase();
    if (key === 'tab') return event.shiftKey ? 'previous-tab' : 'next-tab';
    if (key === '=' || key === '+') return 'font-larger';
    if (key === '-') return 'font-smaller';
    if (key === '0') return 'font-reset';
    return (event.shiftKey
        ? { f: 'focus-search', n: 'new-board', t: 'reopen-tab' }
        : { n: 'new-note', w: 'close-tab', '\\\\': 'toggle-sidebar' })[key];
}
const previewOrigin = 'http://notepad.localhost';
export function listenShortcuts(togglePreview, syncNow, openNote, quickOpen, runCommand, openExternal) {
    const dialogOpen = () => document.querySelector('dialog[open]') !== null;
    const showQuickOpen = () => {
        const previousFocus = document.activeElement;
        if (quickOpen()) quickOpenFocus = previousFocus;
    };
    window.addEventListener('keydown', event => {
        if (event.isComposing || event.keyCode === 229 ||
            !event.ctrlKey || event.altKey || event.metaKey) return;
        const key = event.key.toLowerCase();
        const command = shortcutCommand(event);
        if (dialogOpen()) {
            // 對話框開著時不動底下的畫面，也不觸發 WebView 的列印與縮放
            if (command && key !== 'tab' || 'op'.includes(key) || key === 's' && event.shiftKey) event.preventDefault();
        } else if (command) {
            event.preventDefault();
            if (!event.repeat || key === 'tab' || command.startsWith('font-')) runCommand(command);
        } else if (key === 'o' && !event.shiftKey) {
            event.preventDefault();
            if (!event.repeat) showQuickOpen();
        } else if (key === 'p' && !event.shiftKey && (event.repeat || togglePreview())) {
            event.preventDefault();
        } else if (key === 's' && event.shiftKey) {
            event.preventDefault();
            if (!event.repeat) syncNow();
        }
    });
    window.addEventListener('message', event => {
        const preview = document.querySelector('iframe.preview');
        if (preview && !dialogOpen() && event.origin === previewOrigin &&
            event.source === preview.contentWindow) {
            if (event.data === 'notepad:toggle-preview') togglePreview();
            if (event.data === 'notepad:sync-now') syncNow();
            if (event.data === 'notepad:quick-open') showQuickOpen();
            if (typeof event.data === 'string' && event.data.startsWith('notepad:command:')) {
                runCommand(event.data.slice('notepad:command:'.length));
            }
            if (typeof event.data?.openExternal === 'string') openExternal(event.data.openExternal);
            const id = event.data?.openNote;
            if (typeof id === 'string' && id.length === 26 && /^[0-7][0-9A-HJKMNP-TV-Z]{25}$/.test(id)) {
                openNote(id);
            }
        }
    });
}
export function printPreview() {
    const preview = document.querySelector('iframe.preview');
    preview?.contentWindow?.postMessage('notepad:print-preview', previewOrigin);
}
export function showPreviewHeading(index) {
    const preview = document.querySelector('iframe.preview');
    preview?.contentWindow?.postMessage({ showHeading: index }, previewOrigin);
}
// 底層的 <pre> 與輸入區排版相同，用它量出該字的高度。
function offsetRect(layer, offset) {
    const walker = document.createTreeWalker(layer, NodeFilter.SHOW_TEXT);
    let rest = offset;
    while (walker.nextNode()) {
        const node = walker.currentNode;
        if (rest < node.length) {
            const range = document.createRange();
            range.setStart(node, rest);
            range.setEnd(node, rest + 1);
            return range.getBoundingClientRect();
        }
        rest -= node.length;
    }
    return null;
}
const codeBoxObservers = new WeakMap();
export function drawCodeBoxes(layer, encoded) {
    codeBoxObservers.get(layer)?.disconnect();
    const boxes = JSON.parse(encoded);
    if (boxes.length === 0) {
        codeBoxObservers.delete(layer);
        layer.style.backgroundImage = '';
        layer.style.backgroundSize = '';
        layer.style.backgroundPosition = '';
        return;
    }
    const draw = () => {
        if (codeBoxObservers.get(layer) !== observer) return;
        if (!layer.isConnected) {
            observer.disconnect();
            return;
        }
        const origin = layer.getBoundingClientRect();
        const style = getComputedStyle(layer);
        const padding = parseFloat(style.paddingLeft);
        const width = Math.max(1, layer.clientWidth - padding - parseFloat(style.paddingRight));
        const images = [], sizes = [], positions = [];
        for (const box of boxes) {
            if (box.end <= box.start) continue;
            const first = offsetRect(layer, box.start);
            const last = offsetRect(layer, box.end - 1);
            if (!first || !last) continue;
            const lineHeight = parseFloat(style.lineHeight) || first.height;
            const top = first.top - origin.top + layer.scrollTop - (lineHeight - first.height) / 2;
            const height = Math.max(lineHeight, last.top - first.top + lineHeight);
            images.push(`linear-gradient(${box.background}, ${box.background})`, `linear-gradient(${box.border}, ${box.border})`);
            sizes.push(`${width}px ${Math.max(1, height - 2)}px`, `${width + 2}px ${height}px`);
            positions.push(`${padding}px ${top + 1}px`, `${padding - 1}px ${top}px`);
        }
        layer.style.backgroundImage = images.join(',');
        layer.style.backgroundSize = sizes.join(',');
        layer.style.backgroundPosition = positions.join(',');
        layer.style.backgroundRepeat = 'no-repeat';
        layer.style.backgroundAttachment = 'local';
    };
    const observer = new ResizeObserver(draw);
    codeBoxObservers.set(layer, observer);
    observer.observe(layer);
    requestAnimationFrame(draw);
}
export function revealOffset(editor, layer, offset) {
    const start = Math.min(offset, editor.value.length);
    editor.focus({ preventScroll: true });
    editor.setSelectionRange(start, start);
    const rect = offsetRect(layer, start);
    if (rect) {
        editor.scrollTop = Math.max(0, rect.top - layer.getBoundingClientRect().top + layer.scrollTop - 20);
    }
}
export function centerCaret(editor, layer) {
    requestAnimationFrame(() => {
        if (document.activeElement !== editor || !editor.closest('.typewriter')) return;
        const offset = editor.selectionDirection === 'backward' ? editor.selectionStart : editor.selectionEnd;
        const rect = offsetRect(layer, offset);
        if (!rect) return;
        const middle = rect.top + rect.height / 2 - layer.getBoundingClientRect().top + layer.scrollTop;
        editor.scrollTop = Math.max(0, middle - editor.clientHeight / 2);
        layer.scrollTop = editor.scrollTop;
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
export async function resizeImage(file, ext, maxPixels) {
    if (!maxPixels || !['png', 'jpg', 'jpeg', 'bmp', 'avif', 'heic', 'heif'].includes(ext.toLowerCase())) return file;
    let bitmap;
    try {
        // Check the actual format, since clipboard names or file extensions can be misleading.
        const header = new DataView(await file.slice(0, 8).arrayBuffer());
        const png = header.byteLength === 8 && header.getUint32(0) === 0x89504e47
            && header.getUint32(4) === 0x0d0a1a0a;
        const jpeg = header.byteLength >= 2 && header.getUint16(0) === 0xffd8;
        const bmp = header.byteLength >= 2 && header.getUint16(0) === 0x424d;
        let stillPhoto = false;
        if (header.byteLength === 8 && header.getUint32(4) === 0x66747970) { // ftyp
            const length = header.getUint32(0);
            if (length >= 16 && length <= file.size) {
                const brands = new DataView(await file.slice(8, length).arrayBuffer());
                const major = brands.getUint32(0);
                const supported = [0x61766966, 0x68656963, 0x68656978]; // avif, heic, heix
                const sequences = [0x61766973, 0x68657663, 0x68657678, 0x6d736631]; // avis, hevc, hevx, msf1
                stillPhoto = supported.includes(major);
                for (let offset = 8; offset + 4 <= brands.byteLength; offset += 4) {
                    const brand = brands.getUint32(offset);
                    if (sequences.includes(brand)) {
                        stillPhoto = false;
                        break;
                    }
                }
            }
        }
        if (!png && !jpeg && !bmp && !stillPhoto) return file;
        if (png) {
            const bytes = new DataView(await file.arrayBuffer());
            for (let offset = 8; offset + 12 <= bytes.byteLength;) {
                const length = bytes.getUint32(offset);
                if (bytes.getUint32(offset + 4) === 0x6163544c) return file; // acTL
                offset += length + 12;
            }
        }
        bitmap = await createImageBitmap(file, { imageOrientation: 'from-image' });
        const longest = Math.max(bitmap.width, bitmap.height);
        if (longest <= maxPixels) return file;
        const canvas = document.createElement('canvas');
        canvas.width = Math.max(1, Math.round(bitmap.width * maxPixels / longest));
        canvas.height = Math.max(1, Math.round(bitmap.height * maxPixels / longest));
        canvas.getContext('2d').drawImage(bitmap, 0, 0, canvas.width, canvas.height);
        const type = png ? 'image/png' : 'image/jpeg';
        const blob = await new Promise(resolve => canvas.toBlob(resolve, type, 0.85));
        if (!blob || blob.type !== type) return file;
        return new File([blob], type === 'image/png' ? 'image.png' : 'image.jpg', { type });
    } catch (_) {
        return file;
    } finally {
        bitmap?.close();
    }
}
export function replaceMergedText(editor, end, text) {
    if (document.activeElement === editor) {
        const readOnly = editor.readOnly;
        editor.readOnly = false;
        try {
            replaceText(editor, 0, end, text);
        } finally {
            editor.readOnly = readOnly;
        }
    } else {
        editor.setRangeText(text, 0, end);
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
    #[wasm_bindgen(js_name = listenNewBoard)]
    pub(crate) fn listen_new_board(callback: &js_sys::Function) -> Promise;
    #[wasm_bindgen(js_name = listenSync)]
    pub(crate) fn listen_sync(callback: &js_sys::Function) -> Promise;
    #[wasm_bindgen(js_name = listenShortcuts)]
    pub(crate) fn listen_shortcuts(
        toggle_preview: &js_sys::Function,
        sync_now: &js_sys::Function,
        open_note: &js_sys::Function,
        quick_open: &js_sys::Function,
        run_command: &js_sys::Function,
        open_external: &js_sys::Function,
    );
    #[wasm_bindgen(js_name = showPrompt)]
    pub(crate) fn show_prompt(dialog: &HtmlDialogElement);
    #[wasm_bindgen(js_name = focusEditor)]
    pub(crate) fn focus_editor();
    #[wasm_bindgen(js_name = focusNoteTitle)]
    pub(crate) fn focus_note_title(id: &str);
    #[wasm_bindgen(js_name = focusSearch)]
    pub(crate) fn focus_search();
    #[wasm_bindgen(js_name = restoreQuickOpenFocus)]
    pub(crate) fn restore_quick_open_focus(restore: bool);
    #[wasm_bindgen(js_name = revealQuickOpenSelection)]
    pub(crate) fn reveal_quick_open_selection();
    #[wasm_bindgen(js_name = printPreview)]
    pub(crate) fn print_preview();
    #[wasm_bindgen(js_name = showPreviewHeading)]
    pub(crate) fn show_preview_heading(index: u32);
    #[wasm_bindgen(js_name = drawCodeBoxes)]
    pub(crate) fn draw_code_boxes(layer: &HtmlPreElement, encoded: &str);
    #[wasm_bindgen(js_name = revealOffset)]
    pub(crate) fn reveal_offset(editor: &HtmlTextAreaElement, layer: &HtmlPreElement, offset: u32);
    #[wasm_bindgen(js_name = centerCaret)]
    pub(crate) fn center_caret(editor: &HtmlTextAreaElement, layer: &HtmlPreElement);
    #[wasm_bindgen(js_name = delay)]
    fn js_delay(ms: u32) -> Promise;
    #[wasm_bindgen(js_name = replaceText)]
    pub(crate) fn replace_text(editor: &HtmlTextAreaElement, start: u32, end: u32, text: &str);
    #[wasm_bindgen(js_name = resizeImage)]
    pub(crate) fn resize_image(file: &web_sys::File, ext: &str, max_pixels: u32) -> Promise;
    #[wasm_bindgen(js_name = replaceMergedText)]
    pub(crate) fn replace_merged_text(editor: &HtmlTextAreaElement, end: u32, text: &str);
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
    invoke_with_error(command, args, io_error).await
}

pub(crate) async fn purge_trashed_note(id: String) -> Result<(), Error> {
    invoke("purge_trashed_note", json!({ "id": id })).await
}

pub(crate) async fn render_preview(
    id: Option<String>,
    markdown: String,
    theme_id: String,
    title: String,
    style: PreviewStyle,
) -> Result<String, Error> {
    invoke(
        "render_preview",
        json!({ "id": id, "markdown": markdown, "theme_id": theme_id, "title": title, "style": style }),
    )
    .await
}

pub(crate) async fn backlinks(id: String) -> Result<Vec<NoteSummary>, Error> {
    invoke("backlinks", json!({ "id": id })).await
}

pub(crate) async fn export_html_to_downloads(
    id: String,
    theme_id: String,
    style: PreviewStyle,
) -> Result<String, Error> {
    invoke(
        "export_html_to_downloads",
        json!({ "id": id, "theme_id": theme_id, "style": style }),
    )
    .await
}

pub(crate) async fn add_note_card(
    id: String,
    expected: String,
    note_id: String,
    column: u32,
    slot: Option<u32>,
    auto_done: bool,
) -> Result<(), Error> {
    invoke(
        "add_note_card",
        json!({
            "id": id,
            "expected": expected,
            "note_id": note_id,
            "column": column,
            "slot": slot,
            "auto_done": auto_done,
        }),
    )
    .await
}

pub(crate) async fn create_linked_note_card(
    id: String,
    expected: String,
    column: u32,
    index: u32,
    title: String,
) -> Result<(), Error> {
    invoke(
        "create_linked_note_card",
        json!({
            "id": id,
            "expected": expected,
            "column": column,
            "index": index,
            "title": title,
        }),
    )
    .await
}

pub(crate) async fn invoke_sync<T: DeserializeOwned>(
    command: &str,
    args: serde_json::Value,
) -> Result<T, SyncFailure> {
    invoke_with_error(command, args, SyncFailure::Message).await
}

pub(crate) async fn sync_encryption_status(
    settings: SyncTarget,
) -> Result<SyncEncryptionStatus, SyncFailure> {
    invoke_sync("sync_encryption_status", json!({ "settings": settings })).await
}

pub(crate) async fn enable_sync_encryption(
    settings: SyncTarget,
    password: String,
    policy: DeletionPolicy,
    safety: DeletionLimit,
) -> Result<(), SyncFailure> {
    invoke_sync(
        "enable_sync_encryption",
        json!({ "settings": settings, "password": password, "policy": policy, "safety": safety }),
    )
    .await
}

pub(crate) async fn unlock_sync_encryption(
    settings: SyncTarget,
    password: String,
) -> Result<(), SyncFailure> {
    invoke_sync(
        "unlock_sync_encryption",
        json!({ "settings": settings, "password": password }),
    )
    .await
}

pub(crate) async fn change_sync_encryption_password(
    settings: SyncTarget,
    old_password: String,
    new_password: String,
) -> Result<(), SyncFailure> {
    invoke_sync(
        "change_sync_encryption_password",
        json!({
            "settings": settings,
            "old_password": old_password,
            "new_password": new_password,
        }),
    )
    .await
}

pub(crate) async fn disable_sync_encryption(
    settings: SyncTarget,
    password: String,
    policy: DeletionPolicy,
    safety: DeletionLimit,
) -> Result<(), SyncFailure> {
    invoke_sync(
        "disable_sync_encryption",
        json!({ "settings": settings, "password": password, "policy": policy, "safety": safety }),
    )
    .await
}

pub(crate) async fn forget_sync_encryption_key(settings: SyncTarget) -> Result<(), SyncFailure> {
    invoke_sync(
        "forget_sync_encryption_key",
        json!({ "settings": settings }),
    )
    .await
}

pub(crate) async fn confirm_sync_unencrypted(settings: SyncTarget) -> Result<(), SyncFailure> {
    invoke_sync("confirm_sync_unencrypted", json!({ "settings": settings })).await
}

pub(crate) async fn generate_sync_passphrase() -> Result<String, SyncFailure> {
    invoke_sync("generate_sync_passphrase", json!({})).await
}

async fn invoke_with_error<T: DeserializeOwned, E: DeserializeOwned>(
    command: &str,
    args: serde_json::Value,
    transport_error: impl Fn(String) -> E,
) -> Result<T, E> {
    let args = JSON::parse(&args.to_string())
        .map_err(|_| transport_error("Could not encode the request.".into()))?;
    let result = JsFuture::from(tauri_invoke(command, args))
        .await
        .map_err(|value| {
            decode(&value).unwrap_or_else(|| {
                transport_error(
                    value
                        .as_string()
                        .unwrap_or_else(|| format!("Request failed: {command}")),
                )
            })
        })?;
    decode(&result).ok_or_else(|| transport_error(format!("Invalid response: {command}")))
}

pub(crate) fn decode<T: DeserializeOwned>(value: &JsValue) -> Option<T> {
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

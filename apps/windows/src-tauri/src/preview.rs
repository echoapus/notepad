use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use notepad_ffi::{preview_style_css, PreviewContent, PreviewStyle};
use notepad_windows_api::Error;
use percent_encoding::percent_decode_str;
use tauri::http::{Method, Request, Response, StatusCode};

use crate::{io_error, Vault};

const TEMPLATE: &str = include_str!("../../../../resources/preview.html");
const STYLE: &[u8] = include_bytes!("../../../../resources/style.css");
const MERMAID: &[u8] = include_bytes!("../../../../resources/mermaid.min.js");
const SHORTCUT: &[u8] = include_bytes!("preview-shortcut.js");

#[cfg(target_os = "linux")]
const PREVIEW_ORIGIN: &str = "notepad://localhost";
#[cfg(not(target_os = "linux"))]
const PREVIEW_ORIGIN: &str = "http://notepad.localhost";

#[derive(Default)]
pub(crate) struct Previews {
    next: AtomicU64,
    pages: Mutex<VecDeque<(u64, Vec<u8>)>>,
}

impl Previews {
    pub(crate) fn render(
        &self,
        content: PreviewContent,
        title: &str,
        style: PreviewStyle,
    ) -> Result<String, Error> {
        let body = content
            .body_html
            .replace("src=\"vault://", "src=\"/vault/")
            .replace("href=\"vault://", "href=\"/vault/");
        let body = preview_title(title) + &body;
        let html = TEMPLATE
            .replace(
                "data-theme=\"light\"",
                &format!("data-theme=\"{}\"", content.data_theme),
            )
            .replace(
                "/*THEME_VARS*/",
                &(content.theme_css + &preview_style_css(style)),
            )
            .replace(
                "</head>",
                "<script defer src=\"/preview-shortcut.js\"></script></head>",
            )
            .replace("<!--BODY-->", &body);
        let mut pages = self
            .pages
            .lock()
            .map_err(|_| io_error("Could not cache the preview."))?;
        // Keep the iframe URL stable when a vault refresh leaves this preview unchanged.
        if let Some((id, _)) = pages
            .iter()
            .find(|(_, page)| page.as_slice() == html.as_bytes())
        {
            return Ok(format!("{PREVIEW_ORIGIN}/preview-{id}.html"));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if pages.len() == 8 {
            pages.pop_front();
        }
        pages.push_back((id, html.into_bytes()));
        Ok(format!("{PREVIEW_ORIGIN}/preview-{id}.html"))
    }

    fn page(&self, path: &str) -> Option<Vec<u8>> {
        let id = path
            .strip_prefix("/preview-")?
            .strip_suffix(".html")?
            .parse::<u64>()
            .ok()?;
        let pages = self.pages.lock().ok()?;
        pages
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, page)| page.clone())
    }
}

fn preview_title(title: &str) -> String {
    if title.is_empty() {
        return String::new();
    }
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    // Like the Apple preview, keep the outline indexed to Markdown headings.
    format!(
        "<div role=\"heading\" aria-level=\"1\" style=\"font-size:30px;font-weight:700;line-height:1.25;margin-bottom:1em\">{title}</div>"
    )
}

pub(crate) fn serve(
    request: &Request<Vec<u8>>,
    previews: &Previews,
    vault: Option<&Vault>,
) -> Response<Vec<u8>> {
    let path = request.uri().path();
    let resource = if request.method() != Method::GET {
        None
    } else if let Some(relative) = path.strip_prefix("/vault/") {
        vault.and_then(|vault| image(&vault.root, relative))
    } else {
        match path {
            "/style.css" => Some(("text/css; charset=utf-8", STYLE.to_vec())),
            "/mermaid.min.js" => Some(("text/javascript; charset=utf-8", MERMAID.to_vec())),
            "/preview-shortcut.js" => Some(("text/javascript; charset=utf-8", SHORTCUT.to_vec())),
            _ => previews
                .page(path)
                .map(|page| ("text/html; charset=utf-8", page)),
        }
    };
    let (status, mime, body) = resource.map_or_else(
        || {
            (
                StatusCode::NOT_FOUND,
                "text/plain; charset=utf-8",
                b"Preview resource not found.".to_vec(),
            )
        },
        |(mime, body)| (StatusCode::OK, mime, body),
    );
    let mut response = Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    if path.starts_with("/vault/") {
        response = response.header("Content-Security-Policy", "default-src 'none'; sandbox");
    }
    response.body(body).expect("valid preview response headers")
}

fn relative_path(path: &str) -> Option<&Path> {
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
    {
        return None;
    }
    let path = Path::new(path);
    path.components()
        .all(|part| matches!(part, Component::Normal(_)))
        .then_some(path)
}

fn has_hidden_segment(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

fn image(root: &Path, encoded: &str) -> Option<(&'static str, Vec<u8>)> {
    let decoded = percent_decode_str(encoded).decode_utf8().ok()?;
    let requested = relative_path(&decoded)?;
    if has_hidden_segment(requested) {
        return None;
    }
    let path = root.join(requested).canonicalize().ok()?;
    if has_hidden_segment(path.strip_prefix(root).ok()?) || !path.is_file() {
        return None;
    }
    let mut file = File::open(&path).ok()?;
    let final_path = opened_path(&file, &path)?;
    if has_hidden_segment(final_path.strip_prefix(root).ok()?) || !file.metadata().ok()?.is_file() {
        return None;
    }
    let mime = match final_path
        .extension()?
        .to_str()?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "apng" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => return None,
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some((mime, bytes))
}

#[cfg(windows)]
fn opened_path(file: &File, _path: &Path) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS,
    };

    let handle = file.as_raw_handle();
    let flags = FILE_NAME_NORMALIZED | VOLUME_NAME_DOS;
    // Check the opened handle so a junction change after canonicalize cannot redirect the read.
    let capacity = unsafe { GetFinalPathNameByHandleW(handle, std::ptr::null_mut(), 0, flags) };
    if capacity == 0 {
        return None;
    }
    let mut path = vec![0; capacity as usize];
    let length = unsafe { GetFinalPathNameByHandleW(handle, path.as_mut_ptr(), capacity, flags) };
    if length == 0 || length >= capacity {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&path[..length as usize])))
}

#[cfg(target_os = "linux")]
fn opened_path(file: &File, _path: &Path) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;

    // Check the opened file in case a symlink changed after canonicalize.
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(not(any(windows, target_os = "linux")))]
fn opened_path(_file: &File, path: &Path) -> Option<PathBuf> {
    Some(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::{preview_title, relative_path, Previews, PREVIEW_ORIGIN};
    use crate::convert::Convert;

    #[test]
    fn preview_preferences_change_cached_html() {
        let previews = Previews::default();
        let content = || notepad_ffi::render_preview("Hello".into(), "default-light".into());
        let default = notepad_windows_api::PreviewStyle::default();
        assert_eq!(default.font_size, 17);
        let first = previews.render(content(), "", default.convert()).unwrap();
        let custom = notepad_windows_api::PreviewStyle {
            font: "serif".into(),
            font_size: 22,
            width: "full".into(),
        };
        let second = previews
            .render(content(), "", custom.clone().convert())
            .unwrap();
        assert_ne!(first, second);
        let path = second.strip_prefix(PREVIEW_ORIGIN).unwrap();
        let html = String::from_utf8(previews.page(path).unwrap()).unwrap();
        assert!(html.contains("font-size: 22.0px"));
        assert!(html.contains("max-width: none"));
        assert_eq!(
            second,
            previews.render(content(), "", custom.convert()).unwrap()
        );
    }

    #[test]
    fn preview_title_is_escaped_and_keeps_markdown_heading_indices() {
        let title = preview_title("<h1>Notes & ideas</h1>");
        assert!(preview_title("").is_empty());
        assert!(title.contains("aria-level=\"1\""));
        assert!(title.contains("&lt;h1&gt;Notes &amp; ideas&lt;/h1&gt;"));
        assert!(!title.contains("<h1>"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn opened_path_uses_the_file_descriptor() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let file = std::fs::File::open(&path).unwrap();
        assert_eq!(
            super::opened_path(&file, std::path::Path::new("unrelated")),
            Some(path.canonicalize().unwrap())
        );
    }

    #[test]
    fn preview_paths_reject_traversal_and_windows_absolute_paths() {
        for path in [
            "",
            "../x.png",
            "assets/../x.png",
            "assets//x.png",
            "C:/x.png",
            "\\host\\x.png",
        ] {
            assert!(relative_path(path).is_none(), "{path}");
        }
        assert!(relative_path("assets/emoji 🐈.png").is_some());
    }
}

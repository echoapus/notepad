use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use quick_xml::escape::resolve_xml_entity;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::NsReader;
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::header::{CONTENT_TYPE, ETAG, IF_MATCH, IF_NONE_MATCH};
use reqwest::{Method, StatusCode, Url};

use crate::remote::{ignored, validate_path, validate_windows_path};
use crate::{Error, RemoteEntry, RemoteFile, RemoteStorage, Result};

const PROPERTIES: &str = r#"<d:propfind xmlns:d="DAV:"><d:prop>
<d:resourcetype/><d:getetag/><d:getlastmodified/><d:getcontentlength/>
</d:prop></d:propfind>"#;

const WRITE_LOCK: &str = r#"<d:lockinfo xmlns:d="DAV:">
<d:lockscope><d:exclusive/></d:lockscope><d:locktype><d:write/></d:locktype>
</d:lockinfo>"#;

/// WebDAV storage rooted at an existing collection, using HTTP Basic authentication.
/// File reads require strong ETags. Safe collection removal requires DAV write locks.
pub struct WebDavRemote {
    base_url: Url,
    username: String,
    password: String,
    client: Client,
}

impl WebDavRemote {
    pub fn new(
        base_url: &str,
        username: impl Into<String>,
        password: impl Into<String>,
    ) -> Result<Self> {
        let base_url = collection_url(base_url)?;
        // shortcut: rustls 0.23.48 起 ring 提供者因缺後量子演算法而標為 deprecated；
        // 專案規定不用需要 C 的 aws-lc-rs，等 ring 支援 ML-KEM 或規定改變時再換
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        // Reqwest's rustls backend uses the platform certificate verifier by default.
        let client = Client::builder()
            .tls_backend_rustls()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(request_error)?;
        Ok(Self {
            base_url,
            username: username.into(),
            password: password.into(),
            client,
        })
    }

    fn request(&self, method: Method, url: &Url) -> RequestBuilder {
        self.client
            .request(method, url.clone())
            .basic_auth(&self.username, Some(&self.password))
            .timeout(Duration::from_secs(60))
    }

    fn propfind(
        &self,
        url: &Url,
        depth: usize,
        windows_parent: Option<&str>,
    ) -> Result<Option<BTreeMap<String, RemoteEntry>>> {
        let response = self
            .request(dav_method(b"PROPFIND"), url)
            .header("depth", depth.to_string())
            .header(CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(PROPERTIES)
            .send()
            .map_err(request_error)?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(None),
            StatusCode::MULTI_STATUS => {
                let body = response.bytes().map_err(request_error)?;
                let xml = std::str::from_utf8(&body).map_err(remote_error)?;
                Ok(Some(parse_multistatus(xml, url, depth, windows_parent)?))
            }
            status => Err(status_error("PROPFIND", url.path(), status)),
        }
    }

    fn resource(&self, url: &Url) -> Result<Option<RemoteEntry>> {
        Ok(self
            .propfind(url, 0, None)?
            .and_then(|mut entries| entries.remove("")))
    }

    fn mkdir_one(&self, path: &str) -> Result<()> {
        let url = path_url(&self.base_url, path, true)?;
        let response = self
            .request(dav_method(b"MKCOL"), &url)
            .send()
            .map_err(request_error)?;
        if response.status() == StatusCode::METHOD_NOT_ALLOWED {
            drop(response);
            if self.resource(&url)?.is_some_and(|entry| entry.is_dir) {
                return Ok(());
            }
        } else {
            return mutation_status("MKCOL", path, response.status(), false);
        }
        Err(Error::WebDav(format!(
            "MKCOL {path} returned 405 and the path is not an existing collection"
        )))
    }

    fn ensure_parent(&self, path: &str) -> Result<()> {
        if let Some((parent, _)) = path.rsplit_once('/') {
            self.mkdir(parent)?;
        }
        Ok(())
    }

    fn write(
        &self,
        path: &str,
        bytes: &[u8],
        if_match: Option<&str>,
        create: bool,
    ) -> Result<Option<String>> {
        let url = path_url(&self.base_url, path, false)?;
        let mut request = match_etag(self.request(Method::PUT, &url), if_match);
        if create {
            request = request.header(IF_NONE_MATCH, "*");
        }
        let request = request
            .body(bytes.to_vec())
            .build()
            .map_err(request_error)?;
        self.ensure_parent(path)?;
        let response = self.client.execute(request).map_err(request_error)?;
        mutation_status("PUT", path, response.status(), if_match.is_some())?;
        Ok(response_etag(&response))
    }

    fn delete_locked(
        &self,
        url: &Url,
        path: &str,
        is_dir: bool,
        if_match: Option<&str>,
    ) -> Result<()> {
        // A depth-zero write lock protects the collection's direct membership.
        let response = self
            .request(dav_method(b"LOCK"), url)
            .header("depth", "0")
            .header("timeout", "Second-300")
            .header(IF_MATCH, if_match.unwrap_or("*"))
            .header(CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(WRITE_LOCK)
            .send()
            .map_err(request_error)?;
        let status = response.status();
        if matches!(
            status,
            StatusCode::NOT_FOUND | StatusCode::PRECONDITION_FAILED
        ) {
            if if_match.is_some() {
                return Err(Error::Changed(path.into()));
            }
            return Ok(());
        }
        if status != StatusCode::OK {
            return Err(status_error("LOCK", path, status));
        }
        let token = response
            .headers()
            .get("lock-token")
            .and_then(|value| value.to_str().ok())
            .filter(|token| {
                token
                    .strip_prefix('<')
                    .and_then(|value| value.strip_suffix('>'))
                    .is_some_and(|value| {
                        !value.is_empty()
                            && !value.contains(['<', '>'])
                            && !value.chars().any(char::is_whitespace)
                    })
            })
            .ok_or_else(|| Error::WebDav(format!("LOCK {path} returned no valid lock token")))?
            .to_owned();
        drop(response);

        let deleted = (|| {
            let Some(mut entries) = self.propfind(url, usize::from(is_dir), None)? else {
                return Err(Error::Changed(path.into()));
            };
            let current = entries.remove("").expect("validated PROPFIND response");
            if current.is_dir != is_dir {
                return Err(Error::Changed(path.into()));
            }
            if !entries.is_empty() {
                return Err(io::Error::from(io::ErrorKind::DirectoryNotEmpty).into());
            }
            let status = match_etag(self.request(Method::DELETE, url), if_match)
                .header("if", format!("({token})"))
                .send()
                .map_err(request_error)?
                .status();
            mutation_status("DELETE", path, status, true)
        })();
        if deleted.is_err() {
            // Preserve the original error if unlocking fails. The lock also has a timeout.
            let _ = self
                .request(dav_method(b"UNLOCK"), url)
                .header("lock-token", token)
                .send();
        }
        deleted
    }

    /// Check that the configured root is an accessible WebDAV collection.
    pub fn test_connection(&self) -> Result<()> {
        match self.resource(&self.base_url)? {
            Some(entry) if entry.is_dir => Ok(()),
            Some(_) => Err(Error::WebDav(format!(
                "{} is not a collection",
                self.base_url.path()
            ))),
            None => Err(status_error(
                "PROPFIND",
                self.base_url.path(),
                StatusCode::NOT_FOUND,
            )),
        }
    }

    fn list_for_platform(&self, found: &dyn Fn(usize), windows: bool) -> Result<Vec<RemoteEntry>> {
        let mut pending = vec![String::new()];
        let mut entries = Vec::new();
        while let Some(parent) = pending.pop() {
            let url = if parent.is_empty() {
                self.base_url.clone()
            } else {
                path_url(&self.base_url, &parent, true)?
            };
            let Some(mut children) = self.propfind(&url, 1, windows.then_some(parent.as_str()))?
            else {
                return Err(if parent.is_empty() {
                    status_error("PROPFIND", url.path(), StatusCode::NOT_FOUND)
                } else {
                    Error::Changed(parent)
                });
            };
            let collection = children.remove("").expect("validated PROPFIND response");
            if !collection.is_dir {
                if parent.is_empty() {
                    return Err(Error::WebDav(format!("{} is not a collection", url.path())));
                }
                return Err(Error::Changed(parent));
            }
            for (_, mut child) in children {
                if ignored(&child.path) {
                    continue;
                }
                if !parent.is_empty() {
                    child.path = format!("{parent}/{}", child.path);
                }
                if child.is_dir {
                    pending.push(child.path.clone());
                }
                entries.push(child);
            }
            found(entries.len());
        }
        entries.sort_unstable_by(|left, right| left.path.cmp(&right.path));
        Ok(entries)
    }
}

impl RemoteStorage for WebDavRemote {
    fn list(&self) -> Result<Vec<RemoteEntry>> {
        self.list_with_progress(&|_| {})
    }

    fn list_with_progress(&self, found: &dyn Fn(usize)) -> Result<Vec<RemoteEntry>> {
        self.list_for_platform(found, cfg!(target_os = "windows"))
    }

    fn get(&self, path: &str) -> Result<Option<RemoteFile>> {
        self.get_cached(path, None)
    }

    fn get_cached(&self, path: &str, cached: Option<RemoteFile>) -> Result<Option<RemoteFile>> {
        let url = path_url(&self.base_url, path, false)?;
        let mut request = self.request(Method::GET, &url);
        let tag = cached
            .as_ref()
            .and_then(|file| file.etag.as_deref())
            .filter(|tag| strong_etag(tag));
        if let Some(tag) = tag {
            request = request.header(IF_NONE_MATCH, tag);
        }
        let response = request.send().map_err(request_error)?;
        match response.status() {
            StatusCode::NOT_MODIFIED if tag.is_some() => Ok(cached),
            StatusCode::NOT_FOUND => Ok(None),
            StatusCode::OK => {
                // The engine needs a validator for safe writes after reading a remote file.
                let etag = response_etag(&response)
                    .ok_or_else(|| Error::WebDav(format!("GET {path} returned no strong ETag")))?;
                Ok(Some(RemoteFile {
                    bytes: response.bytes().map_err(request_error)?.to_vec(),
                    etag: Some(etag),
                }))
            }
            status => Err(status_error("GET", path, status)),
        }
    }

    fn put(&self, path: &str, bytes: &[u8], if_match: Option<&str>) -> Result<Option<String>> {
        self.write(path, bytes, if_match, false)
    }

    fn create(&self, path: &str, bytes: &[u8]) -> Result<Option<String>> {
        self.write(path, bytes, None, true)
    }

    fn delete(&self, path: &str, if_match: Option<&str>) -> Result<()> {
        let url = path_url(&self.base_url, path, false)?;
        let Some(entry) = self.resource(&url)? else {
            return if if_match.is_some() {
                Err(Error::Changed(path.into()))
            } else {
                Ok(())
            };
        };
        if !entry.is_dir {
            if let Some(tag) = if_match
                .or(entry.etag.as_deref())
                .filter(|tag| strong_etag(tag))
            {
                let status = match_etag(self.request(Method::DELETE, &url), Some(tag))
                    .send()
                    .map_err(request_error)?
                    .status();
                if status == StatusCode::NOT_FOUND && if_match.is_none() {
                    return Ok(());
                }
                return mutation_status("DELETE", path, status, true);
            }
        }
        let url = path_url(&self.base_url, path, entry.is_dir)?;
        self.delete_locked(&url, path, entry.is_dir, if_match)
    }

    fn remove_empty_dir(&self, path: &str) -> Result<()> {
        let url = path_url(&self.base_url, path, true)?;
        match self.resource(&url)? {
            None => Ok(()),
            Some(entry) if entry.is_dir => self.delete_locked(&url, path, true, None),
            Some(_) => Err(Error::Changed(path.into())),
        }
    }

    fn mkdir(&self, path: &str) -> Result<()> {
        path_url(&self.base_url, path, true)?;
        for (end, _) in path.match_indices('/') {
            self.mkdir_one(&path[..end])?;
        }
        self.mkdir_one(path)
    }

    fn move_file(&self, from: &str, to: &str, if_match: Option<&str>) -> Result<()> {
        let source = path_url(&self.base_url, from, false)?;
        let destination = path_url(&self.base_url, to, false)?;
        let request = match_etag(self.request(dav_method(b"MOVE"), &source), if_match)
            .header("destination", destination.as_str())
            .header("overwrite", "F")
            .build()
            .map_err(request_error)?;
        self.ensure_parent(to)?;
        let status = self
            .client
            .execute(request)
            .map_err(request_error)?
            .status();
        mutation_status(
            "MOVE",
            &format!("{from} -> {to}"),
            status,
            if_match.is_some(),
        )
    }

    fn identity(&self) -> Option<String> {
        Some(format!("webdav:{:?}:{}", self.username, self.base_url))
    }
}

fn dav_method(name: &[u8]) -> Method {
    Method::from_bytes(name).expect("valid WebDAV method literal")
}

fn match_etag(request: RequestBuilder, if_match: Option<&str>) -> RequestBuilder {
    match if_match {
        Some(tag) => request.header(IF_MATCH, tag),
        None => request,
    }
}

fn response_etag(response: &Response) -> Option<String> {
    response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .filter(|value| strong_etag(value))
        .map(str::to_owned)
}

fn strong_etag(tag: &str) -> bool {
    tag.strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .is_some_and(|value| {
            value
                .bytes()
                .all(|byte| byte == b'!' || (b'#'..=b'~').contains(&byte))
        })
}

fn remote_error(error: impl std::fmt::Display) -> Error {
    Error::WebDav(error.to_string())
}

fn request_error(error: reqwest::Error) -> Error {
    // Reqwest's Display can include URL credentials, queries and fragments.
    let path = error.url().map(|url| url.path().to_owned());
    let error = error.without_url();
    match path {
        Some(path) => Error::WebDav(format!("{error} for path ({path})")),
        None => remote_error(error),
    }
}

fn status_error(method: &str, path: &str, status: StatusCode) -> Error {
    let detail = match status {
        StatusCode::UNAUTHORIZED => "authentication failed",
        StatusCode::FORBIDDEN => "access forbidden",
        StatusCode::NOT_FOUND => "resource not found",
        _ if status.is_server_error() => "server error",
        _ => "unexpected response",
    };
    let message = format!("{method} {path}: {detail} ({status})");
    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
        Error::Auth(message)
    } else {
        Error::WebDav(message)
    }
}

fn mutation_status(method: &str, path: &str, status: StatusCode, conditional: bool) -> Result<()> {
    if status == StatusCode::PRECONDITION_FAILED || (conditional && status == StatusCode::NOT_FOUND)
    {
        Err(Error::Changed(path.into()))
    } else if status.is_success()
        && !matches!(status, StatusCode::MULTI_STATUS | StatusCode::ACCEPTED)
    {
        Ok(())
    } else {
        Err(status_error(method, path, status))
    }
}

fn is_loopback_host(url: &Url) -> bool {
    if let Some(domain) = url.domain() {
        return domain.eq_ignore_ascii_case("localhost");
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    if let Some(ipv6) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ipv6.parse::<Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    }
    host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
}

fn collection_url(input: &str) -> Result<Url> {
    let mut url = Url::parse(input).map_err(remote_error)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || (url.scheme() == "http" && !is_loopback_host(&url))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::Invalid(
            "expected an HTTP(S) WebDAV collection URL (HTTP only on loopback) without credentials, query, or fragment"
                .into(),
        ));
    }
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .expect("HTTP URL has a path")
            .push("");
    }
    url_segments(&url)?;
    Ok(url)
}

fn path_url(base: &Url, path: &str, collection: bool) -> Result<Url> {
    validate_path(path)?;
    if ignored(path) {
        return Err(Error::Invalid(format!("internal remote path: {path}")));
    }
    let mut url = base.clone();
    {
        let mut segments = url.path_segments_mut().expect("HTTP URL has a path");
        segments.pop_if_empty().extend(path.split('/'));
        if collection {
            segments.push("");
        }
    }
    Ok(url)
}

fn url_segments(url: &Url) -> Result<Vec<String>> {
    if url.path() == "/" {
        return Ok(Vec::new());
    }
    let path = url.path().strip_prefix('/').expect("HTTP URL has a path");
    let path = path.strip_suffix('/').unwrap_or(path);
    path.split('/').map(decode_segment).collect()
}

fn decode_segment(segment: &str) -> Result<String> {
    let bad_path = || Error::WebDav("invalid URL path segment".into());
    let mut bytes = segment.bytes();
    let mut decoded = Vec::with_capacity(segment.len());
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut hex = (&mut bytes)
                .take(2)
                .map(|byte| char::from(byte).to_digit(16));
            let high = hex.next().flatten().ok_or_else(bad_path)?;
            let low = hex.next().flatten().ok_or_else(bad_path)?;
            decoded.push((high * 16 + low) as u8);
        } else {
            decoded.push(byte);
        }
    }
    let decoded = String::from_utf8(decoded).map_err(remote_error)?;
    if decoded.is_empty() || decoded.contains(['/', '\\']) || decoded.chars().any(char::is_control)
    {
        return Err(bad_path());
    }
    Ok(decoded)
}

fn href_path(
    request: &Url,
    parent: &[String],
    href: &str,
    depth: usize,
    windows_parent: Option<&str>,
) -> Result<String> {
    if href.is_empty() || href.contains('\\') || href.chars().any(char::is_control) {
        return Err(Error::WebDav("invalid PROPFIND href".into()));
    }
    let url = request.join(href).map_err(remote_error)?;
    if url.scheme() != request.scheme()
        || url.origin() != request.origin()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Error::WebDav(
            "PROPFIND href is outside the requested collection".into(),
        ));
    }
    let segments = url_segments(&url)?;
    let Some(relative) = segments.strip_prefix(parent) else {
        return Err(Error::WebDav(
            "PROPFIND href is outside the requested collection".into(),
        ));
    };
    if relative.len() > depth {
        return Err(Error::WebDav(
            "PROPFIND href exceeds the requested depth".into(),
        ));
    }
    let path = relative.join("/");
    if !path.is_empty() {
        if let Some(parent) = windows_parent {
            let full = if parent.is_empty() {
                path.clone()
            } else {
                format!("{parent}/{path}")
            };
            if ignored(&full) {
                return Ok(path);
            }
            validate_windows_path(&full)?;
            validate_path(&full)?;
        } else {
            validate_path(&path)?;
        }
    }
    Ok(path)
}

type XmlReader<'a> = NsReader<&'a [u8]>;

fn parse_multistatus(
    xml: &str,
    request: &Url,
    depth: usize,
    windows_parent: Option<&str>,
) -> Result<BTreeMap<String, RemoteEntry>> {
    let mut reader = NsReader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(remote_error)?;
        match event {
            Event::Start(tag)
                if dav_namespace(namespace) && tag.local_name().as_ref() == "multistatus" =>
            {
                break;
            }
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::Text(text) if text.xml10_content().trim().is_empty() => {}
            _ => return Err(Error::WebDav("expected a DAV multistatus document".into())),
        }
    }

    let parent = url_segments(request)?;
    let mut entries = BTreeMap::new();
    children(&mut reader, |reader, tag| {
        if tag.local_name().as_ref() != "response" {
            return skip(reader, &tag);
        }
        let entry = parse_entry(reader, request, &parent, depth, windows_parent)?;
        if entries.insert(entry.path.clone(), entry).is_some() {
            return Err(Error::WebDav("duplicate PROPFIND href".into()));
        }
        Ok(())
    })?;
    loop {
        match reader.read_event().map_err(remote_error)? {
            Event::Eof => break,
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(text) if text.xml10_content().trim().is_empty() => {}
            _ => {
                return Err(Error::WebDav(
                    "unexpected content after DAV multistatus".into(),
                ))
            }
        }
    }
    if !entries.contains_key("") {
        return Err(Error::WebDav(
            "PROPFIND omitted the requested resource".into(),
        ));
    }
    Ok(entries)
}

fn dav_namespace(namespace: ResolveResult<'_>) -> bool {
    match namespace {
        ResolveResult::Bound(namespace) => namespace.as_ref() == "DAV:",
        ResolveResult::Unbound => true,
        ResolveResult::Unknown(_) => false,
    }
}

fn children<'a>(
    reader: &mut XmlReader<'a>,
    mut child: impl FnMut(&mut XmlReader<'a>, BytesStart<'a>) -> Result<()>,
) -> Result<()> {
    loop {
        let (namespace, event) = reader.read_resolved_event().map_err(remote_error)?;
        match event {
            Event::Start(tag) if dav_namespace(namespace) => child(reader, tag)?,
            Event::Start(tag) => skip(reader, &tag)?,
            Event::End(_) => return Ok(()),
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(text) if text.xml10_content().trim().is_empty() => {}
            _ => {
                return Err(Error::WebDav(
                    "unexpected content in DAV multistatus".into(),
                ))
            }
        }
    }
}

fn skip(reader: &mut XmlReader<'_>, tag: &BytesStart<'_>) -> Result<()> {
    reader.read_to_end(tag.name()).map_err(remote_error)?;
    Ok(())
}

fn property_text(reader: &mut XmlReader<'_>) -> Result<String> {
    let mut text = String::new();
    loop {
        match reader.read_event().map_err(remote_error)? {
            Event::Text(value) => text.push_str(&value.xml10_content()),
            Event::CData(value) => text.push_str(&value.xml10_content()),
            Event::GeneralRef(reference) => {
                if let Some(ch) = reference.resolve_char_ref().map_err(remote_error)? {
                    text.push(ch);
                } else if let Some(value) = resolve_xml_entity(reference.as_ref()) {
                    text.push_str(value);
                } else {
                    return Err(Error::WebDav("unknown XML entity in PROPFIND".into()));
                }
            }
            Event::End(_) => return Ok(text.trim().to_owned()),
            Event::Comment(_) | Event::PI(_) => {}
            _ => return Err(Error::WebDav("expected a text value in PROPFIND".into())),
        }
    }
}

#[derive(Default)]
struct Properties {
    is_dir: Option<bool>,
    etag: Option<String>,
    modified: Option<String>,
    size: Option<String>,
}

fn parse_entry(
    reader: &mut XmlReader<'_>,
    request: &Url,
    parent: &[String],
    depth: usize,
    windows_parent: Option<&str>,
) -> Result<RemoteEntry> {
    let mut href = None;
    let mut status = None;
    let mut properties = Properties::default();
    children(reader, |reader, tag| {
        match tag.local_name().as_ref() {
            "href" if href.is_none() => href = Some(property_text(reader)?),
            "href" => return Err(Error::WebDav("multiple hrefs in PROPFIND response".into())),
            "status" => status = Some(parse_status(&property_text(reader)?)?),
            "propstat" => {
                if let Some(found) = parse_propstat(reader)? {
                    properties.is_dir = properties.is_dir.or(found.is_dir);
                    properties.etag = properties.etag.take().or(found.etag);
                    properties.modified = properties.modified.take().or(found.modified);
                    properties.size = properties.size.take().or(found.size);
                }
            }
            _ => skip(reader, &tag)?,
        }
        Ok(())
    })?;

    let href = href.ok_or_else(|| Error::WebDav("PROPFIND response has no href".into()))?;
    let path = href_path(request, parent, &href, depth, windows_parent)?;
    if let Some(status) = status.filter(|status| !status.is_success()) {
        return Err(status_error("PROPFIND", &href, status));
    }
    let is_dir = properties
        .is_dir
        .ok_or_else(|| Error::WebDav(format!("PROPFIND {href} has no successful resourcetype")))?;
    let modified = properties
        .modified
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(httpdate::parse_http_date)
        .transpose()
        .map_err(remote_error)?;
    let size = if is_dir {
        0
    } else {
        properties
            .size
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(str::parse::<u64>)
            .transpose()
            .map_err(remote_error)?
            .unwrap_or_default()
    };
    Ok(RemoteEntry {
        path,
        is_dir,
        etag: properties.etag.filter(|tag| !tag.is_empty()),
        modified,
        size,
    })
}

fn parse_propstat(reader: &mut XmlReader<'_>) -> Result<Option<Properties>> {
    let mut status = None;
    let mut properties = Properties::default();
    children(reader, |reader, tag| {
        match tag.local_name().as_ref() {
            "status" => status = Some(parse_status(&property_text(reader)?)?),
            "prop" => {
                children(reader, |reader, tag| {
                    match tag.local_name().as_ref() {
                        "resourcetype" => {
                            let mut is_dir = false;
                            children(reader, |reader, tag| {
                                is_dir |= tag.local_name().as_ref() == "collection";
                                skip(reader, &tag)
                            })?;
                            properties.is_dir = Some(is_dir);
                        }
                        "getetag" => properties.etag = Some(property_text(reader)?),
                        "getlastmodified" => properties.modified = Some(property_text(reader)?),
                        "getcontentlength" => properties.size = Some(property_text(reader)?),
                        _ => skip(reader, &tag)?,
                    }
                    Ok(())
                })?;
            }
            _ => skip(reader, &tag)?,
        }
        Ok(())
    })?;
    let status = status.ok_or_else(|| Error::WebDav("PROPFIND propstat has no status".into()))?;
    Ok(status.is_success().then_some(properties))
}

fn parse_status(line: &str) -> Result<StatusCode> {
    let mut fields = line.split_ascii_whitespace();
    if fields
        .next()
        .is_some_and(|version| version.starts_with("HTTP/"))
    {
        if let Some(code) = fields.next() {
            return StatusCode::from_bytes(code.as_bytes()).map_err(remote_error);
        }
    }
    Err(Error::WebDav("invalid PROPFIND HTTP status line".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_listing_skips_internal_paths_and_reports_full_invalid_paths() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        fn entry(path: &str, is_dir: bool) -> String {
            let kind = if is_dir { "<collection/>" } else { "" };
            format!(
                "<response><href>{path}</href><propstat><prop><resourcetype>{kind}</resourcetype></prop>\
                 <status>HTTP/1.1 200 OK</status></propstat></response>"
            )
        }

        for bad in [None, Some("NUL.txt"), Some("a:b.md")] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/vault/", listener.local_addr().unwrap());
            let server = thread::spawn(move || {
                let root = [
                    entry("/vault/", true),
                    entry("/vault/.notepad/", true),
                    entry("/vault/Work/", true),
                    entry("/vault/.notepad-write-a:b", false),
                ]
                .concat();
                let mut work = [
                    entry("/vault/Work/", true),
                    entry("/vault/Work/.notepad-write-a:b", false),
                    entry("/vault/Work/note.md", false),
                ]
                .concat();
                if let Some(bad) = bad {
                    work.push_str(&entry(&format!("/vault/Work/{bad}"), false));
                }
                for (path, entries) in [("/vault/", root), ("/vault/Work/", work)] {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut request = Vec::new();
                    let mut byte = [0];
                    while !request.ends_with(b"\r\n\r\n") {
                        stream.read_exact(&mut byte).unwrap();
                        request.push(byte[0]);
                    }
                    assert!(request.starts_with(format!("PROPFIND {path} ").as_bytes()));
                    stream.read_exact(&mut [0; PROPERTIES.len()]).unwrap();
                    let body = format!("<multistatus xmlns=\"DAV:\">{entries}</multistatus>");
                    write!(
                        stream,
                        "HTTP/1.1 207 Multi-Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .unwrap();
                }
            });
            let remote = WebDavRemote::new(&url, "user", "password").unwrap();
            let result = remote.list_for_platform(&|_| {}, true);
            if let Some(bad) = bad {
                assert!(matches!(result, Err(Error::Invalid(message)) if
                    message.contains(&format!("\"Work/{bad}\""))));
            } else {
                let paths: Vec<_> = result
                    .unwrap()
                    .into_iter()
                    .map(|entry| entry.path)
                    .collect();
                assert_eq!(paths, ["Work", "Work/note.md"]);
            }
            server.join().unwrap();
        }
    }

    #[test]
    fn request_errors_keep_the_path_without_url_secrets() {
        let url =
            Url::parse("https://user:secret@dav.example/vault/note.md?token=private#fragment")
                .unwrap();
        let remote = WebDavRemote::new("https://dav.example/vault/", "user", "password").unwrap();
        let error = remote
            .client
            .get(url.clone())
            .header("x-invalid", "\n")
            .build()
            .unwrap_err()
            .with_url(url);
        let message = request_error(error).to_string();
        assert_eq!(message, "WebDAV: builder error for path (/vault/note.md)");
    }

    #[test]
    fn conditional_get_reuses_304_and_handles_changed_or_deleted_files() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/vault/", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for (expected_tag, response) in [
                (None, "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: 3\r\nConnection: close\r\n\r\nold"),
                (Some("v1"), "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n"),
                (Some("v1"), "HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Length: 3\r\nConnection: close\r\n\r\nnew"),
                (Some("v2"), "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.starts_with("get /vault/asset.bin "));
                match expected_tag {
                    Some(tag) => {
                        assert!(request.contains(&format!("if-none-match: \"{tag}\"\r\n")))
                    }
                    None => assert!(!request.contains("if-none-match:")),
                }
                stream.write_all(response.as_bytes()).unwrap();
            }
        });
        let remote = WebDavRemote::new(&url, "user", "password").unwrap();
        let first = remote.get("asset.bin").unwrap().unwrap();
        let unchanged = remote
            .get_cached("asset.bin", Some(first.clone()))
            .unwrap()
            .unwrap();
        assert_eq!(unchanged, first);
        let changed = remote
            .get_cached("asset.bin", Some(unchanged))
            .unwrap()
            .unwrap();
        assert_eq!(changed.bytes, b"new");
        assert_eq!(changed.etag.as_deref(), Some("\"v2\""));
        assert!(remote
            .get_cached("asset.bin", Some(changed))
            .unwrap()
            .is_none());
        server.join().unwrap();
    }

    #[test]
    fn parses_nextcloud_multistatus() {
        let url = collection_url("https://cloud.example/remote.php/dav/files/alice/Vault").unwrap();
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:response>
    <d:href>/remote.php/dav/files/alice/Vault/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/alice/Vault/%E7%AD%86%E8%A8%98%20%26%20draft.md</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype/>
        <oc:getetag>foreign property</oc:getetag>
        <d:getetag>&quot;file&#x2d;etag&quot;</d:getetag>
        <d:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</d:getlastmodified>
        <d:getcontentlength>42</d:getcontentlength>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
    <d:propstat>
      <d:prop><d:getetag/><d:getcontentlength/></d:prop>
      <d:status>HTTP/1.1 404 Not Found</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/alice/Vault/%E5%B0%88%E6%A1%88/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;
        let entries = parse_multistatus(xml, &url, 1, None).unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[""].is_dir);
        assert!(entries["專案"].is_dir);
        let note = &entries["筆記 & draft.md"];
        assert!(!note.is_dir);
        assert_eq!(note.etag.as_deref(), Some(r#""file-etag""#));
        assert_eq!(note.size, 42);
        assert_eq!(
            note.modified,
            Some(httpdate::parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT").unwrap())
        );
    }

    #[test]
    fn parses_apache_multistatus_with_absolute_hrefs() {
        let url = collection_url("https://dav.example/notes/").unwrap();
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:" xmlns:ns0="DAV:" xmlns:ns1="urn:apache">
<D:response>
<D:href>https://dav.example/notes/</D:href>
<D:propstat>
<D:prop><ns0:resourcetype><D:collection/></ns0:resourcetype></D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
<D:propstat>
<D:prop><ns0:getcontentlength/><ns0:getetag/></D:prop>
<D:status>HTTP/1.1 404 Not Found</D:status>
</D:propstat>
</D:response>
<D:response>
<D:href>https://dav.example/notes/%E6%B8%AC%E8%A9%A6.md</D:href>
<D:propstat>
<D:prop>
<ns0:resourcetype/>
<ns0:getetag>"41008-18-61aabc"</ns0:getetag>
<ns0:getcontentlength>24</ns0:getcontentlength>
</D:prop>
<D:status>HTTP/1.1 200 OK</D:status>
</D:propstat>
</D:response>
</D:multistatus>"#;
        let entries = parse_multistatus(xml, &url, 1, None).unwrap();
        assert!(entries[""].is_dir);
        assert_eq!(entries[""].etag, None);
        let note = &entries["測試.md"];
        assert_eq!(note.etag.as_deref(), Some(r#""41008-18-61aabc""#));
        assert_eq!(note.size, 24);
    }

    #[test]
    fn parses_unprefixed_relative_hrefs_and_rejects_out_of_scope_entries() {
        let url = collection_url("https://dav.example/notes/").unwrap();
        let xml = r#"<multistatus xmlns="DAV:">
  <response><href>./</href><propstat><prop><resourcetype><collection/></resourcetype></prop>
    <status>HTTP/1.1 200 OK</status></propstat></response>
  <response><href>./%E7%AD%86%E8%A8%98%20a&amp;b.md</href><propstat><prop><resourcetype/></prop>
    <status>HTTP/1.1 200 OK</status></propstat></response>
</multistatus>"#;
        for variant in [xml.to_owned(), xml.replace(r#" xmlns="DAV:""#, "")] {
            let entries = parse_multistatus(&variant, &url, 1, None).unwrap();
            assert!(entries[""].is_dir);
            assert!(!entries["筆記 a&b.md"].is_dir);
        }
        for href in [
            "https://other.example/notes/note.md",
            "blob:https://dav.example/notes/note.md",
            "/notes-other/note.md",
            "../note.md",
            "folder/note.md",
            "folder%2Fnote.md",
            "%FF",
        ] {
            let bad = xml.replace("./%E7%AD%86%E8%A8%98%20a&amp;b.md", href);
            assert!(parse_multistatus(&bad, &url, 1, None).is_err(), "{href}");
        }
        assert!(parse_multistatus(xml, &url, 0, None).is_err());
        assert!(parse_multistatus(&xml.replace("200 OK", "403 Forbidden"), &url, 1, None).is_err());
        assert!(parse_multistatus(&xml.replace("</multistatus>", ""), &url, 1, None).is_err());
    }

    #[test]
    fn joins_paths_by_encoding_each_segment() {
        let base = collection_url("https://dav.example/My%20Vault").unwrap();
        assert_eq!(base.as_str(), "https://dav.example/My%20Vault/");
        let url = path_url(&base, "專案 A/筆記 100%.md", false).unwrap();
        assert_eq!(
            url.as_str(),
            "https://dav.example/My%20Vault/%E5%B0%88%E6%A1%88%20A/%E7%AD%86%E8%A8%98%20100%25.md"
        );
        let collection = path_url(&base, "專案 A", true).unwrap();
        assert_eq!(
            collection.as_str(),
            "https://dav.example/My%20Vault/%E5%B0%88%E6%A1%88%20A/"
        );
        for path in ["../outside", "/absolute", "dir//note.md", ".notepad/base"] {
            assert!(path_url(&base, path, false).is_err());
        }
        assert!(collection_url("https://dav.example//").is_err());
    }

    #[test]
    fn builds_if_match_and_maps_failed_preconditions() {
        let remote = WebDavRemote::new("https://dav.example/notes", "user", "secret").unwrap();
        let url = path_url(&remote.base_url, "note.md", false).unwrap();
        let etag = r#""file-etag""#;
        let guarded = match_etag(remote.request(Method::PUT, &url), Some(etag))
            .build()
            .unwrap();
        assert_eq!(guarded.headers()[IF_MATCH].to_str().unwrap(), etag);
        let unguarded = match_etag(remote.request(Method::PUT, &url), None)
            .build()
            .unwrap();
        assert!(!unguarded.headers().contains_key(IF_MATCH));
        assert!(matches!(
            mutation_status("PUT", "note.md", StatusCode::PRECONDITION_FAILED, true),
            Err(Error::Changed(path)) if path == "note.md"
        ));
    }

    #[test]
    fn rejects_plain_http_for_non_loopback_hosts() {
        assert!(matches!(
            collection_url("http://example.com/dav/"),
            Err(Error::Invalid(_))
        ));
        assert!(collection_url("https://example.com/dav/").is_ok());
        assert!(collection_url("http://localhost:8080/dav/").is_ok());
        assert!(collection_url("http://127.0.0.1:8080/dav/").is_ok());
        assert!(collection_url("http://[::1]:8080/dav/").is_ok());
    }

    #[test]
    fn status_error_marks_auth_failures() {
        assert!(status_error("PROPFIND", "/dav/", StatusCode::UNAUTHORIZED).is_auth_failure());
        assert!(status_error("PROPFIND", "/dav/", StatusCode::FORBIDDEN).is_auth_failure());
        assert!(!status_error("PROPFIND", "/dav/", StatusCode::NOT_FOUND).is_auth_failure());
    }
}

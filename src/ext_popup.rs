//! Isolated extension action popup: its own window, webview, and `WebContext`.
//!
//! Extension HTML is never loaded in the chrome webview or the trusted
//! `oxide://` popup. Each popup serves files from `oxide-ext://<ext_id>/...`
//! with `<ext_id>` in the URL host so Windows maps each extension to a distinct
//! origin (`http://oxide-ext.<ext_id>/`).

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::http::{header, Request, Response, StatusCode};
use wry::{WebContext, WebView, WebViewBuilder};

use crate::extensions::inject::popup_api_shim;
use crate::extensions::manifest::is_safe_extension_relpath;
use crate::extensions::{is_safe_extension_id, ExtensionRecord};
use crate::popup::{self, CssRect, PopupPlacement};
use crate::webview::{self, EventSink, HostEvent};

/// Custom scheme for extension pages.
pub const EXT_SCHEME: &str = "oxide-ext";
/// CSP floor applied to every HTML response.
pub const EXT_CSP: &str = "default-src 'self'; script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none';";
/// Largest IPC payload accepted from an extension popup.
pub const MAX_EXT_IPC_BYTES: usize = 64 * 1024;
pub const MIN_POPUP_W: f64 = 200.0;
pub const MIN_POPUP_H: f64 = 100.0;
pub const MAX_POPUP_W: f64 = 800.0;
pub const MAX_POPUP_H: f64 = 600.0;

/// Commands accepted from an extension popup. `ext_id` is bound in Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", deny_unknown_fields)]
pub enum ExtIpcCommand {
    StorageGet {
        request_id: String,
        area: String,
        #[serde(default)]
        keys: Option<Value>,
    },
    StorageSet {
        request_id: String,
        area: String,
        items: Value,
    },
    StorageRemove {
        request_id: String,
        area: String,
        keys: Vec<String>,
    },
    StorageClear {
        request_id: String,
        area: String,
    },
    StorageBytesInUse {
        request_id: String,
        area: String,
        #[serde(default)]
        keys: Option<Value>,
    },
    TabsQuery {
        request_id: String,
        #[serde(default)]
        query: Option<Value>,
    },
    TabsCreate {
        request_id: String,
        url: String,
    },
    ActionSetBadge {
        #[serde(default)]
        request_id: Option<String>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        color: Option<Value>,
    },
    PopupResize {
        width: f64,
        height: f64,
    },
}

/// Parses one extension popup IPC message. Never panics.
pub fn parse_ext_ipc(raw: &str) -> Option<ExtIpcCommand> {
    if raw.len() > MAX_EXT_IPC_BYTES {
        tracing::warn!("ignoring oversized extension IPC message");
        return None;
    }
    match serde_json::from_str::<ExtIpcCommand>(raw) {
        Ok(cmd) => Some(cmd),
        Err(err) => {
            tracing::warn!(%err, "ignoring invalid extension IPC message");
            None
        }
    }
}

/// Start URL for an extension popup page.
pub fn popup_url(ext_id: &str, popup_path: &str) -> String {
    let path = popup_path.trim_start_matches('/');
    format!("{EXT_SCHEME}://{ext_id}/{path}")
}

/// True if `url` belongs to this extension's origin.
pub fn ext_navigation_allowed(url: &str, ext_id: &str) -> bool {
    ext_navigation_allowed_for(url, ext_id, cfg!(target_os = "windows"))
}

pub fn ext_navigation_allowed_for(url: &str, ext_id: &str, windows_map: bool) -> bool {
    let trimmed = url.trim();
    if trimmed.eq_ignore_ascii_case("about:blank") {
        return true;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let scheme = parsed.scheme();
    if scheme == EXT_SCHEME {
        return host == ext_id;
    }
    if windows_map && (scheme == "http" || scheme == "https") {
        return host == format!("{EXT_SCHEME}.{ext_id}");
    }
    false
}

/// True for any `oxide-ext` URL (including the Windows mapped host).
pub fn is_extension_scheme_url(url: &str) -> bool {
    is_extension_scheme_url_for(url, cfg!(any(windows, target_os = "android")))
}

pub fn is_extension_scheme_url_for(url: &str, allow_mapped: bool) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("oxide-ext://") {
        return true;
    }
    if !allow_mapped {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    parsed
        .host_str()
        .map(|h| {
            let h = h.to_ascii_lowercase();
            h == "oxide-ext" || h.starts_with("oxide-ext.")
        })
        .unwrap_or(false)
}

/// Serves one `oxide-ext://<ext_id>/...` request from the installed directory.
pub fn handle_ext_request(
    ext_id: &str,
    root: &Path,
    request: &Request<Vec<u8>>,
    shim: Option<&str>,
) -> Response<Cow<'static, [u8]>> {
    let uri = request.uri().to_string();
    let Some((host, path)) = parse_ext_uri(&uri) else {
        return ext_response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec(), false);
    };
    if host != ext_id || !is_safe_extension_id(ext_id) {
        return ext_response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec(), false);
    }
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "popup.html" } else { rel };
    if !is_safe_extension_relpath(rel) {
        return ext_response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec(), false);
    }
    let Some(mime) = allowed_mime(rel) else {
        return ext_response(
            StatusCode::FORBIDDEN,
            "text/plain",
            b"content type not allowed".to_vec(),
            false,
        );
    };
    let full = root.join(rel);
    let Ok(canon) = full.canonicalize() else {
        return ext_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec(), false);
    };
    let Ok(root_canon) = root.canonicalize() else {
        return ext_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec(), false);
    };
    if !canon.starts_with(&root_canon) || !canon.is_file() {
        return ext_response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec(), false);
    }
    if canon
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return ext_response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec(), false);
    }
    match std::fs::read(&canon) {
        Ok(mut bytes) => {
            let is_html = mime.starts_with("text/html");
            if is_html {
                if let Some(shim) = shim {
                    bytes = inject_shim_into_html(&bytes, shim);
                }
            }
            ext_response(StatusCode::OK, mime, bytes, is_html)
        }
        Err(_) => ext_response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec(), false),
    }
}

fn parse_ext_uri(uri: &str) -> Option<(String, String)> {
    let parsed = url::Url::parse(uri).ok()?;
    let scheme = parsed.scheme();
    let host = parsed.host_str()?.to_ascii_lowercase();
    if scheme == EXT_SCHEME {
        return Some((host, parsed.path().to_string()));
    }
    if scheme == "http" || scheme == "https" {
        if let Some(id) = host.strip_prefix("oxide-ext.") {
            return Some((id.to_string(), parsed.path().to_string()));
        }
    }
    None
}

fn allowed_mime(path: &str) -> Option<&'static str> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())?;
    Some(match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        _ => return None,
    })
}

fn inject_shim_into_html(bytes: &[u8], shim: &str) -> Vec<u8> {
    let html = String::from_utf8_lossy(bytes);
    let tag = format!("<script>{shim}</script>");
    if let Some(idx) = html.to_ascii_lowercase().find("<head>") {
        let mut out = String::new();
        out.push_str(&html[..idx + 6]);
        out.push_str(&tag);
        out.push_str(&html[idx + 6..]);
        out.into_bytes()
    } else {
        format!("{tag}{html}").into_bytes()
    }
}

fn ext_response(
    status: StatusCode,
    mime: &str,
    body: Vec<u8>,
    html: bool,
) -> Response<Cow<'static, [u8]>> {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CACHE_CONTROL, "no-cache");
    if html {
        builder = builder.header(header::CONTENT_SECURITY_POLICY, EXT_CSP);
    }
    builder
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// Owned extension popup. Drop `view` before `window` and `context`.
pub struct ExtensionPopup {
    pub view: WebView,
    pub window: Window,
    #[allow(dead_code)]
    context: WebContext,
    pub ext_id: String,
    #[allow(dead_code)]
    pub parent: WindowId,
    #[allow(dead_code)]
    cleanup_dir: Option<PopupDir>,
}

struct PopupDir(PathBuf);

impl Drop for PopupDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl ExtensionPopup {
    #[allow(clippy::too_many_arguments)]
    pub fn create<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        parent: &Window,
        parent_id: WindowId,
        rec: &ExtensionRecord,
        sink: std::sync::Arc<EventSink>,
        private: bool,
        background: (u8, u8, u8, u8),
        anchor: CssRect,
    ) -> Result<Self, String> {
        let popup_path = rec
            .manifest
            .action_popup
            .clone()
            .ok_or_else(|| "extension has no action popup".to_string())?;
        if !is_safe_extension_id(&rec.id) {
            return Err("invalid extension id".into());
        }

        let mut builder = WindowBuilder::new()
            .with_title(rec.manifest.name.clone())
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_inner_size(LogicalSize::new(360.0, 420.0))
            .with_background_color(background);

        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::WindowBuilderExtWindows;
            builder = builder.with_owner_window({
                use tao::platform::windows::WindowExtWindows;
                parent.hwnd()
            }).with_skip_taskbar(true);
        }
        #[cfg(target_os = "linux")]
        {
            use tao::platform::unix::{WindowBuilderExtUnix, WindowExtUnix};
            builder = builder
                .with_skip_taskbar(true)
                .with_transient_for(parent.gtk_window());
        }

        let window = builder
            .build(target)
            .map_err(|e| format!("could not create extension popup: {e}"))?;

        let dir = std::env::temp_dir().join(format!(
            "oxide-ext-popup-{}-{}-{:?}",
            std::process::id(),
            rec.id,
            parent_id
        ));
        let _ = std::fs::create_dir_all(&dir);
        let mut context = WebContext::new(Some(dir.clone()));

        let ext_id = rec.id.clone();
        let root = rec.install_path.clone();
        let shim = popup_api_shim(rec);
        let proto_id = ext_id.clone();
        let proto_root = root.clone();
        let proto_shim = shim.clone();
        let nav_id = ext_id.clone();
        let ipc_id = ext_id.clone();
        let ipc_sink = sink.clone();

        let start = popup_url(&ext_id, &popup_path);
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_custom_protocol(EXT_SCHEME.to_string(), move |_id, request| {
                handle_ext_request(&proto_id, &proto_root, &request, Some(&proto_shim))
            })
            .with_url(&start)
            .with_initialization_script(&shim)
            .with_navigation_handler(move |url: String| {
                let ok = ext_navigation_allowed(&url, &nav_id);
                if !ok {
                    tracing::warn!(%url, "blocked navigation in extension popup");
                }
                ok
            })
            .with_new_window_req_handler({
                let sink = sink.clone();
                move |url, _| {
                    if url.starts_with("http://") || url.starts_with("https://") {
                        sink(HostEvent::OpenInNewTab {
                            window: parent_id,
                            url,
                        });
                    } else {
                        tracing::warn!(%url, "blocked window.open from extension popup");
                    }
                    wry::NewWindowResponse::Deny
                }
            })
            .with_ipc_handler(move |req: Request<String>| {
                ipc_sink(HostEvent::ExtIpc {
                    window: parent_id,
                    ext_id: ipc_id.clone(),
                    body: req.body().clone(),
                });
            })
            .with_incognito(private)
            .with_background_color(background)
            .with_hotkeys_zoom(false)
            .with_devtools(cfg!(debug_assertions))
            .with_clipboard(true);

        let view = attach_ext_popup(&window, builder)
            .map_err(|e| format!("could not create extension popup webview: {e}"))?;
        webview::attach_popup_shortcuts(&view, parent_id);

        let mut popup = Self {
            view,
            window,
            context,
            ext_id,
            parent: parent_id,
            cleanup_dir: Some(PopupDir(dir)),
        };
        popup.show_near(parent, anchor);
        Ok(popup)
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn hide(&mut self) {
        self.window.set_visible(false);
        let _ = self.view.set_visible(false);
    }

    pub fn resize_clamped(&self, width: f64, height: f64) {
        let w = width.clamp(MIN_POPUP_W, MAX_POPUP_W);
        let h = height.clamp(MIN_POPUP_H, MAX_POPUP_H);
        self.window.set_inner_size(LogicalSize::new(w, h));
        let _ = self.view.set_bounds(wry::Rect {
            position: tao::dpi::LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(w, h).into(),
        });
    }

    pub fn eval(&self, script: &str) {
        if let Err(e) = self.view.evaluate_script(script) {
            tracing::debug!(error = %e, "extension popup eval failed");
        }
    }

    fn show_near(&mut self, parent: &Window, anchor: CssRect) {
        let scale = parent.scale_factor();
        let inner = parent
            .inner_position()
            .unwrap_or(PhysicalPosition::new(0, 0));
        let monitor = parent.current_monitor();
        let (mx, my, mw, mh) = if let Some(m) = monitor {
            let p = m.position();
            let s = m.size();
            (p.x, p.y, s.width, s.height)
        } else {
            (0, 0, 1920, 1080)
        };
        let css = CssRect::new(
            anchor.x,
            anchor.y,
            anchor.width.clamp(MIN_POPUP_W, MAX_POPUP_W),
            anchor.height.clamp(MIN_POPUP_H, MAX_POPUP_H),
        );
        let placed = popup::place_popup(PopupPlacement {
            inner_x: inner.x,
            inner_y: inner.y,
            scale,
            css,
            monitor_x: mx,
            monitor_y: my,
            monitor_w: mw,
            monitor_h: mh,
        });
        self.window
            .set_outer_position(PhysicalPosition::new(placed.screen.x, placed.screen.y));
        self.window.set_inner_size(PhysicalSize::new(
            placed.screen.width,
            placed.screen.height,
        ));
        let _ = self.view.set_visible(true);
        self.window.set_visible(true);
        let _ = self.view.focus();
    }
}

fn attach_ext_popup(window: &Window, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        if let Some(vbox) = window.default_vbox() {
            builder.build_gtk(vbox)
        } else {
            builder.build_gtk(window.gtk_window())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        builder.build(window)
    }
}

/// Reply script for a completed IPC request.
pub fn reply_script(request_id: &str, result: &Value, error: Option<&str>) -> String {
    let id = serde_json::to_string(request_id).unwrap_or_else(|_| "\"\"".into());
    let result = serde_json::to_string(result).unwrap_or_else(|_| "null".into());
    let error = match error {
        Some(e) => serde_json::to_string(e).unwrap_or_else(|_| "\"error\"".into()),
        None => "null".into(),
    };
    format!(
        "(function(){{try{{if(typeof window.__OXIDE_EXT_REPLY__==='function')window.__OXIDE_EXT_REPLY__({id},{result},{error});}}catch(e){{}}}})();"
    )
}

pub fn storage_changed_script(changes: &Value, area: &str) -> String {
    let changes = serde_json::to_string(changes).unwrap_or_else(|_| "{}".into());
    let area = serde_json::to_string(area).unwrap_or_else(|_| "\"local\"".into());
    format!(
        "(function(){{try{{if(typeof window.__OXIDE_EXT_STORAGE_CHANGED__==='function')window.__OXIDE_EXT_STORAGE_CHANGED__({changes},{area});}}catch(e){{}}}})();"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use wry::http::Request;

    #[test]
    fn navigation_is_pinned_to_extension_origin() {
        let id = "0123456789abcdef0123456789abcdef";
        assert!(ext_navigation_allowed_for(
            &format!("oxide-ext://{id}/popup.html"),
            id,
            false
        ));
        assert!(!ext_navigation_allowed_for(
            "oxide-ext://ffffffffffffffffffffffffffffffff/popup.html",
            id,
            false
        ));
        assert!(!ext_navigation_allowed_for("https://example.com/", id, false));
        assert!(!ext_navigation_allowed_for(
            &format!("http://oxide-ext.{id}/popup.html"),
            id,
            false
        ));
        assert!(ext_navigation_allowed_for(
            &format!("http://oxide-ext.{id}/popup.html"),
            id,
            true
        ));
        assert!(ext_navigation_allowed_for(
            &format!("https://oxide-ext.{id}/x"),
            id,
            true
        ));
    }

    #[test]
    fn parse_ext_ipc_enforces_cap_and_schema() {
        assert!(parse_ext_ipc(r#"{"cmd":"StorageGet","request_id":"1","area":"local"}"#).is_some());
        assert!(parse_ext_ipc(r#"{"cmd":"StorageGet","request_id":"1","area":"local","ext_id":"x"}"#).is_none());
        let big = format!(
            r#"{{"cmd":"StorageSet","request_id":"1","area":"local","items":{{"k":"{}"}}}}"#,
            "a".repeat(MAX_EXT_IPC_BYTES)
        );
        assert!(parse_ext_ipc(&big).is_none());
    }

    #[test]
    fn serves_files_with_csp_and_blocks_traversal() {
        let dir = std::env::temp_dir().join(format!("oxide-ext-serve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("popup.html"), b"<html><head></head><body>hi</body></html>").unwrap();
        std::fs::write(dir.join("app.js"), b"console.log(1)").unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        let req = Request::builder()
            .uri(format!("oxide-ext://{id}/popup.html"))
            .body(Vec::new())
            .unwrap();
        let resp = handle_ext_request(id, &dir, &req, Some("window.__shim=1;"));
        assert_eq!(resp.status(), StatusCode::OK);
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(csp.contains("default-src 'self'"));
        assert!(resp.headers().get("Access-Control-Allow-Origin").is_none());
        let body = String::from_utf8_lossy(resp.body());
        assert!(body.contains("window.__shim=1;"));

        let other = Request::builder()
            .uri("oxide-ext://ffffffffffffffffffffffffffffffff/popup.html")
            .body(Vec::new())
            .unwrap();
        let resp = handle_ext_request(id, &dir, &other, None);
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
        let bad = Request::builder()
            .uri(format!("oxide-ext://{id}/foo\\\\bar.html"))
            .body(Vec::new())
            .unwrap();
        let resp = handle_ext_request(id, &dir, &bad, None);
        assert_ne!(resp.status(), StatusCode::OK);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_scheme_detection() {
        assert!(is_extension_scheme_url_for("oxide-ext://abc/x", false));
        assert!(!is_extension_scheme_url_for("https://example.com/", false));
        assert!(is_extension_scheme_url_for(
            "http://oxide-ext.abc/x",
            true
        ));
        assert!(!is_extension_scheme_url_for("http://oxide-ext.abc/x", false));
    }
}

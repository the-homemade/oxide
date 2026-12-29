//! Window and multi-webview plumbing on top of \`tao\` + \`wry\`.
//!
//! Layout of one browser window:
//!
//! * The chrome webview is the only one with an IPC handler. It loads the UI through the
//!   \`oxide://\` custom protocol, which serves files from \`ui/\` and \`assets/\` only, adds a
//!   strict Content-Security-Policy, and its navigation handler refuses every URL that is not
//!   served by that protocol, so it can never load remote content.
//! * Each tab gets its own content webview, created **without** an IPC handler, so pages
//!   cannot call the browser's IPC. The chrome webview fills the whole window underneath;
//!   the active tab's webview is placed on top of the content area.
//! * When the active tab shows a built-in page (New Tab, Settings, ...) or the chrome opens a
//!   full-window overlay (Command Palette, Theme Editor, modal), content webviews are hidden
//!   and the chrome is visible in full. Toolbar popovers (Ad Blocker, `...` menu, password
//!   popover, context menus) keep the live page visible and stationary; a floating popup
//!   window paints the menu on top of the tab webview.
//! * The popup webview is trusted `oxide://` UI and may use IPC. Tab webviews still have no
//!   IPC handler.
//!
//! Platform notes:
//! * Windows: child webviews are attached with \`build_as_child\`.
//! * Linux: child webviews are put into a \`gtk::Fixed\` inside the tao window's default vbox,
//!   which works on both X11 and Wayland and lets \`set_bounds\` position them.
//! * macOS: child webviews are attached with \`build_as_child\` (not a target of the MVP).

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::http::{header, Request, Response, StatusCode};
use wry::{Rect, WebContext, WebView, WebViewBuilder};

use crate::brand::{BRAND_NAME, SCHEME};
use crate::layout::{self, LayoutInput, LayoutRect};

/// Height of the tab strip in CSS px.
pub const TAB_STRIP_HEIGHT: f64 = layout::TAB_STRIP_HEIGHT;
/// Height of the toolbar in CSS px.
pub const TOOLBAR_HEIGHT: f64 = layout::TOOLBAR_HEIGHT;
/// Height of the bookmarks bar in CSS px.
#[allow(dead_code)]
pub const BOOKMARKS_BAR_HEIGHT: f64 = layout::BOOKMARKS_BAR_HEIGHT;
/// Height of the find-in-page bar in CSS px.
#[allow(dead_code)]
pub const FIND_BAR_HEIGHT: f64 = layout::FIND_BAR_HEIGHT;
/// Default chrome height without the bookmarks bar.
pub const DEFAULT_CHROME_HEIGHT: f64 = TAB_STRIP_HEIGHT + TOOLBAR_HEIGHT;

/// Content-Security-Policy sent with every UI response.
pub const CHROME_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data:; font-src 'self' data:; connect-src 'self'; media-src 'none'; object-src 'none'; \
frame-src 'none'; base-uri 'none'; form-action 'none'";

// ---------------------------------------------------------------------------------------------
// Asset roots and the oxide:// protocol
// ---------------------------------------------------------------------------------------------

/// Where the UI files live on disk.
#[derive(Debug, Clone)]
pub struct AssetRoots {
    pub ui: PathBuf,
    pub assets: PathBuf,
}

impl AssetRoots {
    /// Finds the directory that contains \`ui/index.html\`: \`OXIDE_RESOURCE_DIR\`, then the
    /// current directory, then the executable's directory (and its parents, for dev builds),
    /// then the compile-time manifest directory.
    pub fn locate() -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(dir) = std::env::var("OXIDE_RESOURCE_DIR") {
            candidates.push(PathBuf::from(dir));
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.to_path_buf());
                if let Some(parent) = dir.parent() {
                    candidates.push(parent.to_path_buf());
                    if let Some(gp) = parent.parent() {
                        candidates.push(gp.to_path_buf());
                    }
                }
            }
        }
        candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        let root = candidates
            .iter()
            .find(|c| c.join("ui").join("index.html").is_file())
            .cloned()
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
        if !root.join("ui").join("index.html").is_file() {
            tracing::warn!(root = %root.display(), "ui/index.html not found; the browser UI will be blank");
        }
        tracing::debug!(root = %root.display(), "UI resource root");
        Self {
            ui: root.join("ui"),
            assets: root.join("assets"),
        }
    }
}

/// URL the chrome webview loads first.
pub fn chrome_start_url() -> String {
    format!("{SCHEME}://localhost/ui/index.html")
}

/// True on platforms where wry rewrites custom schemes to `http(s)://oxide.localhost/...`.
pub const fn maps_custom_scheme_to_localhost() -> bool {
    cfg!(any(windows, target_os = "android"))
}

/// Host used by the Windows/Android custom-scheme rewrite (`oxide.localhost`).
pub const INTERNAL_MAPPED_HOST: &str = "oxide.localhost";

/// Returns true if `url` is served by the internal `oxide` protocol.
///
/// Linux/macOS chrome and tabs accept only `oxide://...`. On Windows (and Android) wry
/// maps custom schemes to `http://oxide.localhost/...` (or https), so that exact host is
/// accepted there as well. Prefix matches such as `http://oxide.evil.example` are rejected
/// so ordinary tabs can visit legitimate `oxide.*` domains.
pub fn is_internal_scheme_url(url: &str) -> bool {
    is_internal_scheme_url_for(url, maps_custom_scheme_to_localhost())
}

/// Same as [`is_internal_scheme_url`], with the platform rewrite rule passed in for tests.
pub fn is_internal_scheme_url_for(url: &str, allow_localhost_rewrite: bool) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with(&format!("{SCHEME}://")) {
        return true;
    }
    if !allow_localhost_rewrite {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case(INTERNAL_MAPPED_HOST))
            .unwrap_or(false)
}

/// True when a tab must not navigate to `url` (`oxide://`, `oxide-ext://`, mapped hosts).
pub fn tab_navigation_blocked(url: &str) -> bool {
    is_internal_scheme_url(url) || crate::ext_popup::is_extension_scheme_url(url)
}

/// Navigation policy for the chrome webview: only internal pages may load.
pub fn chrome_navigation_allowed(url: &str) -> bool {
    let ok = is_internal_scheme_url(url) || url.trim().eq_ignore_ascii_case("about:blank");
    if !ok {
        tracing::warn!(%url, "blocked navigation in the browser UI webview");
    }
    ok
}

/// Extracts the path component from an internal-protocol request URI.
fn internal_path(uri: &str) -> Option<String> {
    let parsed = url::Url::parse(uri).ok()?;
    let scheme = parsed.scheme();
    let host = parsed.host_str().unwrap_or("");
    let mut path = parsed.path().to_string();
    match scheme {
        s if s == SCHEME => {
            // oxide://localhost/ui/index.html -> host "localhost"; oxide://settings -> host "settings"
            if host != "localhost" && !host.is_empty() {
                path = format!("/{host}{path}");
            }
        }
        "http" | "https" => {
            if !maps_custom_scheme_to_localhost()
                || !host.eq_ignore_ascii_case(INTERNAL_MAPPED_HOST)
            {
                return None;
            }
        }
        _ => return None,
    }
    Some(percent_decode(&path))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let v = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(v) = v {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("woff") => "font/woff",
        Some("woff2") => "font/woff2",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn response(status: StatusCode, mime: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_SECURITY_POLICY, CHROME_CSP)
        .header("X-Content-Type-Options", "nosniff")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

const INTERNAL_PAGES: &[&str] = &["newtab", "settings", "history", "bookmarks", "downloads"];

/// Resolves an internal path to a file inside \`ui/\` or \`assets/\`. Rejects traversal.
pub fn resolve_internal_file(roots: &AssetRoots, path: &str) -> Option<PathBuf> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let trimmed = path.trim_start_matches('/');
    let first = trimmed.split('/').next().unwrap_or("");
    let (base, rel): (&PathBuf, &str) = if trimmed.is_empty() || trimmed == "ui" {
        (&roots.ui, "index.html")
    } else if let Some(rest) = trimmed.strip_prefix("ui/") {
        (&roots.ui, if rest.is_empty() { "index.html" } else { rest })
    } else if let Some(rest) = trimmed.strip_prefix("assets/") {
        (&roots.assets, rest)
    } else if INTERNAL_PAGES.contains(&first) {
        (&roots.ui, "index.html")
    } else {
        // Bare file names such as /styles.css resolve inside ui/.
        (&roots.ui, trimmed)
    };
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    let full = base.join(rel_path);
    // Canonicalize to defeat symlinks pointing outside the roots.
    let canon = full.canonicalize().ok()?;
    let base_canon = base.canonicalize().ok()?;
    if !canon.starts_with(&base_canon) || !canon.is_file() {
        return None;
    }
    Some(canon)
}

/// Handles one \`oxide://\` request.
pub fn handle_internal_request(
    roots: &AssetRoots,
    request: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let uri = request.uri().to_string();
    let Some(path) = internal_path(&uri) else {
        return response(StatusCode::FORBIDDEN, "text/plain", b"forbidden".to_vec());
    };
    match resolve_internal_file(roots, &path) {
        Some(file) => match std::fs::read(&file) {
            Ok(bytes) => response(StatusCode::OK, mime_for(&file), bytes),
            Err(e) => {
                tracing::warn!(file = %file.display(), error = %e, "failed to read UI asset");
                response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec())
            }
        },
        None => {
            tracing::debug!(%uri, "internal asset not found or refused");
            response(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Keyboard shortcuts
// ---------------------------------------------------------------------------------------------

/// Browser shortcuts handled by the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    /// Ctrl+1 .. Ctrl+9
    SelectTabNumber(u8),
    Find,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    FocusAddressBar,
    Back,
    Forward,
    Reload,
    Bookmark,
    History,
    Downloads,
    Bookmarks,
    ToggleBookmarksBar,
    Settings,
    NewWindow,
    NewPrivateWindow,
    ToggleTabLayout,
    ToggleSplitView,
    ToggleReaderView,
    Passwords,
    CommandPalette,
}

/// Matches a key press given modifier state and a key name.
///
/// \`key\` is the lowercase key name: "t", "1", "tab", "f5", "arrowleft", "+", "=", "-", "0".
pub fn match_shortcut(ctrl: bool, shift: bool, alt: bool, key: &str) -> Option<Shortcut> {
    let key = key.to_lowercase();
    if ctrl && alt && !shift && key == "r" {
        return Some(Shortcut::ToggleReaderView);
    }
    if alt && !ctrl {
        return match key.as_str() {
            "arrowleft" | "left" => Some(Shortcut::Back),
            "arrowright" | "right" => Some(Shortcut::Forward),
            _ => None,
        };
    }
    if key == "f5" {
        return Some(Shortcut::Reload);
    }
    if !ctrl || alt {
        return None;
    }
    Some(match key.as_str() {
        "t" if shift => Shortcut::ReopenClosedTab,
        "t" => Shortcut::NewTab,
        "w" | "f4" if !shift || key == "w" => Shortcut::CloseTab,
        "tab" if shift => Shortcut::PrevTab,
        "tab" => Shortcut::NextTab,
        "f" => Shortcut::Find,
        "+" | "=" | "plus" | "equal" => Shortcut::ZoomIn,
        "-" | "_" | "minus" => Shortcut::ZoomOut,
        "0" | "kp_0" => Shortcut::ZoomReset,
        "l" => Shortcut::FocusAddressBar,
        "r" => Shortcut::Reload,
        "d" => Shortcut::Bookmark,
        "h" => Shortcut::History,
        "j" => Shortcut::Downloads,
        "o" if shift => Shortcut::Bookmarks,
        "b" if shift => Shortcut::ToggleBookmarksBar,
        "v" if shift => Shortcut::ToggleTabLayout,
        "s" if shift => Shortcut::ToggleSplitView,
        "p" if shift => Shortcut::Passwords,
        "k" if !shift => Shortcut::CommandPalette,
        "," | "comma" => Shortcut::Settings,
        "n" if shift => Shortcut::NewPrivateWindow,
        "n" => Shortcut::NewWindow,
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_digit() && k != "0" => {
            Shortcut::SelectTabNumber(k.as_bytes()[0] - b'0')
        }
        _ => return None,
    })
}

thread_local! {
    static CURRENT_MODIFIERS: std::cell::Cell<tao::keyboard::ModifiersState> =
        const { std::cell::Cell::new(tao::keyboard::ModifiersState::empty()) };
}

/// Remembers the current modifier state (tao delivers it separately from key presses).
pub fn set_modifiers(m: tao::keyboard::ModifiersState) {
    CURRENT_MODIFIERS.with(|c| c.set(m));
}

/// Matches a tao key event (used when the window receives the key).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn shortcut_from_tao(event: &tao::event::KeyEvent) -> Option<Shortcut> {
    use tao::keyboard::Key;
    let key = match event.logical_key {
        Key::Character(c) => c.to_string(),
        Key::Tab => "tab".to_string(),
        Key::ArrowLeft => "arrowleft".to_string(),
        Key::ArrowRight => "arrowright".to_string(),
        Key::F5 => "f5".to_string(),
        _ => return None,
    };
    let m = CURRENT_MODIFIERS.with(|m| m.get());
    match_shortcut(
        m.control_key() || m.super_key(),
        m.shift_key(),
        m.alt_key(),
        &key,
    )
}

// ---------------------------------------------------------------------------------------------
// Events from webviews to the app
// ---------------------------------------------------------------------------------------------

/// Events the webviews send back to the app.
#[derive(Debug, Clone)]
pub enum HostEvent {
    /// Raw IPC payload from the chrome webview of \`window\`.
    Ipc { window: WindowId, body: String },
    /// IPC from the trusted floating popup webview, tagged with the parent browser window.
    PopupIpc { window: WindowId, body: String },
    /// IPC from an isolated extension action popup. `ext_id` is bound in Rust.
    ExtIpc { window: WindowId, ext_id: String, body: String },
    PageLoad { window: WindowId, tab: u64, started: bool, url: String },
    /// A top-level navigation began or changed the top-level URL without
    /// loading a new document. Native signal only; tabs remain zero-IPC.
    #[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
    PageNavigation { window: WindowId, tab: u64 },
    TitleChanged { window: WindowId, tab: u64, title: String },
    Favicon { window: WindowId, tab: u64, href: String },
    /// A page asked to open a new window (target=_blank / window.open).
    OpenInNewTab { window: WindowId, url: String },
    DownloadStarted { window: WindowId, url: String, path: PathBuf },
    DownloadFinished { window: WindowId, url: String, path: Option<PathBuf>, success: bool },
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    Shortcut { window: WindowId, shortcut: Shortcut },
    /// Windows only: a request was blocked by the ad blocker.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    RequestBlocked { window: WindowId, tab: u64 },
    /// Combined cosmetic CSS (site-specific + generic class/id rules) for a tab.
    CosmeticCss { window: WindowId, tab: u64, css: String },
    /// Find-in-page match counts from the tab webview.
    FindResult { window: WindowId, query: String, active: u32, total: u32 },
    /// A tab webview received keyboard/mouse focus (used by split view).
    TabFocused { window: WindowId, tab: u64 },
    /// A tab navigated to the store-install sentinel URL (store page install button).
    StoreInstallRequested { window: WindowId, tab: u64, url: String },
    /// Reader extraction JSON from a tab webview.
    ReaderExtracted { window: WindowId, tab: u64, payload: String, generation: u64 },
    /// A tab webview asked for a context menu (right-click). Coordinates are
    /// window-relative logical pixels. Page strings are untrusted.
    PageContextMenu {
        window: WindowId,
        tab: u64,
        x: f64,
        y: f64,
        page_url: String,
        link_url: Option<String>,
        image_url: Option<String>,
        selection: String,
        editable: bool,
    },
    /// The user clicked, scrolled, or pressed a key inside a tab webview while a
    /// page context menu may be open.
    PageContextDismiss { window: WindowId },
}

pub type EventSink = dyn Fn(HostEvent) + Send + Sync + 'static;

/// Decides whether a request from a tab should be blocked. Arguments: request URL, source URL.
pub type BlockDecider = Arc<dyn Fn(&str, &str) -> bool + Send + Sync>;

/// Hooks for a tab's network requests.
#[derive(Clone, Default)]
pub struct RequestHooks {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub should_block: Option<BlockDecider>,
}

// ---------------------------------------------------------------------------------------------
// Window host
// ---------------------------------------------------------------------------------------------

/// Per-window native container.
///
/// Field order matters: on Linux the `gtk::Fixed` (and any child webviews owned by
/// the caller) must be dropped *before* the tao `Window`, otherwise GTK/X11 can
/// raise `BadDrawable` when a secondary window closes.
pub struct WindowHost {
    #[cfg(target_os = "linux")]
    fixed: gtk::Fixed,
    pub window: Window,
}

impl WindowHost {
    pub fn create<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        private: bool,
    ) -> Result<Self, String> {
        let title = if private {
            format!("{BRAND_NAME} (Private)")
        } else {
            BRAND_NAME.to_string()
        };
        let mut builder = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(1280.0, 820.0))
            .with_min_inner_size(LogicalSize::new(480.0, 320.0))
            .with_background_color(crate::themes::DEFAULT_BG_RGBA);
        if let Some(pos) = centered_window_position(target, 1280.0, 820.0) {
            builder = builder.with_position(pos);
        }
        let window = builder
            .build(target)
            .map_err(|e| format!("could not create window: {e}"))?;

        #[cfg(target_os = "linux")]
        let fixed = {
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            let fixed = gtk::Fixed::new();
            match window.default_vbox() {
                Some(vbox) => vbox.pack_start(&fixed, true, true, 0),
                None => window.gtk_window().add(&fixed),
            }
            fixed.show_all();
            fixed
        };

        Ok(Self {
            #[cfg(target_os = "linux")]
            fixed,
            window,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    /// Hides the native window before child webviews are dropped.
    pub fn prepare_close(&self) {
        self.window.set_visible(false);
        #[cfg(target_os = "linux")]
        {
            use gtk::prelude::*;
            self.fixed.hide();
        }
    }

    /// Inner size in logical pixels.
    pub fn logical_inner_size(&self) -> (f64, f64) {
        let size = self
            .window
            .inner_size()
            .to_logical::<f64>(self.window.scale_factor());
        (size.width, size.height)
    }

    fn attach(&self, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
        #[cfg(target_os = "linux")]
        {
            use wry::WebViewBuilderExtUnix;
            builder.build_gtk(&self.fixed)
        }
        #[cfg(not(target_os = "linux"))]
        {
            builder.build_as_child(&self.window)
        }
    }

    /// Applies the theme background to the native window so uncovered regions never flash white.
    pub fn set_background_color(&self, color: (u8, u8, u8, u8)) {
        self.window.set_background_color(Some(color));
    }

/// WebView2 browser arguments for every webview that shares a profile.
///
/// Keeps wry's defaults (`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`)
/// and adds Chromium's `--disable-extensions`, which makes
/// `ExtensionRegistrar` refuse to add extensions (`CanAddExtension` returns false).
#[cfg(target_os = "windows")]
pub const WINDOWS_BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-extensions";

/// Turns off WebView2's own browser-extension support for a webview builder.
///
/// * `AreBrowserExtensionsEnabled(false)` (the WebView2 default, set explicitly)
///   means new extensions cannot be added to the profile.
/// * `--disable-extensions` disables the Chromium extension system for the profile.
///
/// Every webview sharing a user-data folder must pass identical environment
/// options, so this is applied to both the chrome and tab builders (popups use
/// their own data folders).
#[cfg(target_os = "windows")]
fn disable_webview2_extensions(builder: WebViewBuilder) -> WebViewBuilder {
    use wry::WebViewBuilderExtWindows;
    builder
        .with_browser_extensions_enabled(false)
        .with_additional_browser_args(Self::WINDOWS_BROWSER_ARGS)
}

#[cfg(not(target_os = "windows"))]
fn disable_webview2_extensions(builder: WebViewBuilder) -> WebViewBuilder {
    builder
}

    /// Creates the chrome (browser UI) webview. Chrome and the floating popup are the
    /// only webviews with an IPC handler.
    pub fn build_chrome(
        &self,
        context: &mut WebContext,
        roots: AssetRoots,
        sink: Arc<EventSink>,
        window_id: WindowId,
        private: bool,
        background: (u8, u8, u8, u8),
    ) -> wry::Result<WebView> {
        let roots = Arc::new(roots);
        let builder = WebViewBuilder::new_with_web_context(context)
            .with_custom_protocol(SCHEME.to_string(), move |_id, request| {
                handle_internal_request(&roots, &request)
            })
            .with_url(chrome_start_url())
            .with_navigation_handler(|url: String| chrome_navigation_allowed(&url))
            .with_new_window_req_handler(|url, _| {
                tracing::warn!(%url, "blocked window.open from the browser UI");
                wry::NewWindowResponse::Deny
            })
            .with_ipc_handler(move |req: Request<String>| {
                sink(HostEvent::Ipc {
                    window: window_id,
                    body: req.body().clone(),
                });
            })
            // The chrome itself is part of the private session too, so nothing it caches is kept.
            .with_incognito(private)
            .with_background_color(background)
            .with_hotkeys_zoom(false)
            .with_devtools(cfg!(debug_assertions))
            .with_clipboard(true)
            .with_bounds(self.full_rect());
        // The chrome UI handles most shortcuts itself in JS (ui/chrome.js keydown
        // listener). Hooking those natively as well would run them twice (e.g. Ctrl+T
        // opening two tabs), so only shortcuts the UI does not handle are forwarded.
        let builder = Self::disable_webview2_extensions(builder);
        let view = self.attach(builder)?;
        #[cfg(target_os = "linux")]
        relax_child_size_request(&view);
        disable_default_context_menu(&view);
        platform::attach_chrome_shortcuts(&view, window_id);
        Ok(view)
    }

    /// Creates a content webview for a tab. **No IPC handler is attached.**
    #[allow(clippy::too_many_arguments)]
    pub fn build_tab(
        &self,
        context: &mut WebContext,
        tab: u64,
        url: &str,
        window_id: WindowId,
        private: bool,
        sink: Arc<EventSink>,
        hooks: RequestHooks,
        download_dir: PathBuf,
        background: (u8, u8, u8, u8),
        initialization_scripts: &[String],
    ) -> wry::Result<WebView> {
        self.build_tab_inner(
            context,
            tab,
            url,
            window_id,
            private,
            sink,
            hooks,
            download_dir,
            background,
            initialization_scripts,
            false,
        )
    }

    /// Creates a "View page source" tab webview that serves its document from
    /// memory through the oxide-src custom scheme. **No IPC handler is attached.**
    #[allow(clippy::too_many_arguments)]
    pub fn build_view_source_tab(
        &self,
        context: &mut WebContext,
        tab: u64,
        url: &str,
        window_id: WindowId,
        private: bool,
        sink: Arc<EventSink>,
        background: (u8, u8, u8, u8),
    ) -> wry::Result<WebView> {
        self.build_tab_inner(
            context,
            tab,
            url,
            window_id,
            private,
            sink,
            RequestHooks::default(),
            PathBuf::new(),
            background,
            &[],
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_tab_inner(
        &self,
        context: &mut WebContext,
        tab: u64,
        url: &str,
        window_id: WindowId,
        private: bool,
        sink: Arc<EventSink>,
        hooks: RequestHooks,
        download_dir: PathBuf,
        background: (u8, u8, u8, u8),
        initialization_scripts: &[String],
        view_source: bool,
    ) -> wry::Result<WebView> {
        // The token of this view-source tab's own document, so it can never
        // navigate to another view-source tab's document.
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd",
        ))]
        let view_source_scheme_registered =
            context.is_custom_protocol_registered(crate::context_menu::VIEW_SOURCE_SCHEME);
        let own_source_token = if view_source {
            crate::context_menu::view_source_token_from_url(url)
        } else {
            None
        };
        let s1 = sink.clone();
        let s2 = sink.clone();
        let s3 = sink.clone();
        let s4 = sink.clone();
        let s5 = sink.clone();
        let s6 = sink.clone();
        let mut builder = WebViewBuilder::new_with_web_context(context)
            .with_url(if url.is_empty() { "about:blank" } else { url })
            .with_incognito(private)
            .with_background_color(background)
            .with_hotkeys_zoom(true)
            .with_clipboard(true)
            .with_devtools(cfg!(debug_assertions))
            .with_navigation_handler(move |target| {
                if view_source {
                    // A view-source tab only ever shows its own in-memory document.
                    let allowed = (crate::context_menu::is_view_source_url(&target)
                        && own_source_token.is_some()
                        && crate::context_menu::view_source_token_from_url(&target) == own_source_token)
                        || target.trim().eq_ignore_ascii_case("about:blank");
                    if !allowed {
                        tracing::debug!(url = %target, "blocked navigation in a view-source tab");
                    }
                    return allowed;
                }
                // Store-page hook: the store's own install button navigates to a
                // sentinel URL. Cancel it and let the app decide (it checks the
                // tab's committed host and private state) whether to start the
                // normal store install flow. No IPC is used.
                if crate::extensions::store::is_store_install_sentinel(&target) {
                    s6(HostEvent::StoreInstallRequested {
                        window: window_id,
                        tab,
                        url: target,
                    });
                    return false;
                }
                // Pages must not navigate themselves into the internal UI origin
                // or an extension origin.
                let blocked = tab_navigation_blocked(&target)
                    || crate::context_menu::is_view_source_url(&target);
                if blocked {
                    tracing::warn!(url = %target, "blocked page navigation to internal or extension scheme");
                }
                !blocked
            });
        for script in initialization_scripts {
            builder = builder.with_initialization_script(script);
        }
        let mut builder = builder;
        if view_source {
            // On Linux wry registers custom schemes on the shared WebContext, so
            // registering oxide-src again for a second view-source tab fails with
            // "Duplicate custom protocol" and the tab stays blank. The scheme is
            // registered once per context there; its handler routes by token.
            // On Windows the handler is attached per webview, so every
            // view-source tab registers it.
            #[cfg(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd",
            ))]
            let register = !view_source_scheme_registered;
            #[cfg(not(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd",
            )))]
            let register = true;
            if register {
                builder = builder.with_custom_protocol(
                    crate::context_menu::VIEW_SOURCE_SCHEME.to_string(),
                    move |_id, request| crate::context_menu::handle_view_source_request(&request),
                );
            }
        }
        let builder = builder
            .with_on_page_load_handler(move |ev, url| {
                s1(HostEvent::PageLoad {
                    window: window_id,
                    tab,
                    started: matches!(ev, wry::PageLoadEvent::Started),
                    url,
                });
            })
            .with_document_title_changed_handler(move |title| {
                s2(HostEvent::TitleChanged { window: window_id, tab, title });
            })
            .with_new_window_req_handler(move |url, _| {
                s3(HostEvent::OpenInNewTab { window: window_id, url });
                wry::NewWindowResponse::Deny
            })
            .with_download_started_handler(move |url, path| {
                let raw = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "download".into());
                let name = crate::downloads::sanitize_filename(&raw);
                let dest = unique_download_path(&download_dir, std::ffi::OsStr::new(&name));
                s4(HostEvent::DownloadStarted { window: window_id, url, path: dest.clone() });
                *path = dest;
                true
            })
            .with_download_completed_handler(move |url, path, success| {
                if let Some(p) = path.as_ref() {
                    crate::downloads::release_download_path(p);
                }
                s5(HostEvent::DownloadFinished { window: window_id, url, path, success });
            })
            .with_visible(false)
            .with_bounds(self.content_rect(DEFAULT_CHROME_HEIGHT));
        let builder = Self::disable_webview2_extensions(builder);
        let view = self.attach(builder)?;
        #[cfg(target_os = "linux")]
        relax_child_size_request(&view);
        platform::attach_shortcuts(&view, window_id);
        platform::attach_tab_focus(&view, window_id, tab, sink.clone());
        platform::install_request_blocking(&view, tab, window_id, sink.clone(), hooks);
        platform::attach_tab_navigation(&view, window_id, tab, sink.clone());
        platform::attach_tab_context_menu(&view, window_id, tab, sink);
        Ok(view)
    }

    pub fn full_rect(&self) -> Rect {
        let (w, h) = self.logical_inner_size();
        Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(w.max(1.0), h.max(1.0)).into(),
        }
    }

    pub fn content_rect(&self, top: f64) -> Rect {
        self.content_rect_inset(top, 0.0)
    }

    pub fn content_rect_inset(&self, top: f64, left: f64) -> Rect {
        let (w, h) = self.logical_inner_size();
        Rect {
            position: LogicalPosition::new(left.max(0.0), top).into(),
            size: LogicalSize::new((w - left).max(1.0), (h - top).max(1.0)).into(),
        }
    }

    fn rect_from_layout(r: LayoutRect) -> Rect {
        Rect {
            position: LogicalPosition::new(r.x, r.y).into(),
            size: LogicalSize::new(r.width.max(1.0), r.height.max(1.0)).into(),
        }
    }

    /// Lays out the chrome and tab webviews.
    ///
    /// * \`show_content\`: the active tab shows a web page (otherwise the chrome shows a
    ///   built-in page and fills the window).
    /// * \`overlay\`: a chrome overlay is open. Full overlays hide tab webviews; toolbar
    ///   popovers leave the live page visible and stationary.
    #[allow(dead_code)]
    pub fn layout(
        &self,
        chrome: &WebView,
        tabs: &[(u64, &WebView)],
        active: Option<u64>,
        chrome_height: f64,
        show_content: bool,
        overlay: bool,
    ) {
        let (w, h) = self.logical_inner_size();
        self.layout_ex(
            chrome,
            tabs,
            LayoutInput {
                window_width: w,
                window_height: h,
                show_content,
                overlay,
                overlay_full: overlay,
                bookmarks_bar: false,
                find_open: false,
                ..LayoutInput::default()
            },
            chrome_height,
            active,
            None,
            false,
        );
    }

    /// Full layout including vertical sidebar and split panes.
    #[allow(clippy::too_many_arguments)]
    pub fn layout_ex(
        &self,
        chrome: &WebView,
        tabs: &[(u64, &WebView)],
        mut input: LayoutInput,
        chrome_height: f64,
        primary: Option<u64>,
        secondary: Option<u64>,
        reader_active: bool,
    ) {
        let (w, h) = self.logical_inner_size();
        input.window_width = w;
        input.window_height = h;
        input.reader_bar = reader_active;
        let mut computed = layout::compute_layout(input);
        if chrome_height > 0.0 && (chrome_height - computed.top_height).abs() > 0.5 {
            computed.top_height = chrome_height;
        }
        layout::apply_content_origin(&mut computed, &input, h);
        // Hide a pane's native webview for built-in pages or a full-window overlay.
        // Toolbar popovers float above the live page and never inset or hide it.
        // Reader View is per-pane: the other split pane must stay visible.
        let content_visible = input.show_content && !layout::hides_tab_webviews(&input);
        let _ = reader_active;
        // Chrome stays full-window on every layout so WebView2 never has to grow the
        // chrome HWND when a popover opens (that resize flashes white and clips menus).
        if let Err(e) = chrome.set_bounds(self.full_rect()) {
            tracing::debug!(error = %e, "chrome set_bounds failed");
        }
        for (id, view) in tabs {
            let is_primary = content_visible && Some(*id) == primary;
            let is_secondary = content_visible && Some(*id) == secondary;
            if is_primary {
                let _ = view.set_bounds(Self::rect_from_layout(computed.primary));
                let _ = view.set_visible(true);
                platform::raise_view(view);
            } else if is_secondary {
                if let Some(sec) = computed.secondary {
                    let _ = view.set_bounds(Self::rect_from_layout(sec));
                    let _ = view.set_visible(true);
                    platform::raise_view(view);
                } else {
                    let _ = view.set_visible(false);
                }
            } else {
                let _ = view.set_bounds(Self::rect_from_layout(computed.primary));
                let _ = view.set_visible(false);
            }
        }
    }
}

/// Centers a window on the primary monitor and clamps it so it cannot open off-screen.
pub fn centered_window_position<T>(
    target: &EventLoopWindowTarget<T>,
    width: f64,
    height: f64,
) -> Option<LogicalPosition<f64>> {
    let monitor = target
        .primary_monitor()
        .or_else(|| target.available_monitors().next())?;
    let scale = monitor.scale_factor().max(0.1);
    let mpos = monitor.position();
    let msize = monitor.size();
    let mon_x = mpos.x as f64 / scale;
    let mon_y = mpos.y as f64 / scale;
    let mon_w = msize.width as f64 / scale;
    let mon_h = msize.height as f64 / scale;
    let mut x = mon_x + ((mon_w - width) / 2.0);
    let mut y = mon_y + ((mon_h - height) / 2.0);
    let max_x = mon_x + (mon_w - width).max(0.0);
    let max_y = mon_y + (mon_h - height).max(0.0);
    x = x.clamp(mon_x, max_x);
    y = y.clamp(mon_y, max_y);
    Some(LogicalPosition::new(x, y))
}

/// Picks a non-existing path in `dir` after sanitizing `name`. Never returns a path
/// that already exists or is reserved by a parallel download. Creates `dir` if missing.
pub fn unique_download_path(dir: &Path, name: &std::ffi::OsStr) -> PathBuf {
    let sanitized = crate::downloads::sanitize_filename(&name.to_string_lossy());
    crate::downloads::allocate_download_path(dir, &sanitized)
}

/// JS run in a tab to discover its favicon; the result comes back through
/// \`evaluate_script_with_callback\` as a JSON string.
pub const FAVICON_PROBE_JS: &str = "(function(){try{var l=document.querySelector(\"link[rel~='icon'],link[rel='shortcut icon'],link[rel='apple-touch-icon']\");var h=l&&l.href?l.href:(location.origin&&location.origin!=='null'?location.origin+'/favicon.ico':'');return h||'';}catch(e){return '';}})()";

/// Find-in-page script. Returns JSON `{query, active, total}` via the script result.
pub fn find_script(query: &str, forward: bool) -> String {
    let q = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(function(){{
  var q={q};
  var forward={forward};
  if (window.__oxideFindQuery !== q) {{
    window.__oxideFindQuery = q;
    window.__oxideFindIndex = 0;
  }}
  function countMatches(text, query) {{
    if (!query) return 0;
    var hay = String(text || '').toLowerCase();
    var needle = String(query).toLowerCase();
    var n = 0, i = 0;
    while (needle && (i = hay.indexOf(needle, i)) !== -1) {{ n++; i += needle.length; }}
    return n;
  }}
  function collectText(root) {{
    var out = '';
    try {{
      var walker = (root.ownerDocument || document).createTreeWalker(root, NodeFilter.SHOW_TEXT, null);
      var node;
      while ((node = walker.nextNode())) {{
        if (node.parentElement && /^(SCRIPT|STYLE|NOSCRIPT)$/.test(node.parentElement.tagName)) continue;
        out += node.nodeValue || '';
      }}
    }} catch (e) {{}}
    return out;
  }}
  function countInWindow(win) {{
    var total = 0;
    try {{
      var doc = win.document;
      if (!doc) return 0;
      total += countMatches(collectText(doc.body || doc.documentElement), q);
      var frames = win.frames || [];
      for (var i = 0; i < frames.length; i++) {{
        try {{ total += countInWindow(frames[i]); }} catch (e) {{}}
      }}
    }} catch (e) {{}}
    return total;
  }}
  function findInWindow(win) {{
    try {{
      if (win.find(q, false, !forward, true, false, true, false)) return true;
    }} catch (e) {{}}
    try {{
      var frames = win.frames || [];
      for (var i = 0; i < frames.length; i++) {{
        try {{ if (findInWindow(frames[i])) return true; }} catch (e) {{}}
      }}
    }} catch (e) {{}}
    return false;
  }}
  var total = countInWindow(window);
  var found = q ? findInWindow(window) : false;
  var active = 0;
  if (found && total > 0) {{
    active = window.__oxideFindIndex || 0;
    if (!active) active = 1;
    else if (forward) active = active >= total ? 1 : active + 1;
    else active = active <= 1 ? total : active - 1;
    window.__oxideFindIndex = active;
  }} else {{
    window.__oxideFindIndex = 0;
  }}
  return JSON.stringify({{query:q, active:active, total:total, found:found}});
}})()"#,
        q = q,
        forward = if forward { "true" } else { "false" },
    )
}

/// Collects unique class names and ids from the page for generic cosmetic rules.
pub const COLLECT_CLASS_ID_JS: &str = r#"(function(){
  var classes = {}, ids = {}, n = 0;
  try {
    var all = document.querySelectorAll('[class],[id]');
    for (var i = 0; i < all.length && n < 4000; i++) {
      var el = all[i];
      if (el.id) { ids[el.id] = 1; n++; }
      if (el.classList) { for (var j = 0; j < el.classList.length; j++) { classes[el.classList[j]] = 1; n++; } }
    }
  } catch (e) {}
  return JSON.stringify({classes: Object.keys(classes), ids: Object.keys(ids)});
})()"#;

pub const FIND_CLEAR_JS: &str =
    "(function(){try{var s=window.getSelection();if(s){s.removeAllRanges();}}catch(e){}})();";

pub const STOP_JS: &str = "window.stop();";

/// Cosmetic CSS injection used on every platform after page load.
pub fn inject_cosmetic_css(view: &WebView, css: &str) {
    if css.trim().is_empty() {
        return;
    }
    let css_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
    let js = format!(
        "(function(){{var c={css_json};var s=document.getElementById('__oxide_cosmetic');\
if(!s){{s=document.createElement('style');s.id='__oxide_cosmetic';\
(document.head||document.documentElement).appendChild(s);}}s.textContent=c;}})();"
    );
    if let Err(e) = view.evaluate_script(&js) {
        tracing::debug!(error = %e, "cosmetic injection failed");
    }
}

// ---------------------------------------------------------------------------------------------
// Shortcut delivery from native webviews
// ---------------------------------------------------------------------------------------------

static SHORTCUT_SENDER: std::sync::OnceLock<Box<dyn Fn(WindowId, Shortcut) + Send + Sync>> =
    std::sync::OnceLock::new();

/// wry gives each child webview in the gtk::Fixed a size request equal to its
/// initial bounds. GTK treats that request as the window's minimum, so the
/// window cannot shrink below its starting size (1280x820, doubled again at
/// GDK_SCALE=2). Clearing the request lets the 480x320 minimum take effect.
#[cfg(target_os = "linux")]
fn relax_child_size_request(view: &WebView) {
    use gtk::prelude::*;
    use wry::WebViewExtUnix;
    view.webview().set_size_request(-1, -1);
}

/// Captures browser shortcuts inside the floating popup and delivers them to the parent window.
/// Turns off the engine's stock right-click menu on an Oxide-owned UI webview
/// (chrome, floating popup). Without this, WebView2 shows Edge's menu inside
/// Oxide's own dialogs. Text editing still works with keyboard shortcuts.
pub fn disable_default_context_menu(view: &WebView) {
    #[cfg(target_os = "windows")]
    {
        use wry::WebViewExtWindows;
        unsafe {
            let Ok(core) = view.webview().Settings() else { return };
            if let Err(e) = core.SetAreDefaultContextMenusEnabled(false) {
                tracing::debug!(error = %e, "could not disable default context menus");
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = view;
    }
}

pub fn attach_popup_shortcuts(view: &WebView, parent: WindowId) {
    platform::attach_shortcuts(view, parent);
}

/// Installs the callback used to deliver shortcuts captured inside webviews to the app.
pub fn set_shortcut_sender(f: impl Fn(WindowId, Shortcut) + Send + Sync + 'static) {
    let _ = SHORTCUT_SENDER.set(Box::new(f));
}

/// True for shortcuts that `ui/chrome.js` handles itself when the chrome has focus.
fn handled_by_chrome_js(s: Shortcut) -> bool {
    !matches!(
        s,
        Shortcut::ZoomIn
            | Shortcut::ZoomOut
            | Shortcut::ZoomReset
            | Shortcut::NewWindow
            | Shortcut::NewPrivateWindow
    )
}

fn deliver_shortcut(window: WindowId, s: Shortcut) -> bool {
    match SHORTCUT_SENDER.get() {
        Some(sender) => {
            sender(window, s);
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------------------------------------
/// Stops tracking a tab webview's native window for page-menu dismissal.
/// Call before dropping the view.
pub fn forget_tab_context_menu(view: &WebView) {
    #[cfg(target_os = "windows")]
    platform::forget_tab_hwnd(view);
    #[cfg(not(target_os = "windows"))]
    let _ = view;
}

/// Removes the native mouse hook used to dismiss page menus (Windows only).
pub fn unhook_tab_context_menu_mouse() {
    #[cfg(target_os = "windows")]
    platform::unhook_mouse_hook();
}

// Platform hooks
// ---------------------------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use gtk::prelude::*;
    use wry::WebViewExtUnix;

    pub fn raise_view(view: &WebView) {
        let widget = view.webview();
        if let Some(gdk_window) = widget.window() {
            gdk_window.raise();
        }
    }

    pub fn attach_chrome_shortcuts(view: &WebView, window: WindowId) {
        attach(view, window, true);
    }

    pub fn attach_shortcuts(view: &WebView, window: WindowId) {
        attach(view, window, false);
    }

    fn attach(view: &WebView, window: WindowId, chrome: bool) {
        let widget = view.webview();
        widget.connect_key_press_event(move |_, event| {
            use gtk::gdk::ModifierType;
            let state = event.state();
            let name = event.keyval().name().map(|n| n.to_string()).unwrap_or_default();
            let (key, iso_shift) = match name.as_str() {
                "ISO_Left_Tab" => ("tab".to_string(), true),
                "Left" => ("arrowleft".to_string(), false),
                "Right" => ("arrowright".to_string(), false),
                other => (other.to_string(), false),
            };
            let shift = iso_shift || state.contains(ModifierType::SHIFT_MASK);
            if let Some(shortcut) = match_shortcut(
                state.contains(ModifierType::CONTROL_MASK),
                shift,
                state.contains(ModifierType::MOD1_MASK),
                &key,
            ) {
                if !(chrome && handled_by_chrome_js(shortcut)) && deliver_shortcut(window, shortcut) {
                    return gtk::glib::Propagation::Stop;
                }
            }
            gtk::glib::Propagation::Proceed
        });
    }

    pub fn attach_tab_focus(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        let widget = view.webview();
        let focus_sink = sink.clone();
        widget.connect_focus_in_event(move |_, _| {
            focus_sink(HostEvent::TabFocused { window, tab });
            gtk::glib::Propagation::Proceed
        });
        widget.connect_button_press_event(move |_, _| {
            sink(HostEvent::TabFocused { window, tab });
            gtk::glib::Propagation::Proceed
        });
    }

    pub fn install_request_blocking(
        _view: &WebView,
        _tab: u64,
        _window_id: WindowId,
        _sink: Arc<EventSink>,
        _hooks: RequestHooks,
    ) {
        // wry exposes no per-request hook on WebKitGTK; cosmetic filtering is applied after load.
    }

    /// Reports native top-level navigations as soon as they start. wry's
    /// page-load events only arrive when the new document commits.
    pub fn attach_tab_navigation(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        use webkit2gtk::{LoadEvent, WebViewExt};
        let widget = view.webview();
        let load_sink = sink.clone();
        widget.connect_load_changed(move |_, event| {
            if matches!(event, LoadEvent::Started | LoadEvent::Redirected) {
                load_sink(HostEvent::PageNavigation { window, tab });
            }
        });
        // Same-document navigations (History API and fragments) change only
        // the URI and do not emit load-changed.
        widget.connect_uri_notify(move |_| {
            sink(HostEvent::PageNavigation { window, tab });
        });
    }

    /// Replaces the stock WebKitGTK context menu with the Oxide menu.
    pub fn attach_tab_context_menu(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        use webkit2gtk::{HitTestResultExt, WebViewExt};
        let widget = view.webview();
        let menu_widget = widget.clone();
        let menu_sink = sink.clone();
        // Invalidate an asynchronous selection probe if the document navigates
        // before the probe returns, so a menu from the old page cannot open.
        let menu_epoch = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let epoch_for_load = menu_epoch.clone();
        widget.connect_load_changed(move |_, event| {
            if matches!(event, webkit2gtk::LoadEvent::Started | webkit2gtk::LoadEvent::Committed) {
                epoch_for_load.set(epoch_for_load.get().wrapping_add(1));
            }
        });
        widget.connect_context_menu(move |wv, _menu, event, hit| {
            use javascriptcore::ValueExt;
            let (ox, oy) = menu_widget
                .toplevel()
                .and_then(|top| menu_widget.translate_coordinates(&top, 0, 0))
                .unwrap_or((0, 0));
            let (cx, cy) = event.coords().unwrap_or((12.0, 12.0));
            let link_url = if hit.context_is_link() {
                hit.link_uri().map(|u| u.to_string())
            } else {
                None
            };
            let image_url = if hit.context_is_image() {
                hit.image_uri().map(|u| u.to_string())
            } else {
                None
            };
            let editable = hit.context_is_editable();
            let page_url = wv.uri().map(|u| u.to_string()).unwrap_or_default();
            let x = ox as f64 + cx;
            let y = oy as f64 + cy;
            let probe_sink = menu_sink.clone();
            let opened_epoch = menu_epoch.get();
            let current_epoch = menu_epoch.clone();
            let emit = move |selection: String, probe_editable: bool| {
                if current_epoch.get() != opened_epoch {
                    return;
                }
                probe_sink(HostEvent::PageContextMenu {
                    window,
                    tab,
                    x,
                    y,
                    page_url: page_url.clone(),
                    link_url: link_url.clone(),
                    image_url: image_url.clone(),
                    selection,
                    editable: editable || probe_editable,
                });
            };
            // Selection text is not exposed by the hit test; ask the page.
            let fallback = std::rc::Rc::new(std::cell::RefCell::new(Some(emit)));
            let fallback_cb = fallback.clone();
            wv.run_javascript(
                crate::context_menu::SELECTION_PROBE_JS,
                None::<&webkit2gtk::gio::Cancellable>,
                move |result| {
                    let Some(emit) = fallback_cb.borrow_mut().take() else { return };
                    let mut selection = String::new();
                    let mut probe_editable = false;
                    if let Ok(js) = result {
                        if let Some(value) = js.js_value() {
                            let raw = value.to_str().to_string();
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                                selection = v.get("selection").and_then(|s| s.as_str()).unwrap_or("").to_string();
                                probe_editable = v.get("editable").and_then(|s| s.as_bool()).unwrap_or(false);
                            }
                        }
                    }
                    emit(selection, probe_editable);
                },
            );
            // If the selection probe never calls back (hung or crashed web
            // process), still show the menu without a selection.
            let fallback_timer = fallback.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(750), move || {
                if let Some(emit) = fallback_timer.borrow_mut().take() {
                    emit(String::new(), false);
                }
            });
            // Suppress the default WebKitGTK menu.
            true
        });
        // Any click or scroll inside the page dismisses an open page menu. The
        // right-click that opens the menu arrives before `context-menu`, so it is
        // harmless.
        let dismiss_sink = sink.clone();
        widget.connect_button_press_event(move |_, _| {
            dismiss_sink(HostEvent::PageContextDismiss { window });
            gtk::glib::Propagation::Proceed
        });
        let scroll_sink = sink.clone();
        widget.connect_scroll_event(move |_, _| {
            scroll_sink(HostEvent::PageContextDismiss { window });
            gtk::glib::Propagation::Proceed
        });
        let key_sink = sink;
        widget.connect_key_press_event(move |_, _| {
            key_sink(HostEvent::PageContextDismiss { window });
            gtk::glib::Propagation::Proceed
        });
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Environment, ICoreWebView2WebResourceRequest,
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
    };
    use webview2_com::{take_pwstr, AcceleratorKeyPressedEventHandler, WebResourceRequestedEventHandler};
    use windows::core::{w, PWSTR};
    use wry::WebViewExtWindows;

    thread_local! {
        static ENV: std::cell::RefCell<Option<ICoreWebView2Environment>> =
            const { std::cell::RefCell::new(None) };
    }

    pub fn raise_view(_view: &WebView) {
        // wry SetWindowPos uses SWP_NOZORDER; creation order keeps tabs above chrome.
    }

    pub fn attach_chrome_shortcuts(view: &WebView, window: WindowId) {
        attach_accel(view, window, true);
    }

    pub fn attach_shortcuts(view: &WebView, window: WindowId) {
        attach_accel(view, window, false);
    }

    pub fn attach_tab_focus(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        use webview2_com::FocusChangedEventHandler;
        let controller = view.controller();
        let handler = FocusChangedEventHandler::create(Box::new(move |_c, _args| {
            sink(HostEvent::TabFocused { window, tab });
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: COM event registration on the UI thread.
        if let Err(e) = unsafe { controller.add_GotFocus(&handler, &mut token) } {
            tracing::debug!(error = %e, "could not install tab focus handler");
        }
    }

    fn attach_accel(view: &WebView, window: WindowId, chrome: bool) {
        ENV.with(|e| *e.borrow_mut() = Some(view.environment()));
        let controller = view.controller();
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_c, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            // SAFETY: COM out-pointer to a local; called on the UI thread by WebView2.
            unsafe { args.KeyEventKind(&mut kind)? };
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }
            let mut vk = 0u32;
            // SAFETY: COM out-pointer to a local.
            unsafe { args.VirtualKey(&mut vk)? };
            if let Some(sc) = shortcut_from_vk(vk) {
                if !(chrome && handled_by_chrome_js(sc)) && deliver_shortcut(window, sc) {
                    // SAFETY: COM setter on a live args object.
                    unsafe { args.SetHandled(true)? };
                }
            }
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: COM event registration on the UI thread; WebView2 keeps the handler alive.
        if let Err(e) = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) } {
            tracing::warn!(error = %e, "could not install accelerator key handler");
        }
    }

    fn key_down(vk: u16) -> bool {
        // SAFETY: GetKeyState is a pure user32 query taking no pointers.
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk as i32) < 0 }
    }

    fn shortcut_from_vk(vk: u32) -> Option<Shortcut> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT};
        let ctrl = key_down(VK_CONTROL.0);
        let shift = key_down(VK_SHIFT.0);
        let alt = key_down(VK_MENU.0);
        let key = match vk {
            0x09 => "tab".to_string(),
            0x25 => "arrowleft".to_string(),
            0x27 => "arrowright".to_string(),
            0x74 => "f5".to_string(),
            0xBB | 0x6B => "=".to_string(),
            0xBD | 0x6D => "-".to_string(),
            0x30..=0x39 => ((b'0' + (vk - 0x30) as u8) as char).to_string(),
            0x60..=0x69 => ((b'0' + (vk - 0x60) as u8) as char).to_string(),
            0x41..=0x5A => ((b'a' + (vk - 0x41) as u8) as char).to_string(),
            0xBC => ",".to_string(),
            _ => return None,
        };
        match_shortcut(ctrl, shift, alt, &key)
    }

    fn read_pwstr(p: PWSTR) -> String {
        take_pwstr(p)
    }

    fn request_uri(req: &ICoreWebView2WebResourceRequest) -> Option<String> {
        let mut p = PWSTR::null();
        // SAFETY: valid out-pointer; WebView2 allocates with CoTaskMemAlloc and take_pwstr frees it.
        unsafe { req.Uri(&mut p) }.ok()?;
        Some(read_pwstr(p))
    }

    fn page_source(webview: &ICoreWebView2) -> String {
        let mut p = PWSTR::null();
        // SAFETY: valid out-pointer; freed by take_pwstr.
        if unsafe { webview.Source(&mut p) }.is_ok() {
            read_pwstr(p)
        } else {
            String::new()
        }
    }

    /// Installs WebView2 \`WebResourceRequested\` interception for ad blocking.
    pub fn install_request_blocking(
        view: &WebView,
        tab: u64,
        window_id: WindowId,
        sink: Arc<EventSink>,
        hooks: RequestHooks,
    ) {
        let Some(decider) = hooks.should_block.clone() else {
            return;
        };
        let webview = view.webview();
        ENV.with(|e| *e.borrow_mut() = Some(view.environment()));
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: COM getter on a live args object supplied by WebView2.
            let Ok(req) = (unsafe { args.Request() }) else {
                return Ok(());
            };
            let Some(uri) = request_uri(&req) else {
                return Ok(());
            };
            if is_internal_scheme_url(&uri) {
                return Ok(());
            }
            let source = sender.as_ref().map(page_source).unwrap_or_default();
            if decider(&uri, &source) {
                let env = ENV.with(|e| e.borrow().clone());
                if let Some(env) = env {
                    // SAFETY: COM call creating a response object owned by this thread.
                    let resp = unsafe {
                        env.CreateWebResourceResponse(None, 403, w!("Blocked by Oxide"), w!(""))
                    };
                    if let Ok(resp) = resp {
                        // SAFETY: COM setter on a live args object.
                        unsafe { args.SetResponse(&resp)? };
                    }
                }
                sink(HostEvent::RequestBlocked { window: window_id, tab });
            }
            Ok(())
        }));
        // SAFETY: COM registration on the UI thread that owns the webview; the handler is kept
        // alive by WebView2 until the webview is destroyed.
        let res = unsafe {
            webview
                .AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)
                .and_then(|_| {
                    let mut token = 0i64;
                    webview.add_WebResourceRequested(&handler, &mut token)
                })
        };
        if let Err(e) = res {
            tracing::warn!(error = %e, "could not install WebView2 request filter");
        }
    }

    // -------------------------------------------------------------------------------------
    // Custom page context menu (WebView2 ContextMenuRequested)
    // -------------------------------------------------------------------------------------

    struct TabHwnd {
        hwnd: isize,
        window: WindowId,
        sink: Arc<EventSink>,
    }

    thread_local! {
        static TAB_HWNDS: std::cell::RefCell<Vec<TabHwnd>> = const { std::cell::RefCell::new(Vec::new()) };
        static MOUSE_HOOK: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    }

    /// Forgets a tab's container window so the mouse hook never matches a
    /// closed (or later reused) HWND.
    pub fn forget_tab_hwnd(view: &WebView) {
        if let Some(hwnd) = controller_hwnd(view) {
            let key = hwnd.0 as isize;
            TAB_HWNDS.with(|t| t.borrow_mut().retain(|e| e.hwnd != key));
        }
    }

    /// Removes the thread mouse hook installed for page-menu dismissal.
    pub fn unhook_mouse_hook() {
        use windows::Win32::UI::WindowsAndMessaging::{HHOOK, UnhookWindowsHookEx};
        let h = MOUSE_HOOK.with(|c| c.replace(0));
        if h != 0 {
            // SAFETY: `h` is the hook handle returned by SetWindowsHookExW on this thread.
            let _ = unsafe { UnhookWindowsHookEx(HHOOK(h as *mut _)) };
        }
    }

    fn controller_hwnd(view: &WebView) -> Option<windows::Win32::Foundation::HWND> {
        let mut hwnd = windows::Win32::Foundation::HWND::default();
        // SAFETY: COM getter with a valid out-pointer.
        unsafe { view.controller().ParentWindow(&mut hwnd) }.ok()?;
        Some(hwnd)
    }

    fn pwstr_getter(
        f: impl FnOnce(*mut windows::core::PWSTR) -> windows::core::Result<()>,
    ) -> String {
        let mut p = windows::core::PWSTR::null();
        if f(&mut p).is_ok() {
            take_pwstr(p)
        } else {
            String::new()
        }
    }

    /// Reports native top-level navigations as soon as they start.
    pub fn attach_tab_navigation(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        use webview2_com::{NavigationStartingEventHandler, SourceChangedEventHandler};
        let core = view.webview();
        let nav_sink = sink.clone();
        let starting = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            if let Some(args) = args {
                let mut uri = windows::core::PWSTR::null();
                // SAFETY: the event arguments are valid during this callback.
                if unsafe { args.Uri(&mut uri) }.is_ok() {
                    let uri = webview2_com::CoTaskMemPWSTR::from(uri).to_string();
                    // The cancelled store-install sentinel is not a navigation.
                    if crate::extensions::store::is_store_install_sentinel(&uri) {
                        return Ok(());
                    }
                }
            }
            nav_sink(HostEvent::PageNavigation { window, tab });
            Ok(())
        }));
        let changed = SourceChangedEventHandler::create(Box::new(move |_, _| {
            sink(HostEvent::PageNavigation { window, tab });
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: registering callbacks on the live WebView2 control on its UI thread.
        if let Err(e) = unsafe { core.add_NavigationStarting(&starting, &mut token) } {
            tracing::warn!(error = %e, "could not observe navigation starts");
        }
        // SAFETY: as above.
        if let Err(e) = unsafe { core.add_SourceChanged(&changed, &mut token) } {
            tracing::warn!(error = %e, "could not observe URL changes");
        }
    }

    /// Replaces the stock WebView2 (Edge) context menu with the Oxide menu.
    pub fn attach_tab_context_menu(view: &WebView, window: WindowId, tab: u64, sink: Arc<EventSink>) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_11, COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND,
            COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE,
        };
        use webview2_com::ContextMenuRequestedEventHandler;
        use windows::core::Interface;
        use windows::Win32::Foundation::POINT;

        if let Some(hwnd) = controller_hwnd(view) {
            TAB_HWNDS.with(|t| {
                t.borrow_mut().push(TabHwnd { hwnd: hwnd.0 as isize, window, sink: sink.clone() })
            });
            install_mouse_hook();
        }

        let controller = view.controller();
        let core = view.webview();
        let Ok(core11) = core.cast::<ICoreWebView2_11>() else {
            tracing::warn!("WebView2 runtime too old for ContextMenuRequested; keeping default menu");
            return;
        };
        let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else { return Ok(()) };
            // Suppress the default Edge menu no matter what happens below.
            // SAFETY: COM setter on live args.
            unsafe { args.SetHandled(true)? };

            let mut pt = POINT::default();
            // SAFETY: COM getter with a valid out-pointer.
            let _ = unsafe { args.Location(&mut pt) };
            let mut scale = 1.0f64;
            // SAFETY: COM getter with a valid out-pointer.
            if let Ok(c3) = controller.cast::<webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller3>() {
                let mut s = 0.0f64;
                if unsafe { c3.RasterizationScale(&mut s) }.is_ok() && s > 0.0 {
                    scale = s;
                }
            }
            let mut bounds = windows::Win32::Foundation::RECT::default();
            // SAFETY: COM getter with a valid out-pointer.
            let _ = unsafe { controller.Bounds(&mut bounds) };
            let x = (bounds.left + pt.x) as f64 / scale;
            let y = (bounds.top + pt.y) as f64 / scale;

            let mut link_url = None;
            let mut image_url = None;
            let mut selection = String::new();
            let mut editable = false;
            let mut page_url = String::new();
            // SAFETY: COM getters on the live target object.
            unsafe {
                if let Ok(target) = args.ContextMenuTarget() {
                    let mut flag = windows::core::BOOL::default();
                    if target.IsEditable(&mut flag).is_ok() {
                        editable = flag.as_bool();
                    }
                    page_url = pwstr_getter(|p| target.PageUri(p));
                    let mut has = windows::core::BOOL::default();
                    if target.HasLinkUri(&mut has).is_ok() && has.as_bool() {
                        link_url = Some(pwstr_getter(|p| target.LinkUri(p)));
                    }
                    let mut kind = COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND::default();
                    let _ = target.Kind(&mut kind);
                    let mut has_src = windows::core::BOOL::default();
                    if kind == COREWEBVIEW2_CONTEXT_MENU_TARGET_KIND_IMAGE
                        && target.HasSourceUri(&mut has_src).is_ok()
                        && has_src.as_bool()
                    {
                        image_url = Some(pwstr_getter(|p| target.SourceUri(p)));
                    }
                    let mut has_sel = windows::core::BOOL::default();
                    if target.HasSelection(&mut has_sel).is_ok() && has_sel.as_bool() {
                        selection = pwstr_getter(|p| target.SelectionText(p));
                    }
                }
            }
            sink(HostEvent::PageContextMenu {
                window,
                tab,
                x,
                y,
                page_url,
                link_url,
                image_url,
                selection,
                editable,
            });
            Ok(())
        }));
        let mut token = 0i64;
        // SAFETY: COM event registration on the UI thread.
        if let Err(e) = unsafe { core11.add_ContextMenuRequested(&handler, &mut token) } {
            tracing::warn!(error = %e, "could not install custom context menu");
        }
    }

    /// Thread mouse hook: dismisses an open page menu when the user clicks or
    /// scrolls inside a tab webview (the page keeps focus semantics otherwise).
    fn install_mouse_hook() {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_MOUSE};
        if MOUSE_HOOK.with(|h| h.get()) != 0 {
            return;
        }
        // SAFETY: installing a thread-local hook (dwThreadId = current thread) needs no module.
        let thread = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        match unsafe { SetWindowsHookExW(WH_MOUSE, Some(mouse_hook_proc), None, thread) } {
            Ok(h) => MOUSE_HOOK.with(|c| c.set(h.0 as isize)),
            Err(e) => tracing::debug!(error = %e, "could not install mouse hook"),
        }
    }

    unsafe extern "system" fn mouse_hook_proc(
        code: i32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::CallNextHookEx;
        // A panic must never unwind across the FFI boundary.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            mouse_hook_dismiss(code, wparam, lparam);
        }));
        // SAFETY: chaining to the next hook.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    fn mouse_hook_dismiss(
        code: i32,
        wparam: windows::Win32::Foundation::WPARAM,
        lparam: windows::Win32::Foundation::LPARAM,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::{
            IsChild, MOUSEHOOKSTRUCT, WM_LBUTTONDOWN, WM_MBUTTONDOWN,
            WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_XBUTTONDOWN,
        };
        if code >= 0 && lparam.0 != 0 {
            let msg = wparam.0 as u32;
            if matches!(
                msg,
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL
            ) {
                // SAFETY: for WH_MOUSE, lparam points to a MOUSEHOOKSTRUCT.
                let info = unsafe { &*(lparam.0 as *const MOUSEHOOKSTRUCT) };
                let target = info.hwnd;
                let hit = TAB_HWNDS.with(|t| {
                    t.borrow()
                        .iter()
                        .find(|e| {
                            let parent = windows::Win32::Foundation::HWND(e.hwnd as *mut _);
                            parent == target || unsafe { IsChild(parent, target) }.as_bool()
                        })
                        .map(|e| (e.window, e.sink.clone()))
                });
                if let Some((window, sink)) = hit {
                    sink(HostEvent::PageContextDismiss { window });
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
mod platform {
    use super::*;

    pub fn raise_view(_view: &WebView) {}

    pub fn attach_chrome_shortcuts(_view: &WebView, _window: WindowId) {}

    pub fn attach_shortcuts(_view: &WebView, _window: WindowId) {
        tracing::debug!("keyboard shortcuts inside webviews are not wired on this OS");
    }

    pub fn attach_tab_focus(_view: &WebView, _window: WindowId, _tab: u64, _sink: Arc<EventSink>) {}

    pub fn install_request_blocking(
        _view: &WebView,
        _tab: u64,
        _window_id: WindowId,
        _sink: Arc<EventSink>,
        _hooks: RequestHooks,
    ) {
    }

    pub fn attach_tab_context_menu(_view: &WebView, _window: WindowId, _tab: u64, _sink: Arc<EventSink>) {}

    pub fn attach_tab_navigation(_view: &WebView, _window: WindowId, _tab: u64, _sink: Arc<EventSink>) {}
}

/// True when requests can be blocked before they load on this platform.
pub const fn request_blocking_supported() -> bool {
    cfg!(target_os = "windows")
}

/// Logs once whether request blocking is available on this platform.
pub fn log_blocking_support() {
    if request_blocking_supported() {
        tracing::info!("ad blocker: request blocking via WebView2 WebResourceRequested is enabled");
    } else {
        tracing::warn!(
            "ad blocker: request blocking before load is only implemented on Windows (WebView2) in the MVP; \
             on this OS only cosmetic (element-hiding) rules are applied by script injection"
        );
    }
}

/// Shows the engine's native "Save as" dialog for a tab, when available.
/// Returns false when the platform has no such dialog (callers fall back to
/// saving the page HTML themselves).
#[cfg(target_os = "windows")]
pub fn show_native_save_as(view: &WebView) -> bool {
    use wry::WebViewExtWindows;
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_25;
    use webview2_com::ShowSaveAsUICompletedHandler;
    use windows::core::Interface;
    let Ok(wv) = view.webview().cast::<ICoreWebView2_25>() else {
        return false;
    };
    let handler = ShowSaveAsUICompletedHandler::create(Box::new(|result, _status| {
        if let Err(e) = result {
            tracing::debug!(error = %e, "Save As UI failed");
        }
        Ok(())
    }));
    // SAFETY: COM call on the UI thread that owns the webview.
    unsafe { wv.ShowSaveAsUI(&handler) }.is_ok()
}

/// See the Windows version.
#[cfg(not(target_os = "windows"))]
pub fn show_native_save_as(_view: &WebView) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_navigation_policy() {
        assert!(chrome_navigation_allowed("oxide://localhost/ui/index.html"));
        assert!(chrome_navigation_allowed("about:blank"));
        assert!(!chrome_navigation_allowed("https://example.com/"));
        assert!(!chrome_navigation_allowed("file:///etc/passwd"));
        assert!(!chrome_navigation_allowed("http://example.org/"));
        assert!(!chrome_navigation_allowed("javascript:alert(1)"));
        assert!(!chrome_navigation_allowed("data:text/html,hi"));
        assert!(!chrome_navigation_allowed("http://oxide.evil.example/ui/index.html"));
        assert!(!chrome_navigation_allowed("https://oxide.localhost.attacker.test/"));
        if maps_custom_scheme_to_localhost() {
            assert!(chrome_navigation_allowed("http://oxide.localhost/ui/index.html"));
            assert!(chrome_navigation_allowed("https://oxide.localhost/ui/index.html"));
        } else {
            assert!(!chrome_navigation_allowed("http://oxide.localhost/ui/index.html"));
            assert!(!chrome_navigation_allowed("https://oxide.localhost/ui/index.html"));
        }
    }

    #[test]
    fn internal_scheme_url_requires_exact_mapped_host() {
        assert!(is_internal_scheme_url_for("oxide://settings", false));
        assert!(is_internal_scheme_url_for("oxide://localhost/ui/index.html", false));
        assert!(!is_internal_scheme_url_for("http://oxide.localhost/ui/index.html", false));
        assert!(!is_internal_scheme_url_for("https://oxide.localhost/x", false));
        assert!(!is_internal_scheme_url_for("http://oxide.example/", false));
        assert!(!is_internal_scheme_url_for("https://oxide.computer/", false));

        assert!(is_internal_scheme_url_for("http://oxide.localhost/ui/index.html", true));
        assert!(is_internal_scheme_url_for("https://oxide.localhost/assets/logo.svg", true));
        assert!(!is_internal_scheme_url_for("http://oxide.localhost.evil.test/", true));
        assert!(!is_internal_scheme_url_for("http://oxide.settings/", true));
        assert!(!is_internal_scheme_url_for("http://not-oxide.localhost/", true));
        assert!(!is_internal_scheme_url_for("http://oxide.example/", true));
    }

    #[test]
    fn tab_webviews_have_no_ipc_handler() {
        let src = include_str!("webview.rs");
        let start = src
            .find("pub fn build_tab(")
            .expect("build_tab must exist");
        let rest = &src[start..];
        let end = rest
            .find("\n    pub fn full_rect(")
            .expect("build_tab must be followed by full_rect");
        let body = &rest[..end];
        assert!(
            !body.contains("with_ipc_handler"),
            "build_tab must remain strictly zero-IPC"
        );
        assert!(body.contains("with_initialization_script"));
        assert!(body.contains("tab_navigation_blocked"));
    }

    #[test]
    fn tabs_cannot_navigate_to_extension_origins() {
        assert!(tab_navigation_blocked("oxide://settings"));
        assert!(tab_navigation_blocked("oxide-ext://0123456789abcdef0123456789abcdef/popup.html"));
        assert!(!tab_navigation_blocked("https://example.com/"));
        if maps_custom_scheme_to_localhost() {
            assert!(tab_navigation_blocked(
                "http://oxide-ext.0123456789abcdef0123456789abcdef/popup.html"
            ));
        }
    }

    #[test]
    fn internal_paths_are_extracted() {
        assert_eq!(internal_path("oxide://localhost/ui/index.html").as_deref(), Some("/ui/index.html"));
        assert_eq!(internal_path("oxide://settings").as_deref(), Some("/settings"));
        assert_eq!(internal_path("https://example.com/x"), None);
        assert_eq!(internal_path("http://oxide.evil.example/ui/index.html"), None);
        if maps_custom_scheme_to_localhost() {
            assert_eq!(
                internal_path("http://oxide.localhost/assets/logo.svg").as_deref(),
                Some("/assets/logo.svg")
            );
        } else {
            assert_eq!(internal_path("http://oxide.localhost/assets/logo.svg"), None);
        }
    }

    #[test]
    fn serves_ui_and_blocks_traversal() {
        let roots = AssetRoots::locate();
        if !roots.ui.join("index.html").is_file() {
            return;
        }
        assert!(resolve_internal_file(&roots, "/ui/index.html").is_some());
        assert!(resolve_internal_file(&roots, "/settings").is_some());
        assert!(resolve_internal_file(&roots, "/ui/../../Cargo.toml").is_none());
        assert!(resolve_internal_file(&roots, "/assets/../Cargo.toml").is_none());
        assert!(resolve_internal_file(&roots, "/../Cargo.toml").is_none());
        assert!(resolve_internal_file(&roots, "/ui/..%2f..%2fCargo.toml").is_none());
    }

    #[test]
    fn shortcuts() {
        assert_eq!(match_shortcut(true, false, false, "t"), Some(Shortcut::NewTab));
        assert_eq!(match_shortcut(true, true, false, "t"), Some(Shortcut::ReopenClosedTab));
        assert_eq!(match_shortcut(true, true, false, "T"), Some(Shortcut::ReopenClosedTab));
        assert_eq!(match_shortcut(true, false, false, "w"), Some(Shortcut::CloseTab));
        assert_eq!(match_shortcut(true, false, false, "Tab"), Some(Shortcut::NextTab));
        assert_eq!(match_shortcut(true, true, false, "tab"), Some(Shortcut::PrevTab));
        assert_eq!(match_shortcut(true, false, false, "3"), Some(Shortcut::SelectTabNumber(3)));
        assert_eq!(match_shortcut(true, false, false, "9"), Some(Shortcut::SelectTabNumber(9)));
        assert_eq!(match_shortcut(true, true, false, "="), Some(Shortcut::ZoomIn));
        assert_eq!(match_shortcut(true, false, false, "+"), Some(Shortcut::ZoomIn));
        assert_eq!(match_shortcut(true, false, false, "-"), Some(Shortcut::ZoomOut));
        assert_eq!(match_shortcut(true, false, false, "0"), Some(Shortcut::ZoomReset));
        assert_eq!(match_shortcut(true, false, false, "l"), Some(Shortcut::FocusAddressBar));
        assert_eq!(match_shortcut(true, false, false, "f"), Some(Shortcut::Find));
        assert_eq!(match_shortcut(true, true, false, "o"), Some(Shortcut::Bookmarks));
        assert_eq!(match_shortcut(true, true, false, "b"), Some(Shortcut::ToggleBookmarksBar));
        assert_eq!(match_shortcut(true, false, false, ","), Some(Shortcut::Settings));
        assert_eq!(match_shortcut(false, false, true, "arrowleft"), Some(Shortcut::Back));
        assert_eq!(match_shortcut(false, false, true, "ArrowRight"), Some(Shortcut::Forward));
        assert_eq!(match_shortcut(false, false, false, "F5"), Some(Shortcut::Reload));
        assert_eq!(match_shortcut(false, false, false, "t"), None);
        assert_eq!(match_shortcut(true, true, false, "v"), Some(Shortcut::ToggleTabLayout));
        assert_eq!(match_shortcut(true, true, false, "s"), Some(Shortcut::ToggleSplitView));
        assert_eq!(match_shortcut(true, false, true, "r"), Some(Shortcut::ToggleReaderView));
        assert_eq!(match_shortcut(true, false, false, "r"), Some(Shortcut::Reload));
        assert_eq!(match_shortcut(true, true, false, "p"), Some(Shortcut::Passwords));
        assert_eq!(match_shortcut(true, false, false, "p"), None);
        assert_eq!(match_shortcut(true, false, false, "k"), Some(Shortcut::CommandPalette));
        assert_eq!(match_shortcut(true, true, false, "k"), None);
    }

    #[test]
    fn download_names_do_not_overwrite() {
        let dir = std::env::temp_dir().join(format!("oxide-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        let p = unique_download_path(&dir, std::ffi::OsStr::new("a.txt"));
        assert_eq!(p.file_name().unwrap(), "a (1).txt");
        let sneaky = unique_download_path(&dir, std::ffi::OsStr::new("../../etc/passwd"));
        assert_eq!(sneaky.file_name().unwrap(), "passwd");
        assert_eq!(sneaky.parent().unwrap(), dir.as_path());
        crate::downloads::release_download_path(&p);
        crate::downloads::release_download_path(&sneaky);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unique_download_path_creates_missing_directory() {
        let dir = std::env::temp_dir().join(format!("oxide-dl-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!dir.exists());
        let p = unique_download_path(&dir, std::ffi::OsStr::new("fresh.txt"));
        assert!(dir.is_dir());
        assert_eq!(p, dir.join("fresh.txt"));
        crate::downloads::release_download_path(&p);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn find_script_returns_counts() {
        let js = find_script("leaf", true);
        assert!(js.contains("leaf"));
        assert!(js.contains("total"));
        assert!(js.contains(".find("));
        assert!(js.contains("__oxideFindQuery"));
        assert!(js.contains("frames"));
        assert!(js.contains("collectText"));
    }
}


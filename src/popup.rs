//! Floating popup layer for toolbar popovers and tab context menus.
//!
//! Native tab webviews sit on top of the chrome, so menus drawn in the chrome
//! cannot paint over a live page. Each browser window owns a pre-warmed,
//! borderless popup `tao` window with a trusted `oxide://` wry webview. The
//! popup floats above the tab webview with no page shift.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Window, WindowBuilder, WindowId};
use wry::{WebContext, WebView, WebViewBuilder};

use crate::brand::SCHEME;
use crate::ipc::SecretString;
use crate::webview::{self, AssetRoots, EventSink, HostEvent};

/// Extra CSS pixels around menus so box-shadows are not clipped.
#[cfg_attr(not(test), allow(dead_code))]
pub const POPUP_SHADOW_PAD: f64 = 48.0;
/// Smallest popup edge in CSS pixels.
pub const MIN_POPUP_SIZE: f64 = 32.0;
/// Largest popup edge in CSS pixels.
pub const MAX_POPUP_SIZE: f64 = 1600.0;
/// Largest popup HTML/JSON payload accepted over IPC.
pub const MAX_POPUP_PAYLOAD: usize = 96 * 1024;

/// Axis-aligned rectangle in CSS pixels relative to the parent window's inner origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CssRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl CssRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self { x, y, width, height }
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Self {
            x,
            y,
            width: (right - x).max(0.0),
            height: (bottom - y).max(0.0),
        }
    }

    pub fn inflate(self, pad: f64) -> Self {
        let pad = if pad.is_finite() { pad.max(0.0) } else { 0.0 };
        Self {
            x: self.x - pad,
            y: self.y - pad,
            width: self.width + pad * 2.0,
            height: self.height + pad * 2.0,
        }
    }
}

/// Physical screen rectangle for the popup window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Converts a chrome CSS point to physical screen coordinates.
pub fn css_to_screen(inner_x: i32, inner_y: i32, scale: f64, css_x: f64, css_y: f64) -> (i32, i32) {
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let x = inner_x.saturating_add((css_x * scale).round() as i32);
    let y = inner_y.saturating_add((css_y * scale).round() as i32);
    (x, y)
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

/// Parent-window and monitor geometry used to place a popup.
#[derive(Debug, Clone, Copy)]
pub struct PopupPlacement {
    pub inner_x: i32,
    pub inner_y: i32,
    pub scale: f64,
    pub css: CssRect,
    pub monitor_x: i32,
    pub monitor_y: i32,
    pub monitor_w: u32,
    pub monitor_h: u32,
}

/// Popup placement after converting to screen pixels and clamping to the monitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedPopup {
    pub screen: ScreenRect,
    /// CSS pixels to add to panel offsets after the window was clamped inward.
    pub dx: f64,
    pub dy: f64,
}

/// Places a CSS popup rect on screen, converting with the parent scale factor and
/// clamping so the popup stays inside the monitor.
#[cfg_attr(not(test), allow(dead_code))]
pub fn popup_screen_rect(place: PopupPlacement) -> ScreenRect {
    place_popup(place).screen
}

/// Same as [`popup_screen_rect`], plus the CSS clamp delta used to keep menus anchored.
pub fn place_popup(place: PopupPlacement) -> PlacedPopup {
    let PopupPlacement {
        inner_x,
        inner_y,
        scale,
        css,
        monitor_x,
        monitor_y,
        monitor_w,
        monitor_h,
    } = place;
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let css_w = finite_or(css.width, MIN_POPUP_SIZE).clamp(MIN_POPUP_SIZE, MAX_POPUP_SIZE);
    let css_h = finite_or(css.height, MIN_POPUP_SIZE).clamp(MIN_POPUP_SIZE, MAX_POPUP_SIZE);
    let css_x = finite_or(css.x, 0.0);
    let css_y = finite_or(css.y, 0.0);
    let (unclamped_x, unclamped_y) = css_to_screen(inner_x, inner_y, scale, css_x, css_y);
    let mut x = unclamped_x;
    let mut y = unclamped_y;
    let mut width = ((css_w * scale).round() as u32).max(1);
    let mut height = ((css_h * scale).round() as u32).max(1);

    let mon_w = monitor_w.max(1);
    let mon_h = monitor_h.max(1);
    if width > mon_w {
        width = mon_w;
    }
    if height > mon_h {
        height = mon_h;
    }
    let max_x = monitor_x.saturating_add(mon_w as i32).saturating_sub(width as i32);
    let max_y = monitor_y.saturating_add(mon_h as i32).saturating_sub(height as i32);
    if x < monitor_x {
        x = monitor_x;
    }
    if y < monitor_y {
        y = monitor_y;
    }
    if x > max_x {
        x = max_x;
    }
    if y > max_y {
        y = max_y;
    }
    PlacedPopup {
        screen: ScreenRect { x, y, width, height },
        dx: (unclamped_x - x) as f64 / scale,
        dy: (unclamped_y - y) as f64 / scale,
    }
}

/// Builds the union popup bounds for a context menu and optional flyout submenu.
#[cfg_attr(not(test), allow(dead_code))]
pub fn union_menu_bounds(menu: CssRect, submenu: Option<CssRect>, pad: f64) -> CssRect {
    let combined = match submenu {
        Some(sub) if sub.width > 0.0 && sub.height > 0.0 => menu.union(sub),
        _ => menu,
    };
    combined.inflate(pad)
}

/// True when a toolbar popover should use the floating popup instead of insetting tabs.
#[cfg_attr(not(test), allow(dead_code))]
pub fn toolbar_popover_uses_popup(overlay: bool, overlay_full: bool) -> bool {
    overlay && !overlay_full
}

/// URL the popup webview loads first.
pub fn popup_start_url() -> String {
    format!("{SCHEME}://localhost/ui/popup.html")
}

/// Per-window floating popup: drop `view` before `window` and `context`.
pub struct PopupHost {
    pub view: WebView,
    pub window: Window,
    /// Dedicated context so the popup can register `oxide://` without colliding
    /// with the chrome webview on Linux, where custom protocols are context-wide.
    #[allow(dead_code)]
    context: WebContext,
    pub ready: bool,
    pub pending_script: Option<String>,
    pub visible: bool,
    /// The popup currently displays a passive notification rather than a menu.
    pub toast: bool,
    focus_disabled: bool,
    /// Private popup profile directory; dropped last so WebKit can close first.
    #[allow(dead_code)]
    cleanup_dir: Option<PrivatePopupDir>,
}

/// Removes a private popup webview directory after the web context is dropped.
struct PrivatePopupDir(PathBuf);

impl Drop for PrivatePopupDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl PopupHost {
    /// Creates a hidden, pre-warmed popup owned by `parent`.
    #[allow(clippy::too_many_arguments)]
    pub fn create<T: 'static>(
        target: &EventLoopWindowTarget<T>,
        parent: &Window,
        roots: AssetRoots,
        sink: std::sync::Arc<EventSink>,
        parent_id: WindowId,
        private: bool,
        private_root: Option<PathBuf>,
        background: (u8, u8, u8, u8),
    ) -> Result<Self, String> {
        let mut builder = WindowBuilder::new()
            .with_title("Oxide popup")
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_transparent(true)
            .with_inner_size(LogicalSize::new(320.0, 240.0))
            .with_background_color((background.0, background.1, background.2, 0));

        #[cfg(target_os = "windows")]
        {
            use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
            builder = builder
                .with_owner_window(parent.hwnd())
                .with_skip_taskbar(true);
        }
        #[cfg(target_os = "linux")]
        {
            use tao::platform::unix::{WindowBuilderExtUnix, WindowExtUnix};
            builder = builder
                .with_skip_taskbar(true)
                .with_transient_for(parent.gtk_window())
                .with_always_on_top(false);
        }
        #[cfg(target_os = "macos")]
        {
            builder = builder.with_always_on_top(false);
        }

        let window = builder
            .build(target)
            .map_err(|e| format!("could not create popup window: {e}"))?;
        window.set_visible(false);

        let (data_dir, cleanup_dir) = if private {
            let root = private_root.unwrap_or_else(|| {
                std::env::temp_dir().join(format!("oxide-private-{}", std::process::id()))
            });
            let dir = root.join(format!("popup-{:?}", parent_id));
            (Some(dir.clone()), Some(PrivatePopupDir(dir)))
        } else {
            (crate::config::data_dir().map(|d| d.join("popup-webview")), None)
        };
        if let Some(dir) = data_dir.as_ref() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut context = WebContext::new(data_dir);

        let roots = std::sync::Arc::new(roots);
        let ipc_sink = sink.clone();
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_custom_protocol(SCHEME.to_string(), move |_id, request| {
                webview::handle_internal_request(&roots, &request)
            })
            .with_url(popup_start_url())
            .with_navigation_handler(|url: String| webview::chrome_navigation_allowed(&url))
            .with_new_window_req_handler(|url, _| {
                tracing::warn!(%url, "blocked window.open from the popup UI");
                wry::NewWindowResponse::Deny
            })
            .with_ipc_handler(move |req: wry::http::Request<String>| {
                ipc_sink(HostEvent::PopupIpc {
                    window: parent_id,
                    body: req.body().clone(),
                });
            })
            .with_incognito(private)
            .with_transparent(true)
            .with_hotkeys_zoom(false)
            .with_devtools(cfg!(debug_assertions))
            .with_clipboard(true);

        let view = attach_popup(&window, builder)
            .map_err(|e| format!("could not create popup webview: {e}"))?;
        #[cfg(target_os = "linux")]
        {
            // Let small toast popups shrink below the popup's initial size.
            use gtk::prelude::*;
            use wry::WebViewExtUnix;
            view.webview().set_size_request(-1, -1);
        }
        webview::attach_popup_shortcuts(&view, parent_id);
        webview::disable_default_context_menu(&view);

        Ok(Self {
            view,
            window,
            context,
            ready: false,
            pending_script: None,
            visible: false,
            toast: false,
            focus_disabled: false,
            cleanup_dir,
        })
    }

    pub fn id(&self) -> WindowId {
        self.window.id()
    }

    pub fn is_toast_visible(&self) -> bool {
        self.visible && self.toast
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.toast = false;
        self.window.set_visible(false);
        #[cfg(not(target_os = "windows"))]
        self.window.set_always_on_top(false);
        let _ = self.view.set_visible(false);
    }

    pub fn set_background_color(&self, color: (u8, u8, u8, u8)) {
        self.window
            .set_background_color(Some((color.0, color.1, color.2, 0)));
        let _ = self.view.set_background_color((0, 0, 0, 0));
    }

    /// Shows a menu, or a toast that leaves keyboard focus where it was.
    pub fn show_screen_with_mode(
        &mut self,
        screen: ScreenRect,
        _scale: f64,
        script: String,
        toast: bool,
    ) {
        // Move first so a later size change uses the destination monitor's DPI.
        self.window
            .set_outer_position(PhysicalPosition::new(screen.x, screen.y));
        self.window
            .set_inner_size(PhysicalSize::new(screen.width, screen.height));
        let _ = self.view.set_bounds(wry::Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(screen.width, screen.height).into(),
        });
        #[cfg(target_os = "windows")]
        let previous_foreground = if toast {
            // SAFETY: GetForegroundWindow takes no arguments and only reads the current window.
            Some(unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() })
        } else {
            None
        };
        if self.focus_disabled != toast {
            self.window.set_focusable(!toast);
            self.focus_disabled = toast;
        }
        let _ = self.view.set_visible(true);
        #[cfg(not(target_os = "windows"))]
        self.window.set_always_on_top(true);
        self.window.set_visible(true);
        self.visible = true;
        self.toast = toast;
        #[cfg(target_os = "linux")]
        if toast {
            // A non-resizable GTK window can retain its default size when it shrinks.
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            let window = self.window.gtk_window();
            let factor = window.scale_factor().max(1);
            let width = (screen.width as f64 / factor as f64).ceil().max(1.0) as i32;
            let height = (screen.height as f64 / factor as f64).ceil().max(1.0) as i32;
            window.set_default_size(width, height);
            window.resize(width, height);
            // WebKitGTK has a minimum window height. Clip the unused area.
            let region = gtk::cairo::Region::create_rectangle(&gtk::cairo::RectangleInt::new(
                0, 0, width, height,
            ));
            window.shape_combine_region(Some(&region));
        }
        #[cfg(target_os = "linux")]
        if !toast {
            use gtk::prelude::*;
            use tao::platform::unix::WindowExtUnix;
            self.window.gtk_window().shape_combine_region(None);
        }
        if self.ready {
            if let Err(e) = self.view.evaluate_script(&script) {
                tracing::debug!(error = %e, "popup evaluate_script failed");
            }
        } else {
            self.pending_script = Some(script);
        }
        if !toast {
            // Focus the popup webview so menu keys and browser shortcuts are handled there.
            let _ = self.view.focus();
        }
        #[cfg(target_os = "windows")]
        if let Some(previous) = previous_foreground {
            use tao::platform::windows::WindowExtWindows;
            use windows::Win32::UI::WindowsAndMessaging::{
                GetForegroundWindow, SetForegroundWindow,
            };
            // Showing a WebView2 popup can activate it on Windows. Restore the
            // previous window only if this toast actually took the foreground.
            // SAFETY: the popup window is alive, and SetForegroundWindow accepts
            // a window handle; an invalid or closed handle is rejected by Windows.
            unsafe {
                let current = GetForegroundWindow();
                if current.0 as isize == self.window.hwnd()
                    && !previous.0.is_null()
                    && previous != current
                {
                    let _ = SetForegroundWindow(previous);
                }
            }
        }
    }

    pub fn mark_ready(&mut self) {
        self.ready = true;
        if let Some(script) = self.pending_script.take() {
            if self.visible {
                let _ = self.view.evaluate_script(&script);
            }
        }
    }

    pub fn eval(&self, script: &str) {
        if let Err(e) = self.view.evaluate_script(script) {
            tracing::debug!(error = %e, "popup eval failed");
        }
    }
}

fn attach_popup(window: &Window, builder: WebViewBuilder<'_>) -> wry::Result<WebView> {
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

/// JavaScript that delivers a popup event to `ui/popup.js`.
pub fn popup_event_script(event: &impl Serialize) -> String {
    let json = serde_json::to_string(event).unwrap_or_else(|_| "{\"event\":\"Error\"}".into());
    let json = json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    format!(
        "(function(e){{try{{if(typeof window.__OXIDE_POPUP__==='function'){{window.__OXIDE_POPUP__(e);}}}}catch(err){{console.error(err);}}}})({json});"
    )
}

/// Commands accepted from the trusted popup webview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", deny_unknown_fields)]
#[allow(clippy::enum_variant_names)]
pub enum PopupIpcCommand {
    PopupReady,
    PopupDismiss,
    PopupClick {
        #[serde(default)]
        id: String,
        #[serde(default)]
        data_ctx: String,
        #[serde(default)]
        data_bm: String,
        #[serde(default)]
        data_action: String,
        #[serde(default)]
        data_id: String,
        #[serde(default)]
        data_group: String,
        #[serde(default)]
        data_fill: String,
        #[serde(default)]
        data_color: String,
    },
    PopupHover {
        target: String,
    },
    PopupInput {
        id: String,
        value: SecretString,
    },
    PopupKey {
        key: String,
        #[serde(default)]
        id: String,
    },
}

/// Parses one popup IPC message. Never panics.
pub fn parse_popup_ipc(raw: &str) -> Option<PopupIpcCommand> {
    if raw.len() > crate::ipc::MAX_IPC_BYTES {
        tracing::warn!("ignoring oversized popup IPC message");
        return None;
    }
    match serde_json::from_str::<PopupIpcCommand>(raw) {
        Ok(cmd) => Some(cmd),
        Err(err) => {
            tracing::warn!(%err, "ignoring invalid popup IPC message");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_to_screen_uses_inner_origin_and_scale() {
        assert_eq!(css_to_screen(100, 50, 1.0, 10.0, 20.0), (110, 70));
        assert_eq!(css_to_screen(100, 50, 2.0, 10.0, 20.0), (120, 90));
        assert_eq!(css_to_screen(0, 0, 1.5, 10.0, 10.0), (15, 15));
        assert_eq!(css_to_screen(8, 8, f64::NAN, 4.0, 4.0), (12, 12));
    }

    #[test]
    fn popup_is_clamped_inside_the_monitor() {
        let rect = popup_screen_rect(PopupPlacement {
            inner_x: 100,
            inner_y: 80,
            scale: 1.0,
            css: CssRect::new(1200.0, 700.0, 280.0, 240.0),
            monitor_x: 0,
            monitor_y: 0,
            monitor_w: 1280,
            monitor_h: 800,
        });
        assert!(rect.x >= 0);
        assert!(rect.y >= 0);
        assert!(rect.x + rect.width as i32 <= 1280);
        assert!(rect.y + rect.height as i32 <= 800);
        assert_eq!(rect.width, 280);
        assert_eq!(rect.height, 240);
    }

    #[test]
    fn popup_scale_and_negative_css_are_clamped() {
        let rect = popup_screen_rect(PopupPlacement {
            inner_x: 40,
            inner_y: 20,
            scale: 2.0,
            css: CssRect::new(-30.0, -10.0, 200.0, 100.0),
            monitor_x: 0,
            monitor_y: 0,
            monitor_w: 1920,
            monitor_h: 1080,
        });
        assert_eq!(rect.x, 0);
        assert_eq!(rect.y, 0);
        assert_eq!(rect.width, 400);
        assert_eq!(rect.height, 200);
    }

    #[test]
    fn union_includes_delete_multiple_flyout_and_shadow_pad() {
        let menu = CssRect::new(40.0, 80.0, 220.0, 260.0);
        let submenu = CssRect::new(256.0, 180.0, 210.0, 80.0);
        let padded = union_menu_bounds(menu, Some(submenu), POPUP_SHADOW_PAD);
        assert_eq!(padded.x, 40.0 - POPUP_SHADOW_PAD);
        assert_eq!(padded.y, 80.0 - POPUP_SHADOW_PAD);
        assert_eq!(padded.right(), 256.0 + 210.0 + POPUP_SHADOW_PAD);
        assert_eq!(padded.bottom(), 80.0 + 260.0 + POPUP_SHADOW_PAD);
        assert_eq!(POPUP_SHADOW_PAD, 48.0);
        let menu_only = union_menu_bounds(menu, None, 0.0);
        assert_eq!(menu_only, menu);
    }

    #[test]
    fn flipped_submenu_union_covers_left_flyout() {
        let menu = CssRect::new(900.0, 60.0, 220.0, 240.0);
        let submenu = CssRect::new(694.0, 140.0, 210.0, 78.0);
        let union = union_menu_bounds(menu, Some(submenu), 0.0);
        assert_eq!(union.x, 694.0);
        assert_eq!(union.right(), 1120.0);
        assert!(union.width > menu.width);
    }

    #[test]
    fn toolbar_popovers_use_popup_full_overlays_do_not() {
        assert!(toolbar_popover_uses_popup(true, false));
        assert!(!toolbar_popover_uses_popup(true, true));
        assert!(!toolbar_popover_uses_popup(false, false));
    }

    #[test]
    fn oversized_popup_is_shrunk_to_monitor() {
        let rect = popup_screen_rect(PopupPlacement {
            inner_x: 0,
            inner_y: 0,
            scale: 1.0,
            css: CssRect::new(0.0, 0.0, 4000.0, 3000.0),
            monitor_x: 0,
            monitor_y: 0,
            monitor_w: 800,
            monitor_h: 600,
        });
        assert_eq!(rect.width, 800);
        assert_eq!(rect.height, 600);
        assert_eq!(rect.x, 0);
        assert_eq!(rect.y, 0);
    }

    #[test]
    fn parse_popup_ipc_accepts_ready_and_click() {
        assert_eq!(
            parse_popup_ipc(r#"{"cmd":"PopupReady"}"#),
            Some(PopupIpcCommand::PopupReady)
        );
        match parse_popup_ipc(r#"{"cmd":"PopupClick","id":"shield-master"}"#) {
            Some(PopupIpcCommand::PopupClick { id, .. }) => assert_eq!(id, "shield-master"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(parse_popup_ipc(r#"{"cmd":"Navigate","input":"x"}"#).is_none());
        match parse_popup_ipc(r#"{"cmd":"PopupInput","id":"pw-pop-pass","value":"s3cret"}"#) {
            Some(PopupIpcCommand::PopupInput { id, value }) => {
                assert_eq!(id, "pw-pop-pass");
                assert_eq!(value.as_str(), "s3cret");
                assert_eq!(format!("{value:?}"), "[redacted]");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn edge_clamp_reports_css_offset_to_keep_menus_anchored() {
        let placed = place_popup(PopupPlacement {
            inner_x: 100,
            inner_y: 80,
            scale: 1.0,
            css: CssRect::new(1200.0, 700.0, 280.0, 240.0),
            monitor_x: 0,
            monitor_y: 0,
            monitor_w: 1280,
            monitor_h: 800,
        });
        assert_eq!(placed.screen.x, 1000);
        assert_eq!(placed.screen.y, 560);
        assert_eq!(placed.dx, 300.0);
        assert_eq!(placed.dy, 220.0);

        let scaled = place_popup(PopupPlacement {
            inner_x: 0,
            inner_y: 0,
            scale: 2.0,
            css: CssRect::new(900.0, 10.0, 200.0, 100.0),
            monitor_x: 0,
            monitor_y: 0,
            monitor_w: 1920,
            monitor_h: 1080,
        });
        assert_eq!(scaled.screen.x, 1520);
        assert_eq!(scaled.dx, 140.0);
        assert_eq!(scaled.dy, 0.0);
    }
}

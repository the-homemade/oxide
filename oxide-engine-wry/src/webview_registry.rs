//! WebView Registry - Global storage for WebViews on the GUI thread
//! Uses integer handles to avoid Send/Sync issues with WebView

use wry::WebView;
use std::sync::{Arc, Mutex, OnceLock};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tracing::{debug, info};

/// Global WebView registry - lives on the GUI thread
static WEBVIEW_REGISTRY: OnceLock<WebViewRegistry> = OnceLock::new();

/// WebView handle - just an integer ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WebViewHandle(pub u64);

/// Registry for WebViews - only accessed from GUI thread
struct WebViewRegistry {
    webviews: Mutex<HashMap<u64, WebView>>,
    next_id: AtomicU64,
}

impl WebViewRegistry {
    fn new() -> Self {
        Self {
            webviews: Mutex::new(std::collections::HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    fn get() -> &'static WebViewRegistry {
        WEBVIEW_REGISTRY.get_or_init(|| WebViewRegistry::new())
    }

    /// Store a WebView and return its handle
    pub fn insert(webview: WebView) -> WebViewHandle {
        let registry = Self::get();
        let id = registry.next_id.fetch_add(1, Ordering::Relaxed);
        registry.webviews.lock().unwrap().insert(id, webview);
        WebViewHandle(id)
    }

    /// Get a WebView by handle
    pub fn get(handle: WebViewHandle) -> Option<WebView> {
        let registry = Self::get();
        registry.webviews.lock().unwrap().get(&handle.0).cloned()
    }

    /// Remove a WebView by handle
    pub fn remove(handle: WebViewHandle) -> Option<WebView> {
        let registry = Self::get();
        registry.webviews.lock().unwrap().remove(&handle.0)
    }

    /// Execute a closure with the WebView
    pub fn with<F, R>(handle: WebViewHandle, f: F) -> Option<R>
    where
        F: FnOnce(&WebView) -> R,
    {
        let registry = Self::get();
        let webviews = registry.webviews.lock().unwrap();
        webviews.get(&handle.0).map(f)
    }

    /// Execute a mutable closure with the WebView
    pub fn with_mut<F, R>(handle: WebViewHandle, f: F) -> Option<R>
    where
        F: FnOnce(&mut WebView) -> R,
    {
        let registry = Self::get();
        let mut webviews = registry.webviews.lock().unwrap();
        webviews.get_mut(&handle.0).map(f)
    }
}

/// Initialize the registry (call once at startup)
pub fn init_registry() {
    WebViewRegistry::get();
    info!("WebView registry initialized");
}

/// Get a WebView handle by ID
pub fn get_webview(handle: WebViewHandle) -> Option<WebView> {
    WebViewRegistry::get(handle)
}

/// Store a WebView and get its handle
pub fn store_webview(webview: WebView) -> WebViewHandle {
    WebViewRegistry::insert(webview)
}

/// Remove a WebView by handle
pub fn remove_webview(handle: WebViewHandle) -> Option<WebView> {
    WebViewRegistry::remove(handle)
}

/// Execute a read-only operation on a WebView
pub fn with_webview<F, R>(handle: WebViewHandle, f: F) -> Option<R>
where
    F: FnOnce(&WebView) -> R,
{
    WebViewRegistry::with(handle, f)
}

/// Execute a mutable operation on a WebView
pub fn with_webview_mut<F, R>(handle: WebViewHandle, f: F) -> Option<R>
where
    F: FnOnce(&mut WebView) -> R,
{
    WebViewRegistry::with_mut(handle, f)
}
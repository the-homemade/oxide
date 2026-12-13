//! Engine Trait — The abstraction layer that allows swapping wry/CEF/other backends.
//! All browser operations go through this trait.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use serde::{Deserialize, Serialize};
use crate::{OxideResult, types::*, ipc::*};

/// Type alias for async trait methods (manual async trait implementation)
pub type AsyncResult<T> = Pin<Box<dyn Future<Output = OxideResult<T>> + Send>>;

/// Unique identifier for a navigation request
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NavigationId(pub u64);

/// Capabilities that an engine may or may not support
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EngineCapabilities {
    /// Can intercept and block/modify network requests (needed for full ad blocking)
    pub request_interception: bool,
    /// Per-tab process isolation (multi-process architecture)
    pub per_tab_process: bool,
    /// Per-tab resource monitoring (CPU, memory, GPU, network)
    pub per_tab_resources: bool,
    /// Chrome Web Store extension (.crx) support
    pub chrome_extensions: bool,
    /// Cookie store isolation (containers/profiles)
    pub cookie_isolation: bool,
    /// Custom protocol handlers (oxide://, etc.)
    pub custom_protocols: bool,
    /// Printing to PDF
    pub print_to_pdf: bool,
    /// DevTools protocol support
    pub devtools: bool,
}

/// Engine metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineInfo {
    pub name: String,
    pub version: String,
    pub webview_version: String,
    pub capabilities: EngineCapabilities,
}

/// Tab state as known by the engine
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabState {
    pub id: TabId,
    pub index: usize,
    pub title: String,
    pub url: String,
    pub favicon: Option<String>,
    pub loading: bool,
    pub muted: bool,
    pub pinned: bool,
    pub group_id: Option<TabGroupId>,
    pub is_private: bool,
    pub discarded: bool,  // Tab sleeping
}

/// Tab group with color
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: TabGroupId,
    pub label: String,
    pub color: String,  // CSS color (hex, rgb, etc.)
    pub collapsed: bool,
    pub tab_ids: Vec<TabId>,
}

/// Workspace (project) containing tab groups
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub icon: Option<String>,
    pub tab_groups: Vec<TabGroup>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

/// Resource usage for a tab/process
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourceUsage {
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub gpu_memory_bytes: u64,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
}

/// Engine event emitted to UI
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum EngineEvent {
    TabCreated { tab: TabState },
    TabUpdated { id: TabId, changes: TabChanges },
    TabClosed { id: TabId, reason: TabCloseReason },
    TabMoved { id: TabId, new_index: usize, new_group: Option<TabGroupId> },
    TabGroupCreated { group: TabGroup },
    TabGroupUpdated { id: TabGroupId, changes: TabGroupChanges },
    TabGroupClosed { id: TabGroupId },
    NavigationStarted { tab_id: TabId, navigation_id: NavigationId, url: String, is_main_frame: bool },
    NavigationFinished { tab_id: TabId, navigation_id: NavigationId, url: String, success: bool, error: Option<String> },
    NavigationRedirected { tab_id: TabId, navigation_id: NavigationId, old_url: String, new_url: String },
    PageTitleChanged { tab_id: TabId, title: String },
    PageFaviconChanged { tab_id: TabId, favicon_url: String },
    PageLoadProgress { tab_id: TabId, progress: f32 },
    ConsoleMessage { tab_id: TabId, level: ConsoleLevel, message: String },
    PermissionRequested { tab_id: TabId, permission: PermissionType, origin: String, callback_id: u64 },
    FileDownloadStarted { tab_id: TabId, download_id: DownloadId, url: String, suggested_filename: String },
    FileDownloadProgress { download_id: DownloadId, received: u64, total: u64 },
    FileDownloadFinished { download_id: DownloadId, path: Option<String>, error: Option<String> },
    ResourceUsageUpdate { tab_id: TabId, usage: ResourceUsage },
    Crash { tab_id: TabId, reason: String },
    ContextMenu { tab_id: TabId, params: ContextMenuParams },
    MediaPlaybackChanged { tab_id: TabId, playing: bool },
    FullscreenChanged { tab_id: TabId, fullscreen: bool },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TabChanges {
    pub title: Option<String>,
    pub url: Option<String>,
    pub favicon: Option<String>,
    pub loading: Option<bool>,
    pub muted: Option<bool>,
    pub pinned: Option<bool>,
    pub group_id: Option<Option<TabGroupId>>,
    pub discarded: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TabCloseReason {
    User,
    Crash,
    Sleep,
    WindowClose,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TabGroupChanges {
    pub label: Option<String>,
    pub color: Option<String>,
    pub collapsed: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ConsoleLevel {
    Log,
    Info,
    Warning,
    Error,
    Debug,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PermissionType {
    Geolocation,
    Camera,
    Microphone,
    Notifications,
    ClipboardRead,
    ClipboardWrite,
    Fullscreen,
    PointerLock,
    Midi,
    PaymentHandler,
    IdleDetection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMenuParams {
    pub x: i32,
    pub y: i32,
    pub link_url: Option<String>,
    pub src_url: Option<String>,
    pub selection_text: Option<String>,
    pub is_editable: bool,
    pub media_type: Option<String>,
    pub misspelled_word: Option<String>,
    pub dictionary_suggestions: Vec<String>,
    pub frame_url: String,
    pub page_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadId(pub u64);

/// The Engine trait — all browser backends must implement this
/// Manual async trait implementation (async_trait not available on Windows)
pub trait Engine: Send + Sync + 'static {
    /// Get engine metadata
    fn info(&self) -> EngineInfo;

    /// Get engine capabilities
    fn capabilities(&self) -> EngineCapabilities;

    /// Create a new browser window with the given configuration
    fn create_window(&self, config: WindowConfig) -> AsyncResult<WindowId>;

    /// Create a new tab in the given window
    fn create_tab(&self, window: WindowId, config: TabConfig) -> AsyncResult<TabId>;

    /// Close a tab
    fn close_tab(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;

    /// Activate (focus) a tab
    fn activate_tab(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;

    /// Move a tab to a new position/group
    fn move_tab(&self, window: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId>) -> AsyncResult<()>;

    /// Pin/unpin a tab
    fn set_tab_pinned(&self, window: WindowId, tab_id: TabId, pinned: bool) -> AsyncResult<()>;

    /// Discard (sleep) or restore a tab
    fn set_tab_discarded(&self, window: WindowId, tab_id: TabId, discarded: bool) -> AsyncResult<()>;

    /// Mute/unmute a tab
    fn set_tab_muted(&self, window: WindowId, tab_id: TabId, muted: bool) -> AsyncResult<()>;

    /// Navigate a tab to a URL
    fn navigate(&self, window: WindowId, tab_id: TabId, url: String, navigation_type: NavigationType) -> AsyncResult<NavigationId>;

    /// Go back/forward in history
    fn go_back(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;
    fn go_forward(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;
    fn reload(&self, window: WindowId, tab_id: TabId, bypass_cache: bool) -> AsyncResult<()>;

    /// Stop loading
    fn stop_loading(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;

    /// Inject JavaScript into a tab
    fn execute_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> AsyncResult<ScriptResult>;

    /// Evaluate JavaScript and get result as JSON
    fn evaluate_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> AsyncResult<serde_json::Value>;

    /// Get page text content (for AI/readability)
    fn get_page_text(&self, window: WindowId, tab_id: TabId) -> AsyncResult<String>;

    /// Get page HTML
    fn get_page_html(&self, window: WindowId, tab_id: TabId) -> AsyncResult<String>;

    /// Take screenshot of a tab
    fn screenshot(&self, window: WindowId, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> AsyncResult<Vec<u8>>;

    /// Print to PDF
    fn print_to_pdf(&self, window: WindowId, tab_id: TabId, options: PrintOptions) -> AsyncResult<Vec<u8>>;

    /// Create a tab group
    fn create_tab_group(&self, window: WindowId, label: String, color: String, tab_ids: Vec<TabId>) -> AsyncResult<TabGroupId>;

    /// Update a tab group
    fn update_tab_group(&self, window: WindowId, group_id: TabGroupId, changes: TabGroupChanges) -> AsyncResult<()>;

    /// Close a tab group (tabs become ungrouped)
    fn close_tab_group(&self, window: WindowId, group_id: TabGroupId) -> AsyncResult<()>;

    /// Get all tabs in a window
    fn get_tabs(&self, window: WindowId) -> AsyncResult<Vec<TabState>>;

    /// Get all tab groups in a window
    fn get_tab_groups(&self, window: WindowId) -> AsyncResult<Vec<TabGroup>>;

    /// Get resource usage for a tab (if supported)
    fn get_resource_usage(&self, window: WindowId, tab_id: TabId) -> AsyncResult<Option<ResourceUsage>>;

    /// Get all resource usage (if supported)
    fn get_all_resource_usage(&self, window: WindowId) -> AsyncResult<HashMap<TabId, ResourceUsage>>;

    /// Set up request interception (for ad blocking) — returns false if not supported
    fn set_request_interceptor(&self, window: WindowId, enabled: bool, rules: Vec<RequestRule>) -> AsyncResult<bool>;

    /// Respond to a permission request
    fn respond_permission(&self, window: WindowId, tab_id: TabId, callback_id: u64, allowed: bool) -> AsyncResult<()>;

    /// Open DevTools for a tab
    fn open_devtools(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;

    /// Close DevTools for a tab
    fn close_devtools(&self, window: WindowId, tab_id: TabId) -> AsyncResult<()>;

    /// Register a custom protocol handler
    fn register_protocol(&self, scheme: String, handler: Box<dyn ProtocolHandler>) -> AsyncResult<()>;

    /// Shutdown the engine
    fn shutdown(&self) -> AsyncResult<()>;
}

/// Opaque handle to a browser window (engine-internal)
/// Use WindowId (from types.rs) for public API
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowHandle(pub u64);

/// Window configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
    pub tab_bar_position: TabBarPosition,
    pub show_tab_bar: bool,
    pub show_toolbar: bool,
    pub show_bookmarks_bar: bool,
    pub is_private: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Oxide".into(),
            width: 1280,
            height: 800,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
            decorations: true,
            transparent: false,
            always_on_top: false,
            tab_bar_position: TabBarPosition::Top,
            show_tab_bar: true,
            show_toolbar: true,
            show_bookmarks_bar: false,
            is_private: false,
        }
    }
}

/// Tab configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabConfig {
    pub url: Option<String>,
    pub background: bool,
    pub group_id: Option<TabGroupId>,
    pub pinned: bool,
    pub private: bool,
}

impl Default for TabConfig {
    fn default() -> Self {
        Self {
            url: None,
            background: false,
            group_id: None,
            pinned: false,
            private: false,
        }
    }
}

/// Tab bar position
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabBarPosition {
    Top,
    Left,
    Right,
}

/// Navigation type
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NavigationType {
    New,
    Back,
    Forward,
    Reload,
    ReloadBypassCache,
}

/// Script execution world (isolated vs main)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptWorld {
    Main,
    Isolated,
}

/// Script execution result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptResult {
    pub value: Option<serde_json::Value>,
    pub exception: Option<String>,
}

/// Screenshot format
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScreenshotFormat {
    Png,
    Jpeg,
    Webp,
}

/// Screenshot area
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Print to PDF options
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrintOptions {
    pub landscape: bool,
    pub paper_width: f32,
    pub paper_height: f32,
    pub margin_top: f32,
    pub margin_right: f32,
    pub margin_bottom: f32,
    pub margin_left: f32,
    pub print_background: bool,
    pub scale: f32,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            landscape: false,
            paper_width: 8.5,
            paper_height: 11.0,
            margin_top: 0.5,
            margin_right: 0.5,
            margin_bottom: 0.5,
            margin_left: 0.5,
            print_background: true,
            scale: 1.0,
        }
    }
}

/// Request interception rule (for ad blocking)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestRule {
    pub id: String,
    pub pattern: String,
    pub action: RequestAction,
    pub resource_types: Vec<ResourceType>,
    pub domains: Vec<String>,
    pub excluded_domains: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RequestAction {
    Block,
    Allow,
    Redirect,
    UpgradeInsecure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceType {
    MainFrame,
    SubFrame,
    Stylesheet,
    Script,
    Image,
    Font,
    Object,
    XmlHttpRequest,
    Ping,
    CspReport,
    Media,
    WebSocket,
    WebTransport,
    Other,
}

/// Protocol handler trait for custom schemes
pub trait ProtocolHandler: Send + Sync {
    fn handle(&self, request: ProtocolRequest) -> OxideResult<ProtocolResponse>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolRequest {
    pub url: String,
    pub method: String,
    pub headers: HashMap<String, String>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}
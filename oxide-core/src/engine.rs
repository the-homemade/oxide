//! Engine Trait — The abstraction layer that allows swapping wry/CEF/other backends.
//! All browser operations go through this trait.

use std::collections::HashMap;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use crate::{OxideResult, types::*, ipc::*};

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
#[async_trait]
pub trait Engine: Send + Sync + 'static {
    /// Get engine metadata
    fn info(&self) -> EngineInfo;

    /// Get engine capabilities
    fn capabilities(&self) -> EngineCapabilities;

    /// Create a new browser window with the given configuration
    async fn create_window(&self, config: WindowConfig) -> OxideResult<WindowId>;

    /// Create a new tab in the given window
    async fn create_tab(&self, window: WindowId, config: TabConfig) -> OxideResult<TabId>;

    /// Close a tab
    async fn close_tab(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;

    /// Activate (focus) a tab
    async fn activate_tab(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;

    /// Move a tab to a new position/group
    async fn move_tab(&self, window: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId>) -> OxideResult<()>;

    /// Pin/unpin a tab
    async fn set_tab_pinned(&self, window: WindowId, tab_id: TabId, pinned: bool) -> OxideResult<()>;

    /// Discard (sleep) or restore a tab
    async fn set_tab_discarded(&self, window: WindowId, tab_id: TabId, discarded: bool) -> OxideResult<()>;

    /// Mute/unmute a tab
    async fn set_tab_muted(&self, window: WindowId, tab_id: TabId, muted: bool) -> OxideResult<()>;

    /// Navigate a tab to a URL
    async fn navigate(&self, window: WindowId, tab_id: TabId, url: String, navigation_type: NavigationType) -> OxideResult<NavigationId>;

    /// Go back/forward in history
    async fn go_back(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;
    async fn go_forward(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;
    async fn reload(&self, window: WindowId, tab_id: TabId, bypass_cache: bool) -> OxideResult<()>;

    /// Stop loading
    async fn stop_loading(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;

    /// Inject JavaScript into a tab
    async fn execute_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<ScriptResult>;

    /// Evaluate JavaScript and get result as JSON
    async fn evaluate_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<serde_json::Value>;

    /// Get page text content (for AI/readability)
    async fn get_page_text(&self, window: WindowId, tab_id: TabId) -> OxideResult<String>;

    /// Get page HTML
    async fn get_page_html(&self, window: WindowId, tab_id: TabId) -> OxideResult<String>;

    /// Take screenshot of a tab
    async fn screenshot(&self, window: WindowId, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>>;

    /// Print to PDF
    async fn print_to_pdf(&self, window: WindowId, tab_id: TabId, options: PrintOptions) -> OxideResult<Vec<u8>>;

    /// Create a tab group
    async fn create_tab_group(&self, window: WindowId, label: String, color: String, tab_ids: Vec<TabId>) -> OxideResult<TabGroupId>;

    /// Update a tab group
    async fn update_tab_group(&self, window: WindowId, group_id: TabGroupId, changes: TabGroupChanges) -> OxideResult<()>;

    /// Close a tab group (tabs become ungrouped)
    async fn close_tab_group(&self, window: WindowId, group_id: TabGroupId) -> OxideResult<()>;

    /// Get all tabs in a window
    async fn get_tabs(&self, window: WindowId) -> OxideResult<Vec<TabState>>;

    /// Get all tab groups in a window
    async fn get_tab_groups(&self, window: WindowId) -> OxideResult<Vec<TabGroup>>;

    /// Get resource usage for a tab (if supported)
    async fn get_resource_usage(&self, window: WindowId, tab_id: TabId) -> OxideResult<Option<ResourceUsage>>;

    /// Get all resource usage (if supported)
    async fn get_all_resource_usage(&self, window: WindowId) -> OxideResult<HashMap<TabId, ResourceUsage>>;

    /// Set up request interception (for ad blocking) — returns false if not supported
    async fn set_request_interceptor(&self, window: WindowId, enabled: bool, rules: Vec<RequestRule>) -> OxideResult<bool>;

    /// Get ad block statistics
    async fn adblock_get_stats(&self, window: WindowId) -> OxideResult<AdBlockStats>;

    /// Add domain to ad block allowlist
    async fn adblock_add_allowlist(&self, window: WindowId, domain: String) -> OxideResult<()>;

    /// Remove domain from ad block allowlist
    async fn adblock_remove_allowlist(&self, window: WindowId, domain: String) -> OxideResult<()>;

    /// Add custom ad block rule
    async fn adblock_add_rule(&self, window: WindowId, rule: RequestRule) -> OxideResult<()>;

    /// Remove ad block rule by ID
    async fn adblock_remove_rule(&self, window: WindowId, rule_id: String) -> OxideResult<()>;

    /// Respond to a permission request
    async fn respond_permission(&self, window: WindowId, tab_id: TabId, callback_id: u64, allowed: bool) -> OxideResult<()>;

    /// Open DevTools for a tab
    async fn open_devtools(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;

    /// Close DevTools for a tab
    async fn close_devtools(&self, window: WindowId, tab_id: TabId) -> OxideResult<()>;

    /// Register a custom protocol handler
    async fn register_protocol(&self, scheme: String, handler: Box<dyn ProtocolHandler>) -> OxideResult<()>;

    /// Shutdown the engine
    async fn shutdown(&self) -> OxideResult<()>;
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
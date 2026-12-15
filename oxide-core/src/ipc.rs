//! IPC Protocol — Tauri-style commands and events for Rust ⇄ Webview communication

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::types::*;
use crate::engine::{
    WindowConfig, TabConfig, TabBarPosition, ScriptWorld, ScriptResult,
    ScreenshotFormat, ScreenshotArea, PrintOptions, DownloadId,
    RequestRule, RequestAction, ResourceType, ConsoleLevel, PermissionType,
    TabState, TabGroup, TabGroupChanges, TabCloseReason, TabChanges,
    NavigationId, ResourceUsage, ProtocolRequest, ProtocolResponse,
};
use crate::config::{
    SearchEngine, AgentPermissions, UserscriptConfig, MessengerAccount, LogLevel,
};
use crate::{OxideError, OxideResult};

/// IPC message envelope
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum IpcMessage {
    Command(IpcCommand),
    Event(IpcEvent),
    Response(IpcResponse),
}

/// Command from UI → Rust (request/response)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", content = "data")]
pub enum IpcCommand {
    // Window/Tab management
    WindowCreate { config: WindowConfig },
    WindowClose { window_id: WindowId },
    WindowMinimize { window_id: WindowId },
    WindowMaximize { window_id: WindowId },
    WindowFullscreen { window_id: WindowId, fullscreen: bool },
    WindowSetTitle { window_id: WindowId, title: String },
    WindowSetTabBarPosition { window_id: WindowId, position: TabBarPosition },

    TabCreate { window_id: WindowId, config: TabConfig },
    TabClose { window_id: WindowId, tab_id: TabId },
    TabActivate { window_id: WindowId, tab_id: TabId },
    TabMove { window_id: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId> },
    TabPin { window_id: WindowId, tab_id: TabId, pinned: bool },
    TabMute { window_id: WindowId, tab_id: TabId, muted: bool },
    TabDiscard { window_id: WindowId, tab_id: TabId, discarded: bool },
    TabReload { window_id: WindowId, tab_id: TabId, bypass_cache: bool },
    TabGoBack { window_id: WindowId, tab_id: TabId },
    TabGoForward { window_id: WindowId, tab_id: TabId },
    TabStop { window_id: WindowId, tab_id: TabId },

    // Navigation
    Navigate { window_id: WindowId, tab_id: TabId, url: String },

    // Tab Groups
    TabGroupCreate { window_id: WindowId, label: String, color: String, tab_ids: Vec<TabId> },
    TabGroupUpdate { window_id: WindowId, group_id: TabGroupId, changes: TabGroupChanges },
    TabGroupClose { window_id: WindowId, group_id: TabGroupId },

    // Script execution
    ExecuteScript { window_id: WindowId, tab_id: TabId, script: String, world: ScriptWorld },
    EvaluateScript { window_id: WindowId, tab_id: TabId, script: String, world: ScriptWorld },
    GetPageText { window_id: WindowId, tab_id: TabId },
    GetPageHtml { window_id: WindowId, tab_id: TabId },

    // Screenshot/Print
    Screenshot { window_id: WindowId, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea> },
    PrintToPdf { window_id: WindowId, tab_id: TabId, options: PrintOptions },

    // DevTools
    OpenDevTools { window_id: WindowId, tab_id: TabId },
    CloseDevTools { window_id: WindowId, tab_id: TabId },

    // Bookmarks
    BookmarkCreate { bookmark: Bookmark },
    BookmarkUpdate { id: Ulid, title: Option<String>, url: Option<String> },
    BookmarkDelete { id: Ulid },
    BookmarkFolderCreate { folder: BookmarkFolder },
    BookmarkFolderUpdate { id: Ulid, title: Option<String> },
    BookmarkFolderDelete { id: Ulid },
    BookmarksGetAll,

    // History
    HistoryGetAll { limit: Option<usize>, offset: Option<usize> },
    HistorySearch { query: String, limit: Option<usize> },
    HistoryDelete { id: Ulid },
    HistoryClear,

    // Reading List
    ReadingListAdd { entry: ReadingListEntry },
    ReadingListUpdate { id: Ulid, read: Option<bool>, archived: Option<bool> },
    ReadingListDelete { id: Ulid },
    ReadingListGetAll { include_archived: bool },

    // Downloads
    DownloadCancel { download_id: DownloadId },
    DownloadPause { download_id: DownloadId },
    DownloadResume { download_id: DownloadId },
    DownloadShowInFolder { download_id: DownloadId },
    DownloadsGetAll,

    // Settings
    ConfigGet { path: String },
    ConfigSet { path: String, value: serde_json::Value },
    
    // WebView2 zoom control (for DPI scaling)
    SetZoomFactor { window_id: WindowId, tab_id: TabId, zoom_factor: f64 },
    ConfigGetAll,
    ConfigReset { path: String },

    // Themes
    ThemeGetCurrent,
    ThemeSet { theme_id: String },
    ThemeGetAll,
    ThemeImport { theme: Theme },
    ThemeExport { theme_id: String },
    ThemeDelete { theme_id: String },

    // Search
    SearchEnginesGetAll,
    SearchEngineAdd { engine: SearchEngine },
    SearchEngineUpdate { id: String, changes: SearchEngineChanges },
    SearchEngineDelete { id: String },
    SearchEngineSetDefault { id: String },
    SearchShortcutsGetAll,
    SearchShortcutAdd { shortcut: SearchShortcut },
    SearchShortcutUpdate { trigger: String, changes: SearchShortcutChanges },
    SearchShortcutDelete { trigger: String },

    // Shortcuts/Keybinds
    KeybindsGetAll,
    KeybindAdd { keybind: Keybind },
    KeybindUpdate { id: Ulid, changes: KeybindChanges },
    KeybindDelete { id: Ulid },
    MouseGesturesGetAll,
    MouseGestureAdd { gesture: MouseGesture },
    MouseGestureUpdate { id: Ulid, changes: MouseGestureChanges },
    MouseGestureDelete { id: Ulid },

    // AI
    AiChat { request: AiChatRequest },
    AiChatCancel { request_id: String },
    AiQuickAction { action_id: String, tab_id: Option<TabId> },
    AiSettingsGet,
    AiSettingsUpdate { changes: AiSettingsChanges },

    // Agent
    AgentRun { goal: String, permissions: AgentPermissions, tab_ids: Vec<TabId> },
    AgentPause { request_id: String },
    AgentResume { request_id: String },
    AgentStop { request_id: String },
    AgentConfirmAction { request_id: String, step_id: Ulid, allowed: bool },
    AgentGetStatus { request_id: String },

    // Privacy/Adblock
    AdblockGetStats { window_id: WindowId },
    AdblockSetEnabled { window_id: WindowId, enabled: bool },
    AdblockAddRule { window_id: WindowId, rule: RequestRule },
    AdblockRemoveRule { window_id: WindowId, rule_id: String },
    AdblockUpdateRule { window_id: WindowId, rule_id: String, changes: RequestRuleChanges },
    AdblockGetRules { window_id: WindowId },
    AdblockAddAllowlist { window_id: WindowId, domain: String },
    AdblockRemoveAllowlist { window_id: WindowId, domain: String },
    AdblockElementPickerStart { window_id: WindowId, tab_id: TabId },
    AdblockElementPickerCancel { window_id: WindowId },

    // Vault
    VaultUnlock { method: VaultUnlockMethod },
    VaultLock,
    VaultGetStatus,
    VaultCreateEntry { entry: VaultEntry },
    VaultUpdateEntry { id: Ulid, changes: VaultEntryChanges },
    VaultDeleteEntry { id: Ulid },
    VaultGetEntries { entry_type: Option<String> },
    VaultAutofill { tab_id: TabId, origin: String },
    VaultGeneratePassword { length: usize, options: PasswordGeneratorOptions },

    // Sync
    SyncStart { types: Vec<SyncType> },
    SyncGetStatus,
    SyncGetKeys,
    SyncRotateKeys,
    SyncShowRecoveryKey,

    // Extensions
    ExtensionsGetAll,
    ExtensionEnable { id: String, enabled: bool },
    ExtensionUninstall { id: String },
    ExtensionInstallFromFile { path: String },
    ExtensionInstallFromUrl { url: String },
    ExtensionGetManifest { id: String },
    ExtensionUpdate { id: String, manifest: ExtensionManifest },

    // Projects
    ProjectsGetAll,
    ProjectCreate { project: Project },
    ProjectUpdate { id: Ulid, changes: ProjectChanges },
    ProjectDelete { id: Ulid },
    ProjectOpenAllTabs { id: Ulid },
    ProjectSleepTabs { id: Ulid },
    ProjectExport { id: Ulid },

    // Resources
    ResourcesGetAll { window_id: WindowId },
    ResourcesGetTab { window_id: WindowId, tab_id: TabId },
    ResourcesSleepTab { window_id: WindowId, tab_id: TabId },
    ResourcesStopTab { window_id: WindowId, tab_id: TabId },

    // Panic Lock
    PanicLockTrigger,
    PanicLockGetStatus,
    PanicLockUnlock { password: String },

    // Custom CSS/JS
    CustomCssGet,
    CustomCssSet { css: String },
    CustomJsGet,
    CustomJsSet { js: String },

    // Userscripts
    UserscriptsGetAll,
    UserscriptAdd { script: UserscriptConfig },
    UserscriptUpdate { id: Ulid, changes: UserscriptChanges },
    UserscriptDelete { id: Ulid },

    // Messenger
    MessengerAddAccount { account: MessengerAccount },
    MessengerRemoveAccount { id: String },
    MessengerToggle { id: String, enabled: bool },

    // Debug/Dev
    DevToolsProtocol { window_id: WindowId, tab_id: TabId, method: String, params: serde_json::Value },
    LogGet { level: Option<LogLevel>, limit: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchEngineChanges {
    pub name: Option<String>,
    pub url_template: Option<String>,
    pub suggest_url_template: Option<String>,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchShortcutChanges {
    pub name: Option<String>,
    pub url_template: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KeybindChanges {
    pub key: Option<String>,
    pub action: Option<KeybindAction>,
    pub when: Option<KeybindWhen>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MouseGestureChanges {
    pub name: Option<String>,
    pub pattern: Option<String>,
    pub action: Option<GestureAction>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AiSettingsChanges {
    pub enabled: Option<bool>,
    pub endpoint: Option<String>,
    pub model: Option<String>,
    pub system_prompt: Option<String>,
    pub send_page_context: Option<bool>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RequestRuleChanges {
    pub pattern: Option<String>,
    pub action: Option<RequestAction>,
    pub resource_types: Option<Vec<ResourceType>>,
    pub domains: Option<Vec<String>>,
    pub excluded_domains: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method")]
pub enum VaultUnlockMethod {
    Password { password: String },
    Biometric,
    DeviceCredential,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VaultEntryChanges {
    pub origin: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub totp_secret: Option<String>,
    pub notes: Option<String>,
    pub name: Option<String>,
    pub number: Option<String>,
    pub expiry_month: Option<u8>,
    pub expiry_year: Option<u16>,
    pub title: Option<String>,
    pub content: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PasswordGeneratorOptions {
    pub length: usize,
    pub uppercase: bool,
    pub lowercase: bool,
    pub numbers: bool,
    pub symbols: bool,
    pub exclude_similar: bool,
    pub exclude_ambiguous: bool,
}

impl Default for PasswordGeneratorOptions {
    fn default() -> Self {
        Self {
            length: 16,
            uppercase: true,
            lowercase: true,
            numbers: true,
            symbols: true,
            exclude_similar: true,
            exclude_ambiguous: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncType {
    Passwords,
    Cards,
    Bookmarks,
    History,
    Tabs,
    Notes,
    Settings,
    Extensions,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectChanges {
    pub name: Option<String>,
    pub description: Option<String>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub archived: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserscriptChanges {
    pub name: Option<String>,
    pub match_patterns: Option<Vec<String>>,
    pub exclude_patterns: Option<Vec<String>>,
    pub script: Option<String>,
    pub enabled: Option<bool>,
    pub run_at: Option<String>,
}

/// Event from Rust → UI (fire-and-forget)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data")]
pub enum IpcEvent {
    // Window/Tab lifecycle
    WindowCreated { window_id: WindowId, config: WindowConfig },
    WindowClosed { window_id: WindowId },
    WindowFocused { window_id: WindowId },
    WindowUnfocused { window_id: WindowId },

    TabCreated { window_id: WindowId, tab: TabState },
    TabUpdated { window_id: WindowId, tab_id: TabId, changes: TabChanges },
    TabClosed { window_id: WindowId, tab_id: TabId, reason: TabCloseReason },
    TabActivated { window_id: WindowId, tab_id: TabId },
    TabMoved { window_id: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId> },
    TabPinned { window_id: WindowId, tab_id: TabId, pinned: bool },
    TabMuted { window_id: WindowId, tab_id: TabId, muted: bool },
    TabDiscarded { window_id: WindowId, tab_id: TabId, discarded: bool },

    TabGroupCreated { window_id: WindowId, group: TabGroup },
    TabGroupUpdated { window_id: WindowId, group_id: TabGroupId, changes: TabGroupChanges },
    TabGroupClosed { window_id: WindowId, group_id: TabGroupId },

    // Navigation
    NavigationStarted { window_id: WindowId, tab_id: TabId, navigation_id: NavigationId, url: String, is_main_frame: bool },
    NavigationFinished { window_id: WindowId, tab_id: TabId, navigation_id: NavigationId, url: String, success: bool, error: Option<String> },
    NavigationRedirected { window_id: WindowId, tab_id: TabId, navigation_id: NavigationId, old_url: String, new_url: String },
    PageTitleChanged { window_id: WindowId, tab_id: TabId, title: String },
    PageFaviconChanged { window_id: WindowId, tab_id: TabId, favicon_url: String },
    PageLoadProgress { window_id: WindowId, tab_id: TabId, progress: f32 },

    // Console
    ConsoleMessage { window_id: WindowId, tab_id: TabId, level: ConsoleLevel, message: String },

    // Permissions
    PermissionRequested { window_id: WindowId, tab_id: TabId, permission: PermissionType, origin: String, callback_id: u64 },

    // Downloads
    DownloadStarted { window_id: WindowId, tab_id: TabId, download_id: DownloadId, url: String, suggested_filename: String },
    DownloadProgress { download_id: DownloadId, received: u64, total: u64 },
    DownloadFinished { download_id: DownloadId, path: Option<String>, error: Option<String> },

    // AI
    AiToken { request_id: String, delta: String, done: bool },
    AiError { request_id: String, error: String },
    AiChatCompleted { request_id: String, response: AiChatResponse },

    // Agent
    AgentStepStarted { request_id: String, step: AgentStep },
    AgentStepCompleted { request_id: String, step_id: Ulid, result: Option<serde_json::Value> },
    AgentStepFailed { request_id: String, step_id: Ulid, error: String },
    AgentStepAwaitingConfirmation { request_id: String, step: AgentStep },
    AgentPaused { request_id: String },
    AgentResumed { request_id: String },
    AgentStopped { request_id: String, reason: String },
    AgentCompleted { request_id: String },

    // Privacy/Adblock
    AdblockStatsUpdated { stats: AdBlockStats },
    AdblockRuleMatched { tab_id: TabId, rule: RequestRule, url: String },
    AdblockElementPickerSelected { selector: String, element_html: String },

    // Vault
    VaultStatusChanged { locked: bool },
    VaultEntryCreated { entry: VaultEntry },
    VaultEntryUpdated { id: Ulid },
    VaultEntryDeleted { id: Ulid },

    // Sync
    SyncStatusChanged { state: SyncState, last_synced: Option<chrono::DateTime<chrono::Utc>>, pending: usize, error: Option<String> },
    SyncConflict { type_: SyncType, local: serde_json::Value, remote: serde_json::Value },

    // Extensions
    ExtensionInstalled { id: String, manifest: ExtensionManifest },
    ExtensionUninstalled { id: String },
    ExtensionEnabled { id: String, enabled: bool },
    ExtensionError { id: String, error: String },

    // Projects
    ProjectCreated { project: Project },
    ProjectUpdated { project: Project },
    ProjectDeleted { id: Ulid },

    // Resources
    ResourceUsageUpdated { window_id: WindowId, usages: HashMap<TabId, ResourceUsage> },
    MemoryWarning { window_id: WindowId, tab_id: Option<TabId>, usage_mb: u64, threshold_mb: u64 },

    // Panic Lock
    PanicLockTriggered,
    PanicLockActivated { decoy_url: Option<String> },
    PanicLockDeactivated,

    // Settings
    ConfigChanged { path: String, value: serde_json::Value },
    ThemeChanged { theme_id: String, variables: HashMap<String, String> },

    // Custom protocol
    ProtocolRequest { request_id: String, request: ProtocolRequest },

    // Error
    Error { code: String, message: String, recoverable: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Disconnected,
    Connecting,
    Connected,
    Syncing,
    Error,
    Paused,
}

/// Response from Rust → UI (for commands)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub id: String,  // Correlation ID from command
    pub success: bool,
    pub data: Option<serde_json::Value>,
    pub error: Option<String>,
}

impl IpcResponse {
    pub fn ok(id: String, data: impl Serialize) -> OxideResult<Self> {
        Ok(Self {
            id,
            success: true,
            data: Some(serde_json::to_value(data)?),
            error: None,
        })
    }

    pub fn err(id: String, error: String) -> Self {
        Self {
            id,
            success: false,
            data: None,
            error: Some(error),
        }
    }
}

/// IPC handler trait for the Rust side
#[async_trait::async_trait]
pub trait IpcHandler: Send + Sync {
    async fn handle_command(&self, command: IpcCommand, correlation_id: String) -> OxideResult<IpcResponse>;
    async fn handle_event(&self, event: IpcEvent) -> OxideResult<()>;
}

/// JavaScript-side IPC types (for webview)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcInvokeArgs {
    pub cmd: String,
    pub data: serde_json::Value,
    pub correlation_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcListenArgs {
    pub event: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcUnlistenArgs {
    pub event: String,
    pub handler_id: String,
}
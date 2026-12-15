//! Core types used across the application

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use uuid::Uuid;
use crate::engine::ScreenshotArea;

/// Re-export Ulid for convenience
pub type Ulid = ulid::Ulid;

/// Tab ID using ULID for sortability and uniqueness
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(pub Ulid);

impl TabId {
    pub fn new() -> Self {
        Self(Ulid::new())
    }
}

impl Default for TabId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Tab Group ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabGroupId(pub Ulid);

impl TabGroupId {
    pub fn new() -> Self {
        Self(Ulid::new())
    }
}

impl std::fmt::Display for TabGroupId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Workspace ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(pub Ulid);

impl WorkspaceId {
    pub fn new() -> Self {
        Self(Ulid::new())
    }
}

impl std::fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Window ID
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId(pub Ulid);

impl WindowId {
    pub fn new() -> Self {
        Self(Ulid::new())
    }
}

impl std::fmt::Display for WindowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Bookmark
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: Ulid,
    pub title: String,
    pub url: String,
    pub parent_id: Option<Ulid>,
    pub index: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Bookmark folder
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BookmarkFolder {
    pub id: Ulid,
    pub title: String,
    pub parent_id: Option<Ulid>,
    pub index: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// History entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: Ulid,
    pub url: String,
    pub title: String,
    pub visit_count: u32,
    pub last_visit: DateTime<Utc>,
    pub typed_count: u32,
}

/// Reading list entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingListEntry {
    pub id: Ulid,
    pub url: String,
    pub title: String,
    pub excerpt: Option<String>,
    pub content_html: Option<String>,
    pub added_at: DateTime<Utc>,
    pub read_at: Option<DateTime<Utc>>,
    pub archived: bool,
}

/// Note (for projects/reading list)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    pub id: Ulid,
    pub title: String,
    pub content: String,  // Markdown
    pub tags: Vec<String>,
    pub project_id: Option<Ulid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Project (Phase 4)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: Ulid,
    pub name: String,
    pub description: Option<String>,
    pub color: String,
    pub icon: Option<String>,
    pub tab_ids: Vec<Ulid>,
    pub note_ids: Vec<Ulid>,
    pub link_ids: Vec<Ulid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub archived: bool,
}

/// Shortcut tile for new tab page
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutTile {
    pub id: Ulid,
    pub title: String,
    pub url: String,
    pub icon_url: Option<String>,
    pub pinned: bool,
    pub visit_count: u32,
    pub last_visited: Option<DateTime<Utc>>,
}

/// Search shortcut (!bang)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchShortcut {
    pub trigger: String,  // e.g., "gh", "ddg", "wiki"
    pub name: String,
    pub url_template: String,  // e.g., "https://github.com/search?q={query}"
    pub is_default: bool,
}

/// Mouse gesture
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MouseGesture {
    pub id: Ulid,
    pub name: String,
    pub pattern: String,  // e.g., "←↑→" (left, up, right)
    pub action: GestureAction,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum GestureAction {
    Back,
    Forward,
    Reload,
    CloseTab,
    NewTab,
    PreviousTab,
    NextTab,
    OpenLinkInNewTab,
    CopyUrl,
    Custom(String),  // Command ID
}

/// Keybind
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Keybind {
    pub id: Ulid,
    pub key: String,  // e.g., "Ctrl+T", "Ctrl+Shift+N"
    pub action: KeybindAction,
    pub when: KeybindWhen,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum KeybindAction {
    Command(String),  // Command palette command ID
    TabAction(TabAction),
    WindowAction(WindowAction),
    NavAction(NavAction),
    PanelAction(PanelAction),
    Custom(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TabAction {
    New,
    Close,
    ReopenClosed,
    Pin,
    Mute,
    Duplicate,
    MoveLeft,
    MoveRight,
    MoveToWindow,
    SelectByIndex { index: u8 },  // 1-9
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WindowAction {
    New,
    NewPrivate,
    Close,
    Minimize,
    Maximize,
    Fullscreen,
    Next,
    Previous,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NavAction {
    Back,
    Forward,
    Reload,
    ReloadBypassCache,
    Stop,
    FocusAddressBar,
    FocusSearch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PanelAction {
    ToggleAi,
    ToggleSidebar,
    ToggleBookmarks,
    ToggleHistory,
    ToggleReadingList,
    ToggleDownloads,
    ToggleDevTools,
    ToggleCommandBar,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum KeybindWhen {
    Always,
    AddressBarFocused,
    WebviewFocused,
    PanelFocused,
    ModalOpen,
}

/// Theme definition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Theme {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub version: String,
    pub variables: HashMap<String, String>,  // CSS variable name -> value
    pub seasonal_variants: Option<SeasonalVariants>,
    pub time_variants: Option<TimeVariants>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeasonalVariants {
    pub spring: HashMap<String, String>,
    pub summer: HashMap<String, String>,
    pub autumn: HashMap<String, String>,
    pub winter: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeVariants {
    pub dawn: HashMap<String, String>,       // ~5:00-8:00
    pub daylight: HashMap<String, String>,   // ~8:00-17:00
    pub golden_hour: HashMap<String, String>, // ~17:00-19:00
    pub blue_hour: HashMap<String, String>,  // ~19:00-21:00
    pub cybercore: HashMap<String, String>,  // ~21:00-5:00
}

/// Extension manifest (own API, MV3-like)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub manifest_version: u32,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub homepage_url: Option<String>,
    pub icons: HashMap<String, String>,
    pub permissions: Vec<ExtensionPermission>,
    pub optional_permissions: Vec<ExtensionPermission>,
    pub host_permissions: Vec<String>,
    pub background: Option<ExtensionBackground>,
    pub content_scripts: Vec<ExtensionContentScript>,
    pub side_panel: Option<ExtensionSidePanel>,
    pub action: Option<ExtensionAction>,
    pub commands: HashMap<String, ExtensionCommand>,
    pub declarative_net_request: Option<ExtensionDNR>,
    pub web_accessible_resources: Vec<ExtensionWebAccessibleResource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionPermission {
    ActiveTab,
    Tabs,
    History,
    Bookmarks,
    Downloads,
    Cookies,
    Storage,
    Scripting,
    WebNavigation,
    WebRequest,
    DeclarativeNetRequest,
    DeclarativeNetRequestWithHostAccess,
    Alarms,
    Identity,
    Notifications,
    ContextMenus,
    ClipboardRead,
    ClipboardWrite,
    DesktopCapture,
    TabCapture,
    TopSites,
    BrowsingData,
    Privacy,
    Proxy,
    FontSettings,
    InputIme,
    Management,
    OverrideKeys,
    PlatformKeys,
    Power,
    PrinterProvider,
    Printing,
    PrintingMetrics,
    Sessions,
    SystemCpu,
    SystemDisplay,
    SystemMemory,
    SystemStorage,
    Tts,
    VpnProvider,
    Wallpaper,
    AudioCapture,
    VideoCapture,
    DocumentScan,
    EnterpriseDeviceAttributes,
    EnterpriseHardwarePlatform,
    EnterpriseNetworkingAttributes,
    EnterprisePlatformKeys,
    FileBrowserHandler,
    FileSystem,
    FileSystemDirectory,
    FileSystemWrite,
    Hid,
    Serial,
    Usb,
    Bluetooth,
    Nfc,
    ScreenCapture,
    WindowManagement,
    LocalFontAccess,
    IdleDetection,
    WindowPlacement,
    // Custom
    AiAgent,
    Vault,
    Sync,
    Projects,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionBackground {
    pub service_worker: String,
    pub type_: Option<String>,  // "module"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionContentScript {
    pub matches: Vec<String>,
    pub exclude_matches: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    pub run_at: String,  // "document_start" | "document_end" | "document_idle"
    pub world: String,   // "ISOLATED" | "MAIN"
    pub all_frames: bool,
    pub match_about_blank: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionSidePanel {
    pub default_path: String,
    pub default_icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionAction {
    pub default_popup: Option<String>,
    pub default_icon: Option<String>,
    pub default_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionCommand {
    pub suggested_key: Option<HashMap<String, String>>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionDNR {
    pub rule_resources: Vec<ExtensionDNRRuleResource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionDNRRuleResource {
    pub id: String,
    pub enabled: bool,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionWebAccessibleResource {
    pub resources: Vec<String>,
    pub matches: Vec<String>,
    pub extension_ids: Vec<String>,
    pub use_dynamic_url: bool,
}

/// Sync data types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncData {
    pub passwords: Vec<SyncPassword>,
    pub cards: Vec<SyncCard>,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub tabs: Vec<SyncTab>,
    pub notes: Vec<Note>,
    pub settings: HashMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPassword {
    pub id: Ulid,
    pub origin: String,
    pub username: String,
    pub password: String,  // Encrypted
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncCard {
    pub id: Ulid,
    pub name: String,
    pub number: String,  // Encrypted (PAN only)
    pub expiry_month: u8,
    pub expiry_year: u16,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncTab {
    pub id: Ulid,
    pub url: String,
    pub title: String,
    pub device_name: String,
    pub last_accessed: DateTime<Utc>,
}

/// AI types
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiMessage {
    pub role: AiRole,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub metadata: Option<AiMessageMetadata>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiMessageMetadata {
    pub model: Option<String>,
    pub tokens: Option<u32>,
    pub source_tabs: Vec<Ulid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiChatRequest {
    pub messages: Vec<AiMessage>,
    pub model: String,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub stream: bool,
    pub system_prompt: Option<String>,
    pub page_context: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiChatResponse {
    pub id: String,
    pub model: String,
    pub choices: Vec<AiChoice>,
    pub usage: Option<AiUsage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiChoice {
    pub index: u32,
    pub message: AiMessage,
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiUsage {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
}

/// Agent action types
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum AgentAction {
    Navigate { url: String, tab_id: Option<Ulid> },
    Click { selector: String, tab_id: Ulid },
    Type { selector: String, text: String, tab_id: Ulid, submit: bool },
    Scroll { direction: ScrollDirection, amount: f32, tab_id: Ulid },
    Wait { ms: u32, condition: Option<String> },
    ExtractText { selector: Option<String>, tab_id: Ulid },
    ExtractHtml { selector: Option<String>, tab_id: Ulid },
    ExecuteScript { script: String, tab_id: Ulid },
    NewTab { url: Option<String> },
    CloseTab { tab_id: Ulid },
    SwitchTab { tab_id: Ulid },
    Screenshot { tab_id: Ulid, area: Option<ScreenshotArea> },
    // Special actions that require confirmation
    FormFill { selector: String, data: HashMap<String, String>, tab_id: Ulid },
    Submit { selector: String, tab_id: Ulid },
    Purchase { tab_id: Ulid },
    Login { tab_id: Ulid },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStep {
    pub id: Ulid,
    pub action: AgentAction,
    pub status: AgentStepStatus,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentStepStatus {
    Pending,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
    AwaitingConfirmation,
}

/// Ad block stats
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AdBlockStats {
    pub total_blocked: u64,
    pub ads_blocked: u64,
    pub trackers_blocked: u64,
    pub cookies_blocked: u64,
    pub cosmetic_filters_applied: u64,
    pub per_domain: HashMap<String, DomainStats>,
    pub per_day: HashMap<String, DayStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DomainStats {
    pub blocked: u64,
    pub allowed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DayStats {
    pub date: String,  // YYYY-MM-DD
    pub blocked: u64,
}

/// Vault entry types
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum VaultEntry {
    Password {
        id: Ulid,
        origin: String,
        username: String,
        password: String,
        totp_secret: Option<String>,
        notes: Option<String>,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    },
    Card {
        id: Ulid,
        name: String,
        number: String,  // PAN only
        expiry_month: u8,
        expiry_year: u16,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    },
    Passkey {
        id: Ulid,
        credential_id: Vec<u8>,
        public_key: Vec<u8>,
        relying_party: String,
        user_name: String,
        user_display_name: String,
        created_at: DateTime<Utc>,
        last_used: Option<DateTime<Utc>>,
    },
    SecureNote {
        id: Ulid,
        title: String,
        content: String,
        created_at: DateTime<Utc>,
        updated_at: DateTime<Utc>,
    },
}

/// Sync encryption keys
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncKeys {
    pub identity_keypair: X25519KeyPair,
    pub encryption_key: [u8; 32],
    pub recovery_mnemonic: String,  // BIP39
    pub created_at: DateTime<Utc>,
    pub rotated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct X25519KeyPair {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

/// Panic lock config
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanicLockConfig {
    pub enabled: bool,
    pub trigger_keys: Vec<String>,  // e.g., ["Control", "BracketLeft", "BracketRight"]
    pub actions: PanicLockActions,
    pub password_hash: Option<String>,  // Argon2id hash
    pub max_attempts: u32,
    pub lockout_duration_secs: u64,
    pub clear_private_data_on_lockout: bool,
    pub auto_lock_idle_minutes: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PanicLockActions {
    pub hide_windows: bool,
    pub mute_audio: bool,
    pub stop_ai_agent: bool,
    pub close_private_windows: bool,
    pub clear_private_session: bool,
    pub show_decoy_page: bool,
    pub decoy_url: Option<String>,
}

impl Default for PanicLockConfig {
    fn default() -> Self {
        // Default password is "b49832" - stored ONLY as Argon2id hash
        // This hash is for "b49832" with default Argon2id params
        // In production, this should be generated at first run
        Self {
            enabled: true,
            trigger_keys: vec!["Control".into(), "BracketLeft".into(), "BracketRight".into()],
            actions: PanicLockActions {
                hide_windows: true,
                mute_audio: true,
                stop_ai_agent: true,
                close_private_windows: true,
                clear_private_session: false,
                show_decoy_page: true,
                decoy_url: Some("https://www.example.com".into()),
            },
            password_hash: None,  // Set at first run
            max_attempts: 3,
            lockout_duration_secs: 300,
            clear_private_data_on_lockout: false,
            auto_lock_idle_minutes: Some(15),
        }
    }
}
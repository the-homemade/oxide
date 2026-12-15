//! Configuration system — TOML-based, schema-validated, migratable

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use crate::types::*;
use crate::engine::TabBarPosition;
use ulid::Ulid;
use crate::{OxideError, OxideResult};
use dirs;

/// Main configuration struct
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: GeneralConfig,
    pub appearance: AppearanceConfig,
    pub tabs: TabsConfig,
    pub toolbar: ToolbarConfig,
    pub sidebar: SidebarConfig,
    pub new_tab: NewTabConfig,
    pub search: SearchConfig,
    pub privacy: PrivacyConfig,
    pub ai: AiConfig,
    pub sync: SyncConfig,
    pub shortcuts: ShortcutsConfig,
    pub advanced: AdvancedConfig,
    pub extensions: ExtensionsConfig,
    #[serde(skip)]
    pub config_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            general: GeneralConfig::default(),
            appearance: AppearanceConfig::default(),
            tabs: TabsConfig::default(),
            toolbar: ToolbarConfig::default(),
            sidebar: SidebarConfig::default(),
            new_tab: NewTabConfig::default(),
            search: SearchConfig::default(),
            privacy: PrivacyConfig::default(),
            ai: AiConfig::default(),
            sync: SyncConfig::default(),
            shortcuts: ShortcutsConfig::default(),
            advanced: AdvancedConfig::default(),
            extensions: ExtensionsConfig::default(),
            config_dir: None,
        }
    }
}

/// Current config version for migrations
pub const CONFIG_VERSION: u32 = 1;

/// General settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub language: String,
    pub auto_update: bool,
    pub check_updates_on_startup: bool,
    pub send_crash_reports: bool,
    pub send_usage_stats: bool,
    pub hardware_acceleration: bool,
    pub startup_behavior: StartupBehavior,
    pub restore_session: bool,
    pub confirm_close_multiple_tabs: bool,
    pub confirm_close_window: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: "en-US".into(),
            auto_update: true,
            check_updates_on_startup: true,
            send_crash_reports: false,
            send_usage_stats: false,
            hardware_acceleration: true,
            startup_behavior: StartupBehavior::RestoreSession,
            restore_session: true,
            confirm_close_multiple_tabs: true,
            confirm_close_window: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupBehavior {
    NewTabPage,
    Homepage,
    RestoreSession,
    LastOpenedTabs,
}

/// Appearance settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme_mode: ThemeMode,
    pub theme_id: String,
    pub custom_theme: Option<ThemeOverride>,
    pub font_ui: String,
    pub font_heading: String,
    pub font_mono: String,
    pub font_size: f32,
    pub font_scale: f32,
    pub density: UiDensity,
    pub animations: bool,
    pub reduced_motion: bool,
    pub seasonal_effects: bool,
    pub theme_priority: ThemePriority,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::System,
            theme_id: "autumn".into(),
            custom_theme: None,
            font_ui: "Inter".into(),
            font_heading: "Space Grotesk".into(),
            font_mono: "JetBrains Mono".into(),
            font_size: 14.0,
            font_scale: 1.0,
            density: UiDensity::Normal,
            animations: true,
            reduced_motion: false,
            seasonal_effects: true,
            theme_priority: ThemePriority::SeasonOverTime,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    System,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    Normal,
    Spacious,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePriority {
    SeasonOverTime,
    TimeOverSeason,
    ManualOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ThemeOverride {
    pub variables: HashMap<String, String>,
}

/// Tabs settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TabsConfig {
    pub tab_bar_position: TabBarPosition,
    pub vertical_tabs_collapsed: bool,
    pub show_tab_icons: bool,
    pub show_tab_close_button: TabCloseButton,
    pub tab_width: TabWidth,
    pub new_tab_position: NewTabPosition,
    pub close_tab_behavior: CloseTabBehavior,
    pub discard_inactive_tabs: bool,
    pub discard_timeout_minutes: u32,
    pub tab_groups_enabled: bool,
    pub tab_group_colors: Vec<String>,
    pub pinned_tab_size: f32,
    pub double_click_to_close: bool,
    pub middle_click_to_close: bool,
}

impl Default for TabsConfig {
    fn default() -> Self {
        Self {
            tab_bar_position: TabBarPosition::Top,
            vertical_tabs_collapsed: false,
            show_tab_icons: true,
            show_tab_close_button: TabCloseButton::Hover,
            tab_width: TabWidth::Medium,
            new_tab_position: NewTabPosition::AfterCurrent,
            close_tab_behavior: CloseTabBehavior::ActivatePrevious,
            discard_inactive_tabs: true,
            discard_timeout_minutes: 30,
            tab_groups_enabled: true,
            tab_group_colors: vec![
                "#EE8434".into(), // pumpkin
                "#3B82F6".into(), // blue
                "#22C55E".into(), // green
                "#F59E0B".into(), // amber
                "#A855F7".into(), // purple
                "#EC4899".into(), // pink
                "#06B6D4".into(), // cyan
                "#EF4444".into(), // red
            ],
            pinned_tab_size: 36.0,
            double_click_to_close: false,
            middle_click_to_close: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabCloseButton {
    Always,
    Hover,
    ActiveOnly,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabWidth {
    Fixed,
    Medium,
    Wide,
    Flexible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewTabPosition {
    AfterCurrent,
    AtEnd,
    AtStart,
    AfterGroup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseTabBehavior {
    ActivatePrevious,
    ActivateNext,
    ActivateLastUsed,
    ActivateFirst,
}

/// Toolbar settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolbarConfig {
    pub show_back_forward: bool,
    pub show_reload: bool,
    pub show_home: bool,
    pub home_url: String,
    pub show_bookmarks_bar: bool,
    pub bookmarks_bar_behavior: BookmarksBarBehavior,
    pub address_bar_search: bool,
    pub address_bar_suggestions: bool,
    pub show_extension_icons: bool,
    pub show_profile_avatar: bool,
}

impl Default for ToolbarConfig {
    fn default() -> Self {
        Self {
            show_back_forward: true,
            show_reload: true,
            show_home: false,
            home_url: "https://duckduckgo.com".into(),
            show_bookmarks_bar: false,
            bookmarks_bar_behavior: BookmarksBarBehavior::NewTabOnly,
            address_bar_search: true,
            address_bar_suggestions: true,
            show_extension_icons: true,
            show_profile_avatar: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookmarksBarBehavior {
    Always,
    NewTabOnly,
    Never,
}

/// Sidebar settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SidebarConfig {
    pub position: SidebarPosition,
    pub width: f32,
    pub collapsed_width: f32,
    pub auto_collapse: bool,
    pub show_workspaces: bool,
    pub show_messengers: bool,
    pub show_music: bool,
    pub show_reading_list: bool,
    pub show_history: bool,
    pub show_downloads: bool,
    pub show_extensions: bool,
    pub messenger_accounts: Vec<MessengerAccount>,
}

impl Default for SidebarConfig {
    fn default() -> Self {
        Self {
            position: SidebarPosition::Left,
            width: 280.0,
            collapsed_width: 48.0,
            auto_collapse: false,
            show_workspaces: true,
            show_messengers: true,
            show_music: true,
            show_reading_list: true,
            show_history: true,
            show_downloads: true,
            show_extensions: true,
            messenger_accounts: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarPosition {
    Left,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessengerAccount {
    pub id: String,
    pub service: MessengerService,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessengerService {
    WhatsApp,
    Telegram,
    Discord,
    Slack,
    Messenger,
    Signal,
    Custom,
}

/// New tab page settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NewTabConfig {
    pub show_wordmark: bool,
    pub show_search_box: bool,
    pub search_box_engine: String,
    pub show_shortcuts: bool,
    pub shortcuts_count: u8,
    pub shortcuts_pinned_only: bool,
    pub background: NewTabBackground,
    pub widgets: Vec<NewTabWidget>,
}

impl Default for NewTabConfig {
    fn default() -> Self {
        Self {
            show_wordmark: true,
            show_search_box: true,
            search_box_engine: "duckduckgo".into(),
            show_shortcuts: true,
            shortcuts_count: 8,
            shortcuts_pinned_only: false,
            background: NewTabBackground::Gradient,
            widgets: vec![
                NewTabWidget::Clock,
                NewTabWidget::Weather,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewTabBackground {
    Solid,
    Gradient,
    Image,
    Daily,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewTabWidget {
    Clock,
    Weather,
    Todo,
    Notes,
    FocusTimer,
    Shortcuts,
    Bookmarks,
    History,
    ReadingList,
}

/// Search settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    pub default_engine: String,
    pub engines: Vec<SearchEngine>,
    pub shortcuts: Vec<SearchShortcut>,
    pub show_suggestions: bool,
    pub suggest_in_address_bar: bool,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            default_engine: "duckduckgo".into(),
            engines: vec![
                SearchEngine {
                    id: "duckduckgo".into(),
                    name: "DuckDuckGo".into(),
                    url_template: "https://duckduckgo.com/?q={query}".into(),
                    suggest_url_template: Some("https://duckduckgo.com/ac/?q={query}".into()),
                    icon_url: Some("https://duckduckgo.com/favicon.ico".into()),
                    is_default: true,
                    uses_post: false,
                },
                SearchEngine {
                    id: "brave".into(),
                    name: "Brave Search".into(),
                    url_template: "https://search.brave.com/search?q={query}".into(),
                    suggest_url_template: Some("https://search.brave.com/api/suggest?q={query}".into()),
                    icon_url: Some("https://search.brave.com/favicon.ico".into()),
                    is_default: false,
                    uses_post: false,
                },
                SearchEngine {
                    id: "google".into(),
                    name: "Google".into(),
                    url_template: "https://www.google.com/search?q={query}".into(),
                    suggest_url_template: Some("https://www.google.com/complete/search?q={query}".into()),
                    icon_url: Some("https://www.google.com/favicon.ico".into()),
                    is_default: false,
                    uses_post: false,
                },
            ],
            shortcuts: vec![
                SearchShortcut {
                    trigger: "gh".into(),
                    name: "GitHub".into(),
                    url_template: "https://github.com/search?q={query}".into(),
                    is_default: true,
                },
                SearchShortcut {
                    trigger: "ddg".into(),
                    name: "DuckDuckGo".into(),
                    url_template: "https://duckduckgo.com/?q={query}".into(),
                    is_default: true,
                },
                SearchShortcut {
                    trigger: "wiki".into(),
                    name: "Wikipedia".into(),
                    url_template: "https://en.wikipedia.org/w/index.php?search={query}".into(),
                    is_default: true,
                },
                SearchShortcut {
                    trigger: "yt".into(),
                    name: "YouTube".into(),
                    url_template: "https://www.youtube.com/results?search_query={query}".into(),
                    is_default: true,
                },
                SearchShortcut {
                    trigger: "npm".into(),
                    name: "npm".into(),
                    url_template: "https://www.npmjs.com/search?q={query}".into(),
                    is_default: true,
                },
                SearchShortcut {
                    trigger: "crates".into(),
                    name: "crates.io".into(),
                    url_template: "https://crates.io/search?q={query}".into(),
                    is_default: true,
                },
            ],
            show_suggestions: true,
            suggest_in_address_bar: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchEngine {
    pub id: String,
    pub name: String,
    pub url_template: String,
    pub suggest_url_template: Option<String>,
    pub icon_url: Option<String>,
    pub is_default: bool,
    pub uses_post: bool,
}

/// Privacy settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    pub ad_blocker_enabled: bool,
    pub ad_blocker_lists: Vec<String>,
    pub ad_blocker_custom_rules: Vec<String>,
    pub ad_blocker_allowlist: Vec<String>,
    pub block_third_party_cookies: bool,
    pub block_cookie_banners: bool,
    pub https_only_mode: bool,
    pub do_not_track: bool,
    pub clear_on_exit: ClearOnExitConfig,
    pub fingerprinting_protection: bool,
    pub referral_header_trim: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            ad_blocker_enabled: true,
            ad_blocker_lists: vec![
                "easylist".into(),
                "easyprivacy".into(),
            ],
            ad_blocker_custom_rules: vec![],
            ad_blocker_allowlist: vec![],
            block_third_party_cookies: false,
            block_cookie_banners: true,
            https_only_mode: false,
            do_not_track: true,
            clear_on_exit: ClearOnExitConfig::default(),
            fingerprinting_protection: false,
            referral_header_trim: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ClearOnExitConfig {
    pub history: bool,
    pub cookies: bool,
    pub cache: bool,
    pub downloads: bool,
    pub form_data: bool,
    pub passwords: bool,
    pub site_settings: bool,
}

/// AI settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    pub enabled: bool,
    pub endpoint: String,
    pub model: String,
    pub api_key_keychain_entry: String,
    pub system_prompt: String,
    pub send_page_context: bool,
    pub temperature: f32,
    pub max_tokens: u32,
    pub quick_actions: Vec<AiQuickAction>,
    pub agent_permissions: AgentPermissions,
    pub project_ai_enabled: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            endpoint: "https://integrate.api.nvidia.com/v1".into(),
            model: "meta/llama-3.3-70b-instruct".into(),
            api_key_keychain_entry: "oxide.ai.api_key".into(),
            system_prompt: "You are a helpful AI assistant integrated into the Oxide browser. You have access to the current page content when the user enables it. Be concise and helpful.".into(),
            send_page_context: false,
            temperature: 0.7,
            max_tokens: 4096,
            quick_actions: vec![
                AiQuickAction {
                    id: "summarize".into(),
                    name: "Summarize Page".into(),
                    prompt: "Summarize the current page in 3-5 bullet points.".into(),
                    icon: "file-text".into(),
                },
                AiQuickAction {
                    id: "explain".into(),
                    name: "Explain Selection".into(),
                    prompt: "Explain the selected text in simple terms.".into(),
                    icon: "lightbulb".into(),
                },
                AiQuickAction {
                    id: "translate".into(),
                    name: "Translate".into(),
                    prompt: "Translate the selected text or page to English.".into(),
                    icon: "globe".into(),
                },
            ],
            agent_permissions: AgentPermissions::default(),
            project_ai_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiQuickAction {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub icon: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AgentPermissions {
    pub allow_navigation: bool,
    pub allow_click: bool,
    pub allow_type: bool,
    pub allow_scroll: bool,
    pub allow_extract: bool,
    pub allow_script: bool,
    pub allow_form_fill: PermissionLevel,
    pub allow_submit: PermissionLevel,
    pub allow_purchase: PermissionLevel,
    pub allow_login: PermissionLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PermissionLevel {
    #[default]
    Allow,
    Ask,
    Block,
}

/// Sync settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub enabled: bool,
    pub server_url: String,
    pub username: String,
    pub encrypt_local: bool,
    pub sync_passwords: bool,
    pub sync_cards: bool,
    pub sync_bookmarks: bool,
    pub sync_history: bool,
    pub sync_tabs: bool,
    pub sync_notes: bool,
    pub sync_settings: bool,
    pub sync_extensions: bool,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server_url: "https://sync.oxide-browser.example".into(),
            username: String::new(),
            encrypt_local: true,
            sync_passwords: true,
            sync_cards: true,
            sync_bookmarks: true,
            sync_history: true,
            sync_tabs: true,
            sync_notes: true,
            sync_settings: false,
            sync_extensions: false,
        }
    }
}

/// Shortcuts settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutsConfig {
    pub keybinds: Vec<Keybind>,
    pub mouse_gestures: Vec<MouseGesture>,
    pub command_bar_enabled: bool,
    pub command_bar_shortcut: String,
}

impl Default for ShortcutsConfig {
    fn default() -> Self {
        Self {
            keybinds: default_keybinds(),
            mouse_gestures: default_mouse_gestures(),
            command_bar_enabled: true,
            command_bar_shortcut: "Ctrl+K".into(),
        }
    }
}

fn default_keybinds() -> Vec<Keybind> {
    vec![
        // Tabs
        Keybind { id: Ulid::new(), key: "Ctrl+T".into(), action: KeybindAction::TabAction(TabAction::New), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+W".into(), action: KeybindAction::TabAction(TabAction::Close), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+T".into(), action: KeybindAction::TabAction(TabAction::ReopenClosed), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Tab".into(), action: KeybindAction::TabAction(TabAction::MoveRight), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+Tab".into(), action: KeybindAction::TabAction(TabAction::MoveLeft), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+1".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 1 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+2".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 2 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+3".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 3 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+4".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 4 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+5".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 5 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+6".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 6 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+7".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 7 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+8".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 8 }), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+9".into(), action: KeybindAction::TabAction(TabAction::SelectByIndex { index: 9 }), when: KeybindWhen::Always, enabled: true },
        // Navigation
        Keybind { id: Ulid::new(), key: "Alt+Left".into(), action: KeybindAction::NavAction(NavAction::Back), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Alt+Right".into(), action: KeybindAction::NavAction(NavAction::Forward), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "F5".into(), action: KeybindAction::NavAction(NavAction::Reload), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+F5".into(), action: KeybindAction::NavAction(NavAction::ReloadBypassCache), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Esc".into(), action: KeybindAction::NavAction(NavAction::Stop), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+L".into(), action: KeybindAction::NavAction(NavAction::FocusAddressBar), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+K".into(), action: KeybindAction::NavAction(NavAction::FocusSearch), when: KeybindWhen::Always, enabled: true },
        // Windows
        Keybind { id: Ulid::new(), key: "Ctrl+N".into(), action: KeybindAction::WindowAction(WindowAction::New), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+N".into(), action: KeybindAction::WindowAction(WindowAction::NewPrivate), when: KeybindWhen::Always, enabled: true },
        // Panels
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+A".into(), action: KeybindAction::PanelAction(PanelAction::ToggleAi), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+B".into(), action: KeybindAction::PanelAction(PanelAction::ToggleBookmarks), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+H".into(), action: KeybindAction::PanelAction(PanelAction::ToggleHistory), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+J".into(), action: KeybindAction::PanelAction(PanelAction::ToggleDownloads), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "F12".into(), action: KeybindAction::PanelAction(PanelAction::ToggleDevTools), when: KeybindWhen::Always, enabled: true },
        Keybind { id: Ulid::new(), key: "Ctrl+Shift+P".into(), action: KeybindAction::PanelAction(PanelAction::ToggleCommandBar), when: KeybindWhen::Always, enabled: true },
    ]
}

fn default_mouse_gestures() -> Vec<MouseGesture> {
    vec![
        MouseGesture { id: Ulid::new(), name: "Back".into(), pattern: "←".into(), action: GestureAction::Back, enabled: true },
        MouseGesture { id: Ulid::new(), name: "Forward".into(), pattern: "→".into(), action: GestureAction::Forward, enabled: true },
        MouseGesture { id: Ulid::new(), name: "Close Tab".into(), pattern: "↓→".into(), action: GestureAction::CloseTab, enabled: true },
        MouseGesture { id: Ulid::new(), name: "New Tab".into(), pattern: "↑".into(), action: GestureAction::NewTab, enabled: true },
        MouseGesture { id: Ulid::new(), name: "Previous Tab".into(), pattern: "←↑".into(), action: GestureAction::PreviousTab, enabled: true },
        MouseGesture { id: Ulid::new(), name: "Next Tab".into(), pattern: "→↑".into(), action: GestureAction::NextTab, enabled: true },
        MouseGesture { id: Ulid::new(), name: "Reload".into(), pattern: "↑↓".into(), action: GestureAction::Reload, enabled: true },
    ]
}

/// Advanced settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AdvancedConfig {
    pub custom_css: String,
    pub custom_js: String,
    pub userscripts: Vec<UserscriptConfig>,
    pub experimental_flags: HashMap<String, bool>,
    pub debug_menu: bool,
    pub devtools_shortcut: bool,
    pub log_level: LogLevel,
}

impl Default for AdvancedConfig {
    fn default() -> Self {
        Self {
            custom_css: String::new(),
            custom_js: String::new(),
            userscripts: vec![],
            experimental_flags: HashMap::new(),
            debug_menu: false,
            devtools_shortcut: true,
            log_level: LogLevel::Info,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserscriptConfig {
    pub id: Ulid,
    pub name: String,
    pub match_patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub script: String,
    pub enabled: bool,
    pub run_at: String,
}

/// Extensions settings
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionsConfig {
    pub enabled: bool,
    pub developer_mode: bool,
    pub allow_local_files: bool,
    pub extensions_dir: Option<PathBuf>,
}

impl Default for ExtensionsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            developer_mode: false,
            allow_local_files: false,
            extensions_dir: None,
        }
    }
}

impl Config {
    /// Load configuration from disk
    pub fn load() -> OxideResult<Self> {
        let config_dir = Self::config_dir()?;
        let config_path = config_dir.join("config.toml");
        
        if config_path.exists() {
            let content = std::fs::read_to_string(&config_path)?;
            let mut config: Config = toml::from_str(&content)?;
            config.config_dir = Some(config_dir);
            config.migrate()?;
            Ok(config)
        } else {
            let mut config = Config::default();
            config.config_dir = Some(config_dir.clone());
            config.save()?;
            Ok(config)
        }
    }

    /// Save configuration to disk
    pub fn save(&self) -> OxideResult<()> {
        let config_dir = self.config_dir.as_ref()
            .ok_or_else(|| OxideError::Config("Config directory not set".into()))?;
        let config_path = config_dir.join("config.toml");
        
        std::fs::create_dir_all(config_dir)?;
        let content = toml::to_string_pretty(self)?;
        std::fs::write(config_path, content)?;
        Ok(())
    }

    /// Get the config directory for this platform
    pub fn config_dir() -> OxideResult<PathBuf> {
        let base = dirs::config_dir()
            .ok_or_else(|| OxideError::Config("Could not determine config directory".into()))?;
        Ok(base.join("oxide"))
    }

    /// Get the data directory (for databases, caches, etc.)
    pub fn data_dir() -> OxideResult<PathBuf> {
        let base = dirs::data_dir()
            .ok_or_else(|| OxideError::Config("Could not determine data directory".into()))?;
        Ok(base.join("oxide"))
    }

    /// Migrate config from older versions
    fn migrate(&mut self) -> OxideResult<()> {
        while self.version < CONFIG_VERSION {
            self.version += 1;
            // Future migrations go here
            tracing::info!("Migrated config to version {}", self.version);
        }
        Ok(())
    }

    /// Get a value by dot-notation path (for settings UI)
    pub fn get_value(&self, path: &str) -> Option<serde_json::Value> {
        let value = serde_json::to_value(self).ok()?;
        path.split('.').fold(Some(value), |v, key| v.and_then(|v| v.get(key).cloned()))
    }

    /// Set a value by dot-notation path (for settings UI)
    pub fn set_value(&mut self, path: &str, value: serde_json::Value) -> OxideResult<()> {
        let mut current = serde_json::to_value(&*self)?;
        let keys: Vec<&str> = path.split('.').collect();
        let mut target = &mut current;
        
        for (i, key) in keys.iter().enumerate() {
            if i == keys.len() - 1 {
                if let Some(obj) = target.as_object_mut() {
                    obj.insert(key.to_string(), value.clone());
                } else {
                    return Err(OxideError::Config("Invalid config path".into()));
                }
            } else {
                target = target.get_mut(key)
                    .ok_or_else(|| OxideError::Config(format!("Config path not found: {}", key)))?;
            }
        }
        
        *self = serde_json::from_value(current)?;
        Ok(())
    }
}
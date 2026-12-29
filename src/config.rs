//! TOML settings stored in the OS config directory.
//!
//! The file lives at `<config dir>/config.toml`, where the config dir comes from
//! [`directories::ProjectDirs`] using `brand::APP_DIR_NAME`:
//!
//! | Platform | Typical location |
//! |----------|------------------|
//! | Windows  | `%APPDATA%\\oxide-browser\\config\\config.toml` |
//! | macOS    | `~/Library/Application Support/oxide-browser/config.toml` |
//! | Linux    | `$XDG_CONFIG_HOME/oxide-browser/config.toml` |
//!
//! Every field has a [`Default`] and the struct uses `#[serde(default)]`, so partial
//! or older config files still load. Unknown keys are ignored.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};
use serde::{Deserialize, Deserializer, Serialize};

use crate::brand::APP_DIR_NAME;

/// File name of the settings file inside the config directory.
pub const CONFIG_FILE_NAME: &str = "config.toml";

/// Default accent preset; matches `data-accent="burnt-orange"` in `ui/index.html`.
pub const DEFAULT_ACCENT_PRESET: &str = "burnt-orange";

#[allow(dead_code)]
/// Accent presets defined by the UI stylesheet.
pub const ACCENT_PRESETS: [&str; 5] = [
    "burnt-orange",
    "amber-gold",
    "autumn-olive",
    "copper-rose",
    "crimson-maple",
];

/// Allowed range for [`Config::default_zoom`].
pub const MIN_ZOOM: f64 = 0.25;
/// Allowed range for [`Config::default_zoom`].
pub const MAX_ZOOM: f64 = 5.0;

/// Errors produced while loading or saving settings.
#[derive(Debug)]
pub enum ConfigError {
    /// The OS config directory could not be determined.
    NoConfigDir,
    Io(io::Error),
    Parse(toml::de::Error),
    Serialize(toml::ser::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::NoConfigDir => write!(f, "could not determine the OS config directory"),
            ConfigError::Io(e) => write!(f, "config I/O error: {e}"),
            ConfigError::Parse(e) => write!(f, "invalid config TOML: {e}"),
            ConfigError::Serialize(e) => write!(f, "could not serialize config: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ConfigError::Io(e) => Some(e),
            ConfigError::Parse(e) => Some(e),
            ConfigError::Serialize(e) => Some(e),
            ConfigError::NoConfigDir => None,
        }
    }
}

impl From<io::Error> for ConfigError {
    fn from(e: io::Error) -> Self {
        ConfigError::Io(e)
    }
}

/// Returns the project directories for Oxide, or `None` if the home dir is unknown.
pub fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("", "", APP_DIR_NAME)
}

/// OS config directory for Oxide (`<config dir>`).
pub fn config_dir() -> Option<PathBuf> {
    project_dirs().map(|d| d.config_dir().to_path_buf())
}

/// OS data directory for Oxide (database, filter lists, ad-block stats).
pub fn data_dir() -> Option<PathBuf> {
    project_dirs().map(|d| d.data_dir().to_path_buf())
}

/// Directory that stores custom `.tob` theme files (`<config dir>/themes`).
pub fn themes_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join(crate::themes::THEMES_DIR_NAME))
}

/// The user's Downloads folder, falling back to `<home>/Downloads` and then the temp dir.
pub fn downloads_dir() -> PathBuf {
    if let Some(dirs) = UserDirs::new() {
        if let Some(d) = dirs.download_dir() {
            return d.to_path_buf();
        }
        return dirs.home_dir().join("Downloads");
    }
    std::env::temp_dir().join(APP_DIR_NAME).join("Downloads")
}

/// Search engine used for queries typed into the address bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    Google,
    Bing,
    Brave,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 4] = [
        SearchEngine::DuckDuckGo,
        SearchEngine::Google,
        SearchEngine::Bing,
        SearchEngine::Brave,
    ];

    /// Human-readable name.
    pub fn display_name(self) -> &'static str {
        match self {
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Google => "Google",
            SearchEngine::Bing => "Bing",
            SearchEngine::Brave => "Brave Search",
        }
    }

    /// Stable lowercase identifier (handy for IPC / UI).
    pub fn id(self) -> &'static str {
        match self {
            SearchEngine::DuckDuckGo => "duckduckgo",
            SearchEngine::Google => "google",
            SearchEngine::Bing => "bing",
            SearchEngine::Brave => "brave",
        }
    }

    /// Parses an identifier or display name case-insensitively.
    pub fn from_id(id: &str) -> Option<SearchEngine> {
        let id = id.trim().to_ascii_lowercase();
        SearchEngine::ALL
            .into_iter()
            .find(|e| e.id() == id || e.display_name().to_ascii_lowercase() == id)
    }

    /// Search URL prefix; append the percent-encoded query.
    pub fn search_url_prefix(self) -> &'static str {
        match self {
            SearchEngine::DuckDuckGo => "https://duckduckgo.com/?q=",
            SearchEngine::Google => "https://www.google.com/search?q=",
            SearchEngine::Bing => "https://www.bing.com/search?q=",
            SearchEngine::Brave => "https://search.brave.com/search?q=",
        }
    }

    /// Search URL template with a `{query}` placeholder.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn search_url_template(self) -> String {
        format!("{}{{query}}", self.search_url_prefix())
    }

    /// Builds a search URL for `query` (percent-encoded).
    pub fn search_url(self, query: &str) -> String {
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        format!("{}{}", self.search_url_prefix(), encoded)
    }
}

impl<'de> Deserialize<'de> for SearchEngine {
    /// Accepts ids case-insensitively: "duckduckgo", "DuckDuckGo", "google", ...
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        SearchEngine::from_id(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown search engine: {s}")))
    }
}

/// Tab strip orientation. Default: [`TabLayout::Horizontal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum TabLayout {
    #[default]
    Horizontal,
    Vertical,
}

impl TabLayout {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "horizontal" | "top" => Some(Self::Horizontal),
            "vertical" | "side" | "sidebar" => Some(Self::Vertical),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    pub fn is_vertical(self) -> bool {
        matches!(self, Self::Vertical)
    }
}

impl<'de> Deserialize<'de> for TabLayout {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        TabLayout::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown tab layout: {s}")))
    }
}

/// What to show when the browser starts. Default: [`StartupBehavior::Continue`]
/// ("Continue where I left off").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum StartupBehavior {
    /// Restore the tabs from the last session.
    #[default]
    Continue,
    /// Open a single new tab.
    NewTab,
}

fn deserialize_zoom<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: Deserializer<'de>,
{
    // Accept integers (e.g. `default_zoom = 1`) as well as floats.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Num {
        F(f64),
        I(i64),
    }
    let z = match Num::deserialize(deserializer)? {
        Num::F(f) => f,
        Num::I(i) => i as f64,
    };
    Ok(clamp_zoom(z))
}

/// Clamps a zoom factor into `MIN_ZOOM..=MAX_ZOOM`; non-finite values become `1.0`.
pub fn clamp_zoom(z: f64) -> f64 {
    if z.is_finite() {
        z.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

/// Normalizes a site entry for the ad-block allowlist: strips scheme, path, port and a
/// leading `www.`, and lowercases it. Returns `None` for empty/invalid input.
pub fn normalize_site(input: &str) -> Option<String> {
    let mut s = input.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some(idx) = s.find("://") {
        s = s[idx + 3..].to_string();
    }
    // Drop path/query/fragment.
    if let Some(idx) = s.find(['/', '?', '#']) {
        s.truncate(idx);
    }
    // Drop userinfo.
    if let Some(idx) = s.rfind('@') {
        s = s[idx + 1..].to_string();
    }
    // Drop port (but keep IPv6 brackets intact).
    if s.starts_with('[') {
        if let Some(end) = s.find(']') {
            s.truncate(end + 1);
        }
    } else if let Some(idx) = s.find(':') {
        s.truncate(idx);
    }
    let s = s.trim_end_matches('.').trim_start_matches("*.");
    let s = s.strip_prefix("www.").unwrap_or(s);
    if s.is_empty() || s.chars().any(|c| c.is_whitespace()) {
        None
    } else {
        Some(s.to_string())
    }
}

/// Returns true if `host` equals `site` or is a subdomain of it.
pub fn host_matches_site(host: &str, site: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    host == site || host.ends_with(&format!(".{site}"))
}

/// Extracts the host from a URL string (lowercased, without `www.`).
pub fn host_of_url(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_string()))
        .and_then(|h| normalize_site(&h))
}

/// User settings persisted as TOML.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub search_engine: SearchEngine,
    /// Default: `Continue`.
    pub startup_behavior: StartupBehavior,
    pub show_bookmarks_bar: bool,
    #[serde(deserialize_with = "deserialize_zoom")]
    pub default_zoom: f64,
    pub accent_preset: String,
    pub adblock_enabled: bool,
    /// Sites (normalized hostnames) where ad blocking is disabled.
    pub adblock_allowlist: Vec<String>,
    pub https_only: bool,
    /// Horizontal tab strip (default) or vertical sidebar.
    pub tab_layout: TabLayout,
    /// When vertical tabs are on, collapse the sidebar to a 52 px icon rail.
    pub vertical_sidebar_collapsed: bool,
    /// Minutes of idle time before the password vault locks. `0` disables auto-lock.
    pub vault_auto_lock_minutes: u32,
    /// Active theme id (`warm-autumn` by default). Missing custom themes fall back at runtime.
    pub active_theme: String,
    /// Automatically check GitHub's public releases endpoint for Oxide updates.
    pub auto_check_updates: bool,
    /// Update channel: `beta` (includes prereleases, default) or `stable`.
    pub update_channel: crate::updater::UpdateChannel,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            search_engine: SearchEngine::DuckDuckGo,
            startup_behavior: StartupBehavior::Continue,
            show_bookmarks_bar: true,
            default_zoom: 1.0,
            accent_preset: DEFAULT_ACCENT_PRESET.to_string(),
            adblock_enabled: true,
            adblock_allowlist: Vec::new(),
            https_only: false,
            tab_layout: TabLayout::Horizontal,
            vertical_sidebar_collapsed: false,
            vault_auto_lock_minutes: crate::vault::DEFAULT_AUTO_LOCK_MINUTES,
            active_theme: crate::themes::DEFAULT_THEME_ID.to_string(),
            auto_check_updates: true,
            update_channel: crate::updater::UpdateChannel::Beta,
        }
    }
}

impl Config {
    /// Path of the settings file in the OS config directory.
    pub fn config_path() -> Result<PathBuf, ConfigError> {
        config_dir()
            .map(|d| d.join(CONFIG_FILE_NAME))
            .ok_or(ConfigError::NoConfigDir)
    }

    /// Loads settings from the OS config directory. A missing file yields defaults.
    pub fn load() -> Result<Config, ConfigError> {
        Self::load_from_path(&Self::config_path()?)
    }

    /// Like [`Config::load`], but falls back to defaults (and logs a warning) on error.
    pub fn load_or_default() -> Config {
        match Self::load() {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("failed to load config, using defaults: {e}");
                Config::default()
            }
        }
    }

    /// Saves settings to the OS config directory.
    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to_path(&Self::config_path()?)
    }

    /// Loads settings from `path`. A missing file yields defaults.
    pub fn load_from_path(path: &Path) -> Result<Config, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(ConfigError::Io(e)),
        };
        let mut cfg: Config = toml::from_str(&text).map_err(ConfigError::Parse)?;
        cfg.normalize();
        Ok(cfg)
    }

    /// Saves settings to `path` (creating parent directories). Writes to a temp file
    /// first and renames it, so a crash cannot leave a half-written config.
    pub fn save_to_path(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut cfg = self.clone();
        cfg.normalize();
        let text = toml::to_string_pretty(&cfg).map_err(ConfigError::Serialize)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text)?;
        if fs::rename(&tmp, path).is_err() {
            // Some platforms refuse to rename over an existing file.
            fs::remove_file(path).ok();
            fs::rename(&tmp, path)?;
        }
        Ok(())
    }

    /// Clamps zoom, normalizes and de-duplicates the allowlist.
    pub fn normalize(&mut self) {
        self.default_zoom = clamp_zoom(self.default_zoom);
        if self.accent_preset.trim().is_empty() {
            self.accent_preset = DEFAULT_ACCENT_PRESET.to_string();
        }
        if self.vault_auto_lock_minutes > 24 * 60 {
            self.vault_auto_lock_minutes = 24 * 60;
        }
        let raw = self.active_theme.trim();
        if raw.contains('/') || raw.contains('\\') || raw.contains("..") {
            self.active_theme = crate::themes::DEFAULT_THEME_ID.to_string();
        } else {
            let slug = crate::themes::slugify(raw);
            if crate::themes::is_safe_id(&slug) {
                self.active_theme = slug;
            } else {
                self.active_theme = crate::themes::DEFAULT_THEME_ID.to_string();
            }
        }
        let mut seen = Vec::new();
        for site in &self.adblock_allowlist {
            if let Some(n) = normalize_site(site) {
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
        }
        self.adblock_allowlist = seen;
    }

    /// Adds a site to the ad-block allowlist. Returns true if it was newly added.
    pub fn allowlist_add(&mut self, site: &str) -> bool {
        match normalize_site(site) {
            Some(n) if !self.adblock_allowlist.contains(&n) => {
                self.adblock_allowlist.push(n);
                true
            }
            _ => false,
        }
    }

    /// Removes a site from the ad-block allowlist. Returns true if it was present.
    #[allow(dead_code)]
    pub fn allowlist_remove(&mut self, site: &str) -> bool {
        let Some(n) = normalize_site(site) else {
            return false;
        };
        let before = self.adblock_allowlist.len();
        self.adblock_allowlist.retain(|s| *s != n);
        before != self.adblock_allowlist.len()
    }

    /// Re-enables blocking for `site` by removing the matching allowlist entry and any
    /// parent-domain entry that currently covers it (e.g. `example.com` when toggling
    /// `sub.example.com`). Returns true if the allowlist changed.
    pub fn allowlist_remove_covering(&mut self, site: &str) -> bool {
        let Some(host) = normalize_site(site) else {
            return false;
        };
        let before = self.adblock_allowlist.len();
        self.adblock_allowlist.retain(|entry| {
            let Some(n) = normalize_site(entry) else {
                return false;
            };
            n != host && !host_matches_site(&host, &n)
        });
        before != self.adblock_allowlist.len()
    }

    /// True if `host_or_url` (a hostname or full URL) is allowlisted, including
    /// subdomains of an allowlisted site.
    pub fn is_allowlisted(&self, host_or_url: &str) -> bool {
        let host = if host_or_url.contains("://") {
            host_of_url(host_or_url)
        } else {
            normalize_site(host_or_url)
        };
        let Some(host) = host else {
            return false;
        };
        self.adblock_allowlist
            .iter()
            .filter_map(|s| normalize_site(s))
            .any(|site| host_matches_site(&host, &site))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-config-test-{}-{}-{}",
            std::process::id(),
            name,
            uuid::Uuid::new_v4()
        ));
        dir.join("nested").join(CONFIG_FILE_NAME)
    }

    #[test]
    fn defaults_are_sensible() {
        let c = Config::default();
        assert_eq!(c.search_engine, SearchEngine::DuckDuckGo);
        assert_eq!(c.startup_behavior, StartupBehavior::Continue);
        assert!(c.show_bookmarks_bar);
        assert_eq!(c.default_zoom, 1.0);
        assert_eq!(c.accent_preset, "burnt-orange");
        assert!(c.adblock_enabled);
        assert!(c.adblock_allowlist.is_empty());
        assert!(!c.https_only);
        assert_eq!(c.tab_layout, TabLayout::Horizontal);
        assert!(!c.vertical_sidebar_collapsed);
        assert_eq!(c.vault_auto_lock_minutes, 15);
        assert_eq!(c.active_theme, "warm-autumn");
    }

    #[test]
    fn tab_layout_defaults_and_round_trip() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.tab_layout, TabLayout::Horizontal);
        assert!(!c.vertical_sidebar_collapsed);

        let c: Config = toml::from_str(
            "tab_layout = \"vertical\"\nvertical_sidebar_collapsed = true\n",
        )
        .unwrap();
        assert_eq!(c.tab_layout, TabLayout::Vertical);
        assert!(c.vertical_sidebar_collapsed);

        let c: Config = toml::from_str("tab_layout = \"Horizontal\"").unwrap();
        assert_eq!(c.tab_layout, TabLayout::Horizontal);
        assert!(toml::from_str::<Config>("tab_layout = \"diagonal\"").is_err());

        let path = temp_path("tablayout");
        let cfg = Config {
            tab_layout: TabLayout::Vertical,
            vertical_sidebar_collapsed: true,
            ..Config::default()
        };
        cfg.save_to_path(&path).unwrap();
        let loaded = Config::load_from_path(&path).unwrap();
        assert_eq!(loaded.tab_layout, TabLayout::Vertical);
        assert!(loaded.vertical_sidebar_collapsed);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("tab_layout"));
        assert!(text.contains("vertical"));
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();

        let json = serde_json::to_string(&TabLayout::Vertical).unwrap();
        assert_eq!(json, "\"vertical\"");
        assert_eq!(TabLayout::parse("SIDEBAR"), Some(TabLayout::Vertical));
        assert_eq!(TabLayout::Vertical.as_str(), "vertical");
    }

    #[test]
    fn round_trip_save_load() {
        let path = temp_path("roundtrip");
        let mut c = Config {
            search_engine: SearchEngine::Brave,
            startup_behavior: StartupBehavior::NewTab,
            show_bookmarks_bar: false,
            default_zoom: 1.25,
            accent_preset: "autumn-olive".into(),
            adblock_enabled: false,
            https_only: true,
            tab_layout: TabLayout::Vertical,
            vertical_sidebar_collapsed: true,
            active_theme: "forest-moss".into(),
            ..Config::default()
        };
        c.allowlist_add("https://www.Example.com/page");
        c.save_to_path(&path).unwrap();
        let loaded = Config::load_from_path(&path).unwrap();
        assert_eq!(loaded, c);
        assert_eq!(loaded.adblock_allowlist, vec!["example.com".to_string()]);
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn missing_file_gives_defaults() {
        let path = temp_path("missing");
        assert_eq!(Config::load_from_path(&path).unwrap(), Config::default());
    }

    #[test]
    fn partial_toml_uses_defaults() {
        let path = temp_path("partial");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "search_engine = \"Bing\"\nhttps_only = true\nfuture_key = 3\n",
        )
        .unwrap();
        let c = Config::load_from_path(&path).unwrap();
        assert_eq!(c.search_engine, SearchEngine::Bing);
        assert!(c.https_only);
        assert!(c.show_bookmarks_bar);
        assert_eq!(c.default_zoom, 1.0);
        assert_eq!(c.tab_layout, TabLayout::Horizontal);
        assert!(!c.vertical_sidebar_collapsed);
        assert_eq!(c.vault_auto_lock_minutes, 15);
        assert_eq!(c.active_theme, "warm-autumn");
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn vault_auto_lock_round_trip_and_clamp() {
        let c: Config = toml::from_str("vault_auto_lock_minutes = 5").unwrap();
        assert_eq!(c.vault_auto_lock_minutes, 5);
        let mut c = Config {
            vault_auto_lock_minutes: 10_000,
            ..Config::default()
        };
        c.normalize();
        assert_eq!(c.vault_auto_lock_minutes, 24 * 60);
        let path = temp_path("vaultlock");
        let cfg = Config {
            vault_auto_lock_minutes: 30,
            ..Config::default()
        };
        cfg.save_to_path(&path).unwrap();
        let loaded = Config::load_from_path(&path).unwrap();
        assert_eq!(loaded.vault_auto_lock_minutes, 30);
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn zoom_is_clamped_and_accepts_integers() {
        let c: Config = toml::from_str("default_zoom = 2").unwrap();
        assert_eq!(c.default_zoom, 2.0);
        let c: Config = toml::from_str("default_zoom = 50.0").unwrap();
        assert_eq!(c.default_zoom, MAX_ZOOM);
        let c: Config = toml::from_str("default_zoom = 0.01").unwrap();
        assert_eq!(c.default_zoom, MIN_ZOOM);
        assert_eq!(clamp_zoom(f64::NAN), 1.0);
    }

    #[test]
    fn invalid_toml_is_an_error() {
        let path = temp_path("invalid");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "search_engine = [").unwrap();
        assert!(matches!(
            Config::load_from_path(&path),
            Err(ConfigError::Parse(_))
        ));
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn allowlist_normalization() {
        assert_eq!(normalize_site(" HTTPS://WWW.Example.COM:443/a?b "), Some("example.com".into()));
        assert_eq!(normalize_site("*.ads.example.org"), Some("ads.example.org".into()));
        assert_eq!(normalize_site("localhost:3000"), Some("localhost".into()));
        assert_eq!(normalize_site("   "), None);

        let mut c = Config::default();
        assert!(c.allowlist_add("www.Example.com"));
        assert!(!c.allowlist_add("example.com/"));
        assert!(c.is_allowlisted("example.com"));
        assert!(c.is_allowlisted("https://shop.example.com/x"));
        assert!(!c.is_allowlisted("notexample.com"));
        assert!(c.allowlist_remove("EXAMPLE.com"));
        assert!(!c.is_allowlisted("example.com"));
    }

    #[test]
    fn allowlist_remove_covering_clears_parent_domain() {
        let mut c = Config::default();
        assert!(c.allowlist_add("example.com"));
        assert!(c.is_allowlisted("sub.example.com"));
        assert!(c.allowlist_remove_covering("sub.example.com"));
        assert!(!c.is_allowlisted("sub.example.com"));
        assert!(!c.is_allowlisted("example.com"));
        assert!(!c.allowlist_remove_covering("sub.example.com"));
    }

    #[test]
    fn search_engine_serde_matches_ui_ids() {
        let c: Config = toml::from_str("search_engine = \"duckduckgo\"").unwrap();
        assert_eq!(c.search_engine, SearchEngine::DuckDuckGo);
        let c: Config = toml::from_str("search_engine = \"Google\"").unwrap();
        assert_eq!(c.search_engine, SearchEngine::Google);
        assert!(toml::from_str::<Config>("search_engine = \"altavista\"").is_err());
        let json = serde_json::to_string(&SearchEngine::Brave).unwrap();
        assert_eq!(json, "\"brave\"");
    }

    #[test]
    fn active_theme_round_trip_and_fallback() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c.active_theme, "warm-autumn");
        let c: Config = toml::from_str("active_theme = \"Forest Moss\"").unwrap();
        let mut c = c;
        c.normalize();
        assert_eq!(c.active_theme, "forest-moss");
        let mut c = Config {
            active_theme: "../etc/passwd".into(),
            ..Config::default()
        };
        c.normalize();
        assert_eq!(c.active_theme, "warm-autumn");

        let path = temp_path("theme");
        let cfg = Config {
            active_theme: "midnight-slate".into(),
            ..Config::default()
        };
        cfg.save_to_path(&path).unwrap();
        let loaded = Config::load_from_path(&path).unwrap();
        assert_eq!(loaded.active_theme, "midnight-slate");
        fs::remove_dir_all(path.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn search_engine_helpers() {
        assert_eq!(SearchEngine::from_id("Google"), Some(SearchEngine::Google));
        assert_eq!(SearchEngine::from_id("brave search"), Some(SearchEngine::Brave));
        assert_eq!(SearchEngine::from_id("nope"), None);
        assert_eq!(
            SearchEngine::DuckDuckGo.search_url("rust & oxide"),
            "https://duckduckgo.com/?q=rust+%26+oxide"
        );
        assert_eq!(
            SearchEngine::Google.search_url_template(),
            "https://www.google.com/search?q={query}"
        );
    }
}

//! Ad & tracker blocking built on Brave's `adblock` crate (adblock-rust 0.13).
//!
//! * Filter lists: EasyList + EasyPrivacy, cached in `<data dir>/adblock/`, plus a
//!   small built-in baseline so blocking works on the very first run while offline.
//! * The lists are refreshed at most once every 24 hours ([`AdblockEngine::update_lists_if_due`]);
//!   failures fall back to the cached lists, then to the built-in rules.
//! * [`AdblockEngine`] is **not** `Send`/`Sync`: the `adblock` crate's default
//!   `single-thread` feature uses `Rc`/`RefCell` internally. Keep it on one thread
//!   (e.g. the UI thread) — do not put it in an `Arc<Mutex<_>>`.
//!
//! Enforcement note: `wry` 0.57 exposes no general sub-resource request interception
//! API, so whether [`AdblockEngine::should_block`] can cancel network requests depends
//! on platform-specific hooks in the app (e.g. WebView2 `WebResourceRequested` via
//! `webview2-com`). Cosmetic filtering ([`AdblockEngine::cosmetic_css`]) can be applied
//! everywhere through injected CSS.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use adblock::engine::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use serde::{Deserialize, Serialize};

use crate::config::{host_matches_site, host_of_url, normalize_site};

/// EasyList download URL.
pub const EASYLIST_URL: &str = "https://easylist.to/easylist/easylist.txt";
/// EasyPrivacy download URL.
pub const EASYPRIVACY_URL: &str = "https://easylist.to/easylist/easyprivacy.txt";

const EASYLIST_FILE: &str = "easylist.txt";
const EASYPRIVACY_FILE: &str = "easyprivacy.txt";
const META_FILE: &str = "lists_meta.json";
const STATS_FILE: &str = "stats.json";

/// Minimum time between list updates.
pub const UPDATE_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// Small built-in baseline so common ads/trackers are blocked before the lists are
/// downloaded (e.g. first run while offline).
pub const BUILTIN_RULES: &str = r#"! Oxide built-in baseline
||doubleclick.net^
||googlesyndication.com^
||googleadservices.com^
||google-analytics.com^
||googletagmanager.com^$third-party
||googletagservices.com^
||adservice.google.com^
||adnxs.com^
||adsrvr.org^
||amazon-adsystem.com^
||criteo.com^
||criteo.net^
||taboola.com^
||outbrain.com^
||scorecardresearch.com^
||quantserve.com^
||moatads.com^
||advertising.com^
||rubiconproject.com^
||pubmatic.com^
||openx.net^
||casalemedia.com^
||smartadserver.com^
||adform.net^
||hotjar.com^$third-party
||facebook.net^$third-party
||connect.facebook.net^*/fbevents.js
||analytics.tiktok.com^
||bat.bing.com^
||ads.yahoo.com^
||popads.net^
||propellerads.com^
/ads.js
/pagead/
/adsbygoogle.js
##.adsbygoogle
##ins.adsbygoogle
##[id^="google_ads_"]
##[id^="div-gpt-ad"]
##iframe[src*="doubleclick.net"]
"#;

/// Errors from the ad-block engine.
#[derive(Debug)]
pub enum AdblockError {
    Io(std::io::Error),
    Http(reqwest::Error),
    BadStatus(reqwest::StatusCode, String),
    InvalidList(String),
}

impl fmt::Display for AdblockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdblockError::Io(e) => write!(f, "adblock I/O error: {e}"),
            AdblockError::Http(e) => write!(f, "adblock download error: {e}"),
            AdblockError::BadStatus(s, url) => write!(f, "adblock download of {url} failed: HTTP {s}"),
            AdblockError::InvalidList(url) => write!(f, "downloaded list from {url} does not look like a filter list"),
        }
    }
}

impl std::error::Error for AdblockError {}

impl From<std::io::Error> for AdblockError {
    fn from(e: std::io::Error) -> Self {
        AdblockError::Io(e)
    }
}

impl From<reqwest::Error> for AdblockError {
    fn from(e: reqwest::Error) -> Self {
        AdblockError::Http(e)
    }
}

/// Where the currently loaded rules came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ListSource {
    /// Downloaded/cached EasyList + EasyPrivacy.
    Downloaded,
    /// Only the built-in baseline rules.
    Builtin,
}

/// Result of an update attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateOutcome {
    /// Lists were downloaded and loaded.
    Updated,
    /// Last update was less than 24h ago; nothing done.
    NotDue,
    /// Download failed; existing rules kept. Contains the error message.
    Failed(String),
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ListsMeta {
    /// Unix seconds of the last successful download.
    last_updated: Option<i64>,
    /// Unix seconds of the last attempt (success or failure).
    last_attempt: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stats {
    /// Local date (`YYYY-MM-DD`) the counter belongs to.
    day: String,
    blocked: u64,
}

/// Cosmetic filtering data for a page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CosmeticResources {
    /// Selectors to hide with `display: none !important`.
    pub hide_selectors: Vec<String>,
    /// Class/id selectors excepted from generic rules.
    pub exceptions: Vec<String>,
    /// Scriptlets to inject (usually empty without adblock resources).
    pub injected_script: String,
    /// If true, generic cosmetic rules must not be applied on this page.
    pub generichide: bool,
}

/// Ad-block engine with settings, allowlist and daily statistics.
pub struct AdblockEngine {
    engine: Engine,
    enabled: bool,
    allowlist: Vec<String>,
    dir: Option<PathBuf>,
    source: ListSource,
    stats: Stats,
    /// When false, `stats.json` is not written (private-only startup, list updater).
    persist_stats: bool,
}

fn today_local() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

fn build_engine(lists: &[String]) -> Engine {
    let mut set = FilterSet::new(false);
    set.add_filter_list(BUILTIN_RULES.to_string(), ParseOptions::default());
    for l in lists {
        set.add_filter_list(l.clone(), ParseOptions::default());
    }
    Engine::new_with_filter_set(set)
}

/// Very small sanity check that a download is a filter list and not an error page.
fn looks_like_filter_list(text: &str) -> bool {
    text.len() > 1000 && !text.trim_start().starts_with('<') && text.contains("[Adblock")
}

/// Default cache directory: `<data dir>/adblock`.
pub fn default_cache_dir() -> Option<PathBuf> {
    crate::config::data_dir().map(|d| d.join("adblock"))
}

impl AdblockEngine {
    #[cfg_attr(not(test), allow(dead_code))]
    /// Creates an engine backed by the default cache directory, loading cached lists
    /// if present, otherwise the built-in baseline. `allowlist` comes from settings.
    pub fn new(enabled: bool, allowlist: &[String]) -> AdblockEngine {
        Self::with_cache_dir(default_cache_dir(), enabled, allowlist)
    }

    /// Like [`AdblockEngine::new`] with an explicit cache directory (`None` = no disk I/O).
    pub fn with_cache_dir(
        dir: Option<PathBuf>,
        enabled: bool,
        allowlist: &[String],
    ) -> AdblockEngine {
        Self::with_cache_dir_mode(dir, enabled, allowlist, true)
    }

    /// Loads cached lists from `dir` without writing `stats.json` or creating the cache
    /// directory. Used for `--private` startup and the background list updater.
    pub fn with_cache_dir_readonly(
        dir: Option<PathBuf>,
        enabled: bool,
        allowlist: &[String],
    ) -> AdblockEngine {
        Self::with_cache_dir_mode(dir, enabled, allowlist, false)
    }

    fn with_cache_dir_mode(
        dir: Option<PathBuf>,
        enabled: bool,
        allowlist: &[String],
        persist_stats: bool,
    ) -> AdblockEngine {
        let persist_stats = persist_stats && dir.is_some();
        let mut lists = Vec::new();
        if let Some(d) = &dir {
            for name in [EASYLIST_FILE, EASYPRIVACY_FILE] {
                if let Ok(text) = fs::read_to_string(d.join(name)) {
                    if !text.trim().is_empty() {
                        lists.push(text);
                    }
                }
            }
        }
        let source = if lists.is_empty() {
            ListSource::Builtin
        } else {
            ListSource::Downloaded
        };
        let stats = if persist_stats {
            dir.as_ref()
                .and_then(|d| fs::read_to_string(d.join(STATS_FILE)).ok())
                .and_then(|t| serde_json::from_str::<Stats>(&t).ok())
                .unwrap_or_default()
        } else {
            Stats::default()
        };
        let mut e = AdblockEngine {
            engine: build_engine(&lists),
            enabled,
            allowlist: Vec::new(),
            dir,
            source,
            stats,
            persist_stats,
        };
        e.set_allowlist(allowlist);
        if persist_stats {
            e.roll_day();
        }
        e
    }

    /// Enables writing stats/cache. Used when a normal window opens after `--private`.
    pub fn enable_persistence(&mut self) {
        if self.dir.is_some() {
            self.persist_stats = true;
            if let Some(d) = &self.dir {
                if let Ok(text) = fs::read_to_string(d.join(STATS_FILE)) {
                    if let Ok(stats) = serde_json::from_str::<Stats>(&text) {
                        self.stats = stats;
                    }
                }
            }
            self.roll_day();
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn persistence_enabled(&self) -> bool {
        self.persist_stats
    }

    /// Engine with only the given filter list text (plus the built-in baseline), no disk I/O.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn from_rules(rules: &str, enabled: bool) -> AdblockEngine {
        AdblockEngine {
            engine: build_engine(&[rules.to_string()]),
            enabled,
            allowlist: Vec::new(),
            dir: None,
            source: ListSource::Downloaded,
            stats: Stats::default(),
            persist_stats: false,
        }
    }

    /// Replaces the loaded rules with the built-in baseline plus `lists`.
    pub fn load_lists(&mut self, lists: &[String]) {
        self.engine = build_engine(lists);
        self.source = if lists.is_empty() {
            ListSource::Builtin
        } else {
            ListSource::Downloaded
        };
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn list_source(&self) -> ListSource {
        self.source
    }

    // ------------------------------------------------------------ settings

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn allowlist(&self) -> &[String] {
        &self.allowlist
    }

    /// Replaces the per-site allowlist (entries are normalized).
    pub fn set_allowlist(&mut self, sites: &[String]) {
        let mut out: Vec<String> = Vec::new();
        for s in sites {
            if let Some(n) = normalize_site(s) {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
        }
        self.allowlist = out;
    }

    /// Adds a site to the allowlist. Returns true if newly added.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn allow_site(&mut self, site: &str) -> bool {
        match normalize_site(site) {
            Some(n) if !self.allowlist.contains(&n) => {
                self.allowlist.push(n);
                true
            }
            _ => false,
        }
    }

    /// Removes a site from the allowlist. Returns true if it was present.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn disallow_site(&mut self, site: &str) -> bool {
        let Some(n) = normalize_site(site) else {
            return false;
        };
        let before = self.allowlist.len();
        self.allowlist.retain(|s| *s != n);
        before != self.allowlist.len()
    }

    /// True if `host_or_url` is on the allowlist (including subdomains).
    pub fn is_allowlisted(&self, host_or_url: &str) -> bool {
        let host = if host_or_url.contains("://") {
            host_of_url(host_or_url)
        } else {
            normalize_site(host_or_url)
        };
        let Some(host) = host else {
            return false;
        };
        self.allowlist.iter().any(|s| host_matches_site(&host, s))
    }

    /// True if blocking currently applies to pages on `page_url`.
    pub fn is_active_for(&self, page_url: &str) -> bool {
        self.enabled && !self.is_allowlisted(page_url)
    }

    // ------------------------------------------------------------ matching

    /// Returns true if a request for `url` of type `request_type` (`"script"`,
    /// `"image"`, `"xmlhttprequest"`, `"subdocument"`, ...) initiated by the page
    /// `source_url` should be blocked. Respects the enabled flag and the per-site
    /// allowlist (matched against `source_url`'s host, falling back to `url`), and
    /// increments the daily blocked counter when it returns true.
    pub fn should_block(&mut self, url: &str, source_url: &str, request_type: &str) -> bool {
        if !self.enabled {
            return false;
        }
        let site = if source_url.trim().is_empty() { url } else { source_url };
        if self.is_allowlisted(site) {
            return false;
        }
        let blocked = self.matches(url, source_url, request_type);
        if blocked {
            self.roll_day();
            self.stats.blocked += 1;
            self.save_stats();
        }
        blocked
    }

    /// Pure match without enabled/allowlist checks or counter updates.
    pub fn matches(&self, url: &str, source_url: &str, request_type: &str) -> bool {
        let rt = if request_type.trim().is_empty() {
            "other"
        } else {
            request_type
        };
        match Request::new(url, source_url, rt, "GET") {
            Ok(req) => self.engine.check_network_request(&req).should_block(),
            Err(_) => false,
        }
    }

    /// Cosmetic resources for `url`, or empty if disabled/allowlisted.
    pub fn cosmetic_resources(&self, url: &str) -> CosmeticResources {
        if !self.is_active_for(url) || crate::url::is_internal_url(url) {
            return CosmeticResources::default();
        }
        let r = self.engine.url_cosmetic_resources(url);
        let mut hide: Vec<String> = r.hide_selectors.into_iter().collect();
        hide.sort();
        let mut exceptions: Vec<String> = r.exceptions.into_iter().collect();
        exceptions.sort();
        CosmeticResources {
            hide_selectors: hide,
            exceptions,
            injected_script: r.injected_script,
            generichide: r.generichide,
        }
    }

    /// CSS stylesheet hiding cosmetic-filtered elements on `url` (empty string if none,
    /// disabled, or allowlisted).
    pub fn cosmetic_css(&self, url: &str) -> String {
        Self::css_for_selectors(&self.cosmetic_resources(url).hide_selectors)
    }

    /// Builds a stylesheet that hides `selectors`.
    pub fn css_for_selectors(selectors: &[String]) -> String {
        selectors
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| format!("{s} {{ display: none !important; }}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Generic class/id selectors to hide, given the classes and ids present on the page.
    pub fn hidden_class_id_selectors(
        &self,
        url: &str,
        classes: &[String],
        ids: &[String],
    ) -> Vec<String> {
        let res = self.cosmetic_resources(url);
        if res.generichide || !self.is_active_for(url) {
            return Vec::new();
        }
        let exceptions: HashSet<String> = res.exceptions.into_iter().collect();
        self.engine
            .hidden_class_id_selectors(classes, ids, &exceptions)
    }

    // ------------------------------------------------------------ stats

    fn roll_day(&mut self) {
        let today = today_local();
        if self.stats.day != today {
            self.stats.day = today;
            self.stats.blocked = 0;
            self.save_stats();
        }
    }

    fn save_stats(&self) {
        if !self.persist_stats {
            return;
        }
        if let Some(d) = &self.dir {
            if fs::create_dir_all(d).is_ok() {
                if let Ok(json) = serde_json::to_string(&self.stats) {
                    let _ = fs::write(d.join(STATS_FILE), json);
                }
            }
        }
    }

    /// Number of requests blocked today (local date). Resets when the day changes.
    pub fn daily_blocked_count(&mut self) -> u64 {
        self.roll_day();
        self.stats.blocked
    }

    /// Resets today's blocked counter.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn reset_daily_blocked_count(&mut self) {
        self.stats.day = today_local();
        self.stats.blocked = 0;
        self.save_stats();
    }

    // ------------------------------------------------------------ updates

    fn meta(&self) -> ListsMeta {
        self.dir
            .as_ref()
            .and_then(|d| fs::read_to_string(d.join(META_FILE)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_meta(&self, meta: &ListsMeta) {
        if let Some(d) = &self.dir {
            if fs::create_dir_all(d).is_ok() {
                if let Ok(json) = serde_json::to_string_pretty(meta) {
                    let _ = fs::write(d.join(META_FILE), json);
                }
            }
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    /// Unix seconds of the last successful list download, if any.
    pub fn last_updated(&self) -> Option<i64> {
        self.meta().last_updated
    }

    /// True if the lists have never been downloaded or the last successful download
    /// was at least 24 hours ago.
    pub fn update_due(&self) -> bool {
        match self.meta().last_updated {
            Some(t) => now_unix() - t >= UPDATE_INTERVAL_SECS,
            None => true,
        }
    }

    /// Downloads EasyList + EasyPrivacy if due. Never returns an error: on failure the
    /// cached lists (or built-in rules) stay in use and [`UpdateOutcome::Failed`] is returned.
    pub async fn update_lists_if_due(&mut self) -> UpdateOutcome {
        if !self.update_due() {
            return UpdateOutcome::NotDue;
        }
        self.force_update_lists().await
    }

    /// Downloads EasyList + EasyPrivacy regardless of the 24h interval.
    pub async fn force_update_lists(&mut self) -> UpdateOutcome {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("OxideBrowser/", env!("CARGO_PKG_VERSION")))
            .build()
        {
            Ok(c) => c,
            Err(e) => return UpdateOutcome::Failed(e.to_string()),
        };
        let result = async {
            let easy = fetch_list(&client, EASYLIST_URL).await?;
            let privacy = fetch_list(&client, EASYPRIVACY_URL).await?;
            Ok::<_, AdblockError>((easy, privacy))
        }
        .await;

        let mut meta = self.meta();
        meta.last_attempt = Some(now_unix());
        match result {
            Ok((easy, privacy)) => {
                if let Some(d) = &self.dir {
                    if let Err(e) = write_cache(d, &easy, &privacy) {
                        tracing::warn!("could not cache filter lists: {e}");
                    }
                }
                self.load_lists(&[easy, privacy]);
                meta.last_updated = Some(now_unix());
                self.write_meta(&meta);
                UpdateOutcome::Updated
            }
            Err(e) => {
                tracing::warn!("filter list update failed, keeping existing rules: {e}");
                self.write_meta(&meta);
                UpdateOutcome::Failed(e.to_string())
            }
        }
    }
}

async fn fetch_list(client: &reqwest::Client, url: &str) -> Result<String, AdblockError> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(AdblockError::BadStatus(resp.status(), url.to_string()));
    }
    let text = resp.text().await?;
    if !looks_like_filter_list(&text) {
        return Err(AdblockError::InvalidList(url.to_string()));
    }
    Ok(text)
}

fn write_cache(dir: &Path, easy: &str, privacy: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join(EASYLIST_FILE), easy)?;
    fs::write(dir.join(EASYPRIVACY_FILE), privacy)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://news.example.com/article";

    fn engine() -> AdblockEngine {
        AdblockEngine::from_rules(
            "! test list\n||ads.example.net^\n||tracker.test^$third-party\n@@||ads.example.net/allowed.js\nnews.example.com##.sponsored-box\n##.generic-ad-banner\n",
            true,
        )
    }

    #[test]
    fn blocks_ads_and_allows_normal_requests() {
        let e = engine();
        assert!(e.matches("https://ads.example.net/banner.js", PAGE, "script"));
        assert!(e.matches("https://tracker.test/pixel", PAGE, "image"));
        assert!(!e.matches("https://news.example.com/style.css", PAGE, "stylesheet"));
        assert!(!e.matches("https://cdn.example.org/app.js", PAGE, "script"));
        // Exception rule.
        assert!(!e.matches("https://ads.example.net/allowed.js", PAGE, "script"));
        // Built-in baseline.
        assert!(e.matches("https://googleads.g.doubleclick.net/pagead/id", PAGE, "script"));
        assert!(e.matches("https://www.google-analytics.com/analytics.js", PAGE, "script"));
    }

    #[test]
    fn should_block_counts_and_respects_allowlist_and_toggle() {
        let mut e = engine();
        assert!(e.should_block("https://ads.example.net/banner.js", PAGE, "script"));
        assert!(!e.should_block("https://news.example.com/a.png", PAGE, "image"));
        assert_eq!(e.daily_blocked_count(), 1);

        assert!(e.allow_site("https://WWW.News.Example.com/"));
        assert!(e.is_allowlisted("sub.news.example.com"));
        assert!(!e.should_block("https://ads.example.net/banner.js", PAGE, "script"));
        assert_eq!(e.daily_blocked_count(), 1);
        assert!(e.disallow_site("news.example.com"));

        e.set_enabled(false);
        assert!(!e.should_block("https://ads.example.net/banner.js", PAGE, "script"));
        e.set_enabled(true);
        assert!(e.should_block("https://ads.example.net/banner.js", PAGE, "script"));
        assert_eq!(e.daily_blocked_count(), 2);

        e.reset_daily_blocked_count();
        assert_eq!(e.daily_blocked_count(), 0);
    }

    #[test]
    fn counter_resets_on_new_day() {
        let mut e = engine();
        assert!(e.should_block("https://ads.example.net/x", PAGE, "script"));
        e.stats.day = "2000-01-01".into();
        assert_eq!(e.daily_blocked_count(), 0);
    }

    #[test]
    fn cosmetic_css_lookup() {
        let mut e = engine();
        let css = e.cosmetic_css(PAGE);
        assert!(css.contains(".sponsored-box"), "css was: {css}");
        // Generic rules (`##.generic-ad-banner`) are applied separately, by class/id.
        let generic = e.hidden_class_id_selectors(PAGE, &["generic-ad-banner".to_string()], &[]);
        assert!(generic.iter().any(|s| s.contains("generic-ad-banner")), "generic: {generic:?}");
        assert!(css.contains("display: none !important;"));
        // Site-specific rule should not apply elsewhere.
        assert!(!e.cosmetic_css("https://other.example.org/").contains(".sponsored-box"));

        e.allow_site("news.example.com");
        assert_eq!(e.cosmetic_css(PAGE), "");
        e.disallow_site("news.example.com");
        e.set_enabled(false);
        assert_eq!(e.cosmetic_css(PAGE), "");
    }

    #[test]
    fn cache_dir_roundtrip_and_update_due() {
        let dir = std::env::temp_dir().join(format!("oxide-adblock-test-{}", uuid::Uuid::new_v4()));
        write_cache(&dir, "! [Adblock Plus 2.0]\n||cached-ads.test^\n", "").unwrap();
        let mut e = AdblockEngine::with_cache_dir(Some(dir.clone()), true, &["Allowed.test".into()]);
        assert_eq!(e.list_source(), ListSource::Downloaded);
        assert!(e.matches("https://cached-ads.test/a", PAGE, "script"));
        assert!(e.is_allowlisted("allowed.test"));
        assert!(e.update_due());

        assert!(e.should_block("https://cached-ads.test/a", PAGE, "script"));
        let e2 = AdblockEngine::with_cache_dir(Some(dir.clone()), true, &[]);
        let mut e2 = e2;
        assert_eq!(e2.daily_blocked_count(), 1, "stats persist in cache dir");

        std::fs::write(
            dir.join(META_FILE),
            serde_json::to_string(&ListsMeta {
                last_updated: Some(now_unix()),
                last_attempt: None,
            })
            .unwrap(),
        )
        .unwrap();
        assert!(!e.update_due());
        std::fs::remove_dir_all(&dir).ok();

        let builtin = AdblockEngine::with_cache_dir(None, true, &[]);
        assert_eq!(builtin.list_source(), ListSource::Builtin);
    }

    #[test]
    fn readonly_engine_does_not_write_stats() {
        let dir = std::env::temp_dir().join(format!("oxide-adblock-ro-{}", uuid::Uuid::new_v4()));
        write_cache(&dir, "! [Adblock Plus 2.0]\n||cached-ads.test^\n", "").unwrap();
        let stats_path = dir.join(STATS_FILE);
        assert!(!stats_path.exists());
        let mut e = AdblockEngine::with_cache_dir_readonly(Some(dir.clone()), true, &[]);
        assert!(!e.persistence_enabled());
        assert!(e.should_block("https://cached-ads.test/a", PAGE, "script"));
        assert_eq!(e.daily_blocked_count(), 1);
        assert!(!stats_path.exists(), "readonly engine must not write stats.json");
        std::fs::remove_dir_all(&dir).ok();
    }
}

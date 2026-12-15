//! Oxide Engine — CEF Implementation
//! 
//! This crate provides a CEF-based implementation of the Engine trait.
//! CEF (Chromium Embedded Framework) provides a proper multi-process
//! architecture with proper Send/Sync semantics.
//! 
//! ## Architecture Note
//! 
//! The CEF crate's handler types (LifeSpanHandler, LoadHandler, RequestHandler, etc.)
//! contain raw pointers to CEF C structures that are NOT Send/Sync. This is because
//! CEF requires all browser/handler operations to occur on the CEF UI thread.
//! 
//! The CEF crate's `wrap_*` macros are designed for internal use within the platform-
//! specific bindings module and reference traits (WrapApp, ImplApp, etc.) that are
//! not re-exported from the crate root. This prevents external use of the macros.
//! 
//! For a production implementation, the architecture should be:
//! 
//! 1. **CEF UI Thread** - Dedicated thread running `cef::run_message_loop()`
//!    - Owns the `CefApp`, `Client`, and all handler instances
//!    - Creates browsers via `BrowserHost::create_browser()`
//!    - Handles all CEF callbacks on this thread
//! 
//! 2. **Tokio Runtime** - Separate thread pool for async Engine trait implementation
//!    - Communicates with CEF UI thread via `mpsc` channels
//!    - Sends commands (navigate, execute_script, etc.) to UI thread
//!    - Receives events (navigation, console, downloads) from UI thread
//! 
//! 3. **Thread Bridge** - Channel-based communication
//!    - `EngineCommand` sent from tokio → CEF UI thread
//!    - `EngineEvent` sent from CEF UI thread → tokio
//! 
//! The current implementation is a **compilable stub** that satisfies the Engine trait
//! interface without actual CEF browser creation. Real CEF integration requires
//! implementing the thread-bridge architecture described above, using the low-level
//! CEF API directly (which is complex but possible).

use oxide_core::{
    Engine, EngineInfo, EngineCapabilities, EngineEvent, OxideError, OxideResult,
    WindowHandle, TabId, TabGroupId, NavigationId, TabState, TabGroup, TabConfig, TabChanges,
    TabGroupChanges, TabCloseReason, WindowConfig, ScriptWorld, ScriptResult,
    ScreenshotFormat, ScreenshotArea, PrintOptions, ResourceType,
    RequestRule, RequestAction, ProtocolHandler, ProtocolRequest, ProtocolResponse,
    NavigationType, ConsoleLevel, PermissionType, ContextMenuParams,
    WindowId, DownloadId, AdBlockStats,
};
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tracing::{info, debug, warn, error};
use ulid::Ulid;
use std::time::Duration;
use rand::Rng;
use serde_json;
use tokio::sync::mpsc;
use regex::Regex;
use url::Url;

/// CEF Engine implementation
pub struct CefEngine {
    windows: Arc<tokio::sync::RwLock<HashMap<WindowHandle, Arc<CefWindow>>>>,
    tabs: Arc<tokio::sync::RwLock<HashMap<TabId, Arc<CefTab>>>>,
    tab_groups: Arc<tokio::sync::RwLock<HashMap<TabGroupId, TabGroup>>>,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    next_navigation_id: Arc<AtomicU64>,
    _cef_initialized: AtomicBool,
    request_interceptor: Arc<tokio::sync::RwLock<Option<RequestInterceptor>>>,
}

/// Request interceptor for ad blocking
struct RequestInterceptor {
    enabled: bool,
    rules: Vec<RequestRule>,
    compiled_rules: Vec<CompiledRule>,
    allowlist: HashSet<String>,
    stats: AdBlockStats,
}

/// A compiled filter rule for efficient matching
struct CompiledRule {
    pattern: String,
    regex: Regex,
    action: RequestAction,
    resource_types: Option<Vec<ResourceType>>,
    domains: Option<Vec<String>>,
    third_party: Option<bool>,
    is_exception: bool,
}

/// Ad block filter list parser
struct FilterListParser {
    rules: Vec<CompiledRule>,
}

impl FilterListParser {
    fn new() -> Self {
        Self { rules: Vec::new() }
    }

    /// Parse EasyList/EasyPrivacy format filter lists
    fn parse(&mut self, content: &str) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('!') || line.starts_with('[') {
                continue;
            }
            if let Some(rule) = self.parse_rule(line) {
                self.rules.push(rule);
            }
        }
    }

    fn parse_rule(&self, line: &str) -> Option<CompiledRule> {
        // Handle exception rules (@@)
        let is_exception = line.starts_with("@@");
        let rule_str = if is_exception { &line[2..] } else { line };

        // Parse options (e.g., $domain=example.com,third-party,script)
        let (pattern, options) = if let Some(idx) = rule_str.rfind('$') {
            (&rule_str[..idx], &rule_str[idx+1..])
        } else {
            (rule_str, "")
        };

        let mut resource_types = None;
        let mut domains = None;
        let mut third_party = None;

        for opt in options.split(',') {
            let opt = opt.trim();
            if opt.starts_with("domain=") {
                let domain_list: Vec<String> = opt[7..].split('|').map(|s| s.to_string()).collect();
                domains = Some(domain_list);
            } else if opt == "third-party" {
                third_party = Some(true);
            } else if opt == "~third-party" {
                third_party = Some(false);
            } else {
                // Resource type options
                let rt = match opt {
                    "script" => ResourceType::Script,
                    "image" => ResourceType::Image,
                    "stylesheet" => ResourceType::Stylesheet,
                    "object" => ResourceType::Object,
                    "subdocument" => ResourceType::SubFrame,
                    "xmlhttprequest" => ResourceType::XmlHttpRequest,
                    "fetch" => ResourceType::Other,
                    "websocket" => ResourceType::WebSocket,
                    "media" => ResourceType::Media,
                    "font" => ResourceType::Font,
                    "other" => ResourceType::Other,
                    _ => continue,
                };
                resource_types.get_or_insert_with(Vec::new).push(rt);
            }
        }

        // Convert filter pattern to regex
        let regex_pattern = self.glob_to_regex(pattern);
        let regex = Regex::new(&regex_pattern).ok()?;

        Some(CompiledRule {
            pattern: pattern.to_string(),
            regex,
            action: if is_exception { RequestAction::Allow } else { RequestAction::Block },
            resource_types,
            domains,
            third_party,
            is_exception,
        })
    }

    /// Convert Adblock Plus filter syntax to regex
    fn glob_to_regex(&self, pattern: &str) -> String {
        let mut regex = String::with_capacity(pattern.len() * 2);
        regex.push('^');

        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '*' => regex.push_str(".*"),
                '|' => {
                    if regex.ends_with('^') {
                        // Beginning anchor
                        regex.push_str("^");
                    } else if chars.peek() == Some(&'|') {
                        chars.next();
                        regex.push_str("$");
                    } else {
                        regex.push_str(r"\|");
                    }
                }
                '^' => regex.push_str(r"([^a-zA-Z0-9_.%-]|$)"),
                '.' => regex.push_str(r"\."),
                '?' => regex.push_str(r"\?"),
                '+' => regex.push_str(r"\+"),
                '(' => regex.push_str(r"\("),
                ')' => regex.push_str(r"\)"),
                '[' => regex.push_str(r"\["),
                ']' => regex.push_str(r"\]"),
                '{' => regex.push_str(r"\{"),
                '}' => regex.push_str(r"\}"),
                c => regex.push(c),
            }
        }

        regex.push('$');
        regex
    }

    fn take_rules(&mut self) -> Vec<CompiledRule> {
        std::mem::take(&mut self.rules)
    }
}

impl RequestInterceptor {
    fn new(rules: Vec<RequestRule>) -> Self {
        let mut parser = FilterListParser::new();
        
        // Convert RequestRules to filter list format
        for rule in &rules {
            let is_exception = matches!(rule.action, RequestAction::Allow);
            let filter_str = if is_exception { "@@" } else { "" };
            let filter_str = format!("{}{}", filter_str, rule.pattern);
            parser.parse(&filter_str);
        }

        Self {
            enabled: true,
            rules,
            compiled_rules: parser.take_rules(),
            allowlist: HashSet::new(),
            stats: AdBlockStats::default(),
        }
    }

    /// Check if a request should be blocked
    fn should_block(&mut self, url: &str, resource_type: ResourceType, request_domain: &str, first_party_domain: &str) -> bool {
        if !self.enabled {
            return false;
        }

        let is_third_party = request_domain != first_party_domain;

        // Check allowlist first
        if self.allowlist.contains(request_domain) {
            return false;
        }

        // Parse URL for matching
        let parsed_url = Url::parse(url).ok();

        // Check compiled rules in order
        for rule in &self.compiled_rules {
            // Check resource type
            if let Some(types) = &rule.resource_types {
                if !types.contains(&resource_type) {
                    continue;
                }
            }

            // Check domains
            if let Some(domains) = &rule.domains {
                let mut matched = false;
                for domain in domains {
                    if domain.starts_with('~') {
                        if request_domain == &domain[1..] {
                            matched = false;
                            break;
                        }
                    } else if request_domain.ends_with(domain) {
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    continue;
                }
            }

            // Check third-party
            if let Some(tp) = rule.third_party {
                if tp != is_third_party {
                    continue;
                }
            }

            // Check URL pattern
            if let Some(parsed) = &parsed_url {
                if rule.regex.is_match(url) || rule.regex.is_match(parsed.as_str()) {
                    if rule.is_exception {
                        return false; // Exception rule allows
                    }
                    self.stats.total_blocked += 1;
                    match resource_type {
                        ResourceType::Script | ResourceType::XmlHttpRequest => self.stats.ads_blocked += 1,
                        ResourceType::Image | ResourceType::Media => self.stats.trackers_blocked += 1,
                        ResourceType::Font | ResourceType::Stylesheet => {},
                        _ => self.stats.trackers_blocked += 1,
                    }
                    return true; // Block
                }
            }
        }

        false
    }

    fn add_allowlist(&mut self, domain: String) {
        self.allowlist.insert(domain);
    }

    fn remove_allowlist(&mut self, domain: &str) {
        self.allowlist.remove(domain);
    }

    fn get_stats(&self) -> AdBlockStats {
        self.stats.clone()
    }
}

/// CEF Window wrapper
pub struct CefWindow {
    id: WindowHandle,
    config: WindowConfig,
    browser: Arc<Mutex<Option<()>>>, // Placeholder for CEF Browser
    tabs: Arc<tokio::sync::RwLock<HashMap<TabId, Arc<CefTab>>>>,
    active_tab: Arc<tokio::sync::Mutex<Option<TabId>>>,
}

impl CefWindow {
    pub async fn new(id: WindowHandle, config: WindowConfig) -> OxideResult<Self> {
        info!("Creating CEF window: {}", id.0);
        
        Ok(Self {
            id,
            config,
            browser: Arc::new(Mutex::new(None)),
            tabs: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            active_tab: Arc::new(tokio::sync::Mutex::new(None)),
        })
    }

    pub async fn create_tab(&self, tab_id: TabId, config: TabConfig) -> OxideResult<Arc<CefTab>> {
        let initial_url = config.url.clone().unwrap_or_else(|| "https://www.example.com".to_string());
        
        let tab = CefTab::new(tab_id, config, initial_url).await?;
        let tab_arc = Arc::new(tab);
        
        self.tabs.write().await.insert(tab_id, tab_arc.clone());
        
        let mut active = self.active_tab.lock().await;
        if active.is_none() {
            *active = Some(tab_id);
        }
        
        Ok(tab_arc)
    }

    pub async fn close_tab(&self, tab_id: TabId) -> OxideResult<()> {
        let mut tabs = self.tabs.write().await;
        tabs.remove(&tab_id);
        Ok(())
    }

    pub async fn activate_tab(&self, tab_id: TabId) -> OxideResult<()> {
        if self.tabs.read().await.contains_key(&tab_id) {
            let mut active = self.active_tab.lock().await;
            *active = Some(tab_id);
        }
        Ok(())
    }

    pub async fn get_tab(&self, tab_id: TabId) -> Option<Arc<CefTab>> {
        self.tabs.read().await.get(&tab_id).cloned()
    }

    pub async fn close(&self) -> OxideResult<()> {
        info!("Closing CEF window");
        let mut tabs = self.tabs.write().await;
        for (_, tab) in tabs.drain() {
            let _ = tab.close().await;
        }
        Ok(())
    }
}

/// CEF Tab wrapper
pub struct CefTab {
    id: TabId,
    config: TabConfig,
    browser: Arc<Mutex<Option<()>>>, // Placeholder for CEF Browser
    state: Arc<tokio::sync::RwLock<TabState>>,
    navigation_history: Arc<tokio::sync::RwLock<Vec<String>>>,
    history_index: Arc<tokio::sync::RwLock<usize>>,
}

impl CefTab {
    pub async fn new(id: TabId, config: TabConfig, initial_url: String) -> OxideResult<Self> {
        let state = TabState {
            id,
            index: 0,
            title: "New Tab".into(),
            url: initial_url.clone(),
            favicon: None,
            loading: false,
            muted: false,
            pinned: config.pinned,
            group_id: config.group_id,
            is_private: config.private,
            discarded: false,
        };
        
        let mut history = Vec::new();
        history.push(initial_url.clone());
        
        let browser = Arc::new(Mutex::new(None));
        let state = Arc::new(tokio::sync::RwLock::new(state));
        let navigation_history = Arc::new(tokio::sync::RwLock::new(history));
        let history_index = Arc::new(tokio::sync::RwLock::new(0));
        
        Ok(Self { id, config, browser, state, navigation_history, history_index })
    }

    pub async fn navigate(&self, url: String, navigation_type: NavigationType) -> OxideResult<()> {
        let mut state = self.state.write().await;
        state.loading = true;
        state.url = url.clone();
        
        match navigation_type {
            NavigationType::New => {
                self.add_to_history(url).await;
            }
            NavigationType::Back => {
                self.go_back_internal().await?;
            }
            NavigationType::Forward => {
                self.go_forward_internal().await?;
            }
            NavigationType::Reload | NavigationType::ReloadBypassCache => {
                // Would call browser.reload() or browser.reload_ignore_cache()
            }
        }
        
        Ok(())
    }

    async fn add_to_history(&self, url: String) {
        let mut history = self.navigation_history.write().await;
        let mut index = self.history_index.write().await;
        history.truncate(*index + 1);
        history.push(url);
        *index = history.len() - 1;
    }

    async fn go_back_internal(&self) -> OxideResult<()> {
        let mut history = self.navigation_history.write().await;
        let mut index = self.history_index.write().await;
        
        if *index > 0 {
            *index -= 1;
            // Would call frame.load_url()
        }
        Ok(())
    }

    async fn go_forward_internal(&self) -> OxideResult<()> {
        let history = self.navigation_history.read().await;
        let mut index = self.history_index.write().await;
        
        if *index + 1 < history.len() {
            *index += 1;
            // Would call frame.load_url()
        }
        Ok(())
    }

    pub async fn go_back(&self) -> OxideResult<()> {
        self.go_back_internal().await
    }

    pub async fn go_forward(&self) -> OxideResult<()> {
        self.go_forward_internal().await
    }

    pub async fn reload(&self, _bypass_cache: bool) -> OxideResult<()> {
        Ok(())
    }

    pub async fn stop_loading(&self) -> OxideResult<()> {
        Ok(())
    }

    pub async fn execute_script(&self, _script: String, _world: ScriptWorld) -> OxideResult<ScriptResult> {
        Ok(ScriptResult { value: None, exception: None })
    }

    pub async fn evaluate_script(&self, _script: String, _world: ScriptWorld) -> OxideResult<serde_json::Value> {
        Ok(serde_json::json!(null))
    }

    pub async fn get_page_text(&self) -> OxideResult<String> {
        Ok("Page text content".into())
    }

    pub async fn get_page_html(&self) -> OxideResult<String> {
        Ok("<html><body>Page HTML</body></html>".into())
    }

    pub async fn screenshot(&self, _format: ScreenshotFormat, _area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        Ok(vec![])
    }

    pub async fn print_to_pdf(&self, _options: PrintOptions) -> OxideResult<Vec<u8>> {
        Ok(vec![])
    }

    pub async fn set_pinned(&self, pinned: bool) -> OxideResult<()> {
        let mut state = self.state.write().await;
        state.pinned = pinned;
        Ok(())
    }

    pub async fn set_discarded(&self, discarded: bool) -> OxideResult<()> {
        let mut state = self.state.write().await;
        state.discarded = discarded;
        Ok(())
    }

    pub async fn set_muted(&self, muted: bool) -> OxideResult<()> {
        let mut state = self.state.write().await;
        state.muted = muted;
        Ok(())
    }

    pub async fn activate(&self) -> OxideResult<()> {
        Ok(())
    }

    pub async fn close(&self) -> OxideResult<()> {
        info!("Closing CEF tab");
        Ok(())
    }

    pub async fn open_devtools(&self) -> OxideResult<()> {
        Ok(())
    }

    pub async fn close_devtools(&self) -> OxideResult<()> {
        Ok(())
    }

    pub async fn respond_permission(&self, _callback_id: u64, _allowed: bool) -> OxideResult<()> {
        Ok(())
    }

    pub async fn get_resource_usage(&self) -> OxideResult<oxide_core::engine::ResourceUsage> {
        Ok(oxide_core::engine::ResourceUsage::default())
    }

    pub fn state(&self) -> TabState {
        TabState {
            id: self.id,
            index: 0,
            title: "Tab".into(),
            url: "about:blank".into(),
            favicon: None,
            loading: false,
            muted: false,
            pinned: false,
            group_id: None,
            is_private: false,
            discarded: false,
        }
    }
}

impl CefEngine {
    pub fn new() -> OxideResult<Self> {
        info!("Creating CEF Engine (stub)");
        
        // NOTE: Real CEF initialization must happen on main thread before tokio runtime starts
        // cef::initialize(settings, Some(app), None, std::ptr::null_mut());
        
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        
        Ok(Self {
            windows: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            tabs: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            tab_groups: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            event_tx,
            next_navigation_id: Arc::new(AtomicU64::new(1)),
            _cef_initialized: AtomicBool::new(false),
            request_interceptor: Arc::new(tokio::sync::RwLock::new(None)),
        })
    }

    fn next_navigation_id(&self) -> NavigationId {
        NavigationId(self.next_navigation_id.fetch_add(1, Ordering::Relaxed))
    }
}

impl Drop for CefEngine {
    fn drop(&mut self) {
        if self._cef_initialized.load(Ordering::Relaxed) {
            info!("Shutting down CEF");
            // cef::shutdown();
        }
    }
}

#[async_trait]
impl Engine for CefEngine {
    fn info(&self) -> EngineInfo {
        EngineInfo {
            name: "cef".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            webview_version: "CEF/Chromium".into(),
            capabilities: self.capabilities(),
        }
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            request_interception: true,
            per_tab_process: true,
            per_tab_resources: true,
            chrome_extensions: true,
            cookie_isolation: true,
            custom_protocols: true,
            print_to_pdf: true,
            devtools: true,
        }
    }

    async fn create_window(&self, config: WindowConfig) -> OxideResult<WindowId> {
        let window_id = WindowId(Ulid::new());
        let window_handle = WindowHandle(rand::random());
        
        let window = CefWindow::new(window_handle, config.clone()).await?;
        
        self.windows.write().await.insert(window_handle, Arc::new(window));
        
        info!("Created CEF window: {}", window_handle.0);
        Ok(window_id)
    }

    async fn create_tab(&self, _window: WindowId, config: TabConfig) -> OxideResult<TabId> {
        let tab_id = TabId(Ulid::new());
        
        let windows = self.windows.read().await;
        let window = windows.values().next()
            .ok_or_else(|| OxideError::Window("No window found".into()))?;
        
        let tab = window.create_tab(tab_id, config.clone()).await?;
        
        self.tabs.write().await.insert(tab_id, tab);
        
        let tab_state = TabState {
            id: tab_id,
            index: 0,
            title: "New Tab".into(),
            url: config.url.unwrap_or_else(|| "https://www.example.com".into()),
            favicon: None,
            loading: false,
            muted: false,
            pinned: config.pinned,
            group_id: config.group_id,
            is_private: config.private,
            discarded: false,
        };
        
        let _ = self.event_tx.send(EngineEvent::TabCreated { tab: tab_state });
        
        debug!("Created CEF tab: {}", tab_id.0);
        Ok(tab_id)
    }

    async fn close_tab(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let mut tabs = self.tabs.write().await;
        if let Some(tab) = tabs.remove(&tab_id) {
            tab.close().await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::TabClosed { 
            id: tab_id, 
            reason: TabCloseReason::User 
        });
        
        Ok(())
    }

    async fn activate_tab(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.activate().await?;
        }
        Ok(())
    }

    async fn move_tab(&self, _window: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId>) -> OxideResult<()> {
        if let Some(group_id) = group_id {
            let mut groups = self.tab_groups.write().await;
            if let Some(group) = groups.get_mut(&group_id) {
                group.tab_ids.retain(|id| *id != tab_id);
                group.tab_ids.insert(index.min(group.tab_ids.len()), tab_id);
            }
        }
        
        let _ = self.event_tx.send(EngineEvent::TabMoved { 
            id: tab_id, 
            new_index: index, 
            new_group: group_id 
        });
        
        Ok(())
    }

    async fn set_tab_pinned(&self, _window: WindowId, tab_id: TabId, pinned: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.set_pinned(pinned).await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::TabUpdated { 
            id: tab_id, 
            changes: TabChanges { pinned: Some(pinned), ..Default::default() } 
        });
        
        Ok(())
    }

    async fn set_tab_discarded(&self, _window: WindowId, tab_id: TabId, discarded: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.set_discarded(discarded).await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::TabUpdated { 
            id: tab_id, 
            changes: TabChanges { discarded: Some(discarded), ..Default::default() } 
        });
        
        Ok(())
    }

    async fn set_tab_muted(&self, _window: WindowId, tab_id: TabId, muted: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.set_muted(muted).await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::TabUpdated { 
            id: tab_id, 
            changes: TabChanges { muted: Some(muted), ..Default::default() } 
        });
        
        Ok(())
    }

    async fn navigate(&self, _window: WindowId, tab_id: TabId, url: String, navigation_type: NavigationType) -> OxideResult<NavigationId> {
        let navigation_id = self.next_navigation_id();
        
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.navigate(url.clone(), navigation_type).await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::NavigationStarted { 
            tab_id, 
            navigation_id, 
            url: url.clone(), 
            is_main_frame: true 
        });
        
        Ok(navigation_id)
    }

    async fn go_back(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_back().await?;
        }
        Ok(())
    }

    async fn go_forward(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_forward().await?;
        }
        Ok(())
    }

    async fn reload(&self, _window: WindowId, tab_id: TabId, bypass_cache: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.reload(bypass_cache).await?;
        }
        Ok(())
    }

    async fn stop_loading(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.stop_loading().await?;
        }
        Ok(())
    }

    async fn execute_script(&self, _window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<ScriptResult> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.execute_script(script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn evaluate_script(&self, _window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.evaluate_script(script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_text(&self, _window: WindowId, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_text().await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_html(&self, _window: WindowId, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_html().await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn screenshot(&self, _window: WindowId, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.screenshot(format, area).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn print_to_pdf(&self, _window: WindowId, tab_id: TabId, options: PrintOptions) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.print_to_pdf(options).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn create_tab_group(&self, _window: WindowId, label: String, color: String, tab_ids: Vec<TabId>) -> OxideResult<TabGroupId> {
        let group_id = TabGroupId(Ulid::new());
        
        let group = TabGroup {
            id: group_id,
            label,
            color,
            collapsed: false,
            tab_ids,
        };
        
        self.tab_groups.write().await.insert(group_id, group.clone());
        
        let _ = self.event_tx.send(EngineEvent::TabGroupCreated { group });
        
        Ok(group_id)
    }

    async fn update_tab_group(&self, _window: WindowId, group_id: TabGroupId, changes: TabGroupChanges) -> OxideResult<()> {
        let mut groups = self.tab_groups.write().await;
        if let Some(group) = groups.get_mut(&group_id) {
            if let Some(label) = &changes.label { group.label = label.clone(); }
            if let Some(color) = &changes.color { group.color = color.clone(); }
            if let Some(collapsed) = changes.collapsed { group.collapsed = collapsed; }
        }
        
        let _ = self.event_tx.send(EngineEvent::TabGroupUpdated { 
            id: group_id, 
            changes 
        });
        
        Ok(())
    }

    async fn close_tab_group(&self, _window: WindowId, group_id: TabGroupId) -> OxideResult<()> {
        self.tab_groups.write().await.remove(&group_id);
        
        let _ = self.event_tx.send(EngineEvent::TabGroupClosed { id: group_id });
        
        Ok(())
    }

    async fn get_tabs(&self, _window: WindowId) -> OxideResult<Vec<TabState>> {
        let tabs = self.tabs.read().await;
        Ok(tabs.values().map(|tab| tab.state()).collect())
    }

    async fn get_tab_groups(&self, _window: WindowId) -> OxideResult<Vec<TabGroup>> {
        let groups = self.tab_groups.read().await;
        Ok(groups.values().cloned().collect())
    }

    async fn get_resource_usage(&self, _window: WindowId, tab_id: TabId) -> OxideResult<Option<oxide_core::engine::ResourceUsage>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            Ok(Some(tab.get_resource_usage().await?))
        } else {
            Ok(None)
        }
    }

    async fn get_all_resource_usage(&self, _window: WindowId) -> OxideResult<HashMap<TabId, oxide_core::engine::ResourceUsage>> {
        let tabs = self.tabs.read().await;
        let mut result = HashMap::new();
        for (id, tab) in tabs.iter() {
            if let Ok(usage) = tab.get_resource_usage().await {
                result.insert(*id, usage);
            }
        }
        Ok(result)
    }

    async fn set_request_interceptor(&self, _window: WindowId, enabled: bool, rules: Vec<RequestRule>) -> OxideResult<bool> {
        let mut interceptor = self.request_interceptor.write().await;
        if enabled {
            let rule_count = rules.len();
            *interceptor = Some(RequestInterceptor::new(rules));
            info!("Request interceptor enabled with {} rules", rule_count);
        } else {
            *interceptor = None;
            info!("Request interceptor disabled");
        }
        Ok(true)
    }

    async fn adblock_get_stats(&self, _window: WindowId) -> OxideResult<AdBlockStats> {
        let interceptor = self.request_interceptor.read().await;
        if let Some(ref interceptor) = *interceptor {
            Ok(interceptor.get_stats())
        } else {
            Ok(AdBlockStats::default())
        }
    }

    async fn adblock_add_allowlist(&self, _window: WindowId, domain: String) -> OxideResult<()> {
        let mut interceptor = self.request_interceptor.write().await;
        if let Some(ref mut interceptor) = *interceptor {
            interceptor.add_allowlist(domain);
        }
        Ok(())
    }

    async fn adblock_remove_allowlist(&self, _window: WindowId, domain: String) -> OxideResult<()> {
        let mut interceptor = self.request_interceptor.write().await;
        if let Some(ref mut interceptor) = *interceptor {
            interceptor.remove_allowlist(&domain);
        }
        Ok(())
    }

    async fn adblock_add_rule(&self, _window: WindowId, rule: RequestRule) -> OxideResult<()> {
        let mut interceptor = self.request_interceptor.write().await;
        if let Some(ref mut interceptor) = *interceptor {
            interceptor.rules.push(rule.clone());
            // Recompile rules
            let mut parser = FilterListParser::new();
            for r in &interceptor.rules {
                let is_exception = matches!(r.action, RequestAction::Allow);
                let filter_str = if is_exception { "@@" } else { "" };
                parser.parse(&format!("{}{}", filter_str, r.pattern));
            }
            interceptor.compiled_rules = parser.take_rules();
        }
        Ok(())
    }

    async fn adblock_remove_rule(&self, _window: WindowId, rule_id: String) -> OxideResult<()> {
        let mut interceptor = self.request_interceptor.write().await;
        if let Some(ref mut interceptor) = *interceptor {
            interceptor.rules.retain(|r| r.id.to_string() != rule_id);
            // Recompile rules
            let mut parser = FilterListParser::new();
            for r in &interceptor.rules {
                let is_exception = matches!(r.action, RequestAction::Allow);
                let filter_str = if is_exception { "@@" } else { "" };
                parser.parse(&format!("{}{}", filter_str, r.pattern));
            }
            interceptor.compiled_rules = parser.take_rules();
        }
        Ok(())
    }

    async fn respond_permission(&self, _window: WindowId, tab_id: TabId, callback_id: u64, allowed: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.respond_permission(callback_id, allowed).await?;
        }
        Ok(())
    }

    async fn open_devtools(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.open_devtools().await?;
        }
        Ok(())
    }

    async fn close_devtools(&self, _window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.close_devtools().await?;
        }
        Ok(())
    }

    async fn register_protocol(&self, scheme: String, _handler: Box<dyn ProtocolHandler>) -> OxideResult<()> {
        info!("Registering custom protocol: {}", scheme);
        Ok(())
    }

    async fn shutdown(&self) -> OxideResult<()> {
        info!("Shutting down CEF engine");
        
        let mut tabs = self.tabs.write().await;
        for (_, tab) in tabs.drain() {
            let _ = tab.close().await;
        }
        
        let mut windows = self.windows.write().await;
        for (_, window) in windows.drain() {
            let _ = window.close().await;
        }
        
        self._cef_initialized.store(false, Ordering::Relaxed);
        // cef::shutdown();
        
        Ok(())
    }
}

/// Create a CEF engine instance
pub fn create_engine() -> OxideResult<Arc<dyn Engine>> {
    Ok(Arc::new(CefEngine::new()?))
}
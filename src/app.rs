//! Application coordinator: owns windows, tabs, settings, storage, the ad blocker and
//! downloads, and routes IPC commands and webview events between them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::window::WindowId;
use wry::{WebContext, WebView};

use crate::adblock_engine::AdblockEngine;
use crate::brand::BRAND_NAME;
use crate::config::{self, Config, StartupBehavior};
use crate::downloads::DownloadManager;
use crate::ipc::{self, ActiveTabState, BrandInfo, ChromeEvent, IpcCommand, ShortcutTile};
use crate::storage::{SessionTab, Storage};
use crate::tabs::{CloseOutcome, InternalPage, TabId, TabManager, ZoomDirection};
use crate::webview::{self, AssetRoots, EventSink, HostEvent, RequestHooks, Shortcut, WindowHost};

/// Events delivered to the tao event loop from other threads / callbacks.
#[derive(Debug)]
pub enum UserEvent {
    Host(HostEvent),
    Shortcut { window: WindowId, shortcut: Shortcut },
    /// Freshly downloaded filter lists (EasyList, EasyPrivacy).
    FilterLists(Vec<String>),
}

/// Shared state used by every window.
pub struct Shared {
    pub config: Config,
    pub storage: Storage,
    pub adblock: std::rc::Rc<std::cell::RefCell<AdblockEngine>>,
    pub downloads: DownloadManager,
    pub roots: AssetRoots,
    pub shortcuts_path: Option<PathBuf>,
}

struct BrowserWindow {
    host: WindowHost,
    chrome: WebView,
    context: WebContext,
    tabs: TabManager,
    views: HashMap<TabId, WebView>,
    private: bool,
    chrome_height: f64,
    overlay: bool,
    ui_ready: bool,
    pending_events: Vec<ChromeEvent>,
    download_ids: HashMap<String, u64>,
}

impl BrowserWindow {
    fn chrome_height_default(&self, cfg: &Config) -> f64 {
        webview::TAB_STRIP_HEIGHT
            + webview::TOOLBAR_HEIGHT
            + if cfg.show_bookmarks_bar { webview::BOOKMARKS_BAR_HEIGHT } else { 0.0 }
    }

    fn emit(&mut self, ev: ChromeEvent) {
        if !self.ui_ready {
            self.pending_events.push(ev);
            return;
        }
        if let Err(e) = self.chrome.evaluate_script(&ev.to_script()) {
            tracing::debug!(error = %e, "failed to deliver event to chrome");
        }
    }

    fn relayout(&self, cfg: &Config) {
        let active = self.tabs.active_id();
        let show_content = self
            .tabs
            .active()
            .map(|t| !t.is_internal())
            .unwrap_or(false)
            && active.map(|a| self.views.contains_key(&a)).unwrap_or(false);
        let views: Vec<(u64, &WebView)> = self.views.iter().map(|(k, v)| (*k, v)).collect();
        let height = if self.chrome_height > 0.0 {
            self.chrome_height
        } else {
            self.chrome_height_default(cfg)
        };
        self.host
            .layout(&self.chrome, &views, active, height, show_content, self.overlay);
        if show_content && !self.overlay {
            if let Some(v) = active.and_then(|a| self.views.get(&a)) {
                let _ = v.focus();
            }
        }
    }

    fn active_view(&self) -> Option<&WebView> {
        let id = self.tabs.active_id()?;
        self.views.get(&id)
    }
}

thread_local! {
    /// The ad-block engine lives on the UI thread only (it is not Send).
    static ADBLOCK: std::cell::RefCell<Option<std::rc::Rc<std::cell::RefCell<AdblockEngine>>>> =
        const { std::cell::RefCell::new(None) };
}

pub struct App {
    shared: Shared,
    windows: HashMap<WindowId, BrowserWindow>,
    normal_context: WebContext,
    proxy: EventLoopProxy<UserEvent>,
    sink: Arc<EventSink>,
    started: Instant,
    start_private: bool,
    exit_requested: bool,
}

fn shortcuts_file() -> Option<PathBuf> {
    config::data_dir().map(|d| d.join("newtab_shortcuts.json"))
}

fn load_shortcuts(path: &Option<PathBuf>) -> Vec<ShortcutTile> {
    path.as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Starts the browser. \`private\` opens the first window as a private window.
pub fn run(start_private: bool) -> Result<(), String> {
    let started = Instant::now();
    let config = Config::load_or_default();
    let storage = if start_private {
        Storage::open_in_memory()
    } else {
        Storage::open()
    }
    .or_else(|e| {
        tracing::error!(error = %e, "could not open the database; using an in-memory database");
        Storage::open_in_memory()
    })
    .map_err(|e| format!("storage unavailable: {e}"))?;

    let cache_dir = if start_private {
        None
    } else {
        crate::adblock_engine::default_cache_dir()
    };
    let adblock = std::rc::Rc::new(std::cell::RefCell::new(AdblockEngine::with_cache_dir(
        cache_dir,
        config.adblock_enabled,
        &config.adblock_allowlist,
    )));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let sink_proxy = proxy.clone();
    let sink: Arc<EventSink> = Arc::new(move |ev: HostEvent| {
        let _ = sink_proxy.send_event(UserEvent::Host(ev));
    });
    let sc_proxy = proxy.clone();
    webview::set_shortcut_sender(move |window, shortcut| {
        let _ = sc_proxy.send_event(UserEvent::Shortcut { window, shortcut });
    });

    // Filter list updates run in the background so startup is not delayed.
    if !start_private {
        let update_proxy = proxy.clone();
        std::thread::Builder::new()
            .name("filter-updates".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        tracing::warn!(error = %e, "no runtime for filter updates");
                        return;
                    }
                };
                rt.block_on(async move {
                    loop {
                        let dir = crate::adblock_engine::default_cache_dir();
                        let mut tmp = AdblockEngine::with_cache_dir(dir.clone(), true, &[]);
                        let outcome = tmp.update_lists_if_due().await;
                        tracing::info!(?outcome, "filter list update check");
                        if let Some(d) = dir {
                            let lists: Vec<String> = ["easylist.txt", "easyprivacy.txt"]
                                .iter()
                                .filter_map(|n| std::fs::read_to_string(d.join(n)).ok())
                                .filter(|s| !s.trim().is_empty())
                                .collect();
                            if !lists.is_empty()
                                && matches!(outcome, crate::adblock_engine::UpdateOutcome::Updated)
                            {
                                let _ = update_proxy.send_event(UserEvent::FilterLists(lists));
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(6 * 60 * 60)).await;
                    }
                });
            })
            .ok();
    }

    let data_dir = config::data_dir();
    let normal_context = WebContext::new(data_dir.map(|d| d.join("webview")));

    ADBLOCK.with(|slot| *slot.borrow_mut() = Some(adblock.clone()));

    let mut app = App {
        shared: Shared {
            config,
            storage,
            adblock,
            downloads: DownloadManager::new(crate::downloads::downloads_dir()),
            roots: AssetRoots::locate(),
            shortcuts_path: shortcuts_file(),
        },
        windows: HashMap::new(),
        normal_context,
        proxy,
        sink,
        started,
        start_private,
        exit_requested: false,
    };

    webview::log_blocking_support();

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        if app.exit_requested {
            app.save_session();
            *control_flow = ControlFlow::Exit;
            return;
        }
        match event {
            Event::NewEvents(StartCause::Init) => {
                let private = app.start_private;
                if let Err(e) = app.open_window(target, private, None) {
                    tracing::error!(error = %e, "could not open the browser window");
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::Host(h)) => app.on_host_event(target, h),
            Event::UserEvent(UserEvent::Shortcut { window, shortcut }) => {
                app.on_shortcut(target, window, shortcut)
            }
            Event::UserEvent(UserEvent::FilterLists(lists)) => {
                app.shared.adblock.borrow_mut().load_lists(&lists);
                tracing::info!("ad blocker: filter lists reloaded");
            }
            Event::WindowEvent { window_id, event, .. } => match event {
                WindowEvent::CloseRequested => {
                    app.close_window(window_id);
                    if app.windows.is_empty() {
                        *control_flow = ControlFlow::Exit;
                    }
                }
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    if let Some(w) = app.windows.get(&window_id) {
                        w.relayout(&app.shared.config);
                    }
                }
                WindowEvent::ModifiersChanged(m) => webview::set_modifiers(m),
                // Shortcuts are not handled at the window level: on Linux the tao window
                // and the focused GTK webview can both see the same key press. They are
                // captured inside tab webviews (native hook) and inside the chrome (JS).
                _ => {}
            },
            Event::LoopDestroyed => app.save_session(),
            _ => {}
        }
    });
}

impl App {
    fn open_window(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        private: bool,
        open_url: Option<String>,
    ) -> Result<(), String> {
        let host = WindowHost::create(target, private)?;
        let id = host.id();
        let mut private_context;
        let context: &mut WebContext = if private {
            // Private windows get their own context; webviews are additionally created
            // with incognito mode, so cookies and cache stay in memory only.
            private_context = WebContext::new(None);
            &mut private_context
        } else {
            &mut self.normal_context
        };
        let chrome = host
            .build_chrome(context, self.shared.roots.clone(), self.sink.clone(), id, private)
            .map_err(|e| format!("could not create the UI webview: {e}"))?;

        let mut tabs = TabManager::new(private);
        tabs.set_default_zoom(self.shared.config.default_zoom);
        let mut win = BrowserWindow {
            host,
            chrome,
            context: if private { WebContext::new(None) } else { WebContext::new(config::data_dir().map(|d| d.join("webview"))) },
            tabs,
            views: HashMap::new(),
            private,
            chrome_height: 0.0,
            overlay: false,
            ui_ready: false,
            pending_events: Vec::new(),
            download_ids: HashMap::new(),
        };
        win.chrome_height = win.chrome_height_default(&self.shared.config);

        // Initial tabs.
        let mut restored = false;
        if let Some(url) = open_url {
            win.tabs.open_url(&url, true);
            restored = true;
        } else if !private
            && self.windows.values().all(|w| w.private)
            && self.shared.config.startup_behavior == StartupBehavior::Continue
        {
            match self.shared.storage.load_session() {
                Ok(session) if !session.is_empty() => {
                    let mut active_idx = 0;
                    for (i, t) in session.iter().enumerate() {
                        win.tabs.append_restored(&t.url, &t.title);
                        if t.active {
                            active_idx = i;
                        }
                    }
                    win.tabs.select_index(active_idx);
                    restored = true;
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "could not load the previous session"),
            }
        }
        if !restored || win.tabs.is_empty() {
            if win.tabs.is_empty() {
                win.tabs.open_new_tab();
            }
        }

        self.windows.insert(id, win);
        // Create webviews for restored web tabs lazily: only the active one now.
        if let Some(active) = self.windows.get(&id).and_then(|w| w.tabs.active().cloned()) {
            if !active.is_internal() && !active.url.is_empty() {
                let url = active.url.clone();
                self.ensure_view(id, active.id, &url);
            }
        }
        if let Some(w) = self.windows.get(&id) {
            w.relayout(&self.shared.config);
        }
        tracing::info!(private, elapsed_ms = self.started.elapsed().as_millis() as u64, "window created");
        Ok(())
    }

    fn close_window(&mut self, id: WindowId) {
        if let Some(w) = self.windows.remove(&id) {
            if !w.private {
                self.save_session_of(&w);
            }
        }
    }

    fn save_session(&mut self) {
        let win = self.windows.values().find(|w| !w.private);
        if let Some(w) = win {
            let snapshot = session_of(w);
            if let Err(e) = self.shared.storage.save_session(&snapshot, false) {
                tracing::warn!(error = %e, "could not save session");
            }
        }
    }

    fn save_session_of(&mut self, w: &BrowserWindow) {
        // Only persist if no other normal window remains (the last normal window wins).
        if self.windows.values().any(|o| !o.private) {
            return;
        }
        let snapshot = session_of(w);
        if let Err(e) = self.shared.storage.save_session(&snapshot, false) {
            tracing::warn!(error = %e, "could not save session");
        }
    }

    fn hooks(&self) -> RequestHooks {
        RequestHooks {
            should_block: Some(Arc::new(|url: &str, source: &str| {
                ADBLOCK.with(|slot| match slot.borrow().as_ref() {
                    // The resource type is not known here, so "other" is used.
                    Some(e) => e.borrow_mut().should_block(url, source, "other"),
                    None => false,
                })
            })),
        }
    }


    /// Creates the content webview for a tab if it does not exist yet, otherwise loads \`url\`.
    fn ensure_view(&mut self, wid: WindowId, tab: TabId, url: &str) {
        let hooks = self.hooks();
        let sink = self.sink.clone();
        let dl_dir = self.shared.downloads.downloads_dir().to_path_buf();
        let Some(w) = self.windows.get_mut(&wid) else { return };
        if let Some(view) = w.views.get(&tab) {
            if let Err(e) = view.load_url(url) {
                tracing::warn!(error = %e, "load_url failed");
            }
            return;
        }
        // Each window uses its own context object for private mode.
        let mut ctx_private;
        let mut ctx_normal;
        let ctx: &mut WebContext = if w.private {
            ctx_private = WebContext::new(None);
            &mut ctx_private
        } else {
            ctx_normal = WebContext::new(config::data_dir().map(|d| d.join("webview")));
            &mut ctx_normal
        };
        let _ = &mut w.context;
        match w.host.build_tab(ctx, tab, url, wid, w.private, sink, hooks, dl_dir) {
            Ok(view) => {
                let zoom = w.tabs.get(tab).map(|t| t.zoom).unwrap_or(1.0);
                if (zoom - 1.0).abs() > f64::EPSILON {
                    let _ = view.zoom(zoom);
                }
                w.views.insert(tab, view);
            }
            Err(e) => tracing::error!(error = %e, "could not create tab webview"),
        }
    }

    fn drop_view(&mut self, wid: WindowId, tab: TabId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            w.views.remove(&tab);
        }
    }

    // -------------------------------------------------------------------------------------
    // Sync UI state
    // -------------------------------------------------------------------------------------

    fn sync_tabs(&mut self, wid: WindowId) {
        let storage = &self.shared.storage;
        let Some(w) = self.windows.get_mut(&wid) else { return };
        let ev = ChromeEvent::TabsChanged {
            tabs: w.tabs.tabs().to_vec(),
            groups: w.tabs.groups().to_vec(),
            active: w.tabs.active_id(),
        };
        w.emit(ev);
        if let Some(t) = w.tabs.active().cloned() {
            let bookmarked = if t.is_internal() || w.private {
                false
            } else {
                storage.is_bookmarked(&t.url).unwrap_or(false)
            };
            let state = ActiveTabState {
                id: t.id,
                url: t.address_text(),
                title: t.title.clone(),
                loading: t.loading,
                can_go_back: t.can_go_back,
                can_go_forward: t.can_go_forward,
                secure: t.url.starts_with("https://"),
                zoom: t.zoom,
                bookmarked,
                internal: t.internal,
                blocked_count: t.blocked_count,
            };
            w.emit(ChromeEvent::ActiveTabChanged { state });
            let title = if t.title.is_empty() { BRAND_NAME.to_string() } else { format!("{} - {}", t.title, BRAND_NAME) };
            w.host.window.set_title(&if w.private { format!("{title} (Private)") } else { title });
        }
        w.relayout(&self.shared.config);
    }

    fn send_settings(&mut self, wid: WindowId) {
        let settings = serde_json::to_value(&self.shared.config).unwrap_or(Value::Null);
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Settings { settings });
        }
    }

    fn send_bookmarks(&mut self, wid: WindowId) {
        let bookmarks = if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
            json!([])
        } else {
            serde_json::to_value(self.shared.storage.list_bookmarks().unwrap_or_default()).unwrap_or(json!([]))
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Bookmarks { bookmarks });
        }
    }

    fn send_adblock_stats(&mut self, wid: WindowId) {
        let (enabled, page_blocked, url) = {
            let Some(w) = self.windows.get(&wid) else { return };
            let t = w.tabs.active();
            (
                self.shared.config.adblock_enabled,
                t.map(|t| t.blocked_count).unwrap_or(0),
                t.map(|t| t.url.clone()).unwrap_or_default(),
            )
        };
        let host = config::host_of_url(&url);
        let (site_enabled, today) = {
            let mut e = self.shared.adblock.borrow_mut();
            (
                host.as_deref().map(|h| !e.is_allowlisted(h)).unwrap_or(true),
                e.daily_blocked_count(),
            )
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::AdblockStats {
                enabled,
                site_enabled,
                host,
                page_blocked,
                blocked_today: today,
                request_blocking_supported: webview::request_blocking_supported(),
            });
        }
    }

    fn send_downloads(&mut self, wid: WindowId) {
        let downloads = serde_json::to_value(self.shared.downloads.list_newest_first()).unwrap_or(json!([]));
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Downloads { downloads });
        }
    }

    fn send_new_tab_data(&mut self, wid: WindowId) {
        let shortcuts = load_shortcuts(&self.shared.shortcuts_path);
        let most_visited = if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
            json!([])
        } else {
            serde_json::to_value(self.shared.storage.top_visited_sites(8).unwrap_or_default()).unwrap_or(json!([]))
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::NewTabData { shortcuts, most_visited });
        }
    }

    fn broadcast_settings(&mut self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.send_settings(id);
            if let Some(w) = self.windows.get_mut(&id) {
                w.chrome_height = w.chrome_height_default(&self.shared.config);
                w.relayout(&self.shared.config);
            }
        }
    }

    // -------------------------------------------------------------------------------------
    // Navigation helpers
    // -------------------------------------------------------------------------------------

    /// Navigates \`tab\` to \`input\` (address-bar text or URL).
    fn navigate_tab(&mut self, wid: WindowId, tab: TabId, input: &str) {
        let resolved = crate::url::resolve_input_detailed(
            input,
            &self.shared.config.search_engine,
            self.shared.config.https_only,
        );
        let url = resolved.url;
        if let Some(page) = crate::tabs::internal_page_from_url(&url) {
            self.show_internal(wid, tab, page);
            return;
        }
        if crate::url::is_internal_url(&url) {
            // Unknown internal page -> New Tab.
            self.show_internal(wid, tab, InternalPage::NewTab);
            return;
        }
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(t) = w.tabs.get_mut(tab) {
                t.internal = None;
                t.url = url.clone();
                t.loading = true;
                t.blocked_count = 0;
                if t.title.is_empty() || t.title == "New Tab" {
                    t.title = url.clone();
                }
            }
        }
        self.ensure_view(wid, tab, &url);
        self.sync_tabs(wid);
    }

    fn show_internal(&mut self, wid: WindowId, tab: TabId, page: InternalPage) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(t) = w.tabs.get_mut(tab) {
                t.internal = Some(page);
                t.url = String::new();
                t.title = page.title().to_string();
                t.loading = false;
                t.favicon = None;
                t.blocked_count = 0;
            }
        }
        self.drop_view(wid, tab);
        self.sync_tabs(wid);
        match page {
            InternalPage::Settings => self.send_settings(wid),
            InternalPage::History => self.send_history(wid, None, 500),
            InternalPage::Bookmarks => self.send_bookmarks(wid),
            InternalPage::Downloads => self.send_downloads(wid),
            InternalPage::NewTab => self.send_new_tab_data(wid),
        }
    }

    fn send_history(&mut self, wid: WindowId, query: Option<String>, limit: usize) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let entries = if private {
            Vec::new()
        } else {
            match &query {
                Some(q) if !q.trim().is_empty() => self.shared.storage.search_history(q, limit),
                _ => self.shared.storage.list_recent_history(limit),
            }
            .unwrap_or_default()
        };
        let entries = serde_json::to_value(entries).unwrap_or(json!([]));
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::History { entries, query });
        }
    }

    fn close_tab(&mut self, _target: &EventLoopWindowTarget<UserEvent>, wid: WindowId, tab: Option<TabId>) {
        let outcome = {
            let Some(w) = self.windows.get_mut(&wid) else { return };
            let Some(id) = tab.or(w.tabs.active_id()) else { return };
            let outcome = w.tabs.close(id);
            if outcome != CloseOutcome::NotFound {
                w.views.remove(&id);
            }
            outcome
        };
        match outcome {
            CloseOutcome::Closed { .. } => {
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
            }
            CloseOutcome::WindowShouldClose { .. } => {
                self.close_window(wid);
                if self.windows.is_empty() {
                    self.exit_requested = true;
                }
            }
            CloseOutcome::NotFound => tracing::warn!("CloseTab for unknown tab"),
        }
    }

    /// Makes sure the active tab has a webview if it is a web page (e.g. restored lazily).
    fn ensure_active_view(&mut self, wid: WindowId) {
        let info = self.windows.get(&wid).and_then(|w| {
            let t = w.tabs.active()?;
            if t.is_internal() || t.url.is_empty() || w.views.contains_key(&t.id) {
                None
            } else {
                Some((t.id, t.url.clone()))
            }
        });
        if let Some((tab, url)) = info {
            self.ensure_view(wid, tab, &url);
        }
    }

    // -------------------------------------------------------------------------------------
    // IPC
    // -------------------------------------------------------------------------------------

    fn on_host_event(&mut self, target: &EventLoopWindowTarget<UserEvent>, ev: HostEvent) {
        match ev {
            HostEvent::Ipc { window, body } => {
                if let Some(cmd) = ipc::parse_ipc_or_warn(&body) {
                    self.on_command(target, window, cmd);
                }
            }
            HostEvent::PageLoad { window, tab, started, url } => {
                let Some(w) = self.windows.get_mut(&window) else { return };
                let Some(t) = w.tabs.get_mut(tab) else { return };
                t.loading = started;
                if !url.is_empty() && url != "about:blank" {
                    t.url = url.clone();
                }
                if started {
                    t.blocked_count = 0;
                    t.favicon = None;
                }
                let view_state = w.views.get(&tab).map(|v| {
                    (v.can_go_back().unwrap_or(false), v.can_go_forward().unwrap_or(false))
                });
                if let (Some((b, f)), Some(t)) = (view_state, w.tabs.get_mut(tab)) {
                    t.can_go_back = b;
                    t.can_go_forward = f;
                }
                let private = w.private;
                if !started && !private && !url.is_empty() && url != "about:blank" {
                    let title = w.tabs.get(tab).map(|t| t.title.clone()).unwrap_or_default();
                    if let Err(e) = self.shared.storage.add_history_entry(&url, &title) {
                        tracing::debug!(error = %e, "history write failed");
                    }
                }
                if !started {
                    self.apply_cosmetics(window, tab, &url);
                    self.probe_favicon(window, tab);
                }
                self.sync_tabs(window);
            }
            HostEvent::TitleChanged { window, tab, title } => {
                let Some(w) = self.windows.get_mut(&window) else { return };
                let private = w.private;
                let Some(t) = w.tabs.get_mut(tab) else { return };
                if t.is_internal() {
                    return;
                }
                t.title = title.clone();
                let url = t.url.clone();
                if !private && !url.is_empty() {
                    let _ = self.shared.storage.update_history_title(&url, &title);
                }
                self.sync_tabs(window);
            }
            HostEvent::Favicon { window, tab, href } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    if let Some(t) = w.tabs.get_mut(tab) {
                        if !t.is_internal() {
                            t.favicon = Some(href);
                        }
                    }
                }
                self.sync_tabs(window);
            }
            HostEvent::OpenInNewTab { window, url } => {
                if url.is_empty() || webview::is_internal_scheme_url(&url) {
                    return;
                }
                let tab = match self.windows.get_mut(&window) {
                    Some(w) => w.tabs.open_url(&url, true),
                    None => return,
                };
                self.ensure_view(window, tab, &url);
                self.sync_tabs(window);
            }
            HostEvent::DownloadStarted { window, url, path } => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let id = self.shared.downloads.start(&url, &name, None);
                if let Some(w) = self.windows.get_mut(&window) {
                    w.download_ids.insert(url.clone(), id);
                    if !w.private {
                        w.emit(ChromeEvent::Toast { message: format!("Downloading {name}") });
                    }
                }
                self.send_downloads(window);
            }
            HostEvent::DownloadFinished { window, url, path, success } => {
                let id = self.windows.get_mut(&window).and_then(|w| w.download_ids.remove(&url));
                if let Some(id) = id {
                    if success {
                        self.shared.downloads.complete(id, path);
                    } else {
                        self.shared.downloads.fail(id, "download failed");
                    }
                }
                self.send_downloads(window);
            }
            HostEvent::Shortcut { window, shortcut } => self.on_shortcut(target, window, shortcut),
            HostEvent::RequestBlocked { window, tab } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    if let Some(t) = w.tabs.get_mut(tab) {
                        t.blocked_count = t.blocked_count.saturating_add(1);
                    }
                }
                self.sync_tabs(window);
                self.send_adblock_stats(window);
            }
        }
    }

    fn apply_cosmetics(&mut self, wid: WindowId, tab: TabId, url: &str) {
        let css = self.shared.adblock.borrow().cosmetic_css(url);
        if css.is_empty() {
            return;
        }
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            webview::inject_cosmetic_css(v, &css);
        }
    }

    fn probe_favicon(&mut self, wid: WindowId, tab: TabId) {
        let proxy = self.proxy.clone();
        let Some(w) = self.windows.get(&wid) else { return };
        let Some(view) = w.views.get(&tab) else { return };
        let _ = view.evaluate_script_with_callback(webview::FAVICON_PROBE_JS, move |result| {
            let href: String = serde_json::from_str(&result).unwrap_or_default();
            if href.starts_with("http://") || href.starts_with("https://") || href.starts_with("data:image/") {
                let _ = proxy.send_event(UserEvent::Host(HostEvent::Favicon {
                    window: wid,
                    tab,
                    href,
                }));
            }
        });
    }

    fn on_command(&mut self, target: &EventLoopWindowTarget<UserEvent>, wid: WindowId, cmd: IpcCommand) {
        if !self.windows.contains_key(&wid) {
            return;
        }
        match cmd {
            IpcCommand::UiReady => {
                let (pending, private) = {
                    let w = self.windows.get_mut(&wid).unwrap();
                    w.ui_ready = true;
                    (std::mem::take(&mut w.pending_events), w.private)
                };
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::Init {
                        brand: BrandInfo::current(),
                        private,
                        platform: std::env::consts::OS,
                    });
                    for ev in pending {
                        w.emit(ev);
                    }
                }
                self.send_settings(wid);
                self.send_bookmarks(wid);
                self.send_new_tab_data(wid);
                self.sync_tabs(wid);
                self.send_adblock_stats(wid);
                tracing::info!(elapsed_ms = self.started.elapsed().as_millis() as u64, "UI ready");
            }
            IpcCommand::NewTab { url } => {
                let tab = {
                    let w = self.windows.get_mut(&wid).unwrap();
                    match &url {
                        Some(u) if !u.trim().is_empty() => w.tabs.open_url("about:blank", true),
                        _ => w.tabs.open_new_tab(),
                    }
                };
                if let Some(u) = url.filter(|u| !u.trim().is_empty()) {
                    self.navigate_tab(wid, tab, &u);
                } else {
                    self.send_new_tab_data(wid);
                    self.sync_tabs(wid);
                }
            }
            IpcCommand::CloseTab { id } => self.close_tab(target, wid, id),
            IpcCommand::ReopenClosedTab => {
                let reopened = self.windows.get_mut(&wid).and_then(|w| w.tabs.reopen_closed());
                if reopened.is_some() {
                    self.ensure_active_view(wid);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::SelectTab { id } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if !w.tabs.select(id) {
                        tracing::warn!(id, "SelectTab for unknown tab");
                    }
                    w.overlay = false;
                }
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
            }
            IpcCommand::ReorderTab { id, to_index } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.reorder(id, to_index);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::Navigate { input, tab_id } => {
                let tab = {
                    let w = self.windows.get(&wid).unwrap();
                    tab_id.filter(|t| w.tabs.get(*t).is_some()).or(w.tabs.active_id())
                };
                if let Some(tab) = tab {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.tabs.select(tab);
                        w.overlay = false;
                    }
                    self.navigate_tab(wid, tab, &input);
                }
            }
            IpcCommand::Back => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                    let _ = v.go_back();
                }
            }
            IpcCommand::Forward => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                    let _ = v.go_forward();
                }
            }
            IpcCommand::Reload => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                    let _ = v.reload();
                }
            }
            IpcCommand::Stop => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if let Some(v) = w.active_view() {
                        let _ = v.evaluate_script(webview::STOP_JS);
                    }
                    if let Some(t) = w.tabs.active_mut() {
                        t.loading = false;
                    }
                }
                self.sync_tabs(wid);
            }
            IpcCommand::Zoom { direction } => self.zoom(wid, direction),
            IpcCommand::FindInPage { query, forward, close } => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                    if close || query.is_empty() {
                        let _ = v.evaluate_script(webview::FIND_CLEAR_JS);
                    } else {
                        let _ = v.evaluate_script(&webview::find_script(&query, forward));
                    }
                }
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::FindResult { query });
                }
            }
            IpcCommand::ToggleBookmark => {
                let info = self.windows.get(&wid).and_then(|w| {
                    let t = w.tabs.active()?;
                    if w.private || t.is_internal() || t.url.is_empty() {
                        None
                    } else {
                        Some((t.url.clone(), t.title.clone()))
                    }
                });
                if let Some((url, title)) = info {
                    let s = &self.shared.storage;
                    let now = if s.is_bookmarked(&url).unwrap_or(false) {
                        let _ = s.delete_bookmark_by_url(&url);
                        false
                    } else {
                        let _ = s.add_bookmark(&url, &title, true);
                        true
                    };
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.emit(ChromeEvent::BookmarkState { bookmarked: now });
                    }
                    self.send_bookmarks(wid);
                }
            }
            IpcCommand::GetBookmarks => self.send_bookmarks(wid),
            IpcCommand::DeleteBookmark { id } => {
                if !self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
                    let _ = self.shared.storage.delete_bookmark(id);
                }
                self.send_bookmarks(wid);
                self.sync_tabs(wid);
            }
            IpcCommand::GetHistory { limit, .. } => {
                self.send_history(wid, None, limit.unwrap_or(500) as usize)
            }
            IpcCommand::SearchHistory { query } => self.send_history(wid, Some(query), 500),
            IpcCommand::ClearBrowsingData { history, cookies, cache } => {
                if history {
                    let _ = self.shared.storage.clear_history();
                }
                if cookies || cache {
                    if let Some(w) = self.windows.get(&wid) {
                        let any = w.views.values().next().unwrap_or(&w.chrome);
                        if let Err(e) = any.clear_all_browsing_data() {
                            tracing::warn!(error = %e, "clearing browsing data failed");
                        }
                    }
                }
                self.send_history(wid, None, 500);
                self.send_new_tab_data(wid);
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::Toast { message: "Browsing data cleared".into() });
                }
            }
            IpcCommand::GetSettings => self.send_settings(wid),
            IpcCommand::UpdateSettings { settings } => {
                match merge_settings(&self.shared.config, &settings) {
                    Ok(new) => {
                        self.shared.config = new;
                        if let Err(e) = self.shared.config.save() {
                            tracing::warn!(error = %e, "could not save settings");
                        }
                        {
                            let mut e = self.shared.adblock.borrow_mut();
                            e.set_enabled(self.shared.config.adblock_enabled);
                            e.set_allowlist(&self.shared.config.adblock_allowlist);
                        }
                        let z = self.shared.config.default_zoom;
                        for w in self.windows.values_mut() {
                            w.tabs.set_default_zoom(z);
                        }
                        self.broadcast_settings();
                        self.send_adblock_stats(wid);
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "rejected settings update");
                        if let Some(w) = self.windows.get_mut(&wid) {
                            w.emit(ChromeEvent::Error { message: "Invalid settings".into() });
                        }
                    }
                }
            }
            IpcCommand::ToggleAdblockMaster { enabled } => {
                let new = enabled.unwrap_or(!self.shared.config.adblock_enabled);
                self.shared.config.adblock_enabled = new;
                let _ = self.shared.config.save();
                self.shared.adblock.borrow_mut().set_enabled(new);
                self.broadcast_settings();
                self.send_adblock_stats(wid);
                self.reload_active(wid);
            }
            IpcCommand::ToggleAdblockSite { host, enabled } => {
                let site = host.or_else(|| {
                    self.windows
                        .get(&wid)
                        .and_then(|w| w.tabs.active())
                        .and_then(|t| config::host_of_url(&t.url))
                });
                if let Some(site) = site {
                    // \`enabled\` here means "blocking enabled for this site".
                    let currently_allowed = self.shared.config.is_allowlisted(&site);
                    let blocking = enabled.unwrap_or(currently_allowed);
                    if blocking {
                        self.shared.config.allowlist_remove(&site);
                    } else {
                        self.shared.config.allowlist_add(&site);
                    }
                    let _ = self.shared.config.save();
                    self.shared.adblock.borrow_mut().set_allowlist(&self.shared.config.adblock_allowlist);
                    self.send_adblock_stats(wid);
                    self.reload_active(wid);
                }
            }
            IpcCommand::GetAdblockStats => self.send_adblock_stats(wid),
            IpcCommand::GetDownloads => self.send_downloads(wid),
            IpcCommand::NewPrivateWindow => {
                if let Err(e) = self.open_window(target, true, None) {
                    tracing::error!(error = %e, "could not open private window");
                }
            }
            IpcCommand::GetNewTabData => self.send_new_tab_data(wid),
            IpcCommand::SaveShortcuts { shortcuts } => {
                if let Some(p) = &self.shared.shortcuts_path {
                    if let Some(dir) = p.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    match serde_json::to_string_pretty(&shortcuts) {
                        Ok(s) => {
                            if let Err(e) = std::fs::write(p, s) {
                                tracing::warn!(error = %e, "could not save shortcuts");
                            }
                        }
                        Err(e) => tracing::warn!(error = %e, "could not serialize shortcuts"),
                    }
                }
                self.send_new_tab_data(wid);
            }
            IpcCommand::OpenInternalPage { page } => {
                let tab = self.windows.get(&wid).and_then(|w| w.tabs.active_id());
                if let Some(tab) = tab {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.overlay = false;
                    }
                    self.show_internal(wid, tab, page);
                }
            }
            IpcCommand::SetChromeOverlay { open, height: _ } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.overlay = open;
                    w.relayout(&self.shared.config);
                }
            }
            IpcCommand::SetChromeLayout { top_height } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if top_height > 0.0 {
                        w.chrome_height = top_height;
                    }
                    w.relayout(&self.shared.config);
                }
            }
        }
    }

    fn reload_active(&mut self, wid: WindowId) {
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
            let _ = v.reload();
        }
    }

    fn zoom(&mut self, wid: WindowId, direction: ZoomDirection) {
        let Some(w) = self.windows.get_mut(&wid) else { return };
        let Some(id) = w.tabs.active_id() else { return };
        if let Some(z) = w.tabs.zoom(id, direction) {
            if let Some(v) = w.views.get(&id) {
                let _ = v.zoom(z);
            }
        }
        self.sync_tabs(wid);
    }

    fn on_shortcut(&mut self, target: &EventLoopWindowTarget<UserEvent>, wid: WindowId, sc: Shortcut) {
        if !self.windows.contains_key(&wid) {
            return;
        }
        let ui_action = |app: &mut App, action: &str| {
            if let Some(w) = app.windows.get_mut(&wid) {
                w.emit(ChromeEvent::Shortcut { action: action.to_string() });
                let _ = w.chrome.focus();
            }
        };
        match sc {
            Shortcut::NewTab => self.on_command(target, wid, IpcCommand::NewTab { url: None }),
            Shortcut::CloseTab => self.close_tab(target, wid, None),
            Shortcut::ReopenClosedTab => self.on_command(target, wid, IpcCommand::ReopenClosedTab),
            Shortcut::NextTab => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.select_next();
                }
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
            }
            Shortcut::PrevTab => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.select_prev();
                }
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
            }
            Shortcut::SelectTabNumber(n) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.select_number(n);
                }
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
            }
            Shortcut::Find => ui_action(self, "find"),
            Shortcut::ZoomIn => self.zoom(wid, ZoomDirection::In),
            Shortcut::ZoomOut => self.zoom(wid, ZoomDirection::Out),
            Shortcut::ZoomReset => self.zoom(wid, ZoomDirection::Reset),
            Shortcut::FocusAddressBar => ui_action(self, "focusaddress"),
            Shortcut::Back => self.on_command(target, wid, IpcCommand::Back),
            Shortcut::Forward => self.on_command(target, wid, IpcCommand::Forward),
            Shortcut::Reload => self.on_command(target, wid, IpcCommand::Reload),
            Shortcut::Bookmark => self.on_command(target, wid, IpcCommand::ToggleBookmark),
            Shortcut::History => {
                self.on_command(target, wid, IpcCommand::OpenInternalPage { page: InternalPage::History })
            }
            Shortcut::Downloads => {
                self.on_command(target, wid, IpcCommand::OpenInternalPage { page: InternalPage::Downloads })
            }
            Shortcut::NewWindow => {
                if let Err(e) = self.open_window(target, false, None) {
                    tracing::error!(error = %e, "could not open window");
                }
            }
            Shortcut::NewPrivateWindow => self.on_command(target, wid, IpcCommand::NewPrivateWindow),
        }
    }
}

fn session_of(w: &BrowserWindow) -> Vec<SessionTab> {
    let active = w.tabs.active_id();
    w.tabs
        .tabs()
        .iter()
        .map(|t| {
            let url = match t.internal {
                Some(p) => format!("{}://{}", crate::brand::SCHEME, p.as_str()),
                None => t.url.clone(),
            };
            let mut s = SessionTab::new(url, t.title.clone());
            s.active = Some(t.id) == active;
            s.pinned = t.pinned;
            s
        })
        .collect()
}

/// Merges a partial settings object into the current config and normalizes it.
pub fn merge_settings(current: &Config, patch: &Value) -> Result<Config, String> {
    let mut base = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let (Some(base_obj), Some(patch_obj)) = (base.as_object_mut(), patch.as_object()) else {
        return Err("settings must be objects".into());
    };
    for (k, v) in patch_obj {
        if base_obj.contains_key(k) {
            base_obj.insert(k.clone(), v.clone());
        } else {
            tracing::debug!(key = %k, "ignoring unknown settings key");
        }
    }
    // search_engine may arrive as a lowercase id ("duckduckgo").
    if let Some(Value::String(s)) = base.get("search_engine").cloned() {
        if let Some(engine) = config::SearchEngine::from_id(&s) {
            base["search_engine"] = serde_json::to_value(engine).map_err(|e| e.to_string())?;
        }
    }
    let mut cfg: Config = serde_json::from_value(base).map_err(|e| e.to_string())?;
    cfg.normalize();
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_partial_settings() {
        let c = Config::default();
        let merged = merge_settings(&c, &json!({"show_bookmarks_bar": false, "search_engine": "google", "bogus": 1})).unwrap();
        assert!(!merged.show_bookmarks_bar);
        assert_eq!(merged.search_engine, config::SearchEngine::Google);
        assert_eq!(merged.startup_behavior, c.startup_behavior);
        assert!(merge_settings(&c, &json!({"default_zoom": "big"})).is_err());
    }
}


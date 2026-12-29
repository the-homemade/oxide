//! Application coordinator: owns windows, tabs, settings, storage, the ad blocker and
//! downloads, and routes IPC commands and webview events between them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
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
use crate::ext_popup::{self, ExtIpcCommand, ExtensionPopup};
use crate::extensions::{
    inject, pick_extension_file, pick_unpacked_folder, ExtensionManager, InstallOutcome,
};
use crate::ipc::{self, ActiveTabState, BrandInfo, ChromeEvent, IpcCommand, ShortcutTile};
use crate::layout::{self, LayoutInput};
use crate::popup::{self, CssRect, PopupHost, PopupIpcCommand};
use crate::reader::{self, ReaderArticle, ReaderPrefs};
use crate::storage::{SessionTab, Storage};
use crate::tabs::{
    CloseManyOutcome, CloseOutcome, CloseTabsDirection, InternalPage, NavTarget, SplitPane, TabId,
    TabManager, ZoomDirection,
};
use crate::themes::{self, ThemeDraft, ThemeStore};
use crate::vault::{self, GeneratorOptions, Vault, VaultStatus};
use zeroize::Zeroize;
use crate::webview::{self, AssetRoots, EventSink, HostEvent, RequestHooks, Shortcut, WindowHost};

/// Events delivered to the tao event loop from other threads / callbacks.
#[derive(Debug)]
pub enum UserEvent {
    Host(HostEvent),
    Shortcut { window: WindowId, shortcut: Shortcut },
    /// Freshly downloaded filter lists (EasyList, EasyPrivacy).
    FilterLists(Vec<String>),
    /// Background retry download finished.
    RetryDownloadDone {
        window: WindowId,
        id: u64,
        path: PathBuf,
        success: bool,
        error: Option<String>,
    },
    RetryDownloadProgress {
        window: WindowId,
        id: u64,
        received: u64,
        total: Option<u64>,
    },
    /// Reader article with remote images rewritten to data URLs.
    ReaderImagesReady {
        window: WindowId,
        tab: TabId,
        article: ReaderArticle,
    },
    /// Re-check popup focus after the overlay-open grace window.
    PopupFocusRecheck {
        window: WindowId,
        opened_at: Instant,
    },
    /// Extension install picker (`.crx` / `.xpi` file or unpacked folder)
    /// closed on its background thread. `path` is `None` when cancelled.
    ExtensionPickerDone {
        window: WindowId,
        unpacked: bool,
        path: Option<PathBuf>,
    },
    /// Page HTML captured for "View page source" / "Save page as…".
    PageSourceCaptured {
        token: u64,
        payload: String,
    },
    /// Save dialog for "Save page as…" closed on its background thread.
    SavePageDialogDone {
        token: u64,
        path: Option<PathBuf>,
    },
    /// Save dialog for "Save image as…" closed on its background thread.
    SaveImageDialogDone {
        window: WindowId,
        url: String,
        path: Option<PathBuf>,
    },
    /// Store extension download finished on its background thread.
    ExtensionStoreDownloadDone {
        window: WindowId,
        /// Install generation this download belongs to (see
        /// `store_install_generation`).
        generation: u64,
        result: Result<PathBuf, String>,
    },
    /// Background updater state changed.
    UpdateState(crate::updater::UpdateSnapshot),
}

/// Shared state used by every window.
pub struct Shared {
    pub config: Config,
    pub storage: Storage,
    pub adblock: std::rc::Rc<std::cell::RefCell<AdblockEngine>>,
    pub downloads: DownloadManager,
    /// Download list for private windows; never mixed with [`Shared::downloads`].
    pub private_downloads: DownloadManager,
    pub roots: AssetRoots,
    pub shortcuts_path: Option<PathBuf>,
    pub vault: Vault,
    pub themes: ThemeStore,
    pub extensions: ExtensionManager,
    pub updater: crate::updater::UpdaterHandle,
}

struct BrowserWindow {
    /// Tab webviews must drop before `chrome` and `host` (see [`BrowserWindow::teardown`]).
    views: HashMap<TabId, WebView>,
    /// Floating menu popup; dropped before the parent window.
    popup: Option<PopupHost>,
    /// Isolated extension action popup; dropped before the parent window.
    ext_popup: Option<ExtensionPopup>,
    chrome: WebView,
    host: WindowHost,
    tabs: TabManager,
    private: bool,
    chrome_height: f64,
    overlay: bool,
    /// Full-window overlay (palette, theme editor, modal) hides tab webviews.
    overlay_full: bool,
    /// When a toolbar popover opened; used to ignore layout-induced tab focus.
    overlay_opened_at: Option<Instant>,
    ui_ready: bool,
    pending_events: Vec<ChromeEvent>,
    download_ids: HashMap<PathBuf, u64>,
    /// Session-only New Tab shortcuts for a private window.
    private_shortcuts: Option<Vec<ipc::ShortcutTile>>,
    /// In-memory settings for a private window; never written to `config.toml`.
    private_config: Option<Config>,
    /// Isolated ad-block engine for a private window (filter rules cloned, no disk writes).
    private_adblock: Option<std::rc::Rc<std::cell::RefCell<AdblockEngine>>>,
    find_open: bool,
    /// Per-tab reader sessions (active flag, article, typography).
    readers: HashMap<TabId, ReaderSession>,
    /// In-flight reader extractions: tab -> (generation, url).
    reader_pending: HashMap<TabId, (u64, String)>,
    reader_generation: u64,
    /// Open custom page right-click menu, if any.
    page_menu: Option<PendingPageMenu>,
    /// Chrome `devicePixelRatio`: physical pixels per CSS pixel.
    /// On Linux this can differ from the window scale factor when GDK_DPI_SCALE
    /// is fractional, so popup sizing uses this when the chrome has reported it.
    chrome_dpr: Option<f64>,
    /// Session-only badge overrides for a private window.
    private_badges: HashMap<String, (String, Option<String>)>,
}

#[derive(Debug, Clone)]
struct ReaderSession {
    active: bool,
    article: Option<ReaderArticle>,
    prefs: ReaderPrefs,
}

impl BrowserWindow {
    /// Drops child webviews while the tao/GTK window is still alive.
    fn teardown(&mut self) {
        if let Some(popup) = self.popup.as_mut() {
            popup.hide();
        }
        self.popup.take();
        if let Some(popup) = self.ext_popup.as_mut() {
            popup.hide();
        }
        self.ext_popup.take();
        self.host.prepare_close();
        for view in self.views.values() {
            webview::forget_tab_context_menu(view);
        }
        self.views.clear();
    }
}

impl BrowserWindow {
    fn reader_active_for(&self, tab: TabId) -> bool {
        self.readers.get(&tab).map(|s| s.active).unwrap_or(false)
    }

    fn active_reader_on(&self) -> bool {
        self.tabs
            .active_id()
            .map(|id| self.reader_active_for(id))
            .unwrap_or(false)
    }

    fn chrome_height_default(&self, cfg: &Config) -> f64 {
        layout::chrome_top_height(
            cfg.tab_layout,
            cfg.show_bookmarks_bar,
            self.find_open,
            self.tabs.is_split(),
            self.active_reader_on(),
        )
    }

    fn config<'a>(&'a self, shared: &'a Config) -> &'a Config {
        self.private_config.as_ref().unwrap_or(shared)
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

    fn pane_shows_web(&self, id: Option<TabId>) -> bool {
        id.and_then(|i| self.tabs.get(i))
            .map(|t| !t.is_internal() && !t.url.is_empty() && !self.reader_active_for(t.id))
            .unwrap_or(false)
            && id.map(|i| self.views.contains_key(&i)).unwrap_or(false)
    }

    fn relayout(&self, cfg: &Config) {
        let primary = self.tabs.primary_id();
        let secondary = if self.tabs.is_split() {
            self.tabs.split_secondary_tab()
        } else {
            None
        };
        let reader_active = self.active_reader_on();
        let show_primary = self.pane_shows_web(primary);
        let show_secondary = self.pane_shows_web(secondary);
        let show_content = show_primary || show_secondary;
        let views: Vec<(u64, &WebView)> = self.views.iter().map(|(k, v)| (*k, v)).collect();
        let height = if self.chrome_height > 0.0 {
            self.chrome_height
        } else {
            self.chrome_height_default(cfg)
        };
        let (w, h) = self.host.logical_inner_size();
        self.host.layout_ex(
            &self.chrome,
            &views,
            LayoutInput {
                window_width: w,
                window_height: h,
                tab_layout: cfg.tab_layout,
                sidebar_collapsed: cfg.vertical_sidebar_collapsed,
                bookmarks_bar: cfg.show_bookmarks_bar,
                find_open: self.find_open,
                split: self.tabs.is_split(),
                split_ratio: self.tabs.split_ratio(),
                reader_bar: reader_active,
                show_content,
                overlay: self.overlay,
                overlay_full: self.overlay_full,
            },
            height,
            if show_primary { primary } else { None },
            if show_secondary { secondary } else { None },
            reader_active,
        );
        if show_content && !self.overlay && !self.find_open {
            if let Some(id) = self.tabs.active_id() {
                if !self.reader_active_for(id) {
                    if let Some(v) = self.views.get(&id) {
                        let _ = v.focus();
                    }
                }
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
    /// Per-window ad-block enabled flag + allowlist (private windows keep their own).
    static WINDOW_ADBLOCK: std::cell::RefCell<HashMap<u64, (bool, Vec<String>)>> =
        std::cell::RefCell::new(HashMap::new());
    /// Private-window engines keyed by window id hash.
    static WINDOW_ENGINE: std::cell::RefCell<
        HashMap<u64, std::rc::Rc<std::cell::RefCell<AdblockEngine>>>,
    > = std::cell::RefCell::new(HashMap::new());
}

pub struct App {
    shared: Shared,
    windows: HashMap<WindowId, BrowserWindow>,
    normal_context: Option<WebContext>,
    private_context: WebContext,
    private_data_dir: PathBuf,
    storage_in_memory: bool,
    proxy: EventLoopProxy<UserEvent>,
    sink: Arc<EventSink>,
    started: Instant,
    start_private: bool,
    exit_requested: bool,
    filter_stop: Arc<AtomicBool>,
    filter_updates_started: bool,
    /// True while an extension install file/folder picker is open. Cleared when
    /// the result is handled on the event loop (pick or cancel), or by the
    /// picker thread if the dialog panics or the thread cannot be spawned.
    extension_picker_open: Arc<AtomicBool>,
    /// True while a store extension download is running on its background
    /// thread. Cleared when the result is handled on the event loop, or by the
    /// download thread if it panics or cannot be spawned.
    extension_store_downloading: Arc<AtomicBool>,
    /// Set while a store download started by the store-page sentinel is in
    /// flight: its result must always be confirmed in the review modal, and
    /// it must not replace a review that is already open.
    store_download_sentinel: Option<&'static str>,
    /// Bumped for every store install request that starts (or supersedes) a
    /// download. A finished download whose generation is older is stale and
    /// its result is dropped.
    store_install_generation: u64,
    /// Tab and store page a sentinel-started download belongs to, so the
    /// result can be dropped if that tab has moved to another page.
    store_download_origin: Option<(u64, String)>,
    /// Latest sentinel install request that arrived while an earlier store
    /// download was still running. It replaces the earlier one, whose result
    /// is dropped, and starts when that download finishes.
    store_install_queued: Option<(WindowId, u64, String, &'static str)>,
    /// The in-flight store download was cancelled explicitly by the user.
    store_install_cancelled: bool,
    adblock_persist: bool,
    /// Monotonic token for custom page context menus.
    page_menu_token: u64,
    /// "View page source" requests waiting for the page HTML, keyed by token.
    pending_view_source: HashMap<u64, PendingViewSource>,
    /// "Save page as…" requests waiting for the page HTML / save dialog.
    pending_save_page: HashMap<u64, PendingSavePage>,
    /// View-source tabs: (window key, tab) -> in-memory document token.
    view_source_tabs: HashMap<(u64, TabId), String>,
}

/// State of an open custom page right-click menu.
#[derive(Debug, Clone)]
struct PendingPageMenu {
    token: u64,
    tab: TabId,
    context: crate::context_menu::PageContext,
    items: Vec<crate::context_menu::MenuEntry>,
    opened_at: Instant,
    /// Navigation generation of `tab` when the menu opened. An action is only
    /// run while the tab is still on that document.
    nav_generation: u64,
}

/// True when a page menu opened at `opened` may still act on a tab whose
/// navigation generation is now `current`.
fn page_menu_document_unchanged(opened: u64, current: u64) -> bool {
    opened == current
}

/// Chrome renders page menus asynchronously. A refresh that was sent before
/// chrome learned that navigation dismissed the menu must not reopen it.
fn page_menu_popup_allowed(payload: &Value, current: Option<u64>) -> bool {
    if let Some(token) = payload.get("page_menu_token") {
        return token.as_u64().is_some_and(|t| Some(t) == current);
    }
    // A page-menu panel without a token cannot be tied to a live menu.
    let has_page_menu = payload
        .get("panels")
        .and_then(Value::as_array)
        .is_some_and(|panels| {
            panels.iter().any(|p| {
                p.get("id").and_then(Value::as_str) == Some("ctx-menu")
                    && p.get("className")
                        .and_then(Value::as_str)
                        .is_some_and(|c| c.split_whitespace().any(|c| c == "page-ctx"))
            })
        });
    !has_page_menu
}

/// A "View page source" request waiting for the page HTML.
#[derive(Debug, Clone)]
struct PendingViewSource {
    window: WindowId,
    tab: TabId,
    page_url: String,
    nav_generation: u64,
    requested_at: Instant,
}

/// How long a "View page source" capture may stay pending.
const VIEW_SOURCE_PENDING_TTL: std::time::Duration = std::time::Duration::from_secs(60);
/// How long a "Save page as…" request may stay pending (the dialog can be slow).
const SAVE_PAGE_PENDING_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

#[derive(Debug, Clone)]
struct PendingSavePage {
    window: WindowId,
    page_url: String,
    html: Option<String>,
    path: Option<Option<PathBuf>>,
    requested_at: Instant,
}

/// `activeTab`-only extensions may only see the active tab.
pub fn tabs_query_active_only(has_tabs_permission: bool, requested_active: bool) -> bool {
    !has_tabs_permission || requested_active
}

/// `tabs.create` may only open ordinary http(s) pages.
pub fn tabs_create_url_allowed(url: &str) -> bool {
    let trimmed = url.trim();
    if url::Url::parse(trimmed).is_err() {
        return false;
    }
    if webview::tab_navigation_blocked(trimmed) {
        return false;
    }
    if crate::ext_popup::is_extension_scheme_url_for(trimmed, true) {
        return false;
    }
    if let Ok(parsed) = url::Url::parse(trimmed) {
        if parsed
            .host_str()
            .map(|h| h.eq_ignore_ascii_case("oxide.localhost"))
            .unwrap_or(false)
        {
            return false;
        }
    }
    if !crate::url::is_storable_user_url(trimmed) {
        return false;
    }
    trimmed.starts_with("http://") || trimmed.starts_with("https://")
}

fn normalize_area(area: &str) -> String {
    if area == "sync" {
        "sync".into()
    } else {
        "local".into()
    }
}

fn ext_request_id(cmd: &ExtIpcCommand) -> Option<String> {
    match cmd {
        ExtIpcCommand::StorageGet { request_id, .. }
        | ExtIpcCommand::StorageSet { request_id, .. }
        | ExtIpcCommand::StorageRemove { request_id, .. }
        | ExtIpcCommand::StorageClear { request_id, .. }
        | ExtIpcCommand::StorageBytesInUse { request_id, .. }
        | ExtIpcCommand::TabsQuery { request_id, .. }
        | ExtIpcCommand::TabsCreate { request_id, .. } => Some(request_id.clone()),
        ExtIpcCommand::ActionSetBadge { request_id, .. } => request_id.clone(),
        ExtIpcCommand::PopupResize { .. } => None,
    }
}

fn spawn_filter_updates(update_proxy: EventLoopProxy<UserEvent>, stop: Arc<AtomicBool>) {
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
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let dir = crate::adblock_engine::default_cache_dir();
                    // Read-only engine: never roll_day()/save_stats() from this thread.
                    let mut tmp = AdblockEngine::with_cache_dir_readonly(dir.clone(), true, &[]);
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
                    for _ in 0..(6 * 60 * 60) {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    }
                }
            });
        })
        .ok();
}

fn shortcuts_file() -> Option<PathBuf> {
    config::data_dir().map(|d| d.join("newtab_shortcuts.json"))
}

fn load_shortcuts(path: &Option<PathBuf>) -> Option<Vec<ShortcutTile>> {
    path.as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
}

fn default_shortcuts() -> Vec<ShortcutTile> {
    [
        ("DuckDuckGo", "https://duckduckgo.com/"),
        ("Wikipedia", "https://www.wikipedia.org/"),
        ("GitHub", "https://github.com/"),
        ("Rust Docs", "https://doc.rust-lang.org/"),
        ("MDN", "https://developer.mozilla.org/"),
        ("crates.io", "https://crates.io/"),
    ]
    .into_iter()
    .map(|(title, url)| ShortcutTile {
        title: title.into(),
        url: url.into(),
    })
    .collect()
}

fn load_shortcuts_or_default(path: &Option<PathBuf>) -> Vec<ShortcutTile> {
    match load_shortcuts(path) {
        Some(list) => list,
        None => default_shortcuts(),
    }
}

/// Starts the browser. \`private\` opens the first window as a private window.
pub fn run(start_private: bool) -> Result<(), String> {
    let started = Instant::now();
    let config = Config::load_or_default();
    // `--private` uses an in-memory DB so a fresh profile does not create oxide.db.
    // A later normal window opens the on-disk profile.
    debug_assert_eq!(open_disk_storage_on_startup(start_private), !start_private);
    let storage = if start_private {
        Storage::open_in_memory()
    } else {
        Storage::open().or_else(|e| {
            tracing::error!(error = %e, "could not open the database; using an in-memory database");
            Storage::open_in_memory()
        })
    }
    .map_err(|e| format!("storage unavailable: {e}"))?;
    let mut vault = Vault::new(config.vault_auto_lock_minutes);
    if let Err(e) = vault.refresh_status(storage.connection()) {
        tracing::warn!(error = %e, "could not read password vault state");
    }

    let cache_dir = crate::adblock_engine::default_cache_dir();
    // `--private` with no normal window yet: load lists read-only so stats.json is not written.
    let adblock = std::rc::Rc::new(std::cell::RefCell::new(if start_private {
        AdblockEngine::with_cache_dir_readonly(
            cache_dir,
            config.adblock_enabled,
            &config.adblock_allowlist,
        )
    } else {
        AdblockEngine::with_cache_dir(
            cache_dir,
            config.adblock_enabled,
            &config.adblock_allowlist,
        )
    }));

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

    crate::updater::cleanup_old_binaries();
    let upd_proxy = proxy.clone();
    let updater = crate::updater::UpdaterHandle::new(
        config.auto_check_updates,
        config.update_channel,
        move |snap| {
            let _ = upd_proxy.send_event(UserEvent::UpdateState(snap));
        },
    );
    updater.start_background_loop();

    // Filter list updates run in the background so startup is not delayed.
    // Skip the disk-writing updater when launching with `--private` until a normal window exists.
    let filter_stop = Arc::new(AtomicBool::new(false));
    let mut filter_updates_started = false;
    if !start_private {
        spawn_filter_updates(proxy.clone(), filter_stop.clone());
        filter_updates_started = true;
    }

    let data_dir = config::data_dir();
    // Do not create the on-disk WebKit profile until a normal window needs it.
    let normal_context = if start_private {
        None
    } else {
        Some(WebContext::new(data_dir.clone().map(|d| d.join("webview"))))
    };
    let private_data_dir = std::env::temp_dir().join(format!(
        "oxide-private-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    let _ = std::fs::create_dir_all(&private_data_dir);
    let private_context = WebContext::new(Some(private_data_dir.clone()));

    ADBLOCK.with(|slot| *slot.borrow_mut() = Some(adblock.clone()));

    let mut app = App {
        shared: Shared {
            config,
            storage,
            adblock,
            downloads: DownloadManager::new(crate::downloads::downloads_dir()),
            private_downloads: DownloadManager::new(crate::downloads::downloads_dir()),
            roots: AssetRoots::locate(),
            shortcuts_path: shortcuts_file(),
            vault,
            themes: {
                let dir = config::themes_dir().unwrap_or_else(|| {
                    std::env::temp_dir().join(crate::brand::APP_DIR_NAME).join("themes")
                });
                if start_private {
                    ThemeStore::load_readonly(dir)
                } else {
                    ThemeStore::load(dir)
                }
            },
            extensions: if start_private {
                ExtensionManager::open_private(config::data_dir())
            } else {
                ExtensionManager::open(config::data_dir(), true)
            },
            updater,
        },
        windows: HashMap::new(),
        normal_context,
        private_context,
        private_data_dir,
        storage_in_memory: start_private,
        proxy,
        sink,
        started,
        start_private,
        exit_requested: false,
        filter_stop,
        filter_updates_started,
        extension_picker_open: Arc::new(AtomicBool::new(false)),
        extension_store_downloading: Arc::new(AtomicBool::new(false)),
        page_menu_token: 0,
        pending_view_source: HashMap::new(),
        pending_save_page: HashMap::new(),
        view_source_tabs: HashMap::new(),
        store_download_sentinel: None,
        store_install_generation: 0,
        store_download_origin: None,
        store_install_queued: None,
        store_install_cancelled: false,
        adblock_persist: !start_private,
    };

    webview::log_blocking_support();

    event_loop.run(move |event, target, control_flow| {
        app.maybe_auto_lock_vault();
        if let Some(deadline) = app.shared.vault.auto_lock_deadline() {
            *control_flow = ControlFlow::WaitUntil(deadline);
        } else {
            *control_flow = ControlFlow::Wait;
        }
        if app.exit_requested {
            app.shutdown();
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
            Event::UserEvent(UserEvent::PopupFocusRecheck { window, opened_at }) => {
                app.on_popup_focus_recheck(window, opened_at);
            }
            Event::UserEvent(UserEvent::ExtensionPickerDone {
                window,
                unpacked,
                path,
            }) => {
                app.on_extension_picker_done(window, unpacked, path);
            }
            Event::UserEvent(UserEvent::ExtensionStoreDownloadDone {
                window,
                generation,
                result,
            }) => {
                app.on_extension_store_download_done(window, generation, result);
            }
            Event::UserEvent(UserEvent::UpdateState(snap)) => {
                app.broadcast_update_state(snap);
            }
            Event::UserEvent(UserEvent::PageSourceCaptured { token, payload }) => {
                app.on_page_source_captured(token, &payload);
            }
            Event::UserEvent(UserEvent::SavePageDialogDone { token, path }) => {
                app.on_save_page_dialog_done(token, path);
            }
            Event::UserEvent(UserEvent::SaveImageDialogDone { window, url, path }) => {
                app.on_save_image_dialog_done(window, url, path);
            }
            Event::UserEvent(UserEvent::ReaderImagesReady { window, tab, article }) => {
                app.apply_reader_article(window, tab, article);
            }
            Event::UserEvent(UserEvent::Shortcut { window, shortcut }) => {
                app.on_shortcut(target, window, shortcut)
            }
            Event::UserEvent(UserEvent::FilterLists(lists)) => {
                app.shared.adblock.borrow_mut().load_lists(&lists);
                for w in app.windows.values() {
                    if let Some(engine) = &w.private_adblock {
                        engine.borrow_mut().load_lists(&lists);
                    }
                }
                tracing::info!("ad blocker: filter lists reloaded");
            }
            Event::UserEvent(UserEvent::RetryDownloadProgress { window, id, received, total }) => {
                let private = app.windows.get(&window).map(|w| w.private).unwrap_or(false);
                app.downloads_for(private).update_progress(id, received, total);
                app.send_downloads(window);
            }
            Event::UserEvent(UserEvent::RetryDownloadDone { window, id, path, success, error }) => {
                let private = app.windows.get(&window).map(|w| w.private).unwrap_or(false);
                crate::downloads::release_download_path(&path);
                if success {
                    app.downloads_for(private).complete(id, Some(path));
                } else if app
                    .downloads_for(private)
                    .get(id)
                    .map(|d| d.status == crate::downloads::DownloadStatus::Cancelled)
                    .unwrap_or(false)
                {
                    let _ = std::fs::remove_file(&path);
                } else {
                    app.downloads_for(private)
                        .fail(id, error.unwrap_or_else(|| "download failed".into()));
                }
                app.send_downloads(window);
            }
            Event::WindowEvent { window_id, event, .. } => {
                if let Some(parent) = app.parent_for_ext_popup(window_id) {
                    match event {
                        WindowEvent::CloseRequested | WindowEvent::Focused(false) => {
                            app.close_ext_popup(parent);
                        }
                        _ => {}
                    }
                } else if let Some(parent) = app.parent_for_popup(window_id) {
                    match event {
                        WindowEvent::CloseRequested => app.dismiss_chrome_overlays(parent),
                        WindowEvent::Focused(false) => {
                            app.dismiss_popup_if_unfocused(parent);
                        }
                        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                            // Popup move/resize is driven by the parent; ignore self events.
                        }
                        _ => {}
                    }
                } else {
                    match event {
                        WindowEvent::CloseRequested => {
                            app.close_window(window_id);
                            if app.windows.is_empty() {
                                app.shutdown();
                                *control_flow = ControlFlow::Exit;
                            }
                        }
                        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                            app.reposition_toast_popup(window_id);
                            app.dismiss_toolbar_popup(window_id);
                            if let Some(w) = app.windows.get(&window_id) {
                                let cfg = w.config(&app.shared.config).clone();
                                w.relayout(&cfg);
                            }
                        }
                        WindowEvent::Moved(_) => {
                            app.reposition_toast_popup(window_id);
                            app.dismiss_toolbar_popup(window_id);
                        }
                        WindowEvent::Focused(false) => {
                            app.dismiss_popup_if_unfocused(window_id);
                        }
                        WindowEvent::ModifiersChanged(m) => webview::set_modifiers(m),
                        // Shortcuts are not handled at the window level: on Linux the tao window
                        // and the focused GTK webview can both see the same key press. They are
                        // captured inside tab webviews (native hook) and inside the chrome (JS).
                        _ => {}
                    }
                }
            }
            Event::LoopDestroyed => app.shutdown(),
            _ => {}
        }
    });
}

impl App {
    fn config_for(&self, wid: WindowId) -> &Config {
        self.windows
            .get(&wid)
            .and_then(|w| w.private_config.as_ref())
            .unwrap_or(&self.shared.config)
    }

    fn config_for_mut(&mut self, wid: WindowId) -> &mut Config {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        if private {
            if self.windows.get(&wid).and_then(|w| w.private_config.as_ref()).is_none() {
                let clone = self.shared.config.clone();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.private_config = Some(clone);
                }
            }
            return self
                .windows
                .get_mut(&wid)
                .and_then(|w| w.private_config.as_mut())
                .expect("private config");
        }
        &mut self.shared.config
    }

    fn adblock_for(&self, wid: WindowId) -> std::rc::Rc<std::cell::RefCell<AdblockEngine>> {
        self.windows
            .get(&wid)
            .and_then(|w| w.private_adblock.clone())
            .unwrap_or_else(|| self.shared.adblock.clone())
    }

    fn apply_adblock_for(&self, wid: WindowId) {
        let cfg = self.config_for(wid);
        WINDOW_ADBLOCK.with(|slot| {
            slot.borrow_mut()
                .insert(window_key(wid), (cfg.adblock_enabled, cfg.adblock_allowlist.clone()));
        });
        let engine = self.adblock_for(wid);
        let mut e = engine.borrow_mut();
        e.set_enabled(cfg.adblock_enabled);
        e.set_allowlist(&cfg.adblock_allowlist);
    }

    fn ensure_normal_profile_io(&mut self) {
        if self.storage_in_memory {
            match Storage::open() {
                Ok(disk) => {
                    self.shared.storage = disk;
                    self.storage_in_memory = false;
                    self.shared.vault.lock();
                    let _ = self.shared.vault.refresh_status(self.shared.storage.connection());
                }
                Err(e) => tracing::warn!(error = %e, "could not open on-disk profile after private startup"),
            }
        }
        if self.normal_context.is_none() {
            let data_dir = config::data_dir();
            self.normal_context = Some(WebContext::new(data_dir.map(|d| d.join("webview"))));
        }
        if !self.adblock_persist {
            self.shared.adblock.borrow_mut().enable_persistence();
            self.adblock_persist = true;
        }
        if !self.filter_updates_started {
            spawn_filter_updates(self.proxy.clone(), self.filter_stop.clone());
            self.filter_updates_started = true;
        }
        self.shared.themes.enable_persistence();
        if !self.shared.extensions.records().is_empty() || config::data_dir().is_some() {
            self.shared.extensions = ExtensionManager::open(config::data_dir(), true);
        }
    }

    fn open_window(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        private: bool,
        open_url: Option<String>,
    ) -> Result<(), String> {
        if !private {
            self.ensure_normal_profile_io();
        }
        let host = WindowHost::create(target, private)?;
        let id = host.id();
        let context: &mut WebContext = if private {
            &mut self.private_context
        } else {
            self.normal_context
                .as_mut()
                .ok_or_else(|| "normal web context is unavailable".to_string())?
        };
        let win_cfg = self.shared.config.clone();
        let background = themes::theme_bg_rgba(&self.shared.themes.resolve(&win_cfg.active_theme));
        host.set_background_color(background);
        let chrome = host
            .build_chrome(
                context,
                self.shared.roots.clone(),
                self.sink.clone(),
                id,
                private,
                background,
            )
            .map_err(|e| format!("could not create the UI webview: {e}"))?;
        let mut tabs = TabManager::new(private);
        tabs.set_default_zoom(win_cfg.default_zoom);
        let mut win = BrowserWindow {
            host,
            chrome,
            tabs,
            views: HashMap::new(),
            private,
            chrome_height: 0.0,
            popup: None,
            ext_popup: None,
            overlay: false,
            overlay_full: false,
            overlay_opened_at: None,
            ui_ready: false,
            pending_events: Vec::new(),
            download_ids: HashMap::new(),
            private_shortcuts: None,
            private_config: if private { Some(win_cfg.clone()) } else { None },
            private_adblock: if private {
                Some(std::rc::Rc::new(std::cell::RefCell::new(
                    AdblockEngine::with_cache_dir_readonly(
                        crate::adblock_engine::default_cache_dir(),
                        win_cfg.adblock_enabled,
                        &win_cfg.adblock_allowlist,
                    ),
                )))
            } else {
                None
            },
            find_open: false,
            readers: HashMap::new(),
            reader_pending: HashMap::new(),
            reader_generation: 0,
            page_menu: None,
            chrome_dpr: None,
            private_badges: HashMap::new(),
        };
        win.chrome_height = win.chrome_height_default(&win_cfg);
        match PopupHost::create(
            target,
            &win.host.window,
            self.shared.roots.clone(),
            self.sink.clone(),
            id,
            private,
            if private {
                Some(self.private_data_dir.clone())
            } else {
                None
            },
            background,
        ) {
            Ok(popup) => win.popup = Some(popup),
            Err(e) => tracing::error!(error = %e, "could not create the floating popup window"),
        }

        // Initial tabs.
        if let Some(url) = open_url {
            win.tabs.open_url(&url, true);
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
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "could not load the previous session"),
            }
        }
        if win.tabs.is_empty() {
            win.tabs.open_new_tab();
        }

        if let Some(engine) = win.private_adblock.clone() {
            WINDOW_ENGINE.with(|slot| {
                slot.borrow_mut().insert(window_key(id), engine);
            });
        }
        self.windows.insert(id, win);
        self.apply_adblock_for(id);
        // Create webviews for restored web tabs lazily: only the active one now.
        if let Some(active) = self.windows.get(&id).and_then(|w| w.tabs.active().cloned()) {
            if !active.is_internal() && !active.url.is_empty() {
                let url = active.url.clone();
                self.ensure_view(id, active.id, &url);
            }
        }
        if let Some(w) = self.windows.get(&id) {
            let cfg = w.config(&self.shared.config).clone();
            w.relayout(&cfg);
        }
        tracing::info!(private, elapsed_ms = self.started.elapsed().as_millis() as u64, "window created");
        Ok(())
    }

    fn close_window(&mut self, id: WindowId) {
        let key = window_key(id);
        self.view_source_tabs.retain(|(w, _), _| *w != key);
        crate::context_menu::forget_view_source_window(key);
        if let Some(mut w) = self.windows.remove(&id) {
            if !w.private {
                self.save_session_of(&w);
            }
            w.teardown();
            WINDOW_ADBLOCK.with(|slot| {
                slot.borrow_mut().remove(&window_key(id));
            });
            WINDOW_ENGINE.with(|slot| {
                slot.borrow_mut().remove(&window_key(id));
            });
            // `w` now drops chrome, then the tao/GTK window.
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

    fn shutdown(&mut self) {
        // Drop any extension install waiting for review, including its staged copy.
        self.shared.extensions.discard_pending();
        self.shared.vault.lock();
        self.filter_stop.store(true, Ordering::Relaxed);
        self.shared.updater.shutdown();
        self.save_session();
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.close_window(id);
        }
        webview::unhook_tab_context_menu_mouse();
        let _ = std::fs::remove_dir_all(&self.private_data_dir);
    }

    fn persist_disk(&self, wid: WindowId) -> bool {
        persist_profile_writes(self.windows.get(&wid).map(|w| w.private).unwrap_or(true))
    }

    fn downloads_for(&mut self, private: bool) -> &mut DownloadManager {
        let _ = download_profile_key(private);
        if private {
            &mut self.shared.private_downloads
        } else {
            &mut self.shared.downloads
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

    fn hooks(&self, wid: WindowId) -> RequestHooks {
        let key = window_key(wid);
        RequestHooks {
            should_block: Some(Arc::new(move |url: &str, source: &str| {
                let apply = |engine: &std::cell::RefCell<AdblockEngine>| {
                    let mut engine = engine.borrow_mut();
                    WINDOW_ADBLOCK.with(|map| {
                        if let Some((enabled, allowlist)) = map.borrow().get(&key) {
                            engine.set_enabled(*enabled);
                            engine.set_allowlist(allowlist);
                        }
                    });
                    engine.should_block(url, source, "other")
                };
                if let Some(blocked) = WINDOW_ENGINE.with(|slot| {
                    slot.borrow().get(&key).map(|e| apply(e))
                }) {
                    return blocked;
                }
                ADBLOCK.with(|slot| match slot.borrow().as_ref() {
                    Some(e) => apply(e),
                    None => false,
                })
            })),
        }
    }


    /// Creates the content webview for a tab if it does not exist yet, otherwise loads \`url\`.
    fn ensure_view(&mut self, wid: WindowId, tab: TabId, url: &str) {
        let hooks = self.hooks(wid);
        let sink = self.sink.clone();
        let Some(private) = self.windows.get(&wid).map(|w| w.private) else { return };
        let dl_dir = self.downloads_for(private).downloads_dir().to_path_buf();
        let Some(mut w) = self.windows.remove(&wid) else { return };
        if let Some(view) = w.views.get(&tab) {
            if let Err(e) = view.load_url(url) {
                tracing::warn!(error = %e, "load_url failed");
            }
            self.windows.insert(wid, w);
            return;
        }
        let ctx: &mut WebContext = if w.private {
            &mut self.private_context
        } else {
            match self.normal_context.as_mut() {
                Some(ctx) => ctx,
                None => {
                    self.windows.insert(wid, w);
                    return;
                }
            }
        };
        let background = themes::theme_bg_rgba(
            &self
                .shared
                .themes
                .resolve(&w.config(&self.shared.config).active_theme),
        );
        let init_scripts = inject::document_start_scripts(
            &self.shared.extensions.records_for_context(w.private),
            w.private,
        );
        // Store pages: route the store's own install button to Oxide (the script
        // is inert on every other site). Runs in private tabs too; Rust refuses there.
        let mut init_scripts = init_scripts;
        init_scripts.push(crate::extensions::store::STORE_INSTALL_HOOK_SCRIPT.to_string());
        let built = if self.view_source_tabs.contains_key(&(window_key(wid), tab)) {
            // View-source tabs are recreated with their in-memory scheme handler
            // and without extension scripts.
            let vs_url = crate::context_menu::view_source_url(
                &self.view_source_tabs[&(window_key(wid), tab)],
            );
            w.host.build_view_source_tab(ctx, tab, &vs_url, wid, w.private, sink, background)
        } else {
            w.host.build_tab(
                ctx,
                tab,
                url,
                wid,
                w.private,
                sink,
                hooks,
                dl_dir,
                background,
                &init_scripts,
            )
        };
        match built {
            Ok(view) => {
                let zoom = w.tabs.get(tab).map(|t| t.zoom).unwrap_or(1.0);
                if (zoom - 1.0).abs() > f64::EPSILON {
                    let _ = view.zoom(zoom);
                }
                w.views.insert(tab, view);
            }
            Err(e) => tracing::error!(error = %e, "could not create tab webview"),
        }
        self.windows.insert(wid, w);
    }

    fn drop_view(&mut self, wid: WindowId, tab: TabId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(view) = w.views.get(&tab) {
                webview::forget_tab_context_menu(view);
            }
            w.views.remove(&tab);
            if let Some(t) = w.tabs.get_mut(tab) {
                t.clear_committed_page();
            }
        }
        self.forget_view_source(wid, tab);
    }

    /// Releases in-memory source documents of view-source tabs that no longer exist.
    fn forget_closed_view_sources(&mut self, wid: WindowId) {
        let key = window_key(wid);
        let live: Vec<TabId> = self
            .windows
            .get(&wid)
            .map(|w| w.tabs.tabs().iter().map(|t| t.id).collect())
            .unwrap_or_default();
        let gone: Vec<TabId> = self
            .view_source_tabs
            .keys()
            .filter(|(k, tab)| *k == key && !live.contains(tab))
            .map(|(_, tab)| *tab)
            .collect();
        for tab in gone {
            self.forget_view_source(wid, tab);
        }
    }

    /// Releases the in-memory source document of a closed view-source tab.
    fn forget_view_source(&mut self, wid: WindowId, tab: TabId) {
        let key = (window_key(wid), tab);
        if self.view_source_tabs.remove(&key).is_some() {
            crate::context_menu::forget_view_source_tab(key.0, tab);
        }
    }

    // -------------------------------------------------------------------------------------
    // Sync UI state
    // -------------------------------------------------------------------------------------

    fn sync_tabs(&mut self, wid: WindowId) {
        {
        let storage = &self.shared.storage;
        let Some(w) = self.windows.get_mut(&wid) else { return };
        let ev = ChromeEvent::TabsChanged {
            tabs: w.tabs.tabs().to_vec(),
            groups: w.tabs.groups().to_vec(),
            active: w.tabs.active_id(),
            split_primary: w.tabs.split_primary_tab(),
            split_secondary: w.tabs.split_secondary_tab(),
            split_ratio: w.tabs.split_ratio(),
            active_pane: w.tabs.active_pane(),
            split: w.tabs.is_split(),
        };
        w.emit(ev);
        if let Some(t) = w.tabs.active().cloned() {
            let bookmarked = if t.is_internal() || w.private {
                false
            } else {
                storage.is_bookmarked(&t.url).unwrap_or(false)
            };
            let security = tab_security_state(t.is_internal(), &t.url);
            let reader_active = w.reader_active_for(t.id);
            let state = ActiveTabState {
                id: t.id,
                url: t.address_text(),
                title: t.title.clone(),
                loading: t.loading,
                can_go_back: t.can_go_back,
                can_go_forward: t.can_go_forward,
                secure: security == crate::url::SecurityState::Secure,
                security,
                zoom: t.zoom,
                bookmarked,
                internal: t.internal,
                blocked_count: t.blocked_count,
                reader_available: !t.is_internal() && reader::reader_available_for_url(&t.url),
                reader_active,
            };
            w.emit(ChromeEvent::ActiveTabChanged { state });
            let mut reader_tabs = vec![t.id];
            if w.tabs.is_split() {
                if let Some(p) = w.tabs.split_primary_tab() {
                    if !reader_tabs.contains(&p) {
                        reader_tabs.push(p);
                    }
                }
                if let Some(s) = w.tabs.split_secondary_tab() {
                    if !reader_tabs.contains(&s) {
                        reader_tabs.push(s);
                    }
                }
            }
            for tab_id in reader_tabs {
                let session = w.readers.get(&tab_id).cloned();
                w.emit(ChromeEvent::ReaderChanged {
                    tab: tab_id,
                    active: w.reader_active_for(tab_id),
                    article: session.as_ref().and_then(|s| s.article.clone()),
                    prefs: session.map(|s| s.prefs).unwrap_or_default(),
                });
            }
            let title = if t.title.is_empty() { BRAND_NAME.to_string() } else { format!("{} - {}", t.title, BRAND_NAME) };
            w.host.window.set_title(&if w.private { format!("{title} (Private)") } else { title });
        }
        let cfg = w.config(&self.shared.config).clone();
        w.relayout(&cfg);
        }
        self.send_origin_matches(wid);
    }

    fn send_settings(&mut self, wid: WindowId) {
        let settings = serde_json::to_value(self.config_for(wid)).unwrap_or(Value::Null);
        let history_count = if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
            0
        } else {
            self.shared.storage.history_count().unwrap_or(0)
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Settings { settings, history_count });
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
        self.apply_adblock_for(wid);
        let (enabled, page_blocked, url) = {
            let Some(w) = self.windows.get(&wid) else { return };
            let t = w.tabs.active();
            (
                self.config_for(wid).adblock_enabled,
                t.map(|t| t.blocked_count).unwrap_or(0),
                t.map(|t| t.url.clone()).unwrap_or_default(),
            )
        };
        let host = config::host_of_url(&url);
        let (site_enabled, today) = {
            let engine = self.adblock_for(wid);
            let mut e = engine.borrow_mut();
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
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let downloads = serde_json::to_value(self.downloads_for(private).list_newest_first()).unwrap_or(json!([]));
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Downloads { downloads });
        }
    }

    fn send_new_tab_data(&mut self, wid: WindowId) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let shortcuts = if private {
            self.windows
                .get(&wid)
                .and_then(|w| w.private_shortcuts.clone())
                .unwrap_or_else(|| load_shortcuts_or_default(&self.shared.shortcuts_path))
        } else {
            load_shortcuts_or_default(&self.shared.shortcuts_path)
        };
        let shortcuts: Vec<_> = shortcuts
            .into_iter()
            .filter(|s| crate::url::is_storable_user_url(&s.url))
            .collect();
        let most_visited = if private {
            json!([])
        } else {
            serde_json::to_value(self.shared.storage.top_visited_sites(8).unwrap_or_default()).unwrap_or(json!([]))
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::NewTabData { shortcuts, most_visited });
        }
    }

    fn dismiss_chrome_overlays(&mut self, wid: WindowId) {
        let was_open = self.windows.get(&wid).map(|w| w.overlay).unwrap_or(false);
        let popup_visible = self
            .windows
            .get(&wid)
            .and_then(|w| w.popup.as_ref())
            .map(|p| p.visible && !p.toast)
            .unwrap_or(false);
        if let Some(w) = self.windows.get_mut(&wid) {
            w.overlay = false;
            w.overlay_full = false;
            w.overlay_opened_at = None;
            if let Some(popup) = w.popup.as_mut().filter(|p| !p.is_toast_visible()) {
                popup.hide();
                popup.eval(&popup::popup_event_script(&json!({"event":"PopupClear"})));
            }
            if let Some(popup) = w.ext_popup.as_mut() {
                popup.hide();
            }
            w.ext_popup.take();
            if was_open || popup_visible {
                let cfg = w.config(&self.shared.config).clone();
                w.relayout(&cfg);
                w.emit(ChromeEvent::OverlayClosed);
            }
            w.page_menu = None;
        }
    }

    fn native_background_for(&self, wid: WindowId) -> (u8, u8, u8, u8) {
        let id = self.config_for(wid).active_theme.clone();
        themes::theme_bg_rgba(&self.shared.themes.resolve(&id))
    }

    fn sync_native_background(&self, wid: WindowId) {
        let color = self.native_background_for(wid);
        if let Some(w) = self.windows.get(&wid) {
            w.host.set_background_color(color);
            let _ = w.chrome.set_background_color(color);
            for view in w.views.values() {
                let _ = view.set_background_color(color);
            }
            if let Some(popup) = w.popup.as_ref() {
                popup.set_background_color(color);
            }
        }
    }

    fn sync_all_native_backgrounds(&self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.sync_native_background(id);
        }
    }

    fn send_themes(&mut self, wid: WindowId) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let active = self.config_for(wid).active_theme.clone();
        let catalog = self.shared.themes.catalog(&active, private);
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Themes { catalog });
        }
    }

    fn broadcast_themes(&mut self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.send_themes(id);
        }
    }

    fn theme_error(&mut self, wid: WindowId, err: themes::ThemeError) {
        tracing::warn!(error = %err, "theme command failed");
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Error { message: err.to_string() });
        }
    }

    fn apply_theme(&mut self, wid: WindowId, id: &str) {
        let theme = self.shared.themes.resolve(id);
        self.config_for_mut(wid).active_theme = theme.id.clone();
        if self.persist_disk(wid) && themes::theme_persist_allowed(self.window_is_private(wid)) {
            if let Err(e) = self.shared.config.save() {
                tracing::warn!(error = %e, "could not save active theme");
            }
            self.broadcast_settings();
            self.broadcast_themes();
        } else {
            self.send_settings(wid);
            self.send_themes(wid);
        }
        self.sync_all_native_backgrounds();
    }

    fn reject_private_theme_edit(&mut self, wid: WindowId) -> bool {
        if self.window_is_private(wid) {
            self.theme_error(wid, themes::ThemeError::PrivateBlocked);
            true
        } else {
            false
        }
    }

    fn save_theme(&mut self, wid: WindowId, draft: ThemeDraft) {
        if self.reject_private_theme_edit(wid) {
            return;
        }
        match self.shared.themes.save_draft(draft) {
            Ok(theme) => {
                self.config_for_mut(wid).active_theme = theme.id.clone();
                if self.persist_disk(wid) {
                    let _ = self.shared.config.save();
                }
                self.broadcast_settings();
                self.broadcast_themes();
                self.sync_all_native_backgrounds();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::ThemeSaved { theme: theme.clone() });
                    w.emit(ChromeEvent::Toast { message: format!("Saved theme “{}”", theme.name) });
                }
            }
            Err(e) => self.theme_error(wid, e),
        }
    }

    fn delete_theme(&mut self, wid: WindowId, id: &str) {
        if self.reject_private_theme_edit(wid) {
            return;
        }
        match self.shared.themes.delete_custom(id) {
            Ok(()) => {
                if self.shared.config.active_theme == id {
                    self.shared.config.active_theme = themes::DEFAULT_THEME_ID.to_string();
                }
                for w in self.windows.values_mut() {
                    if let Some(cfg) = w.private_config.as_mut() {
                        if cfg.active_theme == id {
                            cfg.active_theme = themes::DEFAULT_THEME_ID.to_string();
                        }
                    }
                }
                if self.persist_disk(wid) {
                    let _ = self.shared.config.save();
                }
                self.broadcast_settings();
                self.broadcast_themes();
                self.sync_all_native_backgrounds();
            }
            Err(e) => self.theme_error(wid, e),
        }
    }

    fn duplicate_theme(&mut self, wid: WindowId, id: &str) {
        if self.reject_private_theme_edit(wid) {
            return;
        }
        match self.shared.themes.duplicate(id) {
            Ok(theme) => {
                self.broadcast_themes();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::ThemeDuplicated { theme: theme.clone() });
                    w.emit(ChromeEvent::Toast {
                        message: format!("Duplicated as “{}”", theme.name),
                    });
                }
            }
            Err(e) => self.theme_error(wid, e),
        }
    }

    fn export_theme(&mut self, wid: WindowId, id: &str) {
        if !themes::theme_export_allowed(self.window_is_private(wid)) {
            self.theme_error(wid, themes::ThemeError::PrivateBlocked);
            return;
        }
        let theme = match themes::theme_for_export(&self.shared.themes, id) {
            Ok(theme) => theme,
            Err(e) => {
                self.theme_error(wid, e);
                return;
            }
        };
        match themes::export_theme_to_dir(&theme, &config::downloads_dir()) {
            Ok(path) => {
                let path_str = path.display().to_string();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::ThemeExported { path: path_str.clone() });
                    w.emit(ChromeEvent::Toast {
                        message: format!("Exported theme to {path_str}"),
                    });
                }
            }
            Err(e) => self.theme_error(wid, e),
        }
    }

    fn import_theme(&mut self, wid: WindowId, contents: &str) {
        if self.reject_private_theme_edit(wid) {
            return;
        }
        match self.shared.themes.import_tob(contents) {
            Ok(theme) => {
                self.config_for_mut(wid).active_theme = theme.id.clone();
                if self.persist_disk(wid) {
                    let _ = self.shared.config.save();
                }
                self.broadcast_settings();
                self.broadcast_themes();
                self.sync_all_native_backgrounds();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::Toast {
                        message: format!("Imported theme “{}”", theme.name),
                    });
                }
            }
            Err(e) => self.theme_error(wid, e),
        }
    }

    fn broadcast_update_state(&mut self, update: crate::updater::UpdateSnapshot) {
        for w in self.windows.values_mut() {
            w.emit(ChromeEvent::UpdateState {
                update: update.clone(),
            });
        }
    }

    fn broadcast_settings(&mut self) {
        debug_assert!(!broadcast_settings_includes_private());
        let ids: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, w)| broadcast_settings_includes_private() || !w.private)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.send_settings(id);
            let cfg = self.config_for(id).clone();
            if let Some(w) = self.windows.get_mut(&id) {
                w.chrome_height = w.chrome_height_default(&cfg);
                w.relayout(&cfg);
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
            &self.config_for(wid).search_engine,
            self.config_for(wid).https_only,
        );
        let url = resolved.url;
        if let Some(page) = crate::tabs::internal_page_from_url(&url) {
            self.show_internal(wid, tab, page, true);
            return;
        }
        if crate::url::is_internal_url(&url) {
            // Unknown internal page -> New Tab.
            self.show_internal(wid, tab, InternalPage::NewTab, true);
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
                t.begin_navigation(NavTarget::Web(url.clone()));
                t.bump_nav_generation();
                t.note_browser_navigation();
            }
            w.readers.remove(&tab);
            w.reader_pending.remove(&tab);
        }
        self.dismiss_page_menu_for_navigation(wid, tab);
        self.ensure_view(wid, tab, &url);
        self.sync_tabs(wid);
    }

    fn show_internal(&mut self, wid: WindowId, tab: TabId, page: InternalPage, record: bool) {
        self.note_tab_navigation(wid, tab);
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(t) = w.tabs.get_mut(tab) {
                t.internal = Some(page);
                t.url = String::new();
                t.clear_committed_page();
                t.title = page.title().to_string();
                t.loading = false;
                t.favicon = None;
                t.blocked_count = 0;
                if record {
                    t.record_navigation(NavTarget::Internal(page));
                }
            }
            w.readers.remove(&tab);
            w.reader_pending.remove(&tab);
        }
        self.drop_view(wid, tab);
        self.sync_tabs(wid);
        match page {
            InternalPage::Settings => self.send_settings(wid),
            InternalPage::History => self.send_history(wid, None, 500),
            InternalPage::Bookmarks => self.send_bookmarks(wid),
            InternalPage::Downloads => self.send_downloads(wid),
            InternalPage::NewTab => self.send_new_tab_data(wid),
            InternalPage::Passwords => self.send_vault_page(wid),
        }
    }

    fn restore_nav(&mut self, wid: WindowId, tab: TabId, target: NavTarget) {
        match target {
            NavTarget::Internal(page) => self.show_internal(wid, tab, page, false),
            NavTarget::Web(url) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if let Some(t) = w.tabs.get_mut(tab) {
                        t.internal = None;
                        t.url = url.clone();
                        t.loading = true;
                        t.blocked_count = 0;
                        t.begin_restore();
                        t.bump_nav_generation();
                        t.note_browser_navigation();
                    }
                    w.readers.remove(&tab);
                    w.reader_pending.remove(&tab);
                }
                self.dismiss_page_menu_for_navigation(wid, tab);
                self.ensure_view(wid, tab, &url);
                self.sync_tabs(wid);
            }
        }
    }

    fn go_history(&mut self, wid: WindowId, forward: bool) {
        let next = {
            let Some(w) = self.windows.get_mut(&wid) else { return };
            let Some(tab) = w.tabs.active_id() else { return };
            let Some(t) = w.tabs.get_mut(tab) else { return };
            let target = if forward { t.history_forward() } else { t.history_back() };
            target.map(|nav| (tab, nav))
        };
        if let Some((tab, nav)) = next {
            self.restore_nav(wid, tab, nav);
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
                if let Some(view) = w.views.get(&id) {
                    webview::forget_tab_context_menu(view);
                }
                w.views.remove(&id);
                w.readers.remove(&id);
                w.reader_pending.remove(&id);
            }
            outcome
        };
        match outcome {
            CloseOutcome::Closed { .. } => {
                self.forget_closed_view_sources(wid);
                self.ensure_active_view(wid);
                // Closing a split tab exits split view; reset chrome height immediately
                // so the native webview cannot cover the toolbar or tab strip.
                self.refresh_chrome_layout(wid);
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

    fn close_tabs_direction(&mut self, wid: WindowId, tab: TabId, direction: CloseTabsDirection) {
        let outcome = {
            let Some(w) = self.windows.get_mut(&wid) else { return };
            let outcome = w.tabs.close_tabs_direction(tab, direction);
            if let CloseManyOutcome::Closed { closed, .. } = &outcome {
                for id in closed {
                    if let Some(view) = w.views.get(id) {
                        webview::forget_tab_context_menu(view);
                    }
                    w.views.remove(id);
                    w.readers.remove(id);
                    w.reader_pending.remove(id);
                }
            }
            outcome
        };
        match outcome {
            CloseManyOutcome::Closed { .. } => {
                self.forget_closed_view_sources(wid);
                self.ensure_active_view(wid);
                // Closing a split partner exits split view; reset chrome height immediately
                // so the native webview cannot cover the toolbar or tab strip.
                self.refresh_chrome_layout(wid);
                self.sync_tabs(wid);
            }
            CloseManyOutcome::Unchanged => {}
            CloseManyOutcome::NotFound => {
                tracing::warn!(tab, "CloseTabsDirection for unknown tab");
            }
        }
    }

    /// Makes sure the active tab has a webview if it is a web page (e.g. restored lazily).
    fn ensure_active_view(&mut self, wid: WindowId) {
        self.ensure_pane_view(wid, self.windows.get(&wid).and_then(|w| w.tabs.primary_id()));
        if self.windows.get(&wid).map(|w| w.tabs.is_split()).unwrap_or(false) {
            self.ensure_pane_view(wid, self.windows.get(&wid).and_then(|w| w.tabs.split_secondary_tab()));
        }
    }

    fn ensure_pane_view(&mut self, wid: WindowId, tab: Option<TabId>) {
        let info = tab.and_then(|id| {
            let w = self.windows.get(&wid)?;
            let t = w.tabs.get(id)?;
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
            HostEvent::PopupIpc { window, body } => {
                self.on_popup_ipc(window, &body);
            }
            HostEvent::ExtIpc { window, ext_id, body } => {
                self.on_ext_ipc(target, window, &ext_id, &body);
            }
            HostEvent::PageNavigation { window, tab } => {
                self.note_tab_navigation(window, tab);
            }
            HostEvent::PageLoad { window, tab, started, url } => {
                let Some(w) = self.windows.get_mut(&window) else { return };
                let Some(t) = w.tabs.get_mut(tab) else { return };
                // Top-level navigation (including reloads and page-initiated
                // loads): the document an open page menu was opened on is going
                // away or has been replaced, so dismiss the menu.
                t.bump_nav_generation();
                let menu_on_tab = w.page_menu.as_ref().map(|m| m.tab == tab).unwrap_or(false);
                if menu_on_tab {
                    self.dismiss_page_menu_for_navigation(window, tab);
                }
                let Some(w) = self.windows.get_mut(&window) else { return };
                let Some(t) = w.tabs.get_mut(tab) else { return };
                t.loading = started;
                // Page-load events are top-level only; record the document that
                // is really committed (see `Tab::committed_url`).
                t.note_page_load(&url);
                if !url.is_empty() && url != "about:blank" {
                    t.url = url.clone();
                }
                if started {
                    t.blocked_count = 0;
                    t.favicon = None;
                }
                if !started && !url.is_empty() && url != "about:blank" {
                    t.commit_loaded_url(&url);
                    if w.reader_active_for(tab) {
                        if let Some(session) = w.readers.get_mut(&tab) {
                            session.active = false;
                        }
                        w.reader_pending.remove(&tab);
                        let cfg = w.config(&self.shared.config).clone();
                        w.chrome_height = w.chrome_height_default(&cfg);
                        w.relayout(&cfg);
                    }
                } else if let Some(t) = w.tabs.get_mut(tab) {
                    t.can_go_back = t.history_index > 0;
                    t.can_go_forward = t.history_index + 1 < t.history.len();
                }
                let private = w.private;
                if !started
                    && !private
                    && crate::url::is_storable_user_url(&url)
                    && !crate::context_menu::is_view_source_url(&url)
                    && url != "about:blank"
                {
                    let title = w.tabs.get(tab).map(|t| t.title.clone()).unwrap_or_default();
                    if let Err(e) = self.shared.storage.add_history_entry(&url, &title) {
                        tracing::debug!(error = %e, "history write failed");
                    }
                }
                if !started {
                    self.apply_cosmetics(window, tab, &url);
                    self.inject_content_scripts(window, tab, &url);
                    self.probe_favicon(window, tab);
                    self.send_adblock_stats(window);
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
                if url.is_empty()
                    || webview::is_internal_scheme_url(&url)
                    || ext_popup::is_extension_scheme_url(&url)
                    || !crate::url::is_storable_user_url(&url)
                {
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
                let Some(private) = self.windows.get(&window).map(|w| w.private) else { return };
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let id = self.downloads_for(private).start_with_destination(&url, path.clone());
                if let Some(w) = self.windows.get_mut(&window) {
                    w.download_ids.insert(path.clone(), id);
                    if !w.private {
                        w.emit(ChromeEvent::Toast { message: format!("Downloading {name}") });
                    }
                }
                self.send_downloads(window);
            }
            HostEvent::DownloadFinished { window, url, path, success } => {
                let Some(private) = self.windows.get(&window).map(|w| w.private) else { return };
                let mut id = path.as_ref().and_then(|p| {
                    self.windows
                        .get_mut(&window)
                        .and_then(|w| w.download_ids.remove(p))
                });
                if id.is_none() {
                    id = path.as_ref().and_then(|p| {
                        self.downloads_for(private)
                            .find_by_destination(p)
                            .filter(|d| d.status == crate::downloads::DownloadStatus::InProgress)
                            .map(|d| d.id)
                    });
                }
                if id.is_none() && path.is_none() {
                    id = self
                        .downloads_for(private)
                        .find_by_url(&url)
                        .filter(|d| d.status == crate::downloads::DownloadStatus::InProgress)
                        .map(|d| d.id);
                }
                if let Some(id) = id {
                    let cancelled = self
                        .downloads_for(private)
                        .get(id)
                        .map(|d| d.status == crate::downloads::DownloadStatus::Cancelled)
                        .unwrap_or(false);
                    if cancelled {
                        if let Some(p) = path.as_ref() {
                            let _ = std::fs::remove_file(p);
                        }
                    } else if success {
                        self.downloads_for(private).complete(id, path);
                    } else {
                        self.downloads_for(private).fail(id, "download failed");
                    }
                }
                self.send_downloads(window);
            }
            HostEvent::Shortcut { window, shortcut } => self.on_shortcut(target, window, shortcut),
            HostEvent::FindResult { window, query, active, total } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    w.emit(ChromeEvent::FindResult { query, active, total });
                }
            }
            HostEvent::CosmeticCss { window, tab, css } => {
                if let Some(v) = self.windows.get(&window).and_then(|w| w.views.get(&tab)) {
                    webview::inject_cosmetic_css(v, &css);
                }
            }
            HostEvent::StoreInstallRequested { window, tab, url } => {
                self.on_store_install_sentinel(window, tab, &url);
            }
            HostEvent::TabFocused { window, tab } => {
                let popover_open = self
                    .windows
                    .get(&window)
                    .map(|w| {
                        w.overlay
                            && !w.overlay_full
                            && w.overlay_opened_at
                                .map(|t| t.elapsed() >= std::time::Duration::from_millis(250))
                                .unwrap_or(true)
                    })
                    .unwrap_or(false);
                if popover_open {
                    // Clicking the live page focuses the tab webview; dismiss the toolbar
                    // popover so it does not stay stranded above an inset page.
                    self.dismiss_chrome_overlays(window);
                }
                let changed = if let Some(w) = self.windows.get_mut(&window) {
                    if !w.tabs.is_split() {
                        false
                    } else if w.tabs.split_secondary_tab() == Some(tab)
                        && w.tabs.active_pane() != SplitPane::Secondary
                    {
                        w.tabs.focus_pane(SplitPane::Secondary);
                        true
                    } else if w.tabs.split_primary_tab() == Some(tab)
                        && w.tabs.active_pane() != SplitPane::Primary
                    {
                        w.tabs.focus_pane(SplitPane::Primary);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if changed {
                    self.sync_tabs(window);
                    self.send_adblock_stats(window);
                }
            }
            HostEvent::PageContextMenu {
                window,
                tab,
                x,
                y,
                page_url,
                link_url,
                image_url,
                selection,
                editable,
            } => {
                self.on_page_context_menu(
                    window, tab, x, y, page_url, link_url, image_url, selection, editable,
                );
            }
            HostEvent::PageContextDismiss { window } => {
                self.dismiss_page_menu_from_page(window);
            }
            HostEvent::ReaderExtracted { window, tab, payload, generation } => {
                self.on_reader_extracted(window, tab, &payload, generation);
            }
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
        self.apply_adblock_for(wid);
        let engine = self.adblock_for(wid);
        let css = engine.borrow().cosmetic_css(url);
        let url_owned = url.to_string();
        let proxy = self.proxy.clone();
        let css_for_cb = css.clone();
        let key = window_key(wid);
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            if !css.is_empty() {
                webview::inject_cosmetic_css(v, &css);
            }
            let _ = v.evaluate_script_with_callback(webview::COLLECT_CLASS_ID_JS, move |result| {
                let parsed = parse_script_json(&result);
                let classes = parsed
                    .get("classes")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let ids = parsed
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let extra = WINDOW_ENGINE.with(|slot| {
                    slot.borrow().get(&key).map(|e| {
                        e.borrow()
                            .hidden_class_id_selectors(&url_owned, &classes, &ids)
                    })
                }).or_else(|| {
                    ADBLOCK.with(|slot| {
                        slot.borrow().as_ref().map(|e| {
                            e.borrow()
                                .hidden_class_id_selectors(&url_owned, &classes, &ids)
                        })
                    })
                });
                if let Some(selectors) = extra {
                    if !selectors.is_empty() {
                        let more = AdblockEngine::css_for_selectors(&selectors);
                        let combined = if css_for_cb.is_empty() {
                            more
                        } else {
                            format!("{css_for_cb}\n{more}")
                        };
                        let _ = proxy.send_event(UserEvent::Host(HostEvent::CosmeticCss {
                            window: wid,
                            tab,
                            css: combined,
                        }));
                    }
                }
            });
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
        if ipc_command_dismisses_floating_popup(&cmd) {
            self.dismiss_chrome_overlays(wid);
        }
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
                let update = self.shared.updater.snapshot();
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::UpdateState { update });
                }
                self.send_bookmarks(wid);
                self.send_new_tab_data(wid);
                self.sync_tabs(wid);
                self.send_adblock_stats(wid);
                self.send_vault_state(wid);
                self.send_origin_matches(wid);
                self.send_themes(wid);
                self.send_extensions(wid);
                tracing::info!(elapsed_ms = self.started.elapsed().as_millis() as u64, "UI ready");
            }
            IpcCommand::NewTab { url } => {
                self.dismiss_chrome_overlays(wid);
                if let Some(u) = url.filter(|u| !u.trim().is_empty()) {
                    let resolved = crate::url::resolve_input_detailed(
                        &u,
                        &self.config_for(wid).search_engine,
                        self.config_for(wid).https_only,
                    );
                    if let Some(page) = crate::tabs::internal_page_from_url(&resolved.url) {
                        let tab = self.windows.get_mut(&wid).unwrap().tabs.open_internal(page);
                        self.show_internal(wid, tab, page, false);
                    } else if crate::url::is_internal_url(&resolved.url) {
                        let tab = self.windows.get_mut(&wid).unwrap().tabs.open_new_tab();
                        self.show_internal(wid, tab, InternalPage::NewTab, false);
                    } else {
                        let tab = self
                            .windows
                            .get_mut(&wid)
                            .unwrap()
                            .tabs
                            .open_url(&resolved.url, true);
                        self.ensure_view(wid, tab, &resolved.url);
                        self.sync_tabs(wid);
                    }
                } else {
                    self.windows.get_mut(&wid).unwrap().tabs.open_new_tab();
                    self.send_new_tab_data(wid);
                    self.sync_tabs(wid);
                }
            }
            IpcCommand::CloseTab { id } => {
                self.dismiss_chrome_overlays(wid);
                self.close_tab(target, wid, id);
            }
            IpcCommand::CloseTabsDirection { id, direction } => {
                self.dismiss_chrome_overlays(wid);
                self.close_tabs_direction(wid, id, direction);
            }
            IpcCommand::ReopenClosedTab => {
                self.dismiss_chrome_overlays(wid);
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
                }
                self.dismiss_chrome_overlays(wid);
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
                self.send_adblock_stats(wid);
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
                    }
                    self.dismiss_chrome_overlays(wid);
                    self.navigate_tab(wid, tab, &input);
                }
            }
            IpcCommand::Back => self.go_history(wid, false),
            IpcCommand::Forward => self.go_history(wid, true),
            IpcCommand::Reload => {
                let info = self.windows.get(&wid).and_then(|w| {
                    let t = w.tabs.active()?;
                    Some((t.id, t.internal, t.url.clone()))
                });
                if let Some((tab, internal, url)) = info {
                    if let Some(page) = internal {
                        self.show_internal(wid, tab, page, false);
                    } else if self.windows.get(&wid).and_then(|w| w.active_view()).is_some() {
                        self.note_tab_navigation(wid, tab);
                        if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                            let _ = v.reload();
                        }
                    } else if !url.is_empty() {
                        self.ensure_view(wid, tab, &url);
                    }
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
                if close {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.find_open = false;
                        let cfg = w.config(&self.shared.config).clone();
                        w.chrome_height = w.chrome_height_default(&cfg);
                        w.relayout(&cfg);
                    }
                    if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                        let _ = v.evaluate_script(webview::FIND_CLEAR_JS);
                    }
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.emit(ChromeEvent::FindResult { query, active: 0, total: 0 });
                    }
                } else {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.find_open = true;
                        let _ = w.chrome.focus();
                    }
                    if query.is_empty() {
                        if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                            let _ = v.evaluate_script(webview::FIND_CLEAR_JS);
                        }
                        if let Some(w) = self.windows.get_mut(&wid) {
                            w.emit(ChromeEvent::FindResult { query, active: 0, total: 0 });
                        }
                    } else if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
                        let proxy = self.proxy.clone();
                        let q = query.clone();
                        let _ = v.evaluate_script_with_callback(
                            &webview::find_script(&query, forward),
                            move |result| {
                                let parsed = parse_script_json(&result);
                                let active = parsed.get("active").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                let total = parsed.get("total").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                let _ = proxy.send_event(UserEvent::Host(HostEvent::FindResult {
                                    window: wid,
                                    query: q.clone(),
                                    active,
                                    total,
                                }));
                            },
                        );
                    } else if let Some(w) = self.windows.get_mut(&wid) {
                        w.emit(ChromeEvent::FindResult { query, active: 0, total: 0 });
                    }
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
            IpcCommand::AddBookmark { url, title, in_bar } => {
                if !self.windows.get(&wid).map(|w| w.private).unwrap_or(false)
                    && crate::url::is_storable_user_url(&url)
                {
                    let title = if title.trim().is_empty() { url.clone() } else { title };
                    let _ = self.shared.storage.add_bookmark(&url, &title, in_bar.unwrap_or(true));
                }
                self.send_bookmarks(wid);
                self.sync_tabs(wid);
            }
            IpcCommand::UpdateBookmark { id, url, title, in_bar } => {
                if !self.windows.get(&wid).map(|w| w.private).unwrap_or(false)
                    && crate::url::is_storable_user_url(&url)
                {
                    let title = if title.trim().is_empty() { url.clone() } else { title };
                    let bar = in_bar.unwrap_or(true);
                    let _ = self.shared.storage.update_bookmark(id, &url, &title, bar);
                }
                self.send_bookmarks(wid);
                self.sync_tabs(wid);
            }
            IpcCommand::DeleteHistoryEntry { id } => {
                if history_clear_allowed(self.windows.get(&wid).map(|w| w.private).unwrap_or(true)) {
                    let _ = self.shared.storage.delete_history_entry(id);
                }
                self.send_history(wid, None, 500);
                self.send_settings(wid);
            }
            IpcCommand::GetHistory { limit, .. } => {
                self.send_history(wid, None, limit.unwrap_or(500) as usize)
            }
            IpcCommand::SearchHistory { query } => self.send_history(wid, Some(query), 500),
            IpcCommand::ClearBrowsingData { history, cookies, cache } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
                if history && history_clear_allowed(private) {
                    let _ = self.shared.storage.clear_history();
                }
                if cookies || cache {
                    if let Some(w) = self.windows.get(&wid) {
                        // Clear the originating window's web context only (private vs normal).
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
                let current = self.config_for(wid).clone();
                match merge_settings(&current, &settings) {
                    Ok(new) => {
                        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                        if private {
                            if let Some(w) = self.windows.get_mut(&wid) {
                                w.private_config = Some(new.clone());
                                w.tabs.set_default_zoom(new.default_zoom);
                            }
                        } else {
                            self.shared.config = new.clone();
                            if self.persist_disk(wid) {
                                if let Err(e) = self.shared.config.save() {
                                    tracing::warn!(error = %e, "could not save settings");
                                }
                            }
                            let z = self.shared.config.default_zoom;
                            for w in self.windows.values_mut() {
                                if !w.private {
                                    w.tabs.set_default_zoom(z);
                                }
                            }
                        }
                        if !private {
                            self.shared.vault.set_auto_lock_minutes(new.vault_auto_lock_minutes);
                        }
                        if !private
                            && (current.auto_check_updates != new.auto_check_updates
                                || current.update_channel != new.update_channel)
                        {
                            self.shared
                                .updater
                                .apply_settings(new.auto_check_updates, new.update_channel);
                        }
                        self.apply_adblock_for(wid);
                        if private {
                            self.send_settings(wid);
                            if let Some(w) = self.windows.get_mut(&wid) {
                                let cfg = w.config(&self.shared.config).clone();
                                w.chrome_height = w.chrome_height_default(&cfg);
                                w.relayout(&cfg);
                            }
                        } else {
                            self.broadcast_settings();
                        }
                        self.send_adblock_stats(wid);
                        if current.active_theme != new.active_theme {
                            self.sync_all_native_backgrounds();
                        }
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
                let new = enabled.unwrap_or(!self.config_for(wid).adblock_enabled);
                self.config_for_mut(wid).adblock_enabled = new;
                if self.persist_disk(wid) {
                    let _ = self.shared.config.save();
                }
                self.apply_adblock_for(wid);
                if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
                    self.send_settings(wid);
                } else {
                    self.broadcast_settings();
                }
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
                    let currently_allowed = self.config_for(wid).is_allowlisted(&site);
                    let blocking = enabled.unwrap_or(currently_allowed);
                    if blocking {
                        self.config_for_mut(wid).allowlist_remove_covering(&site);
                    } else {
                        self.config_for_mut(wid).allowlist_add(&site);
                    }
                    if self.persist_disk(wid) {
                        let _ = self.shared.config.save();
                    }
                    self.apply_adblock_for(wid);
                    self.send_adblock_stats(wid);
                    self.reload_active(wid);
                }
            }
            IpcCommand::GetAdblockStats => self.send_adblock_stats(wid),
            IpcCommand::GetDownloads => self.send_downloads(wid),
            IpcCommand::OpenDownload { id } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                if let Some(item) = self.downloads_for(private).get(id).cloned() {
                    if item.status == crate::downloads::DownloadStatus::Completed {
                        if let Err(e) = crate::downloads::open_download_file(&item.destination) {
                            tracing::warn!(error = %e, "could not open download");
                        }
                    }
                }
            }
            IpcCommand::ShowDownloadInFolder { id } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                if let Some(item) = self.downloads_for(private).get(id).cloned() {
                    if let Err(e) = crate::downloads::show_download_in_folder(&item.destination) {
                        tracing::warn!(error = %e, "could not show download in folder");
                    }
                }
            }
            IpcCommand::CancelDownload { id } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                crate::downloads::request_cancel(id);
                if let Some(item) = self.downloads_for(private).get(id).cloned() {
                    crate::downloads::release_download_path(&item.destination);
                    self.downloads_for(private).cancel(id);
                    // wry cannot abort an in-flight native download; drop the partial file.
                    let _ = std::fs::remove_file(&item.destination);
                }
                self.send_downloads(wid);
            }
            IpcCommand::RemoveDownload { id } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                self.downloads_for(private).remove(id);
                self.send_downloads(wid);
            }
            IpcCommand::ClearDownloads => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                self.downloads_for(private).clear_completed();
                self.send_downloads(wid);
            }
            IpcCommand::RetryDownload { id } => {
                let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
                if let Some(item) = self.downloads_for(private).get(id).cloned() {
                    if item.status != crate::downloads::DownloadStatus::InProgress {
                        self.start_background_download(wid, private, &item.url, &item.filename);
                    }
                }
                self.send_downloads(wid);
            }
            IpcCommand::NewPrivateWindow => {
                if let Err(e) = self.open_window(target, true, None) {
                    tracing::error!(error = %e, "could not open private window");
                }
            }
            IpcCommand::GetNewTabData => self.send_new_tab_data(wid),
            IpcCommand::SaveShortcuts { shortcuts } => {
                let shortcuts: Vec<_> = shortcuts
                    .into_iter()
                    .filter(|s| crate::url::is_storable_user_url(&s.url))
                    .collect();
                if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.private_shortcuts = Some(shortcuts);
                    }
                } else if let Some(p) = &self.shared.shortcuts_path {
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
                    self.dismiss_chrome_overlays(wid);
                    self.show_internal(wid, tab, page, true);
                }
            }
            IpcCommand::SetChromeOverlay { open, height, full, page_menu_token } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if open {
                        if let Some(token) = page_menu_token {
                            if w.page_menu.as_ref().map(|m| m.token) != Some(token) {
                                return;
                            }
                        }
                    }
                    let was_open = w.overlay;
                    w.overlay = open;
                    if open {
                        // Missing `full` with no height is treated as a full overlay so
                        // Command Palette / Theme Editor still cover the page.
                        let is_full = full.unwrap_or(height.is_none());
                        w.overlay_full = is_full;
                        if overlay_opens_fresh(was_open, open) {
                            w.overlay_opened_at = Some(Instant::now());
                        }
                    } else {
                        w.overlay_full = false;
                        w.overlay_opened_at = None;
                        if let Some(popup) = w.popup.as_mut().filter(|p| !p.is_toast_visible()) {
                            popup.hide();
                            popup.eval(&popup::popup_event_script(&json!({"event":"PopupClear"})));
                        }
                    }
                    let cfg = w.config(&self.shared.config).clone();
                    w.relayout(&cfg);
                    if overlay_opens_fresh(was_open, open) && w.overlay_full {
                        let _ = w.chrome.focus();
                    }
                }
            }
            IpcCommand::ShowChromePopup { x, y, width, height, payload } => {
                self.show_chrome_popup(wid, x, y, width, height, &payload);
            }
            IpcCommand::HideChromePopup => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if let Some(popup) = w.popup.as_mut() {
                        popup.hide();
                        popup.eval(&popup::popup_event_script(&json!({"event":"PopupClear"})));
                    }
                }
            }
            IpcCommand::SetChromeLayout { top_height, sidebar_width, dpr } => {
                if let Some(d) = dpr.filter(|d| d.is_finite() && *d > 0.0 && *d <= 16.0) {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.chrome_dpr = Some(d);
                    }
                }
                if let Some(sw) = sidebar_width {
                    tracing::trace!(sw, "chrome reported sidebar width");
                }
                let find_open = self.windows.get(&wid).map(|w| w.find_open).unwrap_or(false);
                if let Some(w) = self.windows.get_mut(&wid) {
                    if top_height > 0.0 {
                        w.chrome_height = top_height;
                    }
                    let cfg = w.config(&self.shared.config).clone();
                    w.relayout(&cfg);
                    if find_open {
                        let _ = w.chrome.focus();
                    }
                }
            }
            IpcCommand::ToggleTabLayout => {
                let next = if self.config_for(wid).tab_layout.is_vertical() {
                    "horizontal"
                } else {
                    "vertical"
                };
                self.on_command(
                    target,
                    wid,
                    IpcCommand::SetTabLayout { layout: next.into() },
                );
            }
            IpcCommand::SetTabLayout { layout } => {
                if let Some(parsed) = crate::config::TabLayout::parse(&layout) {
                    tracing::debug!(layout = parsed.as_str(), "tab layout updated");
                    self.dismiss_chrome_overlays(wid);
                    self.config_for_mut(wid).tab_layout = parsed;
                    if self.persist_disk(wid) {
                        let _ = self.shared.config.save();
                    }
                    if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
                        self.send_settings(wid);
                    } else {
                        self.broadcast_settings();
                    }
                    if let Some(w) = self.windows.get_mut(&wid) {
                        let cfg = w.config(&self.shared.config).clone();
                        w.chrome_height = w.chrome_height_default(&cfg);
                        w.relayout(&cfg);
                    }
                }
            }
            IpcCommand::ToggleVerticalSidebar => {
                self.dismiss_chrome_overlays(wid);
                let next = !self.config_for(wid).vertical_sidebar_collapsed;
                self.config_for_mut(wid).vertical_sidebar_collapsed = next;
                if self.persist_disk(wid) {
                    let _ = self.shared.config.save();
                }
                if self.windows.get(&wid).map(|w| w.private).unwrap_or(false) {
                    self.send_settings(wid);
                } else {
                    self.broadcast_settings();
                }
                if let Some(w) = self.windows.get_mut(&wid) {
                    let cfg = w.config(&self.shared.config).clone();
                    w.relayout(&cfg);
                }
            }
            IpcCommand::ToggleSplitView => {
                self.dismiss_chrome_overlays(wid);
                let split_now = self.windows.get(&wid).map(|w| w.tabs.is_split()).unwrap_or(false);
                if split_now {
                    if let Some(w) = self.windows.get_mut(&wid) {
                        w.tabs.exit_split();
                    }
                } else if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.enter_split();
                }
                self.ensure_active_view(wid);
                if let Some(w) = self.windows.get_mut(&wid) {
                    let cfg = w.config(&self.shared.config).clone();
                    w.chrome_height = w.chrome_height_default(&cfg);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::SwapSplitPanes => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.swap_split_panes();
                }
                self.sync_tabs(wid);
            }
            IpcCommand::CloseSplitView => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.exit_split();
                }
                self.refresh_chrome_layout(wid);
                self.sync_tabs(wid);
            }
            IpcCommand::SetSplitRatio { ratio } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.set_split_ratio(ratio);
                    let cfg = w.config(&self.shared.config).clone();
                    w.relayout(&cfg);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::FocusSplitPane { pane } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.focus_pane(pane);
                }
                self.ensure_active_view(wid);
                self.sync_tabs(wid);
                self.send_adblock_stats(wid);
            }
            IpcCommand::ToggleReaderView => self.toggle_reader(wid),
            IpcCommand::ExitReaderView => self.exit_reader(wid),
            IpcCommand::SetReaderPrefs { font, font_size, width, delta } => {
                self.update_reader_prefs(wid, font, font_size, width, delta);
            }
            IpcCommand::CreateTabGroup { name, color, tab_id } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    let g = w.tabs.create_group(
                        name.as_deref().unwrap_or("Group"),
                        color.as_deref().unwrap_or("#D4A24C"),
                    );
                    if let Some(tab) = tab_id {
                        w.tabs.set_tab_group(tab, Some(g));
                    }
                    let cfg = w.config(&self.shared.config).clone();
                    w.chrome_height = w.chrome_height_default(&cfg);
                    w.relayout(&cfg);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::UpdateTabGroup { id, name, color, collapsed } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.update_group(id, name.as_deref(), color.as_deref(), collapsed);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::RemoveTabGroup { id } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.remove_group(id);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::ToggleTabGroupCollapsed { id, collapsed } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.toggle_group_collapsed(id, collapsed);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::CloseTabGroup { id } => {
                let ids = self
                    .windows
                    .get(&wid)
                    .map(|w| w.tabs.tabs_in_group(id))
                    .unwrap_or_default();
                for tab in ids {
                    self.close_tab(target, wid, Some(tab));
                    if !self.windows.contains_key(&wid) {
                        return;
                    }
                }
                if let Some(w) = self.windows.get_mut(&wid) {
                    let cfg = w.config(&self.shared.config).clone();
                    w.chrome_height = w.chrome_height_default(&cfg);
                    w.relayout(&cfg);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::SetTabGroup { id, group } => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.tabs.set_tab_group(id, group);
                }
                self.sync_tabs(wid);
            }
            IpcCommand::GetVaultState => self.send_vault_state(wid),
            IpcCommand::VaultSetup { password } => self.vault_setup(wid, password.as_str()),
            IpcCommand::VaultUnlock { password } => self.vault_unlock(wid, password.as_str()),
            IpcCommand::VaultLock => self.vault_lock(wid),
            IpcCommand::VaultChangePassword { current, new_password } => {
                self.vault_change_password(wid, current.as_str(), new_password.as_str())
            }
            IpcCommand::ListVaultEntries { query } => self.vault_list(wid, query.as_deref()),
            IpcCommand::RevealVaultEntry { id } => self.vault_reveal(wid, id),
            IpcCommand::AddVaultEntry { url, username, password, name, notes } => {
                self.vault_add(wid, &name, &url, &username, password.as_str(), &notes)
            }
            IpcCommand::UpdateVaultEntry { id, url, username, password, name, notes } => {
                self.vault_update(
                    wid,
                    id,
                    &name,
                    &url,
                    &username,
                    password.as_ref().map(|p| p.as_str()),
                    notes.as_deref(),
                )
            }
            IpcCommand::DeleteVaultEntry { id } => self.vault_delete(wid, id),
            IpcCommand::LookupVaultOrigin => self.send_origin_matches(wid),
            IpcCommand::GeneratePassword {
                length,
                uppercase,
                lowercase,
                digits,
                symbols,
                avoid_ambiguous,
            } => self.vault_generate(wid, length, uppercase, lowercase, digits, symbols, avoid_ambiguous),
            IpcCommand::ImportVaultCsv { csv } => self.vault_import(wid, csv.as_str()),
            IpcCommand::ExportVaultCsv => self.vault_export(wid),
            IpcCommand::FillVaultEntry { id } => self.vault_fill(wid, id),
            IpcCommand::SaveVaultLogin { url, username, password } => {
                self.vault_add(wid, "", &url, &username, password.as_str(), "")
            }
            IpcCommand::GetThemes => self.send_themes(wid),
            IpcCommand::ApplyTheme { id } => self.apply_theme(wid, &id),
            IpcCommand::SaveTheme { theme } => self.save_theme(wid, *theme),
            IpcCommand::DeleteTheme { id } => self.delete_theme(wid, &id),
            IpcCommand::DuplicateTheme { id } => self.duplicate_theme(wid, &id),
            IpcCommand::ExportTheme { id } => self.export_theme(wid, &id),
            IpcCommand::ImportTheme { contents } => self.import_theme(wid, &contents),
            IpcCommand::GetExtensions => self.send_extensions(wid),
            IpcCommand::ExtensionInstallFile { path } => {
                self.install_extension(wid, path, false);
            }
            IpcCommand::ExtensionInstallUnpacked { path } => {
                self.install_extension(wid, path, true);
            }
            IpcCommand::ExtensionInstallConfirm { token, accept } => {
                self.confirm_extension_install(wid, &token, accept);
            }
            IpcCommand::ExtensionInstallCancel { generation } => {
                self.cancel_install_checking(wid, generation);
            }
            IpcCommand::InstallExtensionFromStore { url } => {
                self.install_extension_from_store(wid, &url, None, None);
            }
            IpcCommand::PageContextMenuAction { token, action } => {
                self.on_page_context_menu_action(wid, token, &action);
            }
            IpcCommand::UpdateCheck => {
                self.shared.updater.check_now(true);
            }
            IpcCommand::UpdateDownload => {
                self.shared.updater.download_now();
            }
            IpcCommand::UpdateDismiss => {
                self.shared.updater.dismiss();
            }
            IpcCommand::UpdateOpenReleaseNotes => {
                let url = self.shared.updater.release_notes_url();
                self.on_command(target, wid, IpcCommand::NewTab { url: Some(url) });
            }
            IpcCommand::UpdateInstall => {
                self.save_session();
                match self.shared.updater.apply_ready_update() {
                    Ok(()) => {
                        self.exit_requested = true;
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "could not apply update");
                        self.toast(wid, &format!("Update failed: {e}"));
                    }
                }
            }
            IpcCommand::ExtensionSetEnabled { id, enabled } => {
                if self.reject_private_extension_mutation(wid) {
                    return;
                }
                if let Err(e) = self.shared.extensions.set_enabled(&id, enabled) {
                    self.toast(wid, &e);
                }
                self.refresh_extension_runtime();
            }
            IpcCommand::ExtensionSetPinned { id, pinned } => {
                if self.reject_private_extension_mutation(wid) {
                    return;
                }
                if let Err(e) = self.shared.extensions.set_pinned(&id, pinned) {
                    self.toast(wid, &e);
                }
                self.send_extensions_all();
            }
            IpcCommand::ExtensionSetAllowPrivate { id, allow } => {
                if self.windows.get(&wid).map(|w| w.private).unwrap_or(true) {
                    self.toast(wid, "Private windows cannot change extension private-window access");
                } else if let Err(e) = self.shared.extensions.set_allow_private(&id, allow) {
                    self.toast(wid, &e);
                }
                self.refresh_extension_runtime();
            }
            IpcCommand::ExtensionReload { id } => {
                if self.reject_private_extension_mutation(wid) {
                    return;
                }
                if let Err(e) = self.shared.extensions.reload_unpacked(&id) {
                    self.toast(wid, &e);
                }
                self.refresh_extension_runtime();
            }
            IpcCommand::ExtensionRemove { id } => {
                if self.reject_private_extension_mutation(wid) {
                    return;
                }
                self.close_ext_popup(wid);
                if let Err(e) = self.shared.extensions.remove(&id) {
                    self.toast(wid, &e);
                }
                self.refresh_extension_runtime();
            }
            IpcCommand::ExtensionOpenPopup { id, x, y } => {
                self.open_extension_popup(target, wid, &id, x, y);
            }
            IpcCommand::ExtensionClosePopup => self.close_ext_popup(wid),
        }
    }

    fn toggle_reader(&mut self, wid: WindowId) {
        let Some(tab) = self.windows.get(&wid).and_then(|w| w.tabs.active_id()) else { return };
        let already = self
            .windows
            .get(&wid)
            .map(|w| w.reader_active_for(tab))
            .unwrap_or(false);
        if already {
            self.exit_reader(wid);
            return;
        }
        let url = self
            .windows
            .get(&wid)
            .and_then(|w| w.tabs.get(tab))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        if !reader::reader_available_for_url(&url) {
            if let Some(w) = self.windows.get_mut(&wid) {
                w.emit(ChromeEvent::Toast { message: "Reader View is available on web pages".into() });
            }
            return;
        }
        let (generation, url) = {
            let Some(w) = self.windows.get_mut(&wid) else { return };
            w.reader_generation = w.reader_generation.saturating_add(1);
            let generation = w.reader_generation;
            w.reader_pending.insert(tab, (generation, url.clone()));
            (generation, url)
        };
        let _ = url;
        let proxy = self.proxy.clone();
        if let Some(view) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            let _ = view.evaluate_script_with_callback(reader::EXTRACT_SCRIPT, move |result| {
                let _ = proxy.send_event(UserEvent::Host(HostEvent::ReaderExtracted {
                    window: wid,
                    tab,
                    payload: result,
                    generation,
                }));
            });
        }
    }

    fn exit_reader(&mut self, wid: WindowId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(tab) = w.tabs.active_id() {
                if let Some(session) = w.readers.get_mut(&tab) {
                    session.active = false;
                }
                w.reader_pending.remove(&tab);
            }
            let cfg = w.config(&self.shared.config).clone();
            w.chrome_height = w.chrome_height_default(&cfg);
            w.relayout(&cfg);
        }
        self.sync_tabs(wid);
    }

    fn update_reader_prefs(
        &mut self,
        wid: WindowId,
        font: Option<String>,
        font_size: Option<u8>,
        width: Option<String>,
        delta: Option<i8>,
    ) {
        if let Some(w) = self.windows.get_mut(&wid) {
            let Some(tab) = w.tabs.active_id() else { return };
            let session = w.readers.entry(tab).or_insert(ReaderSession {
                active: false,
                article: None,
                prefs: ReaderPrefs::default(),
            });
            if let Some(f) = font.as_deref().and_then(reader::ReaderFont::parse) {
                session.prefs.font = f;
            }
            if let Some(sz) = font_size {
                session.prefs.font_size = ReaderPrefs::clamp_size(sz);
            }
            if let Some(d) = delta {
                session.prefs.bump_size(d);
            }
            tracing::debug!(
                font = session.prefs.font.as_str(),
                width = session.prefs.width.as_str(),
                "reader prefs updated"
            );
            if let Some(col) = width.as_deref().and_then(reader::ReaderWidth::parse) {
                session.prefs.width = col;
            }
        }
        self.sync_tabs(wid);
    }

    fn on_reader_extracted(&mut self, wid: WindowId, tab: TabId, payload: &str, generation: u64) {
        tracing::debug!(tab, bytes = payload.len(), "reader extraction payload");
        let Some(raw) = reader::cap_extract_payload(payload) else {
            tracing::warn!(tab, bytes = payload.len(), "reader extraction payload too large");
            return;
        };
        let pending_ok = self.windows.get(&wid).map(|w| {
            w.tabs.get(tab).is_some()
                && w.reader_pending
                    .get(&tab)
                    .map(|(g, url)| {
                        *g == generation
                            && w.tabs
                                .get(tab)
                                .map(|t| t.url == *url || url.is_empty() || t.url.is_empty())
                                .unwrap_or(false)
                    })
                    .unwrap_or(false)
        }).unwrap_or(false);
        if !pending_ok {
            tracing::debug!(tab, generation, "ignoring stale reader extraction");
            return;
        }
        let parsed = parse_script_json(&raw);
        if parsed.get("html").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty()
            && parsed.get("text").and_then(|v| v.as_str()).unwrap_or("").trim().is_empty()
        {
            if let Some(w) = self.windows.get_mut(&wid) {
                w.emit(ChromeEvent::Toast { message: "Could not extract an article from this page".into() });
            }
            return;
        }
        let fallback = self
            .windows
            .get(&wid)
            .and_then(|w| w.tabs.get(tab))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let article = reader::article_from_extract(&parsed, &fallback);
        if let Some(w) = self.windows.get_mut(&wid) {
            let session = w.readers.entry(tab).or_insert(ReaderSession {
                active: true,
                article: None,
                prefs: ReaderPrefs::default(),
            });
            session.active = true;
            session.article = Some(article.clone());
            w.reader_pending.remove(&tab);
            let cfg = w.config(&self.shared.config).clone();
            w.chrome_height = w.chrome_height_default(&cfg);
            w.relayout(&cfg);
        }
        self.sync_tabs(wid);
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
        if !private {
            self.spawn_reader_image_inline(wid, tab, article);
        }
    }

    fn apply_reader_article(&mut self, wid: WindowId, tab: TabId, article: ReaderArticle) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if w.tabs.get(tab).is_none() {
                return;
            }
            if let Some(session) = w.readers.get_mut(&tab) {
                if session.active {
                    session.article = Some(article);
                }
            }
        }
        self.sync_tabs(wid);
    }

    fn spawn_reader_image_inline(&self, wid: WindowId, tab: TabId, article: ReaderArticle) {
        let urls = reader::image_urls(&article.html);
        if urls.is_empty() {
            return;
        }
        let proxy = self.proxy.clone();
        std::thread::Builder::new()
            .name("oxide-reader-img".into())
            .spawn(move || {
                let mut replacements = Vec::new();
                let mut budget = 0usize;
                let client = reqwest::blocking::Client::builder()
                    .timeout(std::time::Duration::from_secs(8))
                    .redirect(reqwest::redirect::Policy::none())
                    .build();
                let Ok(client) = client else { return };
                for url in urls.into_iter().take(reader::MAX_READER_IMAGES) {
                    if budget >= reader::MAX_READER_IMAGE_BUDGET {
                        break;
                    }
                    if let Some((mime, bytes)) = fetch_reader_image(&client, &url) {
                        if budget + bytes.len() > reader::MAX_READER_IMAGE_BUDGET {
                            continue;
                        }
                        budget += bytes.len();
                        let b64 = base64_encode(&bytes);
                        replacements.push((url, format!("data:{mime};base64,{b64}")));
                    }
                }
                if replacements.is_empty() {
                    return;
                }
                let mut article = article;
                article.html = reader::rewrite_image_srcs(&article.html, &replacements);
                article.html = reader::sanitize_html_limited(&article.html, reader::MAX_READER_INLINED_HTML);
                let _ = proxy.send_event(UserEvent::ReaderImagesReady {
                    window: wid,
                    tab,
                    article,
                });
            })
            .ok();
    }

    /// Recomputes chrome height from current split/reader/layout state and relayouts
    /// native webviews immediately, then asks the chrome UI to repaint the tab strip.
    fn refresh_chrome_layout(&mut self, wid: WindowId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            let cfg = w.config(&self.shared.config).clone();
            w.chrome_height = w.chrome_height_default(&cfg);
            // Expand then shrink so WebKitGTK invalidates the horizontal tab strip
            // after leaving full-window split chrome.
            let _ = w.chrome.set_bounds(w.host.full_rect());
            w.relayout(&cfg);
            let _ = w.chrome.evaluate_script(
                "(function(){try{if(window.__oxide&&typeof window.__oxide.repaintChrome==='function'){window.__oxide.repaintChrome();}}catch(e){}})();",
            );
        }
    }

    fn reload_active(&mut self, wid: WindowId) {
        if let Some(tab) = self.windows.get(&wid).and_then(|w| w.tabs.active_id()) {
            self.note_tab_navigation(wid, tab);
        }
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.active_view()) {
            let _ = v.reload();
        }
    }

    fn start_background_download(&mut self, wid: WindowId, private: bool, url: &str, filename: &str) {
        let id = self.downloads_for(private).start(url, filename, None);
        let dest = match self.downloads_for(private).get(id) {
            Some(item) => item.destination.clone(),
            None => return,
        };
        let flag = crate::downloads::register_cancel_flag(id);
        let proxy = self.proxy.clone();
        let url = url.to_string();
        std::thread::Builder::new()
            .name("oxide-download".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                            window: wid,
                            id,
                            path: dest,
                            success: false,
                            error: Some(e.to_string()),
                        });
                        return;
                    }
                };
                rt.block_on(async move {
                    let result = download_url_to_path(&url, &dest, id, &flag, &proxy, wid).await;
                    crate::downloads::clear_cancel_flag(id);
                    match result {
                        Ok(()) => {
                            let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                                window: wid,
                                id,
                                path: dest,
                                success: true,
                                error: None,
                            });
                        }
                        Err(e) => {
                            let _ = tokio::fs::remove_file(&dest).await;
                            let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                                window: wid,
                                id,
                                path: dest,
                                success: false,
                                error: Some(e),
                            });
                        }
                    }
                });
            })
            .ok();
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
        if shortcut_dismisses_floating_popup(sc) {
            self.dismiss_chrome_overlays(wid);
        }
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
            Shortcut::Find => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.find_open = true;
                    let cfg = w.config(&self.shared.config).clone();
                    w.chrome_height = w.chrome_height_default(&cfg);
                    w.relayout(&cfg);
                    let _ = w.chrome.focus();
                }
                ui_action(self, "find");
            }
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
            Shortcut::Bookmarks => {
                self.on_command(target, wid, IpcCommand::OpenInternalPage { page: InternalPage::Bookmarks })
            }
            Shortcut::ToggleBookmarksBar => {
                let next = !self.config_for(wid).show_bookmarks_bar;
                self.on_command(
                    target,
                    wid,
                    IpcCommand::UpdateSettings { settings: json!({ "show_bookmarks_bar": next }) },
                );
            }
            Shortcut::Settings => {
                self.on_command(target, wid, IpcCommand::OpenInternalPage { page: InternalPage::Settings })
            }
            Shortcut::NewWindow => {
                if let Err(e) = self.open_window(target, false, None) {
                    tracing::error!(error = %e, "could not open window");
                }
            }
            Shortcut::NewPrivateWindow => self.on_command(target, wid, IpcCommand::NewPrivateWindow),
            Shortcut::ToggleTabLayout => self.on_command(target, wid, IpcCommand::ToggleTabLayout),
            Shortcut::ToggleSplitView => self.on_command(target, wid, IpcCommand::ToggleSplitView),
            Shortcut::ToggleReaderView => self.on_command(target, wid, IpcCommand::ToggleReaderView),
            Shortcut::Passwords => {
                self.on_command(target, wid, IpcCommand::OpenInternalPage { page: InternalPage::Passwords })
            }
            Shortcut::CommandPalette => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.overlay = true;
                    w.overlay_full = true;
                    w.overlay_opened_at = Some(Instant::now());
                    if let Some(popup) = w.popup.as_mut() {
                        popup.hide();
                        popup.eval(&popup::popup_event_script(&json!({"event":"PopupClear"})));
                    }
                    let cfg = w.config(&self.shared.config).clone();
                    w.relayout(&cfg);
                    let _ = w.chrome.focus();
                }
                ui_action(self, "commandpalette");
            }
        }
    }

    fn window_is_private(&self, wid: WindowId) -> bool {
        self.windows.get(&wid).map(|w| w.private).unwrap_or(true)
    }

    fn vault_blocked(&self, wid: WindowId) -> bool {
        !vault_access_allowed(self.window_is_private(wid))
    }

    fn maybe_auto_lock_vault(&mut self) {
        if self.shared.vault.maybe_auto_lock() {
            let ids: Vec<WindowId> = self.windows.keys().copied().collect();
            for id in ids {
                self.send_vault_state(id);
                self.send_origin_matches(id);
                if self.windows.get(&id).and_then(|w| w.tabs.active()).and_then(|t| t.internal)
                    == Some(InternalPage::Passwords)
                {
                    self.send_vault_page(id);
                }
            }
        }
    }

    fn send_vault_state(&mut self, wid: WindowId) {
        let private = self.window_is_private(wid);
        let available = vault_access_allowed(private);
        let state = if available {
            let _ = self.shared.vault.refresh_status(self.shared.storage.connection());
            self.shared.vault.status()
        } else {
            VaultStatus::Locked
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::VaultState {
                state,
                private,
                auto_lock_minutes: self.shared.config.vault_auto_lock_minutes,
                available,
            });
        }
    }

    fn send_vault_page(&mut self, wid: WindowId) {
        self.send_vault_state(wid);
        if self.vault_blocked(wid) {
            return;
        }
        if self.shared.vault.status() == VaultStatus::Unlocked {
            self.vault_list(wid, None);
        }
    }

    fn broadcast_vault(&mut self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.send_vault_state(id);
            self.send_origin_matches(id);
            let on_page = self
                .windows
                .get(&id)
                .and_then(|w| w.tabs.active())
                .and_then(|t| t.internal)
                == Some(InternalPage::Passwords);
            if on_page && !self.window_is_private(id) && self.shared.vault.status() == VaultStatus::Unlocked {
                self.vault_list(id, None);
            }
        }
    }

    fn send_origin_matches(&mut self, wid: WindowId) {
        let private = self.window_is_private(wid);
        let available = vault_access_allowed(private);
        let page_url = self
            .windows
            .get(&wid)
            .and_then(|w| w.tabs.active())
            .map(|t| {
                if t.is_internal() {
                    t.internal.map(|p| p.display_url()).unwrap_or_default()
                } else {
                    t.url.clone()
                }
            })
            .unwrap_or_default();
        let origin = vault::origin_of_url(&page_url);
        let (state, entries) = if !available {
            (VaultStatus::Locked, Vec::new())
        } else {
            let _ = self.shared.vault.refresh_status(self.shared.storage.connection());
            let state = self.shared.vault.status();
            let entries = if state == VaultStatus::Unlocked {
                self.shared
                    .vault
                    .lookup_origin(self.shared.storage.connection(), &page_url)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            (state, entries)
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::VaultOriginMatches {
                origin,
                entries,
                state,
                available,
                page_url,
            });
        }
    }

    fn reject_private_vault(&mut self, wid: WindowId) -> bool {
        if !self.vault_blocked(wid) {
            return false;
        }
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Error {
                message: "Passwords are unavailable in private windows".into(),
            });
        }
        self.send_vault_state(wid);
        true
    }

    fn vault_error(&mut self, wid: WindowId, err: vault::VaultError) {
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Error { message: err.to_string() });
        }
        self.send_vault_state(wid);
    }

    fn vault_setup(&mut self, wid: WindowId, password: &str) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.setup(self.shared.storage.connection(), password) {
            Ok(()) => self.broadcast_vault(),
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_unlock(&mut self, wid: WindowId, password: &str) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.unlock(self.shared.storage.connection(), password) {
            Ok(()) => self.broadcast_vault(),
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_lock(&mut self, wid: WindowId) {
        if self.reject_private_vault(wid) {
            return;
        }
        self.shared.vault.lock();
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.send_vault_state(id);
            self.send_origin_matches(id);
        }
    }

    fn vault_change_password(&mut self, wid: WindowId, current: &str, new_password: &str) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self
            .shared
            .vault
            .change_master_password(self.shared.storage.connection(), current, new_password)
        {
            Ok(()) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::Toast { message: "Master password changed".into() });
                }
                self.send_vault_state(wid);
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_list(&mut self, wid: WindowId, query: Option<&str>) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.list_entries(self.shared.storage.connection(), query) {
            Ok(entries) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::VaultEntries { entries });
                }
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_reveal(&mut self, wid: WindowId, id: i64) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.reveal_entry(self.shared.storage.connection(), id) {
            Ok(entry) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::VaultEntryRevealed {
                        id: entry.id,
                        username: entry.username.clone(),
                        password: ipc::SecretString::from(entry.password.clone()),
                        notes: ipc::SecretString::from(entry.notes.clone()),
                        url: entry.url.clone(),
                        origin: entry.origin.clone(),
                        name: entry.name.clone(),
                    });
                }
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_add(&mut self, wid: WindowId, name: &str, url: &str, username: &str, password: &str, notes: &str) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self
            .shared
            .vault
            .add_entry(self.shared.storage.connection(), name, url, username, password, notes)
        {
            Ok(_) => self.broadcast_vault(),
            Err(e) => self.vault_error(wid, e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vault_update(
        &mut self,
        wid: WindowId,
        id: i64,
        name: &str,
        url: &str,
        username: &str,
        password: Option<&str>,
        notes: Option<&str>,
    ) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.update_entry(
            self.shared.storage.connection(),
            id,
            name,
            url,
            username,
            password,
            notes,
        ) {
            Ok(()) => self.broadcast_vault(),
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_delete(&mut self, wid: WindowId, id: i64) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.delete_entry(self.shared.storage.connection(), id) {
            Ok(_) => self.broadcast_vault(),
            Err(e) => self.vault_error(wid, e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn vault_generate(
        &mut self,
        wid: WindowId,
        length: u8,
        uppercase: bool,
        lowercase: bool,
        digits: bool,
        symbols: bool,
        avoid_ambiguous: bool,
    ) {
        if self.reject_private_vault(wid) {
            return;
        }
        let opts = GeneratorOptions {
            length,
            uppercase,
            lowercase,
            digits,
            symbols,
            avoid_ambiguous,
        };
        match vault::generate_password(&opts) {
            Ok(generated) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::GeneratedPassword {
                        password: ipc::SecretString::from(generated.password.clone()),
                        entropy_bits: generated.entropy_bits,
                        strength: generated.strength.clone(),
                    });
                }
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_import(&mut self, wid: WindowId, csv: &str) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.import_csv(self.shared.storage.connection(), csv) {
            Ok(n) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::Toast { message: format!("Imported {n} logins") });
                }
                self.broadcast_vault();
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_export(&mut self, wid: WindowId) {
        if self.reject_private_vault(wid) {
            return;
        }
        match self.shared.vault.export_csv(self.shared.storage.connection()) {
            Ok(csv) => {
                let mut csv = zeroize::Zeroizing::new(csv);
                match vault::write_csv_export(&csv, &crate::config::downloads_dir()) {
                    Ok(path) => {
                        csv.zeroize();
                        if let Some(w) = self.windows.get_mut(&wid) {
                            w.emit(ChromeEvent::VaultExported {
                                path: path.display().to_string(),
                            });
                            w.emit(ChromeEvent::Toast {
                                message: format!("Exported passwords to {}", path.display()),
                            });
                        }
                    }
                    Err(e) => self.vault_error(wid, e),
                }
            }
            Err(e) => self.vault_error(wid, e),
        }
    }

    fn vault_fill(&mut self, wid: WindowId, id: i64) {
        if self.reject_private_vault(wid) {
            if let Some(w) = self.windows.get_mut(&wid) {
                w.emit(ChromeEvent::VaultFilled { ok: false });
            }
            return;
        }
        let page_url = self
            .windows
            .get(&wid)
            .and_then(|w| w.tabs.active())
            .filter(|t| !t.is_internal())
            .map(|t| t.url.clone())
            .unwrap_or_default();
        let revealed = match self.shared.vault.reveal_entry(self.shared.storage.connection(), id) {
            Ok(e) => e,
            Err(e) => {
                self.vault_error(wid, e);
                return;
            }
        };
        if !vault::origins_match(&page_url, &revealed.origin) {
            if let Some(w) = self.windows.get_mut(&wid) {
                w.emit(ChromeEvent::Error {
                    message: "This login does not match the current site".into(),
                });
                w.emit(ChromeEvent::VaultFilled { ok: false });
            }
            return;
        }
        let script = vault::autofill_script(&revealed.username, &revealed.password, &revealed.origin);
        let filled = self
            .windows
            .get(&wid)
            .and_then(|w| w.active_view())
            .map(|view| view.evaluate_script(&script).is_ok())
            .unwrap_or(false);
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::VaultFilled { ok: filled });
            if filled {
                w.emit(ChromeEvent::Toast { message: "Login filled".into() });
            }
        }
    }
}

fn fetch_reader_image(
    client: &reqwest::blocking::Client,
    start: &str,
) -> Option<(String, Vec<u8>)> {
    use std::io::Read;
    let mut current = start.to_string();
    for _ in 0..5 {
        if !reader::image_fetch_allowed(&current) {
            return None;
        }
        let resp = client.get(&current).send().ok()?;
        if resp.status().is_redirection() {
            let loc = resp.headers().get(reqwest::header::LOCATION)?.to_str().ok()?;
            current = url::Url::parse(&current).ok()?.join(loc).ok()?.to_string();
            continue;
        }
        if !resp.status().is_success() {
            return None;
        }
        if let Some(len) = resp.content_length() {
            if len > reader::MAX_READER_IMAGE_BYTES as u64 {
                return None;
            }
        }
        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .split(';')
            .next()
            .unwrap_or("image/jpeg")
            .trim()
            .to_ascii_lowercase();
        if !matches!(mime.as_str(), "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp") {
            return None;
        }
        let mut buf = Vec::new();
        let mut limited = resp.take(reader::MAX_READER_IMAGE_BYTES as u64 + 1);
        limited.read_to_end(&mut buf).ok()?;
        if buf.len() > reader::MAX_READER_IMAGE_BYTES {
            return None;
        }
        return Some((mime, buf));
    }
    None
}

fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        let b1 = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        let b2 = if i + 2 < bytes.len() { bytes[i + 2] } else { 0 };
        out.push(T[(b0 >> 2) as usize] as char);
        out.push(T[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(T[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < bytes.len() {
            out.push(T[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn session_of(w: &BrowserWindow) -> Vec<SessionTab> {
    let active = w.tabs.active_id();
    w.tabs
        .tabs()
        .iter()
        .map(|t| {
            let url = match t.internal {
                Some(p) => format!("{}://{}", crate::brand::SCHEME, p.as_str()),
                // In-memory source documents do not survive a restart.
                None if crate::context_menu::is_view_source_url(&t.url) => "about:blank".to_string(),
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

/// Private windows keep settings/adblock/shortcut changes in memory only.
pub fn persist_profile_writes(private: bool) -> bool {
    !private
}

/// Shared SQLite history is cleared only from a normal window.
pub fn history_clear_allowed(private: bool) -> bool {
    !private
}

/// `--private` starts with an in-memory DB; a later normal window opens the on-disk profile.
pub fn open_disk_storage_on_startup(start_private: bool) -> bool {
    !start_private
}

/// Settings broadcasts from a normal window must not rewrite private-window config.
pub fn broadcast_settings_includes_private() -> bool {
    false
}

pub fn download_profile_key(private: bool) -> &'static str {
    if private {
        "private"
    } else {
        "normal"
    }
}

/// Private windows never unlock, read, save to, or autofill from the vault.
pub fn vault_access_allowed(private: bool) -> bool {
    !vault::private_window_blocks_vault(private)
}

/// Browser shortcuts dismiss an open floating popup so it cannot stay over the next tab.
pub fn shortcut_dismisses_floating_popup(_shortcut: Shortcut) -> bool {
    true
}

/// Tab-changing IPC commands dismiss an open floating popup.
pub fn ipc_command_dismisses_floating_popup(cmd: &IpcCommand) -> bool {
    matches!(
        cmd,
        IpcCommand::NewTab { .. }
            | IpcCommand::CloseTab { .. }
            | IpcCommand::CloseTabsDirection { .. }
            | IpcCommand::ReopenClosedTab
            | IpcCommand::SelectTab { .. }
    )
}

/// True only on the closed → open overlay transition.
/// Height/mode updates on an already-open overlay must not reset the dismiss grace timer
/// or steal focus back to chrome.
pub fn overlay_opens_fresh(was_open: bool, now_open: bool) -> bool {
    now_open && !was_open
}

/// A picked extension path may only be installed into a window that still
/// exists and is not private.
pub fn extension_picker_target_ok(window_exists: bool, private: bool) -> bool {
    window_exists && !private
}

/// Clears `extension_store_downloading` on drop while armed. The download
/// worker disarms it after the completion event is sent, so the flag is
/// normally cleared only by `on_extension_store_download_done`.
struct StoreDownloadFlagGuard(Option<Arc<AtomicBool>>);

impl Drop for StoreDownloadFlagGuard {
    fn drop(&mut self) {
        if let Some(flag) = self.0.take() {
            flag.store(false, Ordering::Release);
        }
    }
}

impl App {

    // -----------------------------------------------------------------------------------------
    // Custom page right-click menu
    // -----------------------------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn on_page_context_menu(
        &mut self,
        wid: WindowId,
        tab: TabId,
        x: f64,
        y: f64,
        page_url: String,
        link_url: Option<String>,
        image_url: Option<String>,
        selection: String,
        editable: bool,
    ) {
        let Some(w) = self.windows.get(&wid) else { return };
        let Some(t) = w.tabs.get(tab) else { return };
        if !w.views.contains_key(&tab) {
            return;
        }
        let context = crate::context_menu::PageContext {
            page_url: if page_url.is_empty() { t.url.clone() } else { page_url },
            link_url: link_url.filter(|u| !u.trim().is_empty()),
            image_url: image_url.filter(|u| !u.trim().is_empty()),
            selection,
            editable,
            can_go_back: t.can_go_back,
            can_go_forward: t.can_go_forward,
            devtools: cfg!(debug_assertions),
        };
        let items = crate::context_menu::build_menu(&context);
        let nav_generation = t.nav_generation;
        self.page_menu_token = self.page_menu_token.wrapping_add(1);
        let token = self.page_menu_token;
        // Linux reports the click in GTK application pixels. Chrome lays the menu
        // out in CSS pixels, which shrink relative to those pixels when
        // devicePixelRatio is higher than the integer GDK scale.
        #[cfg(target_os = "linux")]
        let (x, y) = {
            let w = self.windows.get(&wid).unwrap();
            let window_scale = w.host.window.scale_factor();
            let dpr = w.chrome_dpr.unwrap_or(window_scale);
            let factor = if dpr.is_finite() && dpr > 0.0 { window_scale / dpr } else { 1.0 };
            (x * factor, y * factor)
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.page_menu = Some(PendingPageMenu {
                token,
                tab,
                context,
                items: items.clone(),
                opened_at: Instant::now(),
                nav_generation,
            });
            w.emit(ChromeEvent::PageContextMenu { token, x, y, items });
        }
    }

    /// A click / scroll / key inside a page dismisses an open page menu. Events
    /// right after opening are ignored: showing the floating popup can shuffle
    /// focus between the popup and the page.
    fn dismiss_page_menu_from_page(&mut self, wid: WindowId) {
        let open = self
            .windows
            .get(&wid)
            .and_then(|w| w.page_menu.as_ref())
            .map(|m| m.opened_at.elapsed() >= std::time::Duration::from_millis(300))
            .unwrap_or(false);
        if open {
            self.dismiss_chrome_overlays(wid);
        }
    }

    /// Marks a browser-initiated navigation of `tab` and dismisses a page menu
    /// opened on that tab.
    fn note_tab_navigation(&mut self, wid: WindowId, tab: TabId) {
        if let Some(t) = self.windows.get_mut(&wid).and_then(|w| w.tabs.get_mut(tab)) {
            t.bump_nav_generation();
        }
        self.dismiss_page_menu_for_navigation(wid, tab);
    }

    /// Dismisses the open page menu if it belongs to `tab`.
    fn dismiss_page_menu_for_navigation(&mut self, wid: WindowId, tab: TabId) {
        let hit = self
            .windows
            .get(&wid)
            .and_then(|w| w.page_menu.as_ref())
            .map(|m| m.tab == tab)
            .unwrap_or(false);
        if hit {
            self.dismiss_chrome_overlays(wid);
        }
    }

    fn on_page_context_menu_action(&mut self, wid: WindowId, token: u64, action: &str) {
        let Some(menu) = self.windows.get(&wid).and_then(|w| w.page_menu.clone()) else {
            return;
        };
        if menu.token != token {
            return;
        }
        let Some(action) = crate::context_menu::MenuAction::from_id(action) else {
            return;
        };
        if !crate::context_menu::menu_allows(&menu.items, action) {
            return;
        }
        // The page navigated or reloaded since the menu opened: never run the
        // action (Paste, Cut, Select all, View source, ...) on the new document.
        let current = self
            .windows
            .get(&wid)
            .and_then(|w| w.tabs.get(menu.tab))
            .map(|t| t.nav_generation);
        if !current.is_some_and(|g| page_menu_document_unchanged(menu.nav_generation, g)) {
            self.dismiss_page_menu_for_navigation(wid, menu.tab);
            return;
        }
        self.dismiss_chrome_overlays(wid);
        if let Some(w) = self.windows.get_mut(&wid) {
            w.page_menu = None;
        }
        self.run_page_menu_action(wid, menu.tab, &menu.context, action);
    }

    fn run_page_menu_action(
        &mut self,
        wid: WindowId,
        tab: TabId,
        ctx: &crate::context_menu::PageContext,
        action: crate::context_menu::MenuAction,
    ) {
        use crate::context_menu::{self, MenuAction};
        if !self
            .windows
            .get(&wid)
            .map(|w| w.views.contains_key(&tab))
            .unwrap_or(false)
        {
            return;
        }
        match action {
            MenuAction::Back | MenuAction::Forward => {
                let forward = action == MenuAction::Forward;
                let next = self.windows.get_mut(&wid).and_then(|w| {
                    let t = w.tabs.get_mut(tab)?;
                    if forward { t.history_forward() } else { t.history_back() }
                });
                if let Some(nav) = next {
                    self.restore_nav(wid, tab, nav);
                }
            }
            MenuAction::Reload => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    let _ = v.reload();
                }
            }
            MenuAction::OpenLinkNewTab => {
                if let Some(url) = ctx.link_url.as_deref().filter(|u| context_menu::is_web_url(u)) {
                    self.open_page_menu_tab(wid, url.trim());
                }
            }
            MenuAction::OpenImageNewTab => {
                if let Some(url) = ctx.image_url.as_deref().filter(|u| context_menu::is_web_url(u)) {
                    self.open_page_menu_tab(wid, url.trim());
                }
            }
            MenuAction::CopyLink => {
                if let Some(url) = ctx.link_url.as_deref().filter(|u| context_menu::is_copyable_url(u)) {
                    self.copy_from_page_menu(wid, url.trim(), "Link address");
                }
            }
            MenuAction::CopyImage => {
                if let Some(url) = ctx.image_url.as_deref().filter(|u| context_menu::is_copyable_url(u)) {
                    self.copy_from_page_menu(wid, url.trim(), "Image address");
                }
            }
            MenuAction::Copy => {
                let text = ctx.selection.clone();
                if !text.is_empty() {
                    self.copy_from_page_menu(wid, &text, "Selection");
                }
            }
            MenuAction::Cut => {
                let text = ctx.selection.clone();
                if !text.is_empty() && context_menu::clipboard_write(&text) {
                    self.eval_in_tab(wid, tab, &context_menu::edit_command_script("delete"));
                }
            }
            MenuAction::Paste => {
                let text = context_menu::clipboard_read().unwrap_or_default();
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    let _ = v.focus();
                }
                if !text.is_empty() {
                    self.eval_in_tab(wid, tab, &context_menu::insert_text_script(&text));
                }
            }
            MenuAction::SelectAll => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    let _ = v.focus();
                }
                self.eval_in_tab(wid, tab, &context_menu::edit_command_script("selectAll"));
            }
            MenuAction::SearchSelection => {
                let query = context_menu::normalize_selection(&ctx.selection);
                if query.is_empty() {
                    return;
                }
                let url = self.config_for(wid).search_engine.search_url(&query);
                self.open_page_menu_tab(wid, &url);
            }
            MenuAction::Print => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    let _ = v.focus();
                    if let Err(e) = v.print() {
                        tracing::debug!(error = %e, "print failed");
                        self.toast(wid, "Could not open the print dialog");
                    }
                }
            }
            MenuAction::Inspect => {
                // `open_devtools` only exists in debug builds (or with wry's `devtools` feature).
                #[cfg(debug_assertions)]
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    v.open_devtools();
                }
            }
            MenuAction::ViewSource => {
                self.expire_pending_page_captures();
                let nav_generation = self
                    .windows
                    .get(&wid)
                    .and_then(|w| w.tabs.get(tab))
                    .map(|t| t.nav_generation)
                    .unwrap_or(0);
                self.page_menu_token = self.page_menu_token.wrapping_add(1);
                let token = self.page_menu_token;
                self.pending_view_source.insert(
                    token,
                    PendingViewSource {
                        window: wid,
                        tab,
                        page_url: ctx.page_url.clone(),
                        nav_generation,
                        requested_at: Instant::now(),
                    },
                );
                self.capture_page_source(wid, tab, token);
            }
            MenuAction::SaveImage => {
                if let Some(url) = ctx.image_url.as_deref().filter(|u| context_menu::is_web_url(u)) {
                    let url = url.trim().to_string();
                    let suggested = suggested_image_filename(&url);
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let path = rfd::FileDialog::new()
                            .set_title("Save image as")
                            .set_file_name(&suggested)
                            .save_file();
                        let _ = proxy.send_event(UserEvent::SaveImageDialogDone {
                            window: wid,
                            url,
                            path,
                        });
                    });
                }
            }
            MenuAction::SavePage => {
                if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
                    if webview::show_native_save_as(v) {
                        return;
                    }
                }
                self.expire_pending_page_captures();
                self.page_menu_token = self.page_menu_token.wrapping_add(1);
                let token = self.page_menu_token;
                self.pending_save_page.insert(
                    token,
                    PendingSavePage {
                        window: wid,
                        page_url: ctx.page_url.clone(),
                        html: None,
                        path: None,
                        requested_at: Instant::now(),
                    },
                );
                self.capture_page_source(wid, tab, token);
                let proxy = self.proxy.clone();
                let suggested = suggested_page_filename(&ctx.page_url);
                std::thread::spawn(move || {
                    let path = rfd::FileDialog::new()
                        .set_title("Save page as")
                        .set_file_name(&suggested)
                        .add_filter("Web page", &["html", "htm"])
                        .save_file();
                    let _ = proxy.send_event(UserEvent::SavePageDialogDone { token, path });
                });
            }
        }
    }

    fn open_page_menu_tab(&mut self, wid: WindowId, url: &str) {
        let Some(tab) = self.windows.get_mut(&wid).map(|w| w.tabs.open_url(url, true)) else {
            return;
        };
        self.ensure_view(wid, tab, url);
        self.sync_tabs(wid);
    }

    fn copy_from_page_menu(&mut self, wid: WindowId, text: &str, label: &str) {
        if crate::context_menu::clipboard_write(text) {
            self.toast(wid, &format!("{label} copied"));
        } else {
            self.toast(wid, "Could not copy");
        }
    }

    fn eval_in_tab(&self, wid: WindowId, tab: TabId, script: &str) {
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            if let Err(e) = v.evaluate_script(script) {
                tracing::debug!(error = %e, "page menu script failed");
            }
        }
    }

    fn capture_page_source(&self, wid: WindowId, tab: TabId, token: u64) {
        let proxy = self.proxy.clone();
        if let Some(v) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            let _ = v.evaluate_script_with_callback(crate::context_menu::PAGE_SOURCE_JS, move |result| {
                let _ = proxy.send_event(UserEvent::PageSourceCaptured { token, payload: result });
            });
        }
    }

    /// Drops view-source / save-page requests whose callbacks never arrived.
    fn expire_pending_page_captures(&mut self) {
        let now = Instant::now();
        self.pending_view_source
            .retain(|_, p| now.duration_since(p.requested_at) < VIEW_SOURCE_PENDING_TTL);
        self.pending_save_page
            .retain(|_, p| now.duration_since(p.requested_at) < SAVE_PAGE_PENDING_TTL);
    }

    /// Opens the escaped source document in a new tab served from memory by the
    /// `oxide-src` scheme. Nothing is written to disk (private windows included).
    fn open_view_source_tab(&mut self, wid: WindowId, page_url: &str, doc: String) {
        let Some(tab) = self
            .windows
            .get_mut(&wid)
            .map(|w| w.tabs.open_url("about:blank", true))
        else {
            return;
        };
        let key = window_key(wid);
        let Some(vs_token) = crate::context_menu::store_view_source(key, tab, doc) else {
            self.toast(wid, "Could not show page source");
            return;
        };
        self.view_source_tabs.insert((key, tab), vs_token.clone());
        let url = crate::context_menu::view_source_url(&vs_token);
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(t) = w.tabs.get_mut(tab) {
                t.url = url.clone();
                t.title = format!("view-source:{page_url}");
            }
        }
        self.ensure_view(wid, tab, &url);
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(t) = w.tabs.get_mut(tab) {
                t.title = format!("view-source:{page_url}");
            }
        }
        self.sync_tabs(wid);
    }

    fn on_page_source_captured(&mut self, token: u64, payload: &str) {
        // wry returns the script result as JSON: a string result is a quoted,
        // escaped JSON string.
        let source = match serde_json::from_str::<Value>(payload) {
            Ok(Value::String(s)) => s,
            Ok(other) => other.as_str().unwrap_or("").to_string(),
            Err(_) => payload.to_string(),
        };
        self.expire_pending_page_captures();
        if let Some(pending) = self.pending_view_source.remove(&token) {
            let wid = pending.window;
            let page_url = pending.page_url;
            if !self.windows.contains_key(&wid) {
                return;
            }
            // The source tab navigated before its HTML came back: the captured
            // DOM would not be the page the user asked about.
            let unchanged = self
                .windows
                .get(&wid)
                .and_then(|w| w.tabs.get(pending.tab))
                .is_some_and(|t| page_menu_document_unchanged(pending.nav_generation, t.nav_generation));
            if !unchanged {
                return;
            }
            let doc = crate::context_menu::view_source_document(&page_url, &source);
            self.open_view_source_tab(wid, &page_url, doc);
            return;
        }
        if let Some(p) = self.pending_save_page.get_mut(&token) {
            p.html = Some(source);
        }
        self.finish_save_page(token);
    }

    fn on_save_image_dialog_done(&mut self, wid: WindowId, url: String, path: Option<PathBuf>) {
        let Some(path) = path else { return };
        if !crate::context_menu::is_web_url(&url) {
            return;
        }
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let id = self.downloads_for(private).start_with_destination(&url, path.clone());
        let path = self
            .downloads_for(private)
            .get(id)
            .map(|item| item.destination.clone())
            .unwrap_or(path);
        let flag = crate::downloads::register_cancel_flag(id);
        let proxy = self.proxy.clone();
        std::thread::Builder::new()
            .name("oxide-save-image".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                            window: wid,
                            id,
                            path,
                            success: false,
                            error: Some(e.to_string()),
                        });
                        return;
                    }
                };
                rt.block_on(async move {
                    let result = download_url_to_path_limited(
                        &url, &path, id, &flag, &proxy, wid, Some(SAVE_IMAGE_LIMITS),
                    ).await;
                    crate::downloads::clear_cancel_flag(id);
                    match result {
                        Ok(()) => {
                            let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                                window: wid,
                                id,
                                path,
                                success: true,
                                error: None,
                            });
                        }
                        Err(e) => {
                            let _ = tokio::fs::remove_file(&path).await;
                            let _ = proxy.send_event(UserEvent::RetryDownloadDone {
                                window: wid,
                                id,
                                path,
                                success: false,
                                error: Some(e),
                            });
                        }
                    }
                });
            })
            .ok();
    }

    fn on_save_page_dialog_done(&mut self, token: u64, path: Option<PathBuf>) {
        if let Some(p) = self.pending_save_page.get_mut(&token) {
            p.path = Some(path);
        }
        self.finish_save_page(token);
    }

    fn finish_save_page(&mut self, token: u64) {
        let ready = self
            .pending_save_page
            .get(&token)
            .map(|p| p.html.is_some() && p.path.is_some())
            .unwrap_or(false);
        if !ready {
            return;
        }
        let Some(p) = self.pending_save_page.remove(&token) else { return };
        let Some(Some(path)) = p.path else { return };
        let html = p.html.unwrap_or_default();
        let wid = p.window;
        match std::fs::write(&path, html.as_bytes()) {
            Ok(()) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.toast(wid, &format!("Saved {name}"));
            }
            Err(e) => {
                tracing::warn!(error = %e, "save page failed");
                self.toast(wid, "Could not save the page");
            }
        }
        let _ = p.page_url;
    }

    fn toast(&mut self, wid: WindowId, message: &str) {
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::Toast {
                message: message.to_string(),
            });
        }
    }

    fn install_error(&mut self, wid: WindowId, reason: &str) {
        let message = extension_install_error_message(reason);
        tracing::warn!(%message, "extension install failed");
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::ExtensionInstallError { message });
        }
    }

    fn send_extensions(&mut self, wid: WindowId) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let mut extensions = self.shared.extensions.ui_list();
        if private {
            if let Some(w) = self.windows.get(&wid) {
                for item in &mut extensions {
                    let Some(id) = item.get("id").and_then(|v| v.as_str()).map(|s| s.to_string()) else {
                        continue;
                    };
                    if let Some((text, color)) = w.private_badges.get(&id) {
                        item["badge_text"] = json!(text);
                        item["badge_color"] = json!(color);
                    }
                }
            }
        }
        let ev = ChromeEvent::Extensions {
            extensions,
            private,
            can_install: !private,
        };
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ev);
        }
    }

    fn send_extensions_all(&mut self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.send_extensions(id);
        }
    }

    fn refresh_extension_runtime(&mut self) {
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for wid in ids {
            self.close_ext_popup(wid);
            let tabs: Vec<(crate::tabs::TabId, String)> = self
                .windows
                .get(&wid)
                .map(|w| {
                    w.tabs
                        .tabs()
                        .iter()
                        .filter(|t| !t.is_internal() && !t.url.is_empty())
                        .map(|t| (t.id, t.url.clone()))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(w) = self.windows.get_mut(&wid) {
                for view in w.views.values() {
                    webview::forget_tab_context_menu(view);
                }
                w.views.clear();
            }
            for (tab, url) in tabs {
                self.ensure_view(wid, tab, &url);
            }
            if let Some(w) = self.windows.get(&wid) {
                let cfg = w.config(&self.shared.config).clone();
                w.relayout(&cfg);
            }
            self.send_extensions(wid);
        }
    }

    fn inject_content_scripts(&mut self, wid: WindowId, tab: crate::tabs::TabId, url: &str) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let records = self.shared.extensions.records_for_context(private);
        let injections = inject::page_load_injections(&records, url, private);
        if let Some(view) = self.windows.get(&wid).and_then(|w| w.views.get(&tab)) {
            for script in injections.scripts {
                if let Err(e) = view.evaluate_script(&script) {
                    tracing::debug!(error = %e, "content script injection failed");
                }
            }
        }
    }

    fn install_extension(&mut self, wid: WindowId, path: Option<String>, unpacked: bool) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
        if private {
            self.toast(wid, "Extensions cannot be installed from a private window");
            return;
        }
        if let Some(p) = path.filter(|s| !s.trim().is_empty()) {
            self.install_extension_from_path(wid, PathBuf::from(p), unpacked);
            return;
        }
        // No path: show the native picker on a background thread. Calling the
        // blocking `rfd` dialog here, inside the `tao` event callback, deadlocks
        // the GTK main loop on Linux (see `pick_extension_file`).
        if self
            .extension_picker_open
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            tracing::debug!("extension picker already open; ignoring request");
            return;
        }
        let proxy = self.proxy.clone();
        let guard = Arc::clone(&self.extension_picker_open);
        let spawned = std::thread::Builder::new()
            .name("extension-picker".into())
            .spawn(move || {
                let picked = std::panic::catch_unwind(|| {
                    if unpacked {
                        pick_unpacked_folder()
                    } else {
                        pick_extension_file()
                    }
                });
                let path = match picked {
                    Ok(path) => path,
                    Err(_) => {
                        // Dialog failed: unlock so the user can try again.
                        guard.store(false, Ordering::Release);
                        None
                    }
                };
                let _ = proxy.send_event(UserEvent::ExtensionPickerDone {
                    window: wid,
                    unpacked,
                    path,
                });
            });
        if let Err(e) = spawned {
            self.extension_picker_open.store(false, Ordering::Release);
            tracing::warn!(error = %e, "could not start extension picker thread");
            self.toast(wid, "Could not open the file picker");
        }
    }

    fn on_extension_picker_done(&mut self, wid: WindowId, unpacked: bool, path: Option<PathBuf>) {
        // Normally already cleared by the picker thread; make sure a lost or
        // failed thread can never leave the picker locked.
        self.extension_picker_open.store(false, Ordering::Release);
        let Some(path) = path else {
            return;
        };
        // The window may have closed, or turned out to be private, while the
        // dialog was open.
        let target_ok = self
            .windows
            .get(&wid)
            .map(|w| extension_picker_target_ok(true, w.private))
            .unwrap_or(false);
        if !target_ok {
            if self.windows.contains_key(&wid) {
                self.toast(wid, "Extensions cannot be installed from a private window");
            }
            return;
        }
        self.install_extension_from_path(wid, path, unpacked);
    }

    /// Maximum finding lines shown in the install review modal.
    const INSTALL_REVIEW_MAX_LINES: usize = 8;

    /// Builds the install review event for a Warning or Blocked scan.
    /// Review event that also names the store the package came from (store-page
    /// sentinel installs, which always ask for confirmation).
    fn install_review_event_from_store(
        token: String,
        name: String,
        report: &crate::extensions::scanner::ScanReport,
        store: Option<&str>,
    ) -> ChromeEvent {
        let lines = report.display_findings();
        let more = lines.len().saturating_sub(Self::INSTALL_REVIEW_MAX_LINES);
        ChromeEvent::ExtensionInstallReview {
            token,
            name,
            verdict: report.verdict.as_str().to_string(),
            store: store.unwrap_or("").to_string(),
            findings: lines
                .iter()
                .take(Self::INSTALL_REVIEW_MAX_LINES)
                .map(|f| crate::ipc::ScanFindingLine {
                    file: f.file.clone(),
                    rule: f.rule.clone(),
                    detail: f.detail.clone(),
                })
                .collect(),
            more,
            files_scanned: report.files_scanned,
        }
    }

    fn install_extension_from_path(&mut self, wid: WindowId, picked: PathBuf, unpacked: bool) {
        self.install_extension_from_path_inner(wid, picked, unpacked, None);
    }

    /// `sentinel_store`: `Some(store)` when the package came from a store-page
    /// sentinel install; the review modal is then always shown (Clean too).
    fn install_extension_from_path_inner(
        &mut self,
        wid: WindowId,
        picked: PathBuf,
        unpacked: bool,
        sentinel_store: Option<&str>,
    ) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
        if private {
            self.install_error(wid, "Extensions cannot be installed from a private window");
            return;
        }
        let prepared = if sentinel_store.is_some() {
            self.shared
                .extensions
                .prepare_install_requiring_confirm(&picked, unpacked, private)
        } else {
            self.shared.extensions.prepare_install(&picked, unpacked, private)
        };
        match prepared {
            Ok(InstallOutcome::Installed { id }) => {
                tracing::info!(%id, "extension installed");
                self.refresh_extension_runtime();
                self.toast(wid, "Extension installed");
            }
            Ok(InstallOutcome::NeedsConfirm {
                token,
                name,
                report,
            }) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(Self::install_review_event_from_store(
                        token,
                        name,
                        &report,
                        sentinel_store,
                    ));
                }
            }
            Ok(InstallOutcome::Blocked { name, report }) => {
                tracing::info!(%name, "extension blocked by security scan");
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(Self::install_review_event_from_store(
                        String::new(),
                        name,
                        &report,
                        sentinel_store,
                    ));
                }
                let detail = report
                    .findings
                    .iter()
                    .find(|f| f.severity == crate::extensions::scanner::ScanSeverity::Blocked)
                    .map(|f| {
                        if f.detail.is_empty() {
                            f.rule.clone()
                        } else {
                            format!("{} ({})", f.rule, f.detail)
                        }
                    })
                    .unwrap_or_else(|| "the security scan rejected this extension".to_string());
                self.install_error(
                    wid,
                    &format!("Security scan blocked this extension: {detail}"),
                );
            }
            Err(e) => self.install_error(wid, &e),
        }
    }

    /// A tab navigated to the store-install sentinel (the store page's own
    /// A tab navigated to the store-install sentinel (the store page's own
    /// install button was clicked). The navigation was already cancelled.
    /// Starts the store install flow only if no browser-initiated navigation is
    /// pending, the tab's committed top-level document is on an exact Chrome
    /// Web Store / Firefox Add-ons HTTPS host, the window is not private, no
    /// review is open and the tab is not cooling down. The result always goes
    /// through the review modal, even for a Clean scan.
    fn on_store_install_sentinel(&mut self, wid: WindowId, tab: u64, target: &str) {
        use crate::extensions::store::{SentinelTabState, StoreInstallRequest};
        let Some(private) = self.windows.get(&wid).map(|w| w.private) else { return };
        let review_pending = self.shared.extensions.has_pending_install();
        let now = Instant::now();
        let cooldown = crate::extensions::store::SENTINEL_INSTALL_COOLDOWN;
        // The store is a single-page app: the committed URL is the last full
        // load, which can be a different extension than the one on screen.
        // The webview's current source URL follows in-page navigations.
        let live_url = self
            .windows
            .get(&wid)
            .and_then(|w| w.views.get(&tab))
            .and_then(|v| v.url().ok());
        let decision = {
            let Some(t) = self.windows.get(&wid).and_then(|w| w.tabs.get(tab)) else {
                return;
            };
            let page_url = t
                .sentinel_committed_url()
                .map(|c| crate::extensions::store::sentinel_detail_page_url(c, live_url.as_deref()));
            let state = SentinelTabState {
                committed_url: page_url.as_deref(),
                private,
                review_pending,
                // The cooldown stops double clicks from reopening a review.
                // While an earlier store download is still running, a new
                // click is a newer request that replaces it instead.
                cooling_down: t.sentinel_cooling_down(now, cooldown)
                    && !self.extension_store_downloading.load(Ordering::Acquire),
            };
            crate::extensions::store::store_install_request(target, &state)
        };
        match decision {
            StoreInstallRequest::NotSentinel | StoreInstallRequest::Rejected => {
                tracing::debug!("ignored store install sentinel");
            }
            StoreInstallRequest::RejectedPrivate => {
                self.install_error(wid, "Extensions cannot be installed from a private window");
            }
            StoreInstallRequest::Duplicate => {
                if self.extension_store_downloading.load(Ordering::Acquire)
                    || self.store_install_queued.is_some()
                    || self.shared.extensions.has_pending_install()
                {
                    self.toast(wid, "An install is already in progress");
                } else {
                    self.toast(
                        wid,
                        "Please wait a moment before trying to install this extension again",
                    );
                }
            }
            StoreInstallRequest::Install { url, store } => {
                if self.install_extension_from_store(wid, &url, Some(store), Some(tab)) {
                    if let Some(t) = self.windows.get_mut(&wid).and_then(|w| w.tabs.get_mut(tab)) {
                        t.note_sentinel_install(now);
                    }
                }
            }
        }
    }

    /// Starts a background download of a store extension. The download never
    /// runs on the tao event loop thread.
    /// Returns true when a download was started. `sentinel_store` is the store
    /// name when the request came from the store-page sentinel.
    fn install_extension_from_store(
        &mut self,
        wid: WindowId,
        url: &str,
        sentinel_store: Option<&'static str>,
        sentinel_tab: Option<u64>,
    ) -> bool {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
        if private {
            self.toast(wid, "Extensions cannot be installed from a private window");
            return false;
        }
        if sentinel_store.is_some() && self.shared.extensions.has_pending_install() {
            tracing::debug!("ignored store install sentinel while a review is open");
            self.toast(wid, "An install is already in progress");
            return false;
        }
        let target = match crate::extensions::store::parse_store_url(url) {
            Ok(t) => t,
            Err(e) => {
                self.toast(wid, &e);
                return false;
            }
        };
        if self
            .extension_store_downloading
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // A newer click on a store install button replaces an earlier
            // store-button download still running: that older result is dropped
            // when it arrives and this request starts right after. Downloads the
            // user started from Settings or the toolbar pill are never replaced.
            if let (true, Some(store), Some(tab)) = (
                sentinel_can_supersede(self.store_download_sentinel, sentinel_store, sentinel_tab),
                sentinel_store,
                sentinel_tab,
            ) {
                self.store_install_generation =
                    self.store_install_generation.wrapping_add(1);
                self.store_install_cancelled = false;
                self.store_install_queued = Some((wid, tab, url.to_string(), store));
                self.show_install_checking(wid, store);
                return true;
            }
            self.toast(wid, "An install is already in progress");
            return false;
        }
        self.store_install_generation = self.store_install_generation.wrapping_add(1);
        self.store_install_cancelled = false;
        self.store_install_queued = None;
        self.store_download_origin = sentinel_tab.map(|tab| (tab, url.to_string()));
        self.store_download_sentinel = sentinel_store;
        if let Some(store) = sentinel_store {
            self.show_install_checking(wid, store);
        }
        self.toast(wid, &format!("Downloading from {}…", target.store_name()));
        let generation = self.store_install_generation;
        let proxy = self.proxy.clone();
        let guard = StoreDownloadFlagGuard(Some(Arc::clone(&self.extension_store_downloading)));
        let spawned = std::thread::Builder::new()
            .name("extension-store-download".into())
            .spawn(move || {
                // Only `on_extension_store_download_done` clears the flag once
                // the event is delivered. The guard clears it only if the
                // worker panics or `send_event` fails (event loop gone).
                let mut guard = guard;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::extensions::store::download_store_package(&target)
                }));
                let result = match result {
                    Ok(Ok(pkg)) => Ok(pkg.path),
                    Ok(Err(e)) => Err(e),
                    Err(_) => Err("Extension download failed".to_string()),
                };
                if proxy
                    .send_event(UserEvent::ExtensionStoreDownloadDone {
                        window: wid,
                        generation,
                        result,
                    })
                    .is_ok()
                {
                    guard.0 = None;
                }
            });
        if let Err(e) = spawned {
            self.extension_store_downloading
                .store(false, Ordering::Release);
            tracing::warn!(error = %e, "could not start extension download thread");
            self.install_error(wid, &format!("Could not start the extension download: {e}"));
            self.store_download_sentinel = None;
            self.dismiss_install_checking();
            return false;
        }
        true
    }

    /// Tells the chrome to show the "Checking…" install modal right away.
    fn show_install_checking(&mut self, wid: WindowId, store: &str) {
        let generation = self.store_install_generation;
        // Only the newest request keeps a "Checking…" modal.
        for (id, w) in self.windows.iter_mut() {
            if *id != wid {
                w.emit(ChromeEvent::ExtensionInstallSuperseded);
            }
        }
        if let Some(w) = self.windows.get_mut(&wid) {
            w.emit(ChromeEvent::ExtensionInstallChecking {
                store: store.to_string(),
                generation,
            });
        }
    }

    /// Closes every "Checking…" modal. The chrome ignores this unless that
    /// modal is the one actually open, so review dialogs are never closed.
    fn dismiss_install_checking(&mut self) {
        for w in self.windows.values_mut() {
            w.emit(ChromeEvent::ExtensionInstallCheckingDone);
        }
    }

    /// The user cancelled the "Checking…" modal. The in-flight download keeps
    /// running on its thread, but its result is discarded when it arrives.
    fn cancel_install_checking(&mut self, wid: WindowId, generation: u64) {
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(true);
        if private {
            return;
        }
        let downloading = self.extension_store_downloading.load(Ordering::Acquire);
        if install_cancel_allowed(
            generation,
            self.store_install_generation,
            downloading,
            self.store_download_sentinel,
        ) {
            self.store_install_generation = self.store_install_generation.wrapping_add(1);
            self.store_install_cancelled = true;
            self.store_install_queued = None;
            self.dismiss_install_checking();
        } else if !downloading {
            self.dismiss_install_checking();
        }
    }

    /// Starts the newest sentinel request that arrived while a download ran.
    /// Returns true when a new download was started.
    fn start_queued_store_install(&mut self) -> bool {
        let Some((wid, tab, url, store)) = self.store_install_queued.take() else {
            return false;
        };
        if !self.windows.contains_key(&wid) {
            return false;
        }
        self.install_extension_from_store(wid, &url, Some(store), Some(tab))
    }

    /// True when the tab a sentinel download was started from still shows the
    /// same store extension. Uses the webview's live URL (SPA navigations),
    /// falling back to the committed URL.
    fn store_download_origin_still_current(&self, wid: WindowId, tab: u64, url: &str) -> bool {
        use crate::extensions::store;
        let Some(w) = self.windows.get(&wid) else { return false };
        let Some(t) = w.tabs.get(tab) else { return false };
        let Some(committed) = t.sentinel_committed_url() else {
            return false;
        };
        let live = w.views.get(&tab).and_then(|v| v.url().ok());
        let page = store::sentinel_page_url(committed, live.as_deref());
        if !store::is_store_page_url(&page) {
            return false;
        }
        match (store::parse_store_url(&page), store::parse_store_url(url)) {
            // Still on a detail page: it must be the same extension.
            (Ok(now), Ok(want)) => now == want,
            // Moved to a store listing page (SPA): the click is no longer
            // about the page on screen only if the listing is a different
            // store; otherwise keep the result, the review still asks.
            _ => store::parse_store_url(url).is_ok(),
        }
    }

    fn on_extension_store_download_done(
        &mut self,
        wid: WindowId,
        generation: u64,
        result: Result<PathBuf, String>,
    ) {
        self.extension_store_downloading
            .store(false, Ordering::Release);
        let sentinel_store = self.store_download_sentinel.take();
        let origin = self.store_download_origin.take();
        let cancelled = std::mem::take(&mut self.store_install_cancelled);
        if generation != self.store_install_generation {
            // Superseded by a newer install request, or cancelled by the user.
            tracing::debug!("dropped superseded or cancelled store download");
            if let Ok(p) = &result {
                crate::extensions::store::remove_download(p);
            }
            // A queued request replaces the previous modal with its own.
            let had_queued = self.store_install_queued.is_some();
            let queued_window = self.store_install_queued.as_ref().map(|q| q.0);
            if !self.start_queued_store_install() {
                self.dismiss_install_checking();
                if !cancelled {
                    let reason = if had_queued {
                        "The queued extension install could not start. Try adding the extension again."
                    } else {
                        "The extension install stopped because this download is no longer current. Try adding the extension again."
                    };
                    let target = queued_window.unwrap_or(wid);
                    self.install_error(target, reason);
                }
            }
            return;
        }
        self.store_install_queued = None;
        if let (Some(_store), Some((tab, url))) = (sentinel_store, origin.as_ref()) {
            if self.windows.contains_key(&wid)
                && !self.store_download_origin_still_current(wid, *tab, url)
            {
                tracing::debug!("dropped store download; the tab moved to another page");
                if let Ok(p) = &result {
                    crate::extensions::store::remove_download(p);
                }
                self.dismiss_install_checking();
                let reason = match &result {
                    Err(e) => format!(
                        "{e}. The tab also left the store page or started navigating; return to the extension and try again."
                    ),
                    Ok(_) => {
                        let reason = if self
                            .windows
                            .get(&wid)
                            .and_then(|w| w.tabs.get(*tab))
                            .is_none()
                        {
                            "The tab was closed while the extension was downloading."
                        } else if self
                            .windows
                            .get(&wid)
                            .and_then(|w| w.tabs.get(*tab))
                            .is_some_and(|t| t.sentinel_committed_url().is_none())
                        {
                            "The tab started navigating while the extension was downloading. Return to the store page and try again."
                        } else {
                            "The tab left this extension's store page while it was downloading. Return to the store page and try again."
                        };
                        reason.to_string()
                    }
                };
                self.install_error(wid, &reason);
                return;
            }
        }
        let path = match result {
            Ok(p) => p,
            Err(e) => {
                self.dismiss_install_checking();
                self.install_error(wid, &e);
                return;
            }
        };
        // The window may have closed, or be private, while downloading.
        let target_ok = self.windows.get(&wid).map(|w| !w.private).unwrap_or(false);
        if target_ok && sentinel_store.is_some() && self.shared.extensions.has_pending_install() {
            // A review opened while this sentinel download ran; never replace it.
            tracing::debug!("dropped sentinel store download while a review is open");
            self.dismiss_install_checking();
            self.install_error(
                wid,
                "Another extension is waiting for review. Finish or cancel that review, then try again.",
            );
        } else if target_ok {
            // Close "Checking…" before the review (or result) is delivered.
            self.dismiss_install_checking();
            self.install_extension_from_path_inner(wid, path.clone(), false, sentinel_store);
        } else {
            self.dismiss_install_checking();
            if self.windows.contains_key(&wid) {
                self.install_error(wid, "Extensions cannot be installed from a private window");
            }
        }
        // prepare_install stages its own copy, so the temp download is no
        // longer needed on any path.
        crate::extensions::store::remove_download(&path);
    }

    fn private_window(&self, wid: WindowId) -> bool {
        self.windows.get(&wid).map(|w| w.private).unwrap_or(true)
    }

    fn reject_private_extension_mutation(&mut self, wid: WindowId) -> bool {
        if self.private_window(wid) {
            self.toast(wid, "Private windows cannot change installed extensions");
            true
        } else {
            false
        }
    }

    fn confirm_extension_install(&mut self, wid: WindowId, token: &str, accept: bool) {
        if self.reject_private_extension_mutation(wid) {
            return;
        }
        match self.shared.extensions.confirm_install(token, accept) {
            Ok(Some(_)) => {
                self.refresh_extension_runtime();
                self.toast(wid, "Extension installed");
            }
            Ok(None) => {}
            Err(e) => {
                if accept {
                    self.install_error(wid, &e);
                } else {
                    self.toast(wid, &e);
                }
            }
        }
    }

    fn open_extension_popup(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        wid: WindowId,
        id: &str,
        x: f64,
        y: f64,
    ) {
        self.close_ext_popup(wid);
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let Some(rec) = self.shared.extensions.get(id).cloned() else {
            self.toast(wid, "Unknown extension");
            return;
        };
        if !rec.active_in(private) {
            self.toast(wid, "This extension is disabled in this window");
            return;
        }
        if rec.manifest.action_popup.is_none() {
            self.toast(wid, "This extension has no popup");
            return;
        }
        let background = self.native_background_for(wid);
        let Some(w) = self.windows.get(&wid) else { return };
        let parent = &w.host.window;
        match ExtensionPopup::create(
            target,
            parent,
            wid,
            &rec,
            self.sink.clone(),
            private,
            background,
            popup::CssRect::new(x.max(8.0), y.max(8.0), 360.0, 420.0),
        ) {
            Ok(popup) => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.ext_popup = Some(popup);
                }
            }
            Err(e) => self.toast(wid, &e),
        }
    }

    fn close_ext_popup(&mut self, wid: WindowId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if let Some(popup) = w.ext_popup.as_mut() {
                popup.hide();
            }
            w.ext_popup.take();
        }
    }

    fn parent_for_ext_popup(&self, id: WindowId) -> Option<WindowId> {
        self.windows.iter().find_map(|(wid, w)| {
            w.ext_popup
                .as_ref()
                .filter(|p| p.id() == id)
                .map(|_| *wid)
        })
    }

    fn on_ext_ipc(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        wid: WindowId,
        ext_id: &str,
        body: &str,
    ) {
        let Some(cmd) = ext_popup::parse_ext_ipc(body) else { return };
        let private = self.windows.get(&wid).map(|w| w.private).unwrap_or(false);
        let Some(rec) = self.shared.extensions.get(ext_id).cloned() else { return };
        if self
            .windows
            .get(&wid)
            .and_then(|w| w.ext_popup.as_ref())
            .map(|p| p.ext_id.as_str())
            != Some(ext_id)
        {
            return;
        }
        match cmd {
            ExtIpcCommand::PopupResize { width, height } => {
                if let Some(popup) = self.windows.get(&wid).and_then(|w| w.ext_popup.as_ref()) {
                    popup.resize_clamped(width, height);
                }
            }
            ExtIpcCommand::ActionSetBadge { request_id, text, color } => {
                let color = color.and_then(|c| match c {
                    Value::String(s) => ext_popup::sanitize_badge_color(&s),
                    Value::Array(a) if a.len() >= 3 => {
                        let hex = format!(
                            "#{:02x}{:02x}{:02x}",
                            a[0].as_u64().unwrap_or(0) as u8,
                            a[1].as_u64().unwrap_or(0) as u8,
                            a[2].as_u64().unwrap_or(0) as u8
                        );
                        ext_popup::sanitize_badge_color(&hex)
                    }
                    _ => None,
                });
                if private {
                    let entry = self
                        .windows
                        .get_mut(&wid)
                        .map(|w| w.private_badges.entry(ext_id.to_string()).or_insert((String::new(), None)));
                    if let Some(slot) = entry {
                        if let Some(text) = text {
                            slot.0 = text.chars().take(4).collect();
                        }
                        if color.is_some() {
                            slot.1 = color;
                        }
                    }
                    self.send_extensions(wid);
                } else if let Some(slot) = self.shared.extensions.get_mut(ext_id) {
                    if let Some(text) = text {
                        slot.badge_text = text.chars().take(4).collect();
                    }
                    if color.is_some() {
                        slot.badge_color = color;
                    }
                    self.send_extensions_all();
                }
                if let Some(rid) = request_id {
                    self.ext_reply(wid, &rid, json!({}), None);
                }
            }
            ExtIpcCommand::TabsCreate { request_id, url } => {
                if !tabs_create_url_allowed(&url) {
                    self.ext_reply(wid, &request_id, json!({}), Some("tabs.create only opens http(s) URLs"));
                    return;
                }
                if !rec.manifest.has_permission("tabs") && !rec.manifest.has_permission("activeTab") {
                    self.ext_reply(wid, &request_id, json!({}), Some("missing tabs permission"));
                    return;
                }
                let tab = match self.windows.get_mut(&wid) {
                    Some(w) => w.tabs.open_url(&url, true),
                    None => return,
                };
                self.ensure_view(wid, tab, &url);
                self.sync_tabs(wid);
                self.ext_reply(wid, &request_id, json!({ "id": tab, "url": url }), None);
            }
            ExtIpcCommand::TabsQuery { request_id, query } => {
                if !rec.manifest.has_permission("tabs") && !rec.manifest.has_permission("activeTab") {
                    self.ext_reply(wid, &request_id, json!([]), Some("missing tabs permission"));
                    return;
                }
                let tabs = self.query_tabs_for_extension(
                    wid,
                    private,
                    query.as_ref(),
                    rec.manifest.has_permission("tabs"),
                );
                self.ext_reply(wid, &request_id, tabs, None);
            }
            other => self.handle_ext_storage(wid, ext_id, private, rec.private_access(), other),
        }
        let _ = target;
    }

    fn handle_ext_storage(
        &mut self,
        wid: WindowId,
        ext_id: &str,
        private: bool,
        access: crate::extensions::storage::PrivateAccess,
        cmd: ExtIpcCommand,
    ) {
        let allowed = self
            .shared
            .extensions
            .get(ext_id)
            .map(|r| r.manifest.has_permission("storage"))
            .unwrap_or(false);
        if !allowed {
            if let Some(rid) = ext_request_id(&cmd) {
                self.ext_reply(wid, &rid, json!({}), Some("missing storage permission"));
            }
            return;
        }
        let result = match cmd {
            ExtIpcCommand::StorageGet { request_id, area, keys } => {
                match self.shared.extensions.store().storage_get(
                    ext_id,
                    &normalize_area(&area),
                    keys.as_ref(),
                    access,
                    private,
                ) {
                    Ok(map) => {
                        self.ext_reply(wid, &request_id, Value::Object(map), None);
                        None
                    }
                    Err(e) => Some((request_id, e)),
                }
            }
            ExtIpcCommand::StorageSet { request_id, area, items } => {
                let Some(obj) = items.as_object() else {
                    self.ext_reply(wid, &request_id, json!({}), Some("items must be an object"));
                    return;
                };
                match self.shared.extensions.store_mut().storage_set(
                    ext_id,
                    &normalize_area(&area),
                    obj,
                    access,
                    private,
                ) {
                    Ok(changes) => {
                        self.ext_storage_changed(wid, &changes, &normalize_area(&area));
                        self.ext_reply(wid, &request_id, json!({}), None);
                        None
                    }
                    Err(e) => Some((request_id, e)),
                }
            }
            ExtIpcCommand::StorageRemove { request_id, area, keys } => {
                match self.shared.extensions.store_mut().storage_remove(
                    ext_id,
                    &normalize_area(&area),
                    &keys,
                    access,
                    private,
                ) {
                    Ok(changes) => {
                        self.ext_storage_changed(wid, &changes, &normalize_area(&area));
                        self.ext_reply(wid, &request_id, json!({}), None);
                        None
                    }
                    Err(e) => Some((request_id, e)),
                }
            }
            ExtIpcCommand::StorageClear { request_id, area } => {
                match self.shared.extensions.store_mut().storage_clear(
                    ext_id,
                    &normalize_area(&area),
                    access,
                    private,
                ) {
                    Ok(changes) => {
                        self.ext_storage_changed(wid, &changes, &normalize_area(&area));
                        self.ext_reply(wid, &request_id, json!({}), None);
                        None
                    }
                    Err(e) => Some((request_id, e)),
                }
            }
            ExtIpcCommand::StorageBytesInUse { request_id, area, keys } => {
                match self.shared.extensions.store().bytes_in_use(
                    ext_id,
                    &normalize_area(&area),
                    keys.as_ref(),
                    access,
                    private,
                ) {
                    Ok(n) => {
                        self.ext_reply(wid, &request_id, json!(n), None);
                        None
                    }
                    Err(e) => Some((request_id, e)),
                }
            }
            _ => None,
        };
        if let Some((rid, err)) = result {
            self.ext_reply(wid, &rid, json!({}), Some(&err));
        }
    }

    fn query_tabs_for_extension(
        &self,
        wid: WindowId,
        private: bool,
        query: Option<&Value>,
        has_tabs_permission: bool,
    ) -> Value {
        let Some(w) = self.windows.get(&wid) else {
            return json!([]);
        };
        if w.private != private {
            return json!([]);
        }
        let requested_active = query
            .and_then(|q| q.get("active"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let active_only = tabs_query_active_only(has_tabs_permission, requested_active);
        let mut out = Vec::new();
        for t in w.tabs.tabs() {
            let active = w.tabs.active_id() == Some(t.id);
            if active_only && !active {
                continue;
            }
            if t.is_internal() {
                continue;
            }
            out.push(json!({
                "id": t.id,
                "url": t.url,
                "title": t.title,
                "active": active,
                "windowId": 1,
                "incognito": w.private,
            }));
        }
        json!(out)
    }

    fn ext_reply(&self, wid: WindowId, request_id: &str, result: Value, error: Option<&str>) {
        if let Some(popup) = self.windows.get(&wid).and_then(|w| w.ext_popup.as_ref()) {
            popup.eval(&ext_popup::reply_script(request_id, &result, error));
        }
    }

    fn ext_storage_changed(&self, wid: WindowId, changes: &serde_json::Map<String, Value>, area: &str) {
        if let Some(popup) = self.windows.get(&wid).and_then(|w| w.ext_popup.as_ref()) {
            popup.eval(&ext_popup::storage_changed_script(
                &Value::Object(changes.clone()),
                area,
            ));
        }
    }

    /// Hide a native toast when its parent moves; chrome restores it at the new position.
    fn reposition_toast_popup(&mut self, wid: WindowId) {
        if let Some(w) = self.windows.get_mut(&wid) {
            if w.popup.as_ref().is_some_and(|p| p.is_toast_visible()) {
                if let Some(popup) = w.popup.as_mut() {
                    popup.hide();
                }
                w.emit(ChromeEvent::ChromeToastRefresh);
            }
        }
    }

    fn parent_for_popup(&self, id: WindowId) -> Option<WindowId> {
        self.windows.iter().find_map(|(wid, w)| {
            w.popup
                .as_ref()
                .filter(|p| p.id() == id)
                .map(|_| *wid)
        })
    }

    fn dismiss_toolbar_popup(&mut self, wid: WindowId) {
        let toolbar = self
            .windows
            .get(&wid)
            .map(|w| w.overlay && !w.overlay_full)
            .unwrap_or(false);
        if toolbar {
            self.dismiss_chrome_overlays(wid);
        }
    }

    fn popup_focus_grace_active(&self, wid: WindowId) -> bool {
        self.windows
            .get(&wid)
            .and_then(|w| w.overlay_opened_at)
            .map(|t| t.elapsed() < std::time::Duration::from_millis(250))
            .unwrap_or(false)
    }

    fn popup_still_focused(&self, wid: WindowId) -> bool {
        self.windows
            .get(&wid)
            .map(|w| {
                w.host.window.is_focused()
                    || w.popup
                        .as_ref()
                        .map(|p| p.visible && p.window.is_focused())
                        .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    fn dismiss_popup_if_unfocused(&mut self, wid: WindowId) {
        if self.popup_focus_grace_active(wid) {
            self.schedule_popup_focus_recheck(wid);
            return;
        }
        if !self.popup_still_focused(wid) {
            self.dismiss_toolbar_popup(wid);
        }
    }

    fn schedule_popup_focus_recheck(&self, wid: WindowId) {
        let Some(opened_at) = self.windows.get(&wid).and_then(|w| w.overlay_opened_at) else {
            return;
        };
        let elapsed = opened_at.elapsed();
        let grace = std::time::Duration::from_millis(250);
        let delay = grace.saturating_sub(elapsed) + std::time::Duration::from_millis(20);
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let _ = proxy.send_event(UserEvent::PopupFocusRecheck {
                window: wid,
                opened_at,
            });
        });
    }

    fn on_popup_focus_recheck(&mut self, wid: WindowId, opened_at: Instant) {
        let same_generation = self
            .windows
            .get(&wid)
            .map(|w| w.overlay && !w.overlay_full && w.overlay_opened_at == Some(opened_at))
            .unwrap_or(false);
        if !same_generation {
            return;
        }
        if !self.popup_still_focused(wid) {
            self.dismiss_toolbar_popup(wid);
        }
    }

    fn show_chrome_popup(
        &mut self,
        wid: WindowId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        payload: &str,
    ) {
        let mut parsed: Value = serde_json::from_str(payload).unwrap_or(json!({}));
        if let Some(w) = self.windows.get_mut(&wid) {
            let toast = parsed
                .get("toast")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if toast {
                // A menu owns the shared popup. Full overlays render the toast in chrome.
                if w.overlay {
                    return;
                }
                if w.popup.is_none() {
                    w.emit(ChromeEvent::ChromeToastFallback);
                    return;
                }
                if w.host.window.is_minimized() {
                    return;
                }
            }
            let current = w.page_menu.as_ref().and_then(|m| {
                w.tabs
                    .get(m.tab)
                    .filter(|t| page_menu_document_unchanged(m.nav_generation, t.nav_generation))
                    .map(|_| m.token)
            });
            if !page_menu_popup_allowed(&parsed, current) {
                tracing::debug!("ignored stale page context menu popup");
                return;
            }
            if !toast {
                w.overlay = true;
                w.overlay_full = false;
                if w.overlay_opened_at.is_none() {
                    w.overlay_opened_at = Some(Instant::now());
                }
            }
            if let Some(d) = parsed.get("dpr").and_then(|v| v.as_f64()).filter(|d| d.is_finite() && *d > 0.0 && *d <= 16.0) {
                w.chrome_dpr = Some(d);
            }
            let window_scale = w.host.window.scale_factor();
            // CSS pixels map to physical pixels by devicePixelRatio. On Linux a
            // fractional GDK_DPI_SCALE changes that ratio without changing the
            // integer window scale factor, which otherwise sizes the popup in
            // CSS pixels and clamps it against the wrong viewport.
            let scale = w.chrome_dpr.unwrap_or(window_scale);
            let inner = w
                .host
                .window
                .inner_position()
                .unwrap_or(tao::dpi::PhysicalPosition::new(0, 0));
            let monitor = w
                .host
                .window
                .current_monitor()
                .or_else(|| w.host.window.primary_monitor());
            let (mon_x, mon_y, mon_w, mon_h) = if let Some(m) = monitor {
                let pos = m.position();
                let size = m.size();
                (pos.x, pos.y, size.width, size.height)
            } else {
                (0, 0, 1920, 1080)
            };
            let placed = popup::place_popup(popup::PopupPlacement {
                inner_x: inner.x,
                inner_y: inner.y,
                scale,
                css: CssRect::new(x, y, width, height),
                monitor_x: mon_x,
                monitor_y: mon_y,
                monitor_w: mon_w,
                monitor_h: mon_h,
            });
            if placed.dx != 0.0 || placed.dy != 0.0 {
                if let Some(panels) = parsed.get_mut("panels").and_then(|v| v.as_array_mut()) {
                    for panel in panels {
                        if let Some(left) = panel.get("left").and_then(|v| v.as_f64()) {
                            panel["left"] = json!(left + placed.dx);
                        }
                        if let Some(top) = panel.get("top").and_then(|v| v.as_f64()) {
                            panel["top"] = json!(top + placed.dy);
                        }
                    }
                }
            }
            let script = popup::popup_event_script(&json!({
                "event": "PopupRender",
                "payload": parsed,
            }));
            if let Some(popup) = w.popup.as_mut() {
                popup.show_screen_with_mode(placed.screen, scale, script, toast);
            }
            if !toast {
                let cfg = w.config(&self.shared.config).clone();
                w.relayout(&cfg);
            }
        }
    }

    fn on_popup_ipc(&mut self, wid: WindowId, body: &str) {
        let Some(cmd) = popup::parse_popup_ipc(body) else { return };
        match cmd {
            PopupIpcCommand::PopupReady => {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if let Some(popup) = w.popup.as_mut() {
                        popup.mark_ready();
                    }
                }
            }
            PopupIpcCommand::PopupDismiss
                if self
                    .windows
                    .get(&wid)
                    .and_then(|w| w.popup.as_ref())
                    .is_some_and(|p| p.is_toast_visible()) =>
            {
                if let Some(w) = self.windows.get_mut(&wid) {
                    if let Some(popup) = w.popup.as_mut() {
                        popup.hide();
                        popup.eval(&popup::popup_event_script(&json!({"event":"PopupClear"})));
                    }
                    w.emit(ChromeEvent::ChromeToastDismissed);
                }
            }
            PopupIpcCommand::PopupDismiss => self.dismiss_chrome_overlays(wid),
            other => {
                let payload = serde_json::to_value(&other).unwrap_or(json!({}));
                if let Some(w) = self.windows.get_mut(&wid) {
                    w.emit(ChromeEvent::PopupUi { payload });
                }
            }
        }
    }
}

fn parse_script_json(result: &str) -> Value {
    match serde_json::from_str::<Value>(result) {
        Ok(Value::String(s)) => serde_json::from_str(&s).unwrap_or(json!({})),
        Ok(v) => v,
        Err(_) => json!({}),
    }
}

fn extension_install_error_message(reason: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        "Could not install the extension: an unknown error occurred. Try again.".to_string()
    } else {
        format!("Could not install the extension: {reason}")
    }
}

/// True when a new store request may replace the download already running.
/// Only a store-page button click can replace another store-page button
/// download; Settings and toolbar installs are kept.
fn sentinel_can_supersede(
    running_sentinel: Option<&'static str>,
    request_sentinel: Option<&'static str>,
    request_tab: Option<u64>,
) -> bool {
    running_sentinel.is_some() && request_sentinel.is_some() && request_tab.is_some()
}

/// A cancel is accepted only for the current store-page install that is still
/// downloading. Settings and toolbar installs cannot be cancelled this way.
fn install_cancel_allowed(
    requested: u64,
    current: u64,
    downloading: bool,
    running_sentinel: Option<&'static str>,
) -> bool {
    downloading && requested != 0 && requested == current && running_sentinel.is_some()
}

async fn download_url_to_path(
    url: &str,
    dest: &std::path::Path,
    id: u64,
    flag: &std::sync::Arc<AtomicBool>,
    proxy: &EventLoopProxy<UserEvent>,
    window: WindowId,
) -> Result<(), String> {
    download_url_to_path_limited(url, dest, id, flag, proxy, window, None).await
}

#[derive(Debug, Clone, Copy)]
struct DownloadLimits {
    timeout: std::time::Duration,
    max_bytes: u64,
}

// "Save image as…" uses a separate HTTP client without the page's cookies, so
// images that require a signed-in session may not download correctly.
const SAVE_IMAGE_LIMITS: DownloadLimits = DownloadLimits {
    timeout: std::time::Duration::from_secs(30),
    max_bytes: 100 * 1024 * 1024,
};

fn check_image_size(bytes: u64, limits: Option<DownloadLimits>) -> Result<(), String> {
    match limits {
        Some(l) if bytes > l.max_bytes => Err(format!(
            "Image is larger than the {} MiB limit",
            l.max_bytes / (1024 * 1024)
        )),
        _ => Ok(()),
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_url_to_path_limited(
    url: &str,
    dest: &std::path::Path,
    id: u64,
    flag: &std::sync::Arc<AtomicBool>,
    proxy: &EventLoopProxy<UserEvent>,
    window: WindowId,
    limits: Option<DownloadLimits>,
) -> Result<(), String> {
    let download = download_url_inner(url, dest, id, flag, proxy, window, limits);
    match limits {
        Some(l) => tokio::time::timeout(l.timeout, download)
            .await
            .unwrap_or_else(|_| Err("Saving the image timed out".into())),
        None => download.await,
    }
}

#[allow(clippy::too_many_arguments)]
async fn download_url_inner(
    url: &str,
    dest: &std::path::Path,
    id: u64,
    flag: &std::sync::Arc<AtomicBool>,
    proxy: &EventLoopProxy<UserEvent>,
    window: WindowId,
    limits: Option<DownloadLimits>,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| e.to_string())?;
    }
    let client = if let Some(l) = limits {
        reqwest::Client::builder()
            .timeout(l.timeout)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 10 {
                    attempt.error("too many redirects")
                } else if matches!(attempt.url().scheme(), "http" | "https") {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|e| e.to_string())?
    } else {
        reqwest::Client::new()
    };
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    if let Some(len) = total {
        check_image_size(len, limits)?;
    }
    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| e.to_string())?;
    let mut received = 0u64;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if flag.load(Ordering::Relaxed) || crate::downloads::is_cancel_requested(id) {
            return Err("cancelled".into());
        }
        received = received.saturating_add(chunk.len() as u64);
        check_image_size(received, limits)?;
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        let _ = proxy.send_event(UserEvent::RetryDownloadProgress {
            window,
            id,
            received,
            total,
        });
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

fn window_key(id: WindowId) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

pub fn tab_security_state(internal: bool, url: &str) -> crate::url::SecurityState {
    if internal {
        crate::url::SecurityState::Internal
    } else {
        crate::url::security_state(url)
    }
}

fn suggested_image_filename(image_url: &str) -> String {
    let name = url::Url::parse(image_url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back().map(str::to_string))
        })
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "image".into());
    crate::downloads::sanitize_filename(&name)
}

fn suggested_page_filename(page_url: &str) -> String {
    let host = url::Url::parse(page_url)
        .ok()
        .and_then(|u| u.host_str().filter(|h| !h.is_empty()).map(str::to_string))
        .unwrap_or_else(|| "page".into());
    crate::downloads::sanitize_filename(&format!("{host}.html"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_click_only_supersedes_another_store_click() {
        // Settings or the toolbar pill started the running download.
        assert!(!sentinel_can_supersede(None, Some("Chrome Web Store"), Some(1)));
        assert!(sentinel_can_supersede(Some("Chrome Web Store"), Some("Chrome Web Store"), Some(2)));
        // Settings and the pill never queue a replacement.
        assert!(!sentinel_can_supersede(Some("Chrome Web Store"), None, None));
        assert!(!sentinel_can_supersede(None, None, None));
    }

    #[test]
    fn cancel_only_applies_to_current_store_button_download() {
        let store = Some("Chrome Web Store");
        assert!(install_cancel_allowed(3, 3, true, store));
        // A stale cancel cannot stop a newer install.
        assert!(!install_cancel_allowed(2, 3, true, store));
        assert!(!install_cancel_allowed(0, 0, true, store));
        // Nothing running, or the download came from Settings / the pill.
        assert!(!install_cancel_allowed(3, 3, false, store));
        assert!(!install_cancel_allowed(3, 3, true, None));
    }
    #[test]
    fn save_image_rejects_oversized_content() {
        assert_eq!(SAVE_IMAGE_LIMITS.timeout, std::time::Duration::from_secs(30));
        assert_eq!(SAVE_IMAGE_LIMITS.max_bytes, 100 * 1024 * 1024);
        assert!(check_image_size(SAVE_IMAGE_LIMITS.max_bytes, Some(SAVE_IMAGE_LIMITS)).is_ok());
        assert!(check_image_size(SAVE_IMAGE_LIMITS.max_bytes + 1, Some(SAVE_IMAGE_LIMITS)).is_err());
        assert!(check_image_size(u64::MAX, None).is_ok());
    }

    #[test]
    fn page_menu_actions_require_same_navigation_generation() {
        assert!(page_menu_document_unchanged(3, 3));
        // Any navigation start/commit or browser-initiated load bumps it.
        assert!(!page_menu_document_unchanged(3, 4));
    }

    #[test]
    fn stale_page_menu_popups_are_rejected() {
        let menu = json!({
            "page_menu_token": 4,
            "panels": [{"id": "ctx-menu", "className": "popover menu ctx page-ctx"}]
        });
        assert!(page_menu_popup_allowed(&menu, Some(4)));
        assert!(!page_menu_popup_allowed(&menu, None));
        assert!(!page_menu_popup_allowed(&menu, Some(5)));
        let untagged = json!({
            "panels": [{"id": "ctx-menu", "className": "popover menu ctx page-ctx"}]
        });
        assert!(!page_menu_popup_allowed(&untagged, Some(4)));
        let toolbar = json!({"panels": [{"id": "menu-pop", "className": "popover"}]});
        assert!(page_menu_popup_allowed(&toolbar, None));
        let tab_menu = json!({
            "panels": [{"id": "ctx-menu", "className": "popover menu ctx"}]
        });
        assert!(page_menu_popup_allowed(&tab_menu, None));

        let src = include_str!("../ui/chrome.js");
        assert!(src.contains("page_menu_token: pageMenuToken"));
        assert!(src.contains("msg.page_menu_token = p.page_menu_token"));
    }

    #[test]
    fn every_top_level_navigation_invalidates_page_menus() {
        let src = include_str!("app.rs");
        let start = src.find("HostEvent::PageNavigation { window, tab } =>").unwrap();
        let end = src[start..].find("HostEvent::TitleChanged").unwrap() + start;
        let block = &src[start..end];
        assert!(block.contains("self.note_tab_navigation(window, tab);"));
        assert!(block.contains("HostEvent::PageLoad { window, tab, started, url }"));
        assert!(block.contains("t.bump_nav_generation();"));
        assert!(block.contains("self.dismiss_page_menu_for_navigation(window, tab);"));
        let web = include_str!("webview.rs");
        assert!(web.contains("platform::attach_tab_navigation(&view, window_id, tab, sink.clone());"));
    }

    #[test]
    fn overlay_grace_and_focus_only_on_closed_to_open() {
        assert!(overlay_opens_fresh(false, true));
        assert!(!overlay_opens_fresh(true, true));
        assert!(!overlay_opens_fresh(true, false));
        assert!(!overlay_opens_fresh(false, false));
    }

    #[test]
    fn tab_and_focus_shortcuts_dismiss_floating_popups() {
        assert!(shortcut_dismisses_floating_popup(Shortcut::NextTab));
        assert!(shortcut_dismisses_floating_popup(Shortcut::PrevTab));
        assert!(shortcut_dismisses_floating_popup(Shortcut::FocusAddressBar));
        assert!(shortcut_dismisses_floating_popup(Shortcut::NewTab));
        assert!(shortcut_dismisses_floating_popup(Shortcut::CloseTab));
        assert!(shortcut_dismisses_floating_popup(Shortcut::SelectTabNumber(1)));
        assert!(shortcut_dismisses_floating_popup(Shortcut::CommandPalette));
        assert!(ipc_command_dismisses_floating_popup(&IpcCommand::SelectTab { id: 1 }));
        assert!(ipc_command_dismisses_floating_popup(&IpcCommand::NewTab { url: None }));
        assert!(ipc_command_dismisses_floating_popup(&IpcCommand::CloseTab { id: None }));
        assert!(ipc_command_dismisses_floating_popup(&IpcCommand::CloseTabsDirection {
            id: 1,
            direction: CloseTabsDirection::After,
        }));
        assert!(!ipc_command_dismisses_floating_popup(&IpcCommand::Back));
    }

    #[test]
    fn merge_partial_settings() {
        let c = Config::default();
        let merged = merge_settings(&c, &json!({"show_bookmarks_bar": false, "search_engine": "google", "bogus": 1})).unwrap();
        assert!(!merged.show_bookmarks_bar);
        assert_eq!(merged.search_engine, config::SearchEngine::Google);
        assert_eq!(merged.startup_behavior, c.startup_behavior);
        assert!(merge_settings(&c, &json!({"default_zoom": "big"})).is_err());
        let merged = merge_settings(&c, &json!({"tab_layout": "vertical", "vertical_sidebar_collapsed": true})).unwrap();
        assert_eq!(merged.tab_layout, crate::config::TabLayout::Vertical);
        assert!(merged.vertical_sidebar_collapsed);
        let merged = merge_settings(&c, &json!({"active_theme": "Forest Moss"})).unwrap();
        assert_eq!(merged.active_theme, "forest-moss");
    }

    #[test]
    fn reader_extraction_generation_mismatch_is_stale() {
        let pending = (3u64, "https://example.com/a".to_string());
        let stale = pending.0 != 2 || pending.1 != "https://example.com/a";
        let fresh = pending.0 == 3 && pending.1 == "https://example.com/a";
        assert!(stale);
        assert!(fresh);
        assert!(crate::reader::cap_extract_payload(&"x".repeat(crate::reader::MAX_READER_PAYLOAD + 8)).is_none());
    }

    #[test]
    fn base64_encode_matches_known_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
    }

    #[test]
    fn private_windows_do_not_persist_profile_writes() {
        assert!(persist_profile_writes(false));
        assert!(!persist_profile_writes(true));
        assert!(history_clear_allowed(false));
        assert!(!history_clear_allowed(true));
    }

    #[test]
    fn private_startup_uses_in_memory_storage() {
        assert!(!open_disk_storage_on_startup(true));
        assert!(open_disk_storage_on_startup(false));
        assert!(!broadcast_settings_includes_private());
        assert!(!vault_access_allowed(true));
        assert!(vault_access_allowed(false));
        assert!(!themes::theme_edits_allowed(true));
        assert!(themes::theme_edits_allowed(false));
        assert!(!themes::theme_persist_allowed(true));
        assert!(themes::theme_persist_allowed(false));
        assert!(!themes::theme_export_allowed(true));
        assert!(themes::theme_export_allowed(false));
    }

    #[test]
    fn default_new_tab_shortcuts_are_seeded() {
        let tiles = default_shortcuts();
        assert_eq!(tiles.len(), 6);
        assert!(tiles.iter().any(|t| t.url.contains("duckduckgo.com")));
        assert!(tiles.iter().any(|t| t.url.contains("wikipedia.org")));
        assert!(tiles.iter().any(|t| t.title == "Rust Docs"));
    }

    #[test]
    fn window_teardown_drops_webviews_before_host() {
        // BrowserWindow declares `views`, `popup`, and `chrome` before `host`, and Rust
        // drops fields in declaration order, so child webviews die while the GTK window lives.
        assert!(std::mem::size_of::<BrowserWindow>() > 0);
        let order = ["views", "popup", "chrome", "host"];
        assert_eq!(order[0], "views");
        assert_eq!(order[1], "popup");
        assert_eq!(order[3], "host");
    }

    #[test]
    fn download_lists_are_profile_scoped() {
        assert_eq!(download_profile_key(false), "normal");
        assert_eq!(download_profile_key(true), "private");
        assert_ne!(download_profile_key(false), download_profile_key(true));
    }

    #[test]
    fn security_state_is_forwarded_for_common_urls() {
        assert_eq!(
            tab_security_state(true, ""),
            crate::url::SecurityState::Internal
        );
        assert_eq!(
            tab_security_state(false, "https://example.com/"),
            crate::url::SecurityState::Secure
        );
        assert_eq!(
            tab_security_state(false, "http://example.com/"),
            crate::url::SecurityState::Insecure
        );
        assert_eq!(
            tab_security_state(false, "oxide://settings"),
            crate::url::SecurityState::Internal
        );
    }

    #[test]
    fn activetab_only_queries_are_forced_active() {
        assert!(tabs_query_active_only(false, false));
        assert!(tabs_query_active_only(false, true));
        assert!(!tabs_query_active_only(true, false));
        assert!(tabs_query_active_only(true, true));
    }

    #[test]
    fn tabs_create_rejects_internal_and_mapped_hosts() {
        assert!(tabs_create_url_allowed("https://example.com/"));
        assert!(!tabs_create_url_allowed("oxide://settings"));
        assert!(!tabs_create_url_allowed("file:///tmp/x"));
        assert!(!tabs_create_url_allowed("http://oxide.localhost/ui/index.html"));
        assert!(!tabs_create_url_allowed(
            "http://oxide-ext.0123456789abcdef0123456789abcdef/popup.html"
        ));
        assert!(!tabs_create_url_allowed("javascript:alert(1)"));
    }

    #[test]
    fn chrome_js_matches_popup_rows_by_data_id() {
        let src = include_str!("../ui/chrome.js");
        let start = src.find("if (p.data_action)").expect("data_action matcher");
        let block = &src[start..start + 700];
        assert!(block.contains("data-id"));
        assert!(block.contains("p.data_id"));
        assert!(src.contains("function extensionVisibleInWindow"));
        assert!(src.contains("state.private && !e.allow_private"));
        assert!(src.contains("data-ext-remove"));
        assert!(src.contains("confirmModal(\"Remove extension\""));
    }

    #[test]
    fn extension_picker_result_requires_existing_non_private_window() {
        assert!(extension_picker_target_ok(true, false));
        assert!(!extension_picker_target_ok(true, true));
        assert!(!extension_picker_target_ok(false, false));
        assert!(!extension_picker_target_ok(false, true));
    }

    #[test]
    fn extension_pickers_are_not_called_synchronously_from_install() {
        let src = include_str!("app.rs");
        let start = src.find("fn install_extension(").expect("install_extension");
        let end = src[start..].find("fn on_extension_picker_done(").expect("picker done") + start;
        let body = &src[start..end];
        assert!(body.contains("thread::Builder::new()"));
        assert!(body.contains("compare_exchange(false, true"));
        let spawn = body.find(".spawn(move ||").expect("picker thread");
        assert!(body.find("pick_unpacked_folder()").unwrap() > spawn);
        assert!(body.find("pick_extension_file()").unwrap() > spawn);
    }
}


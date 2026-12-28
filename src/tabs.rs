//! Tab and tab-group state machine.
//!
//! This module is pure data: it knows nothing about webviews. The window layer
//! (\`webview.rs\` / \`app.rs\`) mirrors these changes onto real \`wry\` webviews.

use serde::{Deserialize, Serialize};

/// Stable identifier for a tab within one window.
pub type TabId = u64;

/// Identifier for a tab group.
pub type GroupId = u64;

/// Default zoom factor (100%).
pub const DEFAULT_ZOOM: f64 = 1.0;
const MIN_ZOOM: f64 = 0.25;
const MAX_ZOOM: f64 = 5.0;
/// Chrome-style zoom steps.
const ZOOM_STEPS: &[f64] = &[
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];

/// Zoom direction from keyboard shortcuts or the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ZoomDirection {
    In,
    Out,
    Reset,
}

/// Which built-in page an internal tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InternalPage {
    NewTab,
    Settings,
    History,
    Bookmarks,
    Downloads,
    Passwords,
}

impl InternalPage {
    pub fn as_str(self) -> &'static str {
        match self {
            InternalPage::NewTab => "newtab",
            InternalPage::Settings => "settings",
            InternalPage::History => "history",
            InternalPage::Bookmarks => "bookmarks",
            InternalPage::Downloads => "downloads",
            InternalPage::Passwords => "passwords",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "newtab" | "new-tab" | "home" | "" => InternalPage::NewTab,
            "settings" => InternalPage::Settings,
            "history" => InternalPage::History,
            "bookmarks" => InternalPage::Bookmarks,
            "downloads" => InternalPage::Downloads,
            "passwords" | "password" => InternalPage::Passwords,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            InternalPage::NewTab => "New Tab",
            InternalPage::Settings => "Settings",
            InternalPage::History => "History",
            InternalPage::Bookmarks => "Bookmarks",
            InternalPage::Downloads => "Downloads",
            InternalPage::Passwords => "Passwords",
        }
    }

    /// URL displayed in the address bar for this internal page.
    pub fn display_url(self) -> String {
        match self {
            InternalPage::NewTab => String::new(),
            other => format!("{}://{}", crate::brand::SCHEME, other.as_str()),
        }
    }
}

/// A colored, named tab group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: GroupId,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
}

/// One entry in a tab's navigation history (internal pages and web URLs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavTarget {
    Internal(InternalPage),
    Web(String),
}

/// One browser tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    /// Current URL of the page (empty for the New Tab page).
    pub url: String,
    pub title: String,
    /// Favicon URL, if known.
    pub favicon: Option<String>,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub zoom: f64,
    pub group: Option<GroupId>,
    /// \`Some\` when the tab shows a built-in page rendered by the chrome UI.
    pub internal: Option<InternalPage>,
    /// Number of requests blocked on the current page.
    pub blocked_count: u32,
    /// Pinned tabs are kept at the left of the strip.
    pub pinned: bool,
    /// Per-tab back/forward list covering both `oxide://` pages and web URLs.
    #[serde(skip)]
    pub history: Vec<NavTarget>,
    #[serde(skip)]
    pub history_index: usize,
    /// True while a user-initiated load (or redirect chain) should replace the current
    /// history entry with the final URL instead of pushing a second one.
    #[serde(skip)]
    pub pending_commit: bool,
    /// True while Back/Forward is restoring an existing history entry.
    #[serde(skip)]
    pub restoring_history: bool,
    /// Bumped whenever this tab starts or commits a top-level navigation
    /// (including reloads). Used to tie an open page context menu to the
    /// document it was opened on.
    #[serde(skip)]
    pub nav_generation: u64,
    /// URL of the top-level document that is actually committed in this tab.
    /// Unlike [`Tab::url`] (which the address bar and Back/Forward set to the
    /// destination before it commits) this is written only from page-load
    /// events, so it always names the page that is really loaded.
    #[serde(skip)]
    pub committed_url: String,
    /// True from a browser-initiated navigation (address bar, Back/Forward)
    /// until the next top-level page-load event.
    #[serde(skip)]
    pub browser_nav_pending: bool,
    /// When this tab last started a store install from the store-page sentinel.
    #[serde(skip)]
    pub last_sentinel_install: Option<std::time::Instant>,
}

impl Tab {
    fn new(id: TabId, internal: Option<InternalPage>) -> Self {
        Self {
            id,
            url: String::new(),
            title: internal
                .map(|p| p.title().to_string())
                .unwrap_or_else(|| "New Tab".into()),
            favicon: None,
            loading: false,
            can_go_back: false,
            can_go_forward: false,
            zoom: DEFAULT_ZOOM,
            group: None,
            internal,
            blocked_count: 0,
            pinned: false,
            history: vec![match internal {
                Some(page) => NavTarget::Internal(page),
                None => NavTarget::Web(String::new()),
            }],
            history_index: 0,
            pending_commit: false,
            restoring_history: false,
            nav_generation: 0,
            committed_url: String::new(),
            browser_nav_pending: false,
            last_sentinel_install: None,
        }
    }

    /// Records that a top-level navigation started or committed in this tab.
    pub fn bump_nav_generation(&mut self) {
        self.nav_generation = self.nav_generation.wrapping_add(1);
    }

    /// Records that the browser (address bar or Back/Forward) started a
    /// navigation in this tab. Until it commits, the previously committed
    /// document is still loaded and may still run script.
    pub fn note_browser_navigation(&mut self) {
        self.browser_nav_pending = true;
    }

    /// Records a top-level page-load event (`Started` is the commit on every
    /// platform wry supports; `Finished` refreshes the final URL).
    pub fn note_page_load(&mut self, url: &str) {
        self.browser_nav_pending = false;
        if url.is_empty() {
            return;
        }
        if url == "about:blank" {
            self.committed_url.clear();
        } else {
            self.committed_url = url.to_string();
        }
    }

    /// The tab stopped showing a web document (built-in page, view dropped).
    pub fn clear_committed_page(&mut self) {
        self.committed_url.clear();
        self.browser_nav_pending = false;
    }

    /// The committed top-level URL a store-install sentinel must be judged
    /// against, or `None` while a browser-initiated navigation is pending.
    pub fn sentinel_committed_url(&self) -> Option<&str> {
        if self.browser_nav_pending {
            None
        } else {
            Some(&self.committed_url)
        }
    }

    /// Per-tab cooldown for sentinel-triggered store installs. Returns true
    /// (and records `now`) when no sentinel install started in this tab within
    /// `cooldown`; returns false otherwise.
    pub fn sentinel_cooling_down(&self, now: std::time::Instant, cooldown: std::time::Duration) -> bool {
        self.last_sentinel_install
            .is_some_and(|last| now.saturating_duration_since(last) < cooldown)
    }

    /// Records that a sentinel-triggered store install started in this tab.
    pub fn note_sentinel_install(&mut self, now: std::time::Instant) {
        self.last_sentinel_install = Some(now);
    }

    fn sync_nav_flags(&mut self) {
        self.can_go_back = self.history_index > 0;
        self.can_go_forward = self.history_index + 1 < self.history.len();
    }

    /// Records a visit unless it is the same as the current history entry (reload / restore).
    pub fn record_navigation(&mut self, target: NavTarget) {
        if self.history.get(self.history_index) == Some(&target) {
            self.sync_nav_flags();
            return;
        }
        if self.history_index + 1 < self.history.len() {
            self.history.truncate(self.history_index + 1);
        }
        self.history.push(target);
        self.history_index = self.history.len() - 1;
        self.sync_nav_flags();
    }

    /// Replaces the current history entry without touching Forward history.
    pub fn replace_current_navigation(&mut self, target: NavTarget) {
        if self.history.is_empty() {
            self.history.push(target);
            self.history_index = 0;
        } else if let Some(slot) = self.history.get_mut(self.history_index) {
            *slot = target;
        }
        self.sync_nav_flags();
    }

    /// Marks the next finished page load as a user navigation / redirect chain.
    pub fn begin_navigation(&mut self, target: NavTarget) {
        self.restoring_history = false;
        self.pending_commit = true;
        self.record_navigation(target);
    }

    /// Marks the next finished page load as Back/Forward restore.
    pub fn begin_restore(&mut self) {
        self.pending_commit = false;
        self.restoring_history = true;
    }

    /// Applies the URL from `PageLoad(Finished)` to history.
    ///
    /// * Restore: rewrite the current entry if the engine normalized the URL; keep Forward.
    /// * Pending user navigation: replace the pre-redirect entry with the final URL.
    /// * Otherwise (in-page / link click): push a new entry.
    pub fn commit_loaded_url(&mut self, url: &str) {
        let target = NavTarget::Web(url.to_string());
        if self.restoring_history {
            self.replace_current_navigation(target);
            self.restoring_history = false;
            self.pending_commit = false;
            return;
        }
        if self.pending_commit {
            self.replace_current_navigation(target);
            self.pending_commit = false;
            return;
        }
        self.record_navigation(target);
    }

    pub fn history_back(&mut self) -> Option<NavTarget> {
        if self.history_index == 0 {
            return None;
        }
        self.history_index -= 1;
        self.sync_nav_flags();
        self.history.get(self.history_index).cloned()
    }

    pub fn history_forward(&mut self) -> Option<NavTarget> {
        if self.history_index + 1 >= self.history.len() {
            return None;
        }
        self.history_index += 1;
        self.sync_nav_flags();
        self.history.get(self.history_index).cloned()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn current_nav(&self) -> Option<NavTarget> {
        self.history.get(self.history_index).cloned()
    }

    /// True when the tab shows a built-in page (New Tab, Settings, ...).
    pub fn is_internal(&self) -> bool {
        self.internal.is_some()
    }

    /// Text the address bar should show for this tab.
    pub fn address_text(&self) -> String {
        match self.internal {
            Some(p) => p.display_url(),
            None => self.url.clone(),
        }
    }
}

/// Snapshot of a closed tab, kept so it can be reopened.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub internal: Option<InternalPage>,
    pub group: Option<GroupId>,
    pub zoom: f64,
    /// Index the tab had when it was closed.
    pub index: usize,
    pub history: Vec<NavTarget>,
    pub history_index: usize,
}

/// Result of closing a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseOutcome {
    /// The tab was closed; carries the id of the tab that is now active.
    Closed { closed: TabId, active: TabId },
    /// The last tab was closed; the window should close.
    WindowShouldClose { closed: TabId },
    NotFound,
}

/// Direction for bulk-closing tabs relative to a target tab.
///
/// `Before` is left in horizontal tabs and above in vertical tabs.
/// `After` is right in horizontal tabs and below in vertical tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseTabsDirection {
    Before,
    After,
}

/// Result of closing every tab strictly before or after a target tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseManyOutcome {
    /// One or more tabs were closed. `active` is the tab that is now focused.
    Closed { closed: Vec<TabId>, active: TabId },
    /// The target tab exists, but there were no tabs in that direction.
    Unchanged,
    /// The target tab id is unknown.
    NotFound,
}

/// Which split pane currently owns the toolbar / address bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum SplitPane {
    #[default]
    Primary,
    Secondary,
}

impl SplitPane {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "primary" | "left" => Some(Self::Primary),
            "secondary" | "right" => Some(Self::Secondary),
            _ => None,
        }
    }
}

/// All tabs of one window.
#[derive(Debug)]
pub struct TabManager {
    tabs: Vec<Tab>,
    groups: Vec<TabGroup>,
    active: Option<TabId>,
    closed: Vec<ClosedTab>,
    next_id: TabId,
    #[cfg_attr(not(test), allow(dead_code))]
    next_group_id: GroupId,
    #[cfg_attr(not(test), allow(dead_code))]
    private: bool,
    default_zoom: f64,
    max_closed: usize,
    /// Left/primary pane tab while split view is active.
    split_primary_tab: Option<TabId>,
    /// Right/secondary pane tab while split view is active.
    split_secondary_tab: Option<TabId>,
    /// Primary pane share of the content width (`0.25..=0.75`).
    split_ratio: f64,
    /// Pane that currently drives the toolbar.
    active_pane: SplitPane,
}

impl TabManager {
    pub fn new(private: bool) -> Self {
        Self {
            tabs: Vec::new(),
            groups: Vec::new(),
            active: None,
            closed: Vec::new(),
            next_id: 1,
            next_group_id: 1,
            private,
            default_zoom: DEFAULT_ZOOM,
            max_closed: 25,
            split_primary_tab: None,
            split_secondary_tab: None,
            split_ratio: crate::layout::DEFAULT_SPLIT_RATIO,
            active_pane: SplitPane::Primary,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn set_default_zoom(&mut self, zoom: f64) {
        if zoom.is_finite() {
            self.default_zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        }
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn groups(&self) -> &[TabGroup] {
        &self.groups
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn closed_count(&self) -> usize {
        self.closed.len()
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active
    }

    pub fn is_split(&self) -> bool {
        self.split_secondary_tab.is_some() && self.split_primary_tab.is_some()
    }

    pub fn split_primary_tab(&self) -> Option<TabId> {
        self.split_primary_tab
    }

    pub fn split_secondary_tab(&self) -> Option<TabId> {
        self.split_secondary_tab
    }

    pub fn split_ratio(&self) -> f64 {
        self.split_ratio
    }

    pub fn active_pane(&self) -> SplitPane {
        self.active_pane
    }

    /// Tab shown in the left/primary pane (the active tab when not split).
    pub fn primary_id(&self) -> Option<TabId> {
        if self.is_split() {
            self.split_primary_tab
        } else {
            self.active
        }
    }

    pub fn set_split_ratio(&mut self, ratio: f64) {
        self.split_ratio = crate::layout::clamp_split_ratio(ratio);
    }

    /// Enters split view. Secondary is the next tab, or a freshly opened New Tab.
    /// Returns the secondary tab id.
    pub fn enter_split(&mut self) -> Option<TabId> {
        if self.is_split() {
            return self.split_secondary_tab;
        }
        let primary = self.active.or_else(|| self.tabs.first().map(|t| t.id))?;
        let secondary = self
            .next_tab_id(primary)
            .unwrap_or_else(|| self.open_new_tab_without_activating());
        self.split_primary_tab = Some(primary);
        self.split_secondary_tab = Some(secondary);
        self.active_pane = SplitPane::Primary;
        self.active = Some(primary);
        Some(secondary)
    }

    fn open_new_tab_without_activating(&mut self) -> TabId {
        let keep = self.active;
        let id = self.open_new_tab();
        if let Some(prev) = keep {
            self.active = Some(prev);
        }
        id
    }

    fn next_tab_id(&self, current: TabId) -> Option<TabId> {
        if self.tabs.len() < 2 {
            return None;
        }
        let idx = self.index_of(current).unwrap_or(0);
        let next = self.tabs[(idx + 1) % self.tabs.len()].id;
        if next == current {
            None
        } else {
            Some(next)
        }
    }

    /// Leaves split view, keeping the focused pane's tab active.
    pub fn exit_split(&mut self) {
        self.split_primary_tab = None;
        self.split_secondary_tab = None;
        self.active_pane = SplitPane::Primary;
    }

    /// Swaps the two panes. The focused tab stays focused.
    pub fn swap_split_panes(&mut self) -> bool {
        if !self.is_split() {
            return false;
        }
        std::mem::swap(&mut self.split_primary_tab, &mut self.split_secondary_tab);
        self.active_pane = match self.active_pane {
            SplitPane::Primary => SplitPane::Secondary,
            SplitPane::Secondary => SplitPane::Primary,
        };
        true
    }

    /// Focuses a split pane and makes its tab the toolbar's active tab.
    pub fn focus_pane(&mut self, pane: SplitPane) -> bool {
        if !self.is_split() {
            return false;
        }
        let id = match pane {
            SplitPane::Primary => self.split_primary_tab,
            SplitPane::Secondary => self.split_secondary_tab,
        };
        let Some(id) = id else {
            return false;
        };
        self.active_pane = pane;
        self.active = Some(id);
        true
    }

    fn assign_active_to_focused_pane(&mut self, id: TabId) {
        if !self.is_split() {
            return;
        }
        if self.split_primary_tab == Some(id) {
            self.active_pane = SplitPane::Primary;
            return;
        }
        if self.split_secondary_tab == Some(id) {
            self.active_pane = SplitPane::Secondary;
            return;
        }
        match self.active_pane {
            SplitPane::Primary => self.split_primary_tab = Some(id),
            SplitPane::Secondary => self.split_secondary_tab = Some(id),
        }
    }

    fn repair_split_after_close(&mut self, closed: TabId) {
        if self.split_primary_tab == Some(closed) || self.split_secondary_tab == Some(closed) {
            self.exit_split();
        } else if let (Some(p), Some(s)) = (self.split_primary_tab, self.split_secondary_tab) {
            if self.get(p).is_none() || self.get(s).is_none() || p == s {
                self.exit_split();
            }
        }
    }

    pub fn active(&self) -> Option<&Tab> {
        self.active.and_then(|id| self.get(id))
    }

    pub fn active_mut(&mut self) -> Option<&mut Tab> {
        let id = self.active?;
        self.get_mut(id)
    }

    pub fn get(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    fn alloc_id(&mut self) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Opens a new tab showing the New Tab page, placed after the active tab, and activates it.
    pub fn open_new_tab(&mut self) -> TabId {
        self.open_internal(InternalPage::NewTab)
    }

    /// Opens a new tab showing a built-in page.
    pub fn open_internal(&mut self, page: InternalPage) -> TabId {
        let id = self.alloc_id();
        let mut tab = Tab::new(id, Some(page));
        tab.zoom = self.default_zoom;
        let at = self
            .active
            .and_then(|a| self.index_of(a))
            .map(|i| i + 1)
            .unwrap_or(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = Some(id);
        self.assign_active_to_focused_pane(id);
        id
    }

    /// Opens a new tab that will load \`url\`.
    pub fn open_url(&mut self, url: &str, activate: bool) -> TabId {
        let id = self.alloc_id();
        let mut tab = Tab::new(id, None);
        tab.url = url.to_string();
        tab.title = url.to_string();
        tab.loading = true;
        tab.zoom = self.default_zoom;
        tab.history = vec![NavTarget::Web(url.to_string())];
        tab.history_index = 0;
        tab.pending_commit = true;
        tab.sync_nav_flags();
        let at = self
            .active
            .and_then(|a| self.index_of(a))
            .map(|i| i + 1)
            .unwrap_or(self.tabs.len());
        self.tabs.insert(at, tab);
        if activate || self.active.is_none() {
            self.active = Some(id);
            self.assign_active_to_focused_pane(id);
        }
        id
    }

    /// Appends a restored tab at the end without changing which tab is active
    /// (unless there is none).
    pub fn append_restored(&mut self, url: &str, title: &str) -> TabId {
        let id = self.alloc_id();
        let internal = internal_page_from_url(url);
        let mut tab = Tab::new(id, internal);
        if internal.is_none() {
            tab.url = url.to_string();
            tab.title = if title.is_empty() { url.to_string() } else { title.to_string() };
            tab.history = vec![NavTarget::Web(url.to_string())];
        }
        tab.zoom = self.default_zoom;
        tab.sync_nav_flags();
        self.tabs.push(tab);
        if self.active.is_none() {
            self.active = Some(id);
        }
        id
    }

    /// Closes a tab. The tab to the right becomes active (or the left one if it was last).
    pub fn close(&mut self, id: TabId) -> CloseOutcome {
        let Some(index) = self.index_of(id) else {
            return CloseOutcome::NotFound;
        };
        let tab = self.tabs.remove(index);
        self.closed.push(ClosedTab {
            url: tab.url.clone(),
            title: tab.title.clone(),
            favicon: tab.favicon.clone(),
            internal: tab.internal,
            group: tab.group,
            zoom: tab.zoom,
            index,
            history: tab.history.clone(),
            history_index: tab.history_index,
        });
        if self.closed.len() > self.max_closed {
            self.closed.remove(0);
        }
        self.drop_empty_groups();

        if self.tabs.is_empty() {
            self.active = None;
            self.exit_split();
            return CloseOutcome::WindowShouldClose { closed: id };
        }
        let was_split = self.is_split();
        let closed_primary = self.split_primary_tab == Some(id);
        let closed_secondary = self.split_secondary_tab == Some(id);
        if closed_secondary {
            let keep = self.split_primary_tab.filter(|p| self.get(*p).is_some());
            self.exit_split();
            if let Some(p) = keep {
                self.active = Some(p);
            }
        } else if closed_primary {
            let keep = self.split_secondary_tab.filter(|s| self.get(*s).is_some());
            self.exit_split();
            if let Some(s) = keep {
                self.active = Some(s);
            }
        } else if self.active == Some(id) {
            let new_index = index.min(self.tabs.len() - 1);
            self.active = Some(self.tabs[new_index].id);
        }
        if was_split && !closed_primary && !closed_secondary {
            self.repair_split_after_close(id);
        }
        if self.active.is_none() || self.active.and_then(|a| self.get(a)).is_none() {
            self.active = self.tabs.first().map(|t| t.id);
        }
        CloseOutcome::Closed {
            closed: id,
            active: self.active.unwrap_or(self.tabs[0].id),
        }
    }

    /// Closes every tab strictly before or after `id`, keeping `id` open.
    ///
    /// If the previously active tab was closed, focus moves to `id`. Split view
    /// exits when either pane's tab is among the closed tabs. Empty groups are
    /// dropped, matching single-tab close. The window is never closed because
    /// the target tab always remains.
    pub fn close_tabs_direction(
        &mut self,
        id: TabId,
        direction: CloseTabsDirection,
    ) -> CloseManyOutcome {
        let Some(index) = self.index_of(id) else {
            return CloseManyOutcome::NotFound;
        };
        let to_close: Vec<TabId> = match direction {
            CloseTabsDirection::Before => self.tabs[..index].iter().map(|t| t.id).collect(),
            CloseTabsDirection::After => self.tabs[index + 1..].iter().map(|t| t.id).collect(),
        };
        if to_close.is_empty() {
            return CloseManyOutcome::Unchanged;
        }

        let active_before = self.active;
        for closed_id in &to_close {
            let Some(closed_index) = self.index_of(*closed_id) else {
                continue;
            };
            let tab = self.tabs.remove(closed_index);
            self.closed.push(ClosedTab {
                url: tab.url.clone(),
                title: tab.title.clone(),
                favicon: tab.favicon.clone(),
                internal: tab.internal,
                group: tab.group,
                zoom: tab.zoom,
                index: closed_index,
                history: tab.history.clone(),
                history_index: tab.history_index,
            });
            if self.closed.len() > self.max_closed {
                self.closed.remove(0);
            }
        }
        self.drop_empty_groups();

        let split_invalid = match (self.split_primary_tab, self.split_secondary_tab) {
            (Some(primary), Some(secondary)) => {
                self.get(primary).is_none()
                    || self.get(secondary).is_none()
                    || primary == secondary
            }
            (None, None) => false,
            _ => true,
        };
        if split_invalid {
            self.exit_split();
        }

        let active_closed = active_before
            .map(|active| self.get(active).is_none())
            .unwrap_or(true);
        if active_closed {
            self.active = Some(id);
        }
        if self.active.and_then(|active| self.get(active)).is_none() {
            self.active = Some(id);
        }

        CloseManyOutcome::Closed {
            closed: to_close,
            active: self.active.unwrap_or(id),
        }
    }

    /// Reopens the most recently closed tab at its old position (Ctrl+Shift+T).
    pub fn reopen_closed(&mut self) -> Option<TabId> {
        let closed = self.closed.pop()?;
        let id = self.alloc_id();
        let mut tab = Tab::new(id, closed.internal);
        tab.url = closed.url;
        tab.title = closed.title;
        tab.favicon = closed.favicon;
        tab.zoom = closed.zoom;
        tab.group = closed.group.filter(|g| self.groups.iter().any(|x| x.id == *g));
        tab.loading = tab.internal.is_none() && !tab.url.is_empty();
        if !closed.history.is_empty() {
            tab.history = closed.history;
            tab.history_index = closed.history_index.min(tab.history.len().saturating_sub(1));
        }
        tab.sync_nav_flags();
        let at = closed.index.min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = Some(id);
        self.assign_active_to_focused_pane(id);
        Some(id)
    }

    /// Makes \`id\` the active tab. Returns false if it does not exist.
    pub fn select(&mut self, id: TabId) -> bool {
        if self.index_of(id).is_some() {
            self.active = Some(id);
            self.assign_active_to_focused_pane(id);
            true
        } else {
            false
        }
    }

    /// Selects the tab at \`index\` (0-based). Returns the selected id.
    pub fn select_index(&mut self, index: usize) -> Option<TabId> {
        let id = self.tabs.get(index)?.id;
        self.active = Some(id);
        self.assign_active_to_focused_pane(id);
        Some(id)
    }

    /// Ctrl+1..8 select that tab; Ctrl+9 selects the last tab (browser convention).
    pub fn select_number(&mut self, n: u8) -> Option<TabId> {
        if self.tabs.is_empty() || n == 0 {
            return None;
        }
        if n >= 9 {
            self.select_index(self.tabs.len() - 1)
        } else {
            self.select_index((n - 1) as usize)
        }
    }

    /// Activates the next tab, wrapping around (Ctrl+Tab).
    pub fn select_next(&mut self) -> Option<TabId> {
        let len = self.tabs.len();
        if len == 0 {
            return None;
        }
        let cur = self.active.and_then(|a| self.index_of(a)).unwrap_or(0);
        self.select_index((cur + 1) % len)
    }

    /// Activates the previous tab, wrapping around (Ctrl+Shift+Tab).
    pub fn select_prev(&mut self) -> Option<TabId> {
        let len = self.tabs.len();
        if len == 0 {
            return None;
        }
        let cur = self.active.and_then(|a| self.index_of(a)).unwrap_or(0);
        self.select_index((cur + len - 1) % len)
    }

    /// Moves tab \`id\` to position \`to_index\` (drag reorder). Returns false if unknown.
    pub fn reorder(&mut self, id: TabId, to_index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let to = to_index.min(self.tabs.len() - 1);
        if from == to {
            return true;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        true
    }

    /// Applies a zoom step to a tab and returns the new zoom factor.
    pub fn zoom(&mut self, id: TabId, direction: ZoomDirection) -> Option<f64> {
        let default = self.default_zoom;
        let tab = self.get_mut(id)?;
        tab.zoom = match direction {
            ZoomDirection::Reset => {
                let _ = default;
                DEFAULT_ZOOM
            }
            ZoomDirection::In => ZOOM_STEPS
                .iter()
                .copied()
                .find(|s| *s > tab.zoom + 1e-6)
                .unwrap_or(MAX_ZOOM),
            ZoomDirection::Out => ZOOM_STEPS
                .iter()
                .rev()
                .copied()
                .find(|s| *s < tab.zoom - 1e-6)
                .unwrap_or(MIN_ZOOM),
        };
        Some(tab.zoom)
    }

    // ---- tab groups (data model; group UI arrives in a later phase) ----

    pub fn create_group(&mut self, name: &str, color: &str) -> GroupId {
        let id = self.next_group_id;
        self.next_group_id += 1;
        self.groups.push(TabGroup {
            id,
            name: name.to_string(),
            color: color.to_string(),
            collapsed: false,
        });
        id
    }

    /// Assigns a tab to a group (or removes it from its group with \`None\`).
    pub fn set_tab_group(&mut self, tab: TabId, group: Option<GroupId>) -> bool {
        if let Some(g) = group {
            if !self.groups.iter().any(|x| x.id == g) {
                return false;
            }
        }
        let Some(t) = self.get_mut(tab) else {
            return false;
        };
        t.group = group;
        self.drop_empty_groups();
        true
    }

    pub fn update_group(
        &mut self,
        id: GroupId,
        name: Option<&str>,
        color: Option<&str>,
        collapsed: Option<bool>,
    ) -> bool {
        let Some(g) = self.groups.iter_mut().find(|g| g.id == id) else {
            return false;
        };
        if let Some(n) = name {
            if !n.trim().is_empty() {
                g.name = n.trim().to_string();
            }
        }
        if let Some(c) = color {
            if !c.trim().is_empty() {
                g.color = c.trim().to_string();
            }
        }
        if let Some(c) = collapsed {
            g.collapsed = c;
        }
        true
    }

    pub fn toggle_group_collapsed(&mut self, id: GroupId, collapsed: Option<bool>) -> bool {
        let Some(g) = self.groups.iter_mut().find(|g| g.id == id) else {
            return false;
        };
        g.collapsed = collapsed.unwrap_or(!g.collapsed);
        true
    }

    /// Removes a group and ungroups its tabs.
    pub fn remove_group(&mut self, id: GroupId) -> bool {
        if !self.groups.iter().any(|g| g.id == id) {
            return false;
        }
        for t in &mut self.tabs {
            if t.group == Some(id) {
                t.group = None;
            }
        }
        self.groups.retain(|g| g.id != id);
        true
    }

    /// Tab ids that currently belong to `id`.
    pub fn tabs_in_group(&self, id: GroupId) -> Vec<TabId> {
        self.tabs
            .iter()
            .filter(|t| t.group == Some(id))
            .map(|t| t.id)
            .collect()
    }

    fn drop_empty_groups(&mut self) {
        let tabs = &self.tabs;
        self.groups
            .retain(|g| tabs.iter().any(|t| t.group == Some(g.id)));
    }

    /// URLs/titles to persist for session restore. Internal pages are stored as \`oxide://page\`.
    #[allow(dead_code)]
    pub fn session_snapshot(&self) -> Vec<(String, String)> {
        self.tabs
            .iter()
            .map(|t| {
                let url = match t.internal {
                    Some(InternalPage::NewTab) | None => t.url.clone(),
                    Some(p) => format!("{}://{}", crate::brand::SCHEME, p.as_str()),
                };
                (url, t.title.clone())
            })
            .collect()
    }
}

/// Recognises \`oxide://settings\` etc. and returns the internal page, if any.
pub fn internal_page_from_url(url: &str) -> Option<InternalPage> {
    let lower = url.trim().to_ascii_lowercase();
    let scheme = crate::brand::SCHEME;
    if let Some(rest) = lower.strip_prefix(&format!("{scheme}://")) {
        let rest = rest.trim_start_matches('/');
        let name = rest.split(['/', '?', '#']).next().unwrap_or("");
        return match name {
            "ui" | "assets" | "localhost" => None,
            other => InternalPage::parse(other),
        };
    }
    if crate::webview::maps_custom_scheme_to_localhost() {
        if let Ok(parsed) = url::Url::parse(url.trim()) {
            if matches!(parsed.scheme(), "http" | "https")
                && parsed.host_str() == Some(crate::webview::INTERNAL_MAPPED_HOST)
            {
                let name = parsed
                    .path()
                    .trim_start_matches('/')
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or("");
                return match name {
                    "ui" | "assets" | "" => None,
                    other => InternalPage::parse(other),
                };
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mgr_with(n: usize) -> (TabManager, Vec<TabId>) {
        let mut m = TabManager::new(false);
        let ids = (0..n)
            .map(|i| m.open_url(&format!("https://example.com/{i}"), true))
            .collect();
        (m, ids)
    }

    #[test]
    fn open_places_new_tab_after_active() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[0]);
        let new = m.open_new_tab();
        assert_eq!(m.index_of(new), Some(1));
        assert_eq!(m.active_id(), Some(new));
        assert!(m.get(new).unwrap().is_internal());
    }

    #[test]
    fn close_activates_right_neighbour_then_left() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[1]);
        assert_eq!(
            m.close(ids[1]),
            CloseOutcome::Closed { closed: ids[1], active: ids[2] }
        );
        m.select(ids[2]);
        assert_eq!(
            m.close(ids[2]),
            CloseOutcome::Closed { closed: ids[2], active: ids[0] }
        );
        assert_eq!(m.close(999), CloseOutcome::NotFound);
        assert_eq!(
            m.close(ids[0]),
            CloseOutcome::WindowShouldClose { closed: ids[0] }
        );
        assert!(m.is_empty());
    }

    #[test]
    fn close_inactive_keeps_active() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[2]);
        m.close(ids[0]);
        assert_eq!(m.active_id(), Some(ids[2]));
    }

    #[test]
    fn reopen_closed_restores_position_and_lifo_order() {
        let (mut m, ids) = mgr_with(3);
        m.close(ids[1]);
        m.close(ids[0]);
        assert_eq!(m.closed_count(), 2);
        let r1 = m.reopen_closed().unwrap();
        assert_eq!(m.get(r1).unwrap().url, "https://example.com/0");
        assert_eq!(m.index_of(r1), Some(0));
        let r2 = m.reopen_closed().unwrap();
        assert_eq!(m.get(r2).unwrap().url, "https://example.com/1");
        assert_eq!(m.index_of(r2), Some(1));
        assert_eq!(m.active_id(), Some(r2));
        assert_eq!(m.reopen_closed(), None);
    }

    #[test]
    fn reorder_moves_tabs_and_clamps() {
        let (mut m, ids) = mgr_with(4);
        assert!(m.reorder(ids[0], 2));
        let order: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![ids[1], ids[2], ids[0], ids[3]]);
        assert!(m.reorder(ids[3], 100));
        let order: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![ids[1], ids[2], ids[0], ids[3]]);
        assert!(m.reorder(ids[3], 0));
        assert_eq!(m.tabs()[0].id, ids[3]);
        assert!(!m.reorder(42, 0));
        assert_eq!(m.active_id(), Some(ids[3]));
    }

    #[test]
    fn switch_next_prev_wrap_and_numbers() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[2]);
        assert_eq!(m.select_next(), Some(ids[0]));
        assert_eq!(m.select_prev(), Some(ids[2]));
        assert_eq!(m.select_prev(), Some(ids[1]));
        assert_eq!(m.select_number(1), Some(ids[0]));
        assert_eq!(m.select_number(9), Some(ids[2]));
        assert_eq!(m.select_number(3), Some(ids[2]));
        assert_eq!(m.select_number(5), None);
        assert!(!m.select(1234));
    }

    #[test]
    fn zoom_steps_and_reset() {
        let (mut m, ids) = mgr_with(1);
        assert_eq!(m.zoom(ids[0], ZoomDirection::In), Some(1.1));
        assert_eq!(m.zoom(ids[0], ZoomDirection::In), Some(1.25));
        assert_eq!(m.zoom(ids[0], ZoomDirection::Out), Some(1.1));
        assert_eq!(m.zoom(ids[0], ZoomDirection::Reset), Some(1.0));
        assert_eq!(m.zoom(ids[0], ZoomDirection::Out), Some(0.9));
    }

    #[test]
    fn groups_drop_when_empty() {
        let (mut m, ids) = mgr_with(2);
        let g = m.create_group("Work", "#D4A24C");
        assert!(m.set_tab_group(ids[0], Some(g)));
        assert!(!m.set_tab_group(ids[1], Some(999)));
        assert_eq!(m.groups().len(), 1);
        m.close(ids[0]);
        assert!(m.groups().is_empty());
    }

    #[test]
    fn internal_urls_are_recognised() {
        assert_eq!(internal_page_from_url("oxide://settings"), Some(InternalPage::Settings));
        assert_eq!(internal_page_from_url("oxide://newtab"), Some(InternalPage::NewTab));
        assert_eq!(internal_page_from_url("oxide://passwords"), Some(InternalPage::Passwords));
        assert_eq!(internal_page_from_url("oxide://ui/index.html"), None);
        assert_eq!(internal_page_from_url("https://example.com"), None);
        assert_eq!(internal_page_from_url("http://oxide.settings/"), None);
        assert_eq!(internal_page_from_url("https://oxide.computer/"), None);
        if crate::webview::maps_custom_scheme_to_localhost() {
            assert_eq!(
                internal_page_from_url("http://oxide.localhost/settings"),
                Some(InternalPage::Settings)
            );
        } else {
            assert_eq!(internal_page_from_url("http://oxide.localhost/settings"), None);
        }
    }

    #[test]
    fn navigation_history_covers_internal_and_web_pages() {
        let mut m = TabManager::new(false);
        let id = m.open_new_tab();
        {
            let t = m.get_mut(id).unwrap();
            assert!(!t.can_go_back);
            t.record_navigation(NavTarget::Internal(InternalPage::Settings));
            t.internal = Some(InternalPage::Settings);
            t.record_navigation(NavTarget::Web("https://example.com/".into()));
            t.internal = None;
            t.url = "https://example.com/".into();
            assert!(t.can_go_back);
            assert!(!t.can_go_forward);
        }
        {
            let t = m.get_mut(id).unwrap();
            assert_eq!(t.history_back(), Some(NavTarget::Internal(InternalPage::Settings)));
            assert!(t.can_go_forward);
            assert_eq!(t.history_back(), Some(NavTarget::Internal(InternalPage::NewTab)));
            assert!(!t.can_go_back);
            assert_eq!(t.history_forward(), Some(NavTarget::Internal(InternalPage::Settings)));
            t.record_navigation(NavTarget::Internal(InternalPage::History));
            assert!(!t.can_go_forward);
            assert_eq!(t.current_nav(), Some(NavTarget::Internal(InternalPage::History)));
        }
    }

    #[test]
    fn redirect_replaces_pending_history_entry() {
        let mut m = TabManager::new(false);
        let id = m.open_new_tab();
        {
            let t = m.get_mut(id).unwrap();
            t.begin_navigation(NavTarget::Web("http://example.com/".into()));
            t.commit_loaded_url("https://www.example.com/");
            assert_eq!(
                t.history,
                vec![
                    NavTarget::Internal(InternalPage::NewTab),
                    NavTarget::Web("https://www.example.com/".into())
                ]
            );
            assert!(t.can_go_back);
            assert_eq!(t.history_back(), Some(NavTarget::Internal(InternalPage::NewTab)));
        }
    }

    #[test]
    fn restore_keeps_forward_history_when_url_normalizes() {
        let mut m = TabManager::new(false);
        let id = m.open_new_tab();
        {
            let t = m.get_mut(id).unwrap();
            t.record_navigation(NavTarget::Web("https://a.test/".into()));
            t.record_navigation(NavTarget::Web("https://b.test/".into()));
            assert_eq!(t.history_back(), Some(NavTarget::Web("https://a.test/".into())));
            assert!(t.can_go_forward);
            t.begin_restore();
            t.commit_loaded_url("https://a.test");
            assert!(t.can_go_forward, "normalization during Back must keep Forward");
            assert_eq!(t.history_forward(), Some(NavTarget::Web("https://b.test/".into())));
        }
    }

    #[test]
    fn open_url_does_not_seed_about_blank() {
        let mut m = TabManager::new(false);
        let id = m.open_url("https://docs.example/", true);
        let t = m.get(id).unwrap();
        assert_eq!(t.history, vec![NavTarget::Web("https://docs.example/".into())]);
        assert!(!t.can_go_back);
        assert!(!t.history.iter().any(|h| matches!(h, NavTarget::Web(u) if u == "about:blank")));
    }

    #[test]
    fn zoom_reset_goes_to_100_percent() {
        let (mut m, ids) = mgr_with(1);
        m.set_default_zoom(1.25);
        assert_eq!(m.zoom(ids[0], ZoomDirection::In), Some(1.1));
        assert_eq!(m.zoom(ids[0], ZoomDirection::Reset), Some(1.0));
    }

    #[test]
    fn restored_tabs_keep_first_active() {
        let mut m = TabManager::new(true);
        let a = m.append_restored("https://a.test", "A");
        let b = m.append_restored("oxide://history", "History");
        assert_eq!(m.active_id(), Some(a));
        assert_eq!(m.get(b).unwrap().internal, Some(InternalPage::History));
        assert!(m.is_private());
    }

    #[test]
    fn split_enter_uses_next_tab_or_opens_newtab() {
        let (mut m, ids) = mgr_with(2);
        m.select(ids[0]);
        let secondary = m.enter_split().unwrap();
        assert_eq!(secondary, ids[1]);
        assert!(m.is_split());
        assert_eq!(m.split_primary_tab(), Some(ids[0]));
        assert_eq!(m.split_secondary_tab(), Some(ids[1]));
        assert_eq!(m.active_id(), Some(ids[0]));
        assert_eq!(m.active_pane(), SplitPane::Primary);
        assert_eq!(m.split_ratio(), 0.5);

        let mut one = TabManager::new(false);
        let only = one.open_new_tab();
        let created = one.enter_split().unwrap();
        assert_ne!(created, only);
        assert_eq!(one.len(), 2);
        assert_eq!(one.split_primary_tab(), Some(only));
        assert_eq!(one.active_id(), Some(only));
        assert!(one.get(created).unwrap().is_internal());
    }

    #[test]
    fn split_swap_focus_and_ratio_clamp() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[0]);
        m.enter_split();
        assert!(m.focus_pane(SplitPane::Secondary));
        assert_eq!(m.active_id(), Some(ids[1]));
        assert_eq!(m.active_pane(), SplitPane::Secondary);
        assert!(m.swap_split_panes());
        assert_eq!(m.split_primary_tab(), Some(ids[1]));
        assert_eq!(m.split_secondary_tab(), Some(ids[0]));
        assert_eq!(m.active_id(), Some(ids[1]));
        assert_eq!(m.active_pane(), SplitPane::Primary);
        m.set_split_ratio(0.1);
        assert_eq!(m.split_ratio(), 0.25);
        m.set_split_ratio(0.9);
        assert_eq!(m.split_ratio(), 0.75);
        m.set_split_ratio(0.6);
        assert_eq!(m.split_ratio(), 0.6);
        m.select(ids[2]);
        assert_eq!(m.split_primary_tab(), Some(ids[2]));
        assert_eq!(m.active_id(), Some(ids[2]));
    }

    #[test]
    fn closing_split_tabs_exits_cleanly() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[0]);
        m.enter_split();
        assert_eq!(
            m.close(ids[1]),
            CloseOutcome::Closed { closed: ids[1], active: ids[0] }
        );
        assert!(!m.is_split());
        assert_eq!(m.active_id(), Some(ids[0]));

        m.select(ids[0]);
        m.enter_split();
        assert_eq!(m.split_secondary_tab(), Some(ids[2]));
        assert_eq!(
            m.close(ids[0]),
            CloseOutcome::Closed { closed: ids[0], active: ids[2] }
        );
        assert!(!m.is_split());
        assert_eq!(m.active_id(), Some(ids[2]));
        assert!(m.get(ids[2]).is_some());
    }

    #[test]
    fn split_pane_parse() {
        assert_eq!(SplitPane::parse("primary"), Some(SplitPane::Primary));
        assert_eq!(SplitPane::parse("Right"), Some(SplitPane::Secondary));
        assert_eq!(SplitPane::parse("nope"), None);
    }

    #[test]
    fn tab_groups_survive_updates_and_ungroup() {
        let (mut m, ids) = mgr_with(3);
        let g = m.create_group("Work", "#D4A24C");
        assert!(m.set_tab_group(ids[0], Some(g)));
        assert!(m.set_tab_group(ids[1], Some(g)));
        assert_eq!(m.groups().len(), 1);
        assert!(m.update_group(g, Some("Home"), Some("#EE8434"), Some(true)));
        assert_eq!(m.groups()[0].name, "Home");
        assert!(m.groups()[0].collapsed);
        assert!(m.toggle_group_collapsed(g, Some(false)));
        assert!(!m.groups()[0].collapsed);
        assert_eq!(m.tabs_in_group(g), vec![ids[0], ids[1]]);
        assert!(m.remove_group(g));
        assert!(m.groups().is_empty());
        assert!(m.get(ids[0]).unwrap().group.is_none());
    }

    #[test]
    fn close_tabs_before_and_after_middle_tab() {
        let (mut m, ids) = mgr_with(5);
        m.select(ids[2]);
        assert_eq!(
            m.close_tabs_direction(ids[2], CloseTabsDirection::Before),
            CloseManyOutcome::Closed {
                closed: vec![ids[0], ids[1]],
                active: ids[2]
            }
        );
        let order: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![ids[2], ids[3], ids[4]]);
        assert_eq!(m.active_id(), Some(ids[2]));
        assert!(m.get(ids[2]).is_some());

        let (mut m, ids) = mgr_with(5);
        m.select(ids[2]);
        assert_eq!(
            m.close_tabs_direction(ids[2], CloseTabsDirection::After),
            CloseManyOutcome::Closed {
                closed: vec![ids[3], ids[4]],
                active: ids[2]
            }
        );
        let order: Vec<_> = m.tabs().iter().map(|t| t.id).collect();
        assert_eq!(order, vec![ids[0], ids[1], ids[2]]);
        assert_eq!(m.active_id(), Some(ids[2]));
        assert!(m.get(ids[2]).is_some());
    }

    #[test]
    fn close_tabs_direction_first_and_last_are_noops() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[1]);
        assert_eq!(
            m.close_tabs_direction(ids[0], CloseTabsDirection::Before),
            CloseManyOutcome::Unchanged
        );
        assert_eq!(m.len(), 3);
        assert_eq!(m.active_id(), Some(ids[1]));
        assert_eq!(
            m.close_tabs_direction(ids[2], CloseTabsDirection::After),
            CloseManyOutcome::Unchanged
        );
        assert_eq!(m.len(), 3);
        assert_eq!(
            m.tabs().iter().map(|t| t.id).collect::<Vec<_>>(),
            ids
        );
    }

    #[test]
    fn close_tabs_direction_activates_target_when_active_closed() {
        let (mut m, ids) = mgr_with(4);
        m.select(ids[0]);
        assert_eq!(
            m.close_tabs_direction(ids[2], CloseTabsDirection::Before),
            CloseManyOutcome::Closed {
                closed: vec![ids[0], ids[1]],
                active: ids[2]
            }
        );
        assert_eq!(m.active_id(), Some(ids[2]));
        assert!(m.get(ids[0]).is_none());
        assert!(m.get(ids[1]).is_none());
        assert!(m.get(ids[3]).is_some());
    }

    #[test]
    fn close_tabs_direction_keeps_active_when_it_survives() {
        let (mut m, ids) = mgr_with(4);
        m.select(ids[3]);
        m.close_tabs_direction(ids[1], CloseTabsDirection::Before);
        assert_eq!(m.active_id(), Some(ids[3]));
        assert_eq!(
            m.tabs().iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![ids[1], ids[2], ids[3]]
        );
    }

    #[test]
    fn close_tabs_direction_exits_split_when_partner_closed() {
        let (mut m, ids) = mgr_with(4);
        m.select(ids[0]);
        m.enter_split();
        assert!(m.is_split());
        assert_eq!(m.split_primary_tab(), Some(ids[0]));
        assert_eq!(m.split_secondary_tab(), Some(ids[1]));
        assert_eq!(
            m.close_tabs_direction(ids[2], CloseTabsDirection::Before),
            CloseManyOutcome::Closed {
                closed: vec![ids[0], ids[1]],
                active: ids[2]
            }
        );
        assert!(!m.is_split());
        assert_eq!(m.split_primary_tab(), None);
        assert_eq!(m.split_secondary_tab(), None);
        assert_eq!(m.active_id(), Some(ids[2]));
        assert!(m.get(ids[2]).is_some());
        assert!(m.get(ids[3]).is_some());
    }

    #[test]
    fn close_tabs_direction_unknown_id_is_noop() {
        let (mut m, ids) = mgr_with(3);
        m.select(ids[1]);
        assert_eq!(
            m.close_tabs_direction(999, CloseTabsDirection::Before),
            CloseManyOutcome::NotFound
        );
        assert_eq!(
            m.close_tabs_direction(999, CloseTabsDirection::After),
            CloseManyOutcome::NotFound
        );
        assert_eq!(m.len(), 3);
        assert_eq!(m.active_id(), Some(ids[1]));
        assert_eq!(
            m.tabs().iter().map(|t| t.id).collect::<Vec<_>>(),
            ids
        );
    }

    #[test]
    fn close_tabs_direction_drops_empty_groups_and_works_when_private() {
        let mut m = TabManager::new(true);
        let ids: Vec<_> = (0..4)
            .map(|i| m.open_url(&format!("https://example.com/{i}"), true))
            .collect();
        let g = m.create_group("Work", "#D4A24C");
        assert!(m.set_tab_group(ids[0], Some(g)));
        assert!(m.set_tab_group(ids[1], Some(g)));
        assert_eq!(m.groups().len(), 1);
        m.close_tabs_direction(ids[2], CloseTabsDirection::Before);
        assert!(m.groups().is_empty());
        assert!(m.is_private());
        assert_eq!(m.active_id(), Some(ids[3]));
        assert!(m.get(ids[2]).is_some());
        assert!(m.get(ids[3]).is_some());
    }

    #[test]
    fn committed_url_ignores_destination_until_page_load() {
        let (mut m, ids) = mgr_with(1);
        let id = ids[0];
        let t = m.get_mut(id).unwrap();
        // Nothing committed yet.
        assert_eq!(t.sentinel_committed_url(), Some(""));
        t.note_page_load("https://evil.test/attack");
        assert_eq!(t.sentinel_committed_url(), Some("https://evil.test/attack"));

        // Address bar: `url` becomes the destination, committed stays the loaded page.
        t.url = "https://chromewebstore.google.com/detail/x/jghecgabfgfdldnmbfkhmffcabddioke".into();
        t.begin_navigation(NavTarget::Web(t.url.clone()));
        t.note_browser_navigation();
        assert_eq!(t.sentinel_committed_url(), None);

        // Commit of the store page.
        t.note_page_load("https://chromewebstore.google.com/detail/x/jghecgabfgfdldnmbfkhmffcabddioke");
        assert_eq!(
            t.sentinel_committed_url(),
            Some("https://chromewebstore.google.com/detail/x/jghecgabfgfdldnmbfkhmffcabddioke")
        );

        // Back/Forward restore to an attacker page: pending until it commits.
        t.url = "https://evil.test/attack".into();
        t.begin_restore();
        t.note_browser_navigation();
        assert_eq!(t.sentinel_committed_url(), None);
        t.note_page_load("https://evil.test/attack");
        assert_eq!(t.sentinel_committed_url(), Some("https://evil.test/attack"));

        // Page-initiated navigation (link click) updates on commit.
        t.note_page_load("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/");
        assert_eq!(
            t.sentinel_committed_url(),
            Some("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/")
        );

        // Empty event URLs keep the last committed document; about:blank clears it.
        t.note_page_load("");
        assert!(t.sentinel_committed_url().is_some_and(|u| u.starts_with("https://addons.mozilla.org/")));
        t.note_page_load("about:blank");
        assert_eq!(t.sentinel_committed_url(), Some(""));

        // Built-in pages / dropped views clear it and any pending flag.
        t.note_page_load("https://evil.test/");
        t.note_browser_navigation();
        t.clear_committed_page();
        assert_eq!(t.sentinel_committed_url(), Some(""));
    }

    #[test]
    fn sentinel_cooldown_is_per_tab_and_three_seconds() {
        use std::time::{Duration, Instant};
        let (mut m, ids) = mgr_with(2);
        let cooldown = Duration::from_secs(3);
        let t0 = Instant::now();
        let a = m.get_mut(ids[0]).unwrap();
        assert!(!a.sentinel_cooling_down(t0, cooldown));
        a.note_sentinel_install(t0);
        assert!(a.sentinel_cooling_down(t0 + Duration::from_millis(50), cooldown));
        assert!(a.sentinel_cooling_down(t0 + Duration::from_millis(2999), cooldown));
        assert!(!a.sentinel_cooling_down(t0 + Duration::from_secs(3), cooldown));
        let b = m.get_mut(ids[1]).unwrap();
        assert!(!b.sentinel_cooling_down(t0 + Duration::from_millis(50), cooldown));
    }
}

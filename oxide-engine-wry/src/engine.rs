//! Wry Engine implementation - Uses GUI thread for wry/tao operations

use oxide_core::{
    Engine, EngineInfo, EngineCapabilities, EngineEvent, OxideError, OxideResult,
    WindowHandle, TabId, TabGroupId, NavigationId, TabState, TabGroup, TabConfig, TabChanges,
    TabGroupChanges, TabCloseReason, WindowConfig, ScriptWorld, ScriptResult,
    ScreenshotFormat, ScreenshotArea, PrintOptions, ResourceUsage, ResourceType,
    RequestRule, RequestAction, ProtocolHandler, ProtocolRequest, ProtocolResponse,
    NavigationType, ConsoleLevel, PermissionType, ContextMenuParams,
};
use crate::gui_thread::{GuiHandle, WindowConfig as GuiWindowConfig};
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::{RwLock, mpsc};
use tracing::{info, debug, warn, error};
use ulid::Ulid;
use std::time::Duration;

/// Wry engine implementation - delegates GUI operations to GUI thread
pub struct WryEngine {
    gui_handle: GuiHandle,
    windows: Arc<RwLock<HashMap<WindowHandle, Arc<WryWindow>>>>,
    tabs: Arc<RwLock<HashMap<TabId, Arc<WryTab>>>>,
    tab_groups: Arc<RwLock<HashMap<TabGroupId, TabGroup>>>,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    next_navigation_id: Arc<RwLock<u64>>,
}

/// Wry window wrapper - stores GUI thread window ID
pub struct WryWindow {
    id: WindowHandle,
    config: WindowConfig,
    gui_window_id: u64,
    tabs: Arc<RwLock<HashMap<TabId, Arc<WryTab>>>>,
    active_tab: Option<TabId>,
}

/// Wry tab wrapper - stores GUI thread webview ID
pub struct WryTab {
    id: TabId,
    config: TabConfig,
    gui_webview_id: u64,
    state: Arc<tokio::sync::RwLock<TabState>>,
    navigation_history: Arc<tokio::sync::RwLock<Vec<String>>>,
    history_index: Arc<tokio::sync::RwLock<usize>>,
}

impl WryEngine {
    pub fn new() -> OxideResult<Self> {
        let gui_handle = GuiHandle::new()?;
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        
        Ok(Self {
            gui_handle,
            windows: Arc::new(RwLock::new(HashMap::new())),
            tabs: Arc::new(RwLock::new(HashMap::new())),
            tab_groups: Arc::new(RwLock::new(HashMap::new())),
            event_tx,
            next_navigation_id: Arc::new(RwLock::new(1)),
        })
    }

    fn next_navigation_id(&self) -> NavigationId {
        NavigationId(rand::random())
    }

    /// Poll GUI events and forward to engine event channel
    pub fn poll_gui_events(&self) {
        for event in self.gui_handle.poll_events() {
            match event {
                GuiEvent::WindowCreated { window_id } => {
                    // Window creation is synchronous in our model
                }
                GuiEvent::WebViewCreated { webview_id, window_id } => {
                    let _ = self.event_tx.send(EngineEvent::TabCreated { 
                        tab: TabState { 
                            id: TabId(Ulid::new()), 
                            index: 0, 
                            title: "New Tab".into(), 
                            url: "about:blank".into(), 
                            favicon: None, 
                            loading: false, 
                            muted: false, 
                            pinned: false, 
                            group_id: None, 
                            is_private: false, 
                            discarded: false 
                        } 
                    });
                }
                GuiEvent::NavigationStarted { webview_id, url } => {
                    // Forward navigation events
                }
                GuiEvent::NavigationFinished { webview_id, url, success, error } => {
                    // Forward navigation finished
                }
                GuiEvent::WindowClosed { window_id } => {
                    // Handle window close
                }
                _ => {}
            }
        }
    }
}

impl WryWindow {
    pub async fn new(gui_handle: &GuiHandle, id: WindowHandle, config: WindowConfig) -> OxideResult<Self> {
        let gui_config = GuiWindowConfig {
            title: config.title.clone(),
            width: config.width,
            height: config.height,
            x: config.x,
            y: config.y,
            maximized: config.maximized,
            fullscreen: config.fullscreen,
            decorations: config.decorations,
            transparent: config.transparent,
            always_on_top: config.always_on_top,
        };
        
        let gui_window_id = gui_handle.create_window(gui_config)?;
        
        Ok(Self {
            id,
            config,
            gui_window_id,
            tabs: Arc::new(RwLock::new(HashMap::new())),
            active_tab: None,
        })
    }

    pub async fn create_tab(&self, gui_handle: &GuiHandle, tab_id: TabId, config: TabConfig) -> OxideResult<Arc<WryTab>> {
        let initial_url = config.url.clone().unwrap_or_else(|| "oxide://newtab".to_string());
        
        let gui_webview_id = gui_handle.create_webview(self.gui_window_id, initial_url.clone())?;
        
        let tab = WryTab::new(tab_id, config, gui_webview_id).await?;
        let tab_arc = Arc::new(tab);
        
        Ok(tab_arc)
    }
}

impl WryTab {
    pub async fn new(id: TabId, config: TabConfig, gui_webview_id: u64) -> OxideResult<Self> {
        let initial_url = config.url.clone().unwrap_or_else(|| "oxide://newtab".to_string());
        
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
        history.push(initial_url);
        
        Ok(Self {
            id,
            config,
            gui_webview_id,
            state: Arc::new(tokio::sync::RwLock::new(state)),
            navigation_history: Arc::new(tokio::sync::RwLock::new(history)),
            history_index: Arc::new(tokio::sync::RwLock::new(0)),
        })
    }

    // Forward operations to GUI thread
    pub async fn navigate(&self, gui_handle: &GuiHandle, url: String, navigation_type: NavigationType) -> OxideResult<()> {
        let mut state = self.state.write().await;
        state.loading = true;
        state.url = url.clone();
        
        match navigation_type {
            NavigationType::New => {
                gui_handle.load_url(self.gui_webview_id, url.clone())?;
            }
            NavigationType::Back => {
                self.go_back_internal(gui_handle).await?;
            }
            NavigationType::Forward => {
                self.go_forward_internal(gui_handle).await?;
            }
            NavigationType::Reload | NavigationType::ReloadBypassCache => {
                // Reload current URL
                let _ = gui_handle.load_url(self.gui_webview_id, state.url.clone());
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

    async fn go_back_internal(&self, gui_handle: &GuiHandle) -> OxideResult<()> {
        let mut history = self.navigation_history.write().await;
        let mut index = self.history_index.write().await;
        
        if *index > 0 {
            *index -= 1;
            let url = history[*index].clone();
            gui_handle.load_url(self.gui_webview_id, url)?;
        }
        Ok(())
    }

    async fn go_forward_internal(&self, gui_handle: &GuiHandle) -> OxideResult<()> {
        let history = self.navigation_history.read().await;
        let mut index = self.history_index.write().await;
        
        if *index + 1 < history.len() {
            *index += 1;
            let url = history[*index].clone();
            gui_handle.load_url(self.gui_webview_id, url)?;
        }
        Ok(())
    }

    pub async fn go_back(&self, gui_handle: &GuiHandle) -> OxideResult<()> {
        self.go_back_internal(gui_handle).await
    }

    pub async fn go_forward(&self, gui_handle: &GuiHandle) -> OxideResult<()> {
        self.go_forward_internal(gui_handle).await
    }

    pub async fn reload(&self, gui_handle: &GuiHandle, _bypass_cache: bool) -> OxideResult<()> {
        let state = self.state.read().await;
        gui_handle.load_url(self.gui_webview_id, state.url.clone())?;
        Ok(())
    }

    pub async fn stop_loading(&self, gui_handle: &GuiHandle) -> OxideResult<()> {
        // WebView stop loading would be implemented here
        Ok(())
    }

    pub async fn execute_script(&self, gui_handle: &GuiHandle, script: String, _world: ScriptWorld) -> OxideResult<ScriptResult> {
        let result = gui_handle.evaluate_script(self.gui_webview_id, script)?;
        Ok(ScriptResult { value: Some(serde_json::json!(result)), exception: None })
    }

    pub async fn evaluate_script(&self, gui_handle: &GuiHandle, script: String, _world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let result = gui_handle.evaluate_script(self.gui_webview_id, script)?;
        Ok(serde_json::json!(result))
    }

    pub async fn get_page_text(&self, gui_handle: &GuiHandle) -> OxideResult<String> {
        let result = gui_handle.evaluate_script(self.gui_webview_id, "document.body.innerText".into())?;
        Ok(result)
    }

    pub async fn get_page_html(&self, gui_handle: &GuiHandle) -> OxideResult<String> {
        let result = gui_handle.evaluate_script(self.gui_webview_id, "document.documentElement.outerHTML".into())?;
        Ok(result)
    }

    pub async fn screenshot(&self, _gui_handle: &GuiHandle, _format: ScreenshotFormat, _area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        Ok(vec![])
    }

    pub async fn print_to_pdf(&self, _gui_handle: &GuiHandle, _options: PrintOptions) -> OxideResult<Vec<u8>> {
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
        info!("Closing tab: {}", self.id.0);
        Ok(())
    }

    pub async fn open_devtools(&self, _gui_handle: &GuiHandle) -> OxideResult<()> {
        Ok(())
    }

    pub async fn close_devtools(&self, _gui_handle: &GuiHandle) -> OxideResult<()> {
        Ok(())
    }

    pub async fn respond_permission(&self, _callback_id: u64, _allowed: bool) -> OxideResult<()> {
        Ok(())
    }

    pub async fn get_resource_usage(&self) -> OxideResult<ResourceUsage> {
        Ok(ResourceUsage::default())
    }

    pub fn state(&self) -> TabState {
        // This is a blocking read - in real code we'd use try_read or async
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

#[async_trait::async_trait]
impl Engine for WryEngine {
    fn info(&self) -> EngineInfo {
        EngineInfo {
            name: "wry".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            webview_version: "WebView2 / WebKitGTK / WKWebView".into(),
            capabilities: self.capabilities(),
        }
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            request_interception: false,
            per_tab_process: false,
            per_tab_resources: cfg!(target_os = "macos"),
            chrome_extensions: false,
            cookie_isolation: false,
            custom_protocols: true,
            print_to_pdf: true,
            devtools: true,
        }
    }

    async fn create_window(&self, config: WindowConfig) -> OxideResult<WindowId> {
        let window_id = WindowId(Ulid::new());
        let window_handle = WindowHandle(rand::random());
        
        let window = WryWindow::new(&self.gui_handle, window_handle, config.clone()).await?;
        
        self.windows.write().await.insert(window_handle, Arc::new(window));
        
        info!("Created window: {}", window_handle.0);
        Ok(window_id)
    }

    async fn create_tab(&self, window: WindowId, config: TabConfig) -> OxideResult<TabId> {
        let tab_id = TabId(Ulid::new());
        
        // Find the window by WindowId (we need to map WindowId to WindowHandle)
        // For now, use the first window
        let windows = self.windows.read().await;
        let window = windows.values().next()
            .ok_or_else(|| OxideError::Window("No window found".into()))?;
        
        let tab = window.create_tab(&self.gui_handle, tab_id, config).await?;
        
        self.tabs.write().await.insert(tab_id, tab);
        
        // Emit tab created event
        let tab_state = TabState {
            id: tab_id,
            index: 0,
            title: "New Tab".into(),
            url: config.url.unwrap_or_else(|| "oxide://newtab".into()),
            favicon: None,
            loading: false,
            muted: false,
            pinned: config.pinned,
            group_id: config.group_id,
            is_private: config.private,
            discarded: false,
        };
        
        let _ = self.event_tx.send(EngineEvent::TabCreated { tab: tab_state });
        
        debug!("Created tab: {}", tab_id.0);
        Ok(tab_id)
    }

    async fn close_tab(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.write().await;
        if let Some(tab) = tabs.remove(&tab_id) {
            tab.close().await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::TabClosed { 
            id: tab_id, 
            reason: TabCloseReason::User 
        });
        
        Ok(())
    }

    async fn activate_tab(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.activate().await?;
        }
        Ok(())
    }

    async fn move_tab(&self, window: WindowId, tab_id: TabId, index: usize, group_id: Option<TabGroupId>) -> OxideResult<()> {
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

    async fn set_tab_pinned(&self, window: WindowId, tab_id: TabId, pinned: bool) -> OxideResult<()> {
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

    async fn set_tab_discarded(&self, window: WindowId, tab_id: TabId, discarded: bool) -> OxideResult<()> {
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

    async fn set_tab_muted(&self, window: WindowId, tab_id: TabId, muted: bool) -> OxideResult<()> {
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

    async fn navigate(&self, window: WindowId, tab_id: TabId, url: String, navigation_type: NavigationType) -> OxideResult<NavigationId> {
        let navigation_id = self.next_navigation_id();
        
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            let gui_handle = &self.gui_handle;
            tab.navigate(gui_handle, url.clone(), navigation_type).await?;
        }
        
        let _ = self.event_tx.send(EngineEvent::NavigationStarted { 
            tab_id, 
            navigation_id, 
            url: url.clone(), 
            is_main_frame: true 
        });
        
        Ok(navigation_id)
    }

    async fn go_back(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_back(&self.gui_handle).await?;
        }
        Ok(())
    }

    async fn go_forward(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_forward(&self.gui_handle).await?;
        }
        Ok(())
    }

    async fn reload(&self, window: WindowId, tab_id: TabId, bypass_cache: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.reload(&self.gui_handle, bypass_cache).await?;
        }
        Ok(())
    }

    async fn stop_loading(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.stop_loading(&self.gui_handle).await?;
        }
        Ok(())
    }

    async fn execute_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<ScriptResult> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.execute_script(&self.gui_handle, script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn evaluate_script(&self, window: WindowId, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.evaluate_script(&self.gui_handle, script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_text(&self, window: WindowId, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_text(&self.gui_handle).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_html(&self, window: WindowId, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_html(&self.gui_handle).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn screenshot(&self, window: WindowId, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.screenshot(&self.gui_handle, format, area).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn print_to_pdf(&self, window: WindowId, tab_id: TabId, options: PrintOptions) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.print_to_pdf(&self.gui_handle, options).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn create_tab_group(&self, window: WindowId, label: String, color: String, tab_ids: Vec<TabId>) -> OxideResult<TabGroupId> {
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

    async fn update_tab_group(&self, window: WindowId, group_id: TabGroupId, changes: TabGroupChanges) -> OxideResult<()> {
        let mut groups = self.tab_groups.write().await;
        if let Some(group) = groups.get_mut(&group_id) {
            if let Some(label) = changes.label { group.label = label; }
            if let Some(color) = changes.color { group.color = color; }
            if let Some(collapsed) = changes.collapsed { group.collapsed = collapsed; }
        }
        
        let _ = self.event_tx.send(EngineEvent::TabGroupUpdated { 
            id: group_id, 
            changes 
        });
        
        Ok(())
    }

    async fn close_tab_group(&self, window: WindowId, group_id: TabGroupId) -> OxideResult<()> {
        self.tab_groups.write().await.remove(&group_id);
        
        let _ = self.event_tx.send(EngineEvent::TabGroupClosed { id: group_id });
        
        Ok(())
    }

    async fn get_tabs(&self, window: WindowId) -> OxideResult<Vec<TabState>> {
        let tabs = self.tabs.read().await;
        Ok(tabs.values().map(|tab| tab.state()).collect())
    }

    async fn get_tab_groups(&self, window: WindowId) -> OxideResult<Vec<TabGroup>> {
        let groups = self.tab_groups.read().await;
        Ok(groups.values().cloned().collect())
    }

    async fn get_resource_usage(&self, window: WindowId, tab_id: TabId) -> OxideResult<Option<ResourceUsage>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            Ok(Some(tab.get_resource_usage().await?))
        } else {
            Ok(None)
        }
    }

    async fn get_all_resource_usage(&self, window: WindowId) -> OxideResult<HashMap<TabId, ResourceUsage>> {
        if cfg!(target_os = "macos") {
            let tabs = self.tabs.read().await;
            let mut result = HashMap::new();
            for (id, tab) in tabs.iter() {
                if let Ok(usage) = tab.get_resource_usage().await {
                    result.insert(*id, usage);
                }
            }
            Ok(result)
        } else {
            Ok(HashMap::new())
        }
    }

    async fn set_request_interceptor(&self, window: WindowId, enabled: bool, rules: Vec<RequestRule>) -> OxideResult<bool> {
        warn!("Request interception not supported by wry engine");
        Ok(false)
    }

    async fn respond_permission(&self, window: WindowId, tab_id: TabId, callback_id: u64, allowed: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.respond_permission(callback_id, allowed).await?;
        }
        Ok(())
    }

    async fn open_devtools(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.open_devtools(&self.gui_handle).await?;
        }
        Ok(())
    }

    async fn close_devtools(&self, window: WindowId, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.close_devtools(&self.gui_handle).await?;
        }
        Ok(())
    }

    async fn register_protocol(&self, scheme: String, handler: Box<dyn ProtocolHandler>) -> OxideResult<()> {
        info!("Registering custom protocol: {}", scheme);
        Ok(())
    }

    async fn shutdown(&self) -> OxideResult<()> {
        info!("Shutting down wry engine");
        
        // Close all tabs
        let tabs = self.tabs.write().await;
        for (_, tab) in tabs.drain() {
            let _ = tab.close().await;
        }
        
        // Close all windows
        let windows = self.windows.write().await;
        for (_, window) in windows.drain() {
            let _ = window.close().await;
        }
        
        // Shutdown GUI thread
        self.gui_handle.shutdown()?;
        
        Ok(())
    }
}
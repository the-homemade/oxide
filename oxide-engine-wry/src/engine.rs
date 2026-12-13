//! Wry Engine implementation

use oxide_core::{
    Engine, EngineInfo, EngineCapabilities, EngineEvent, OxideError, OxideResult,
    WindowHandle, TabId, TabGroupId, NavigationId, TabState, TabGroup, TabConfig, TabChanges,
    TabGroupChanges, TabCloseReason, WindowConfig, ScriptWorld, ScriptResult,
    ScreenshotFormat, ScreenshotArea, PrintOptions, ResourceUsage, ResourceType,
    RequestRule, RequestAction, ProtocolHandler, ProtocolRequest, ProtocolResponse,
    NavigationType, ConsoleLevel, PermissionType, ContextMenuParams,
};
use crate::window::WryWindow;
use crate::tab::WryTab;
use wry::WebViewBuilder;
use tao::event_loop::EventLoop;
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::{RwLock, mpsc};
use tracing::{info, debug, warn, error};
use ulid::Ulid;
use std::time::Duration;

/// Wry engine implementation
pub struct WryEngine {
    event_loop: Option<EventLoop<()>>,
    windows: Arc<RwLock<HashMap<WindowHandle, Arc<WryWindow>>>>,
    tabs: Arc<RwLock<HashMap<TabId, Arc<WryTab>>>>,
    tab_groups: Arc<RwLock<HashMap<TabGroupId, TabGroup>>>,
    event_tx: mpsc::UnboundedSender<EngineEvent>,
    next_navigation_id: Arc<RwLock<u64>>,
}

impl WryEngine {
    pub fn new() -> OxideResult<Self> {
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        
        Ok(Self {
            event_loop: None,
            windows: Arc::new(RwLock::new(HashMap::new())),
            tabs: Arc::new(RwLock::new(HashMap::new())),
            tab_groups: Arc::new(RwLock::new(HashMap::new())),
            event_tx,
            next_navigation_id: Arc::new(RwLock::new(1)),
        })
    }

    fn next_navigation_id(&self) -> NavigationId {
        // In a real implementation, this would be atomic
        NavigationId(rand::random())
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
            request_interception: false,  // wry doesn't support this
            per_tab_process: false,       // Single renderer on Windows/Linux
            per_tab_resources: cfg!(target_os = "macos"), // Only on macOS with WKWebView
            chrome_extensions: false,     // No .crx support
            cookie_isolation: false,      // Limited profile support
            custom_protocols: true,       // wry supports custom protocols
            print_to_pdf: true,
            devtools: true,
        }
    }

    async fn create_window(&self, config: WindowConfig) -> OxideResult<WindowHandle> {
        let window_id = WindowHandle(rand::random());
        
        // Create tao event loop if not exists
        let event_loop = if self.event_loop.is_none() {
            Some(EventLoop::new())
        } else {
            None
        };
        
        // Create wry window
        let window = WryWindow::new(window_id, config, event_loop).await?;
        
        self.windows.write().await.insert(window_id, Arc::new(window));
        
        info!("Created window: {}", window_id.0);
        Ok(window_id)
    }

    async fn create_tab(&self, window: WindowHandle, config: TabConfig) -> OxideResult<TabId> {
        let tab_id = TabId(Ulid::new());
        
        let windows = self.windows.read().await;
        let window = windows.get(&window)
            .ok_or_else(|| OxideError::Window("Window not found".into()))?;
        
        let tab = window.create_tab(tab_id, config).await?;
        
        self.tabs.write().await.insert(tab_id, Arc::new(tab));
        
        // Emit tab created event
        let tab_state = TabState {
            id: tab_id,
            index: 0, // Would be determined by window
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
        
        debug!("Created tab: {} in window: {}", tab_id.0, window.0);
        Ok(tab_id)
    }

    async fn close_tab(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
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

    async fn activate_tab(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.activate().await?;
        }
        Ok(())
    }

    async fn move_tab(&self, window: WindowHandle, tab_id: TabId, index: usize, group_id: Option<TabGroupId>) -> OxideResult<()> {
        // Update tab group membership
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

    async fn set_tab_pinned(&self, window: WindowHandle, tab_id: TabId, pinned: bool) -> OxideResult<()> {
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

    async fn set_tab_discarded(&self, window: WindowHandle, tab_id: TabId, discarded: bool) -> OxideResult<()> {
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

    async fn set_tab_muted(&self, window: WindowHandle, tab_id: TabId, muted: bool) -> OxideResult<()> {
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

    async fn navigate(&self, window: WindowHandle, tab_id: TabId, url: String, navigation_type: NavigationType) -> OxideResult<NavigationId> {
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

    async fn go_back(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_back().await?;
        }
        Ok(())
    }

    async fn go_forward(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.go_forward().await?;
        }
        Ok(())
    }

    async fn reload(&self, window: WindowHandle, tab_id: TabId, bypass_cache: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.reload(bypass_cache).await?;
        }
        Ok(())
    }

    async fn stop_loading(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.stop_loading().await?;
        }
        Ok(())
    }

    async fn execute_script(&self, window: WindowHandle, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<ScriptResult> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.execute_script(script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn evaluate_script(&self, window: WindowHandle, tab_id: TabId, script: String, world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.evaluate_script(script, world).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_text(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_text().await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn get_page_html(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<String> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.get_page_html().await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn screenshot(&self, window: WindowHandle, tab_id: TabId, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.screenshot(format, area).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn print_to_pdf(&self, window: WindowHandle, tab_id: TabId, options: PrintOptions) -> OxideResult<Vec<u8>> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.print_to_pdf(options).await
        } else {
            Err(OxideError::Tab("Tab not found".into()))
        }
    }

    async fn create_tab_group(&self, window: WindowHandle, label: String, color: String, tab_ids: Vec<TabId>) -> OxideResult<TabGroupId> {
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

    async fn update_tab_group(&self, window: WindowHandle, group_id: TabGroupId, changes: TabGroupChanges) -> OxideResult<()> {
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

    async fn close_tab_group(&self, window: WindowHandle, group_id: TabGroupId) -> OxideResult<()> {
        self.tab_groups.write().await.remove(&group_id);
        
        let _ = self.event_tx.send(EngineEvent::TabGroupClosed { id: group_id });
        
        Ok(())
    }

    async fn get_tabs(&self, window: WindowHandle) -> OxideResult<Vec<TabState>> {
        // In a real implementation, this would query the window's tab strip
        let tabs = self.tabs.read().await;
        Ok(tabs.values().map(|tab| tab.state()).collect())
    }

    async fn get_tab_groups(&self, window: WindowHandle) -> OxideResult<Vec<TabGroup>> {
        let groups = self.tab_groups.read().await;
        Ok(groups.values().cloned().collect())
    }

    async fn get_resource_usage(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<Option<ResourceUsage>> {
        // wry doesn't support per-tab resources on Windows/Linux
        if cfg!(target_os = "macos") {
            let tabs = self.tabs.read().await;
            if let Some(tab) = tabs.get(&tab_id) {
                Ok(Some(tab.get_resource_usage().await?))
            } else {
                Ok(None)
            }
        } else {
            Ok(None)
        }
    }

    async fn get_all_resource_usage(&self, window: WindowHandle) -> OxideResult<HashMap<TabId, ResourceUsage>> {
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

    async fn set_request_interceptor(&self, window: WindowHandle, enabled: bool, rules: Vec<RequestRule>) -> OxideResult<bool> {
        // wry doesn't support request interception
        warn!("Request interception not supported by wry engine");
        Ok(false)
    }

    async fn respond_permission(&self, window: WindowHandle, tab_id: TabId, callback_id: u64, allowed: bool) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.respond_permission(callback_id, allowed).await?;
        }
        Ok(())
    }

    async fn open_devtools(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.open_devtools().await?;
        }
        Ok(())
    }

    async fn close_devtools(&self, window: WindowHandle, tab_id: TabId) -> OxideResult<()> {
        let tabs = self.tabs.read().await;
        if let Some(tab) = tabs.get(&tab_id) {
            tab.close_devtools().await?;
        }
        Ok(())
    }

    async fn register_protocol(&self, scheme: String, handler: Box<dyn ProtocolHandler>) -> OxideResult<()> {
        // wry supports custom protocols via WebViewBuilder
        // This would be registered at webview creation time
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
        
        Ok(())
    }
}
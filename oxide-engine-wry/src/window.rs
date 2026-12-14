//! Wry Window implementation - GUI thread version

use oxide_core::{OxideError, OxideResult, WindowConfig, TabId, TabConfig, WindowHandle};
use crate::tab::WryTab;
use crate::gui_thread::{GuiHandle, WindowConfig as GuiWindowConfig};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use tracing::{info, debug};
use ulid::Ulid;

/// Wry window wrapper - stores GUI thread window ID
pub struct WryWindow {
    id: WindowHandle,
    config: WindowConfig,
    gui_window_id: u64,
    tabs: Arc<RwLock<HashMap<TabId, Arc<WryTab>>>>,
    active_tab: Option<TabId>,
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
        
        self.tabs.write().await.insert(tab_id, tab_arc.clone());
        
        if self.active_tab.is_none() {
            self.active_tab = Some(tab_id);
        }
        
        Ok(tab_arc)
    }

    pub async fn close_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.tabs.write().await.remove(&tab_id);
        Ok(())
    }

    pub async fn activate_tab(&self, tab_id: TabId) -> OxideResult<()> {
        if self.tabs.read().await.contains_key(&tab_id) {
            self.active_tab = Some(tab_id);
        }
        Ok(())
    }

    pub async fn get_tab(&self, tab_id: TabId) -> Option<Arc<WryTab>> {
        self.tabs.read().await.get(&tab_id).cloned()
    }

    pub async fn close(&self) -> OxideResult<()> {
        info!("Closing window: {}", self.id.0);
        Ok(())
    }
}
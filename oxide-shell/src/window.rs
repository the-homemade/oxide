//! Window management

use oxide_core::{Engine, OxideError, OxideResult, WindowConfig, TabId, WindowId, TabState, TabGroup, TabGroupId, ResourceUsage};
use tokio::sync::{mpsc, RwLock};
use std::sync::Arc;
use std::collections::HashMap;
use tracing::{info, debug, warn};
use wry::WebView;
use tao::event_loop::EventLoopProxy;
use crate::app::AppCommand;

/// Manages browser windows
#[derive(Clone)]
pub struct WindowManager {
    windows: Arc<RwLock<HashMap<WindowId, WindowState>>>,
    event_loop_proxy: Option<EventLoopProxy<AppCommand>>,
    app_command_tx: mpsc::UnboundedSender<AppCommand>,
}

struct WindowState {
    id: WindowId,
    config: WindowConfig,
    webview: Option<WebView>,
    focused_tab: Option<TabId>,
    is_focused: bool,
    is_maximized: bool,
    is_fullscreen: bool,
}

impl WindowManager {
    pub fn new(app_command_tx: mpsc::UnboundedSender<AppCommand>) -> Self {
        Self {
            windows: Arc::new(RwLock::new(HashMap::new())),
            event_loop_proxy: None,
            app_command_tx,
        }
    }

    pub fn set_event_loop_proxy(&mut self, proxy: EventLoopProxy<AppCommand>) {
        self.event_loop_proxy = Some(proxy);
    }

    pub async fn create_window(&self, window_id: WindowId, config: WindowConfig, engine: Arc<dyn Engine>) -> OxideResult<()> {
        info!("Creating window: {}", window_id);
        
        // Create the actual window via engine
        let window_handle = engine.create_window(config.clone()).await?;
        
        let state = WindowState {
            id: window_id,
            config,
            webview: None, // Will be set by engine
            focused_tab: None,
            is_focused: true,
            is_maximized: false,
            is_fullscreen: false,
        };
        
        self.windows.write().await.insert(window_id, state);
        
        Ok(())
    }

    pub async fn close_window(&self, window_id: WindowId) -> OxideResult<()> {
        info!("Closing window: {}", window_id);
        self.windows.write().await.remove(&window_id);
        Ok(())
    }

    pub async fn get_window(&self, window_id: WindowId) -> Option<WindowConfig> {
        self.windows.read().await.get(&window_id).map(|w| w.config.clone())
    }

    pub async fn update_window_config(&self, window_id: WindowId, config: WindowConfig) -> OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.config = config;
            Ok(())
        } else {
            Err(OxideError::Window("Window not found".into()))
        }
    }

    pub async fn set_focused_tab(&self, window_id: WindowId, tab_id: Option<TabId>) -> OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.focused_tab = tab_id;
            Ok(())
        } else {
            Err(OxideError::Window("Window not found".into()))
        }
    }

    pub async fn get_focused_tab(&self, window_id: WindowId) -> Option<TabId> {
        self.windows.read().await.get(&window_id).and_then(|w| w.focused_tab)
    }

    pub async fn set_window_focused(&self, window_id: WindowId, focused: bool) -> OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.is_focused = focused;
            Ok(())
        } else {
            Err(OxideError::Window("Window not found".into()))
        }
    }

    pub async fn get_focused_window(&self) -> Option<WindowId> {
        let windows = self.windows.read().await;
        windows.iter()
            .find(|(_, w)| w.is_focused)
            .map(|(id, _)| *id)
    }

    pub async fn window_count(&self) -> usize {
        self.windows.read().await.len()
    }

    pub async fn get_all_windows(&self) -> Vec<WindowId> {
        self.windows.read().await.keys().copied().collect()
    }

    pub async fn get_all_window_configs(&self) -> Vec<(WindowId, WindowConfig)> {
        self.windows.read().await
            .iter()
            .map(|(id, w)| (*id, w.config.clone()))
            .collect()
    }
}
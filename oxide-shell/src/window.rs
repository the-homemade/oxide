//! Window management

use oxide_core::{Engine, OxideError, OxideResult, WindowConfig, TabId, WindowId, TabState, TabGroup, TabGroupId, ResourceUsage};
use tokio::sync::{mpsc, RwLock};
use std::sync::Arc;
use std::collections::HashMap;
use tracing::{info, debug, warn};
use crate::app::AppCommand;

/// Manages browser windows
#[derive(Clone)]
pub struct WindowManager {
    windows: Arc<tokio::sync::RwLock<HashMap<WindowId, WindowState>>>,
    app_command_tx: mpsc::UnboundedSender<crate::app::AppCommand>,
}

struct WindowState {
    id: WindowId,
    config: WindowConfig,
    webview_handle: Option<u64>, // CEF browser ID
    focused_tab: Option<TabId>,
    is_focused: bool,
    is_maximized: bool,
    is_fullscreen: bool,
}

impl WindowManager {
    pub fn new(app_command_tx: mpsc::UnboundedSender<crate::app::AppCommand>) -> Self {
        Self {
            windows: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            app_command_tx,
        }
    }

    pub async fn create_window(&self, window_id: WindowId, config: WindowConfig, engine: Arc<dyn oxide_core::Engine>) -> oxide_core::OxideResult<()> {
        info!("Creating window: {}", window_id);
        
        // Create the actual window via engine
        let window_handle = engine.create_window(config.clone()).await?;
        
        let state = WindowState {
            id: window_id,
            config,
            webview_handle: None, // Will be set by engine
            focused_tab: None,
            is_focused: true,
            is_maximized: false,
            is_fullscreen: false,
        };
        
        self.windows.write().await.insert(window_id, state);
        
        Ok(())
    }

    pub async fn close_window(&self, window_id: WindowId) -> oxide_core::OxideResult<()> {
        info!("Closing window: {}", window_id);
        self.windows.write().await.remove(&window_id);
        Ok(())
    }

    pub async fn get_window(&self, window_id: WindowId) -> Option<WindowConfig> {
        self.windows.read().await.get(&window_id).map(|w| w.config.clone())
    }

    pub async fn update_window_config(&self, window_id: WindowId, config: WindowConfig) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.config = config;
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn get_all_windows(&self) -> Vec<WindowId> {
        self.windows.read().await.keys().cloned().collect()
    }

    pub async fn get_window_count(&self) -> usize {
        self.windows.read().await.len()
    }

    pub async fn set_focused_tab(&self, window_id: WindowId, tab_id: Option<oxide_core::TabId>) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.focused_tab = tab_id;
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn get_focused_tab(&self, window_id: WindowId) -> Option<oxide_core::TabId> {
        self.windows.read().await.get(&window_id).map(|w| w.focused_tab).flatten()
    }

    pub async fn get_focused_window(&self) -> Option<WindowId> {
        self.windows.read().await.iter()
            .find(|(_, state)| state.is_focused)
            .map(|(id, _)| *id)
    }

    pub async fn set_window_focused(&self, window_id: WindowId, focused: bool) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.is_focused = focused;
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn set_window_maximized(&self, window_id: WindowId, maximized: bool) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.is_maximized = maximized;
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn set_window_fullscreen(&self, window_id: WindowId, fullscreen: bool) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.is_fullscreen = fullscreen;
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn set_webview_handle(&self, window_id: WindowId, handle: u64) -> oxide_core::OxideResult<()> {
        if let Some(state) = self.windows.write().await.get_mut(&window_id) {
            state.webview_handle = Some(handle);
            Ok(())
        } else {
            Err(oxide_core::OxideError::Window("Window not found".into()))
        }
    }

    pub async fn get_webview_handle(&self, window_id: WindowId) -> Option<u64> {
        self.windows.read().await.get(&window_id).and_then(|w| w.webview_handle)
    }
}
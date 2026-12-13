//! Wry Window implementation

use oxide_core::{OxideError, OxideResult, WindowConfig, TabId, TabConfig, WindowHandle};
use crate::tab::WryTab;
use wry::{WebViewBuilder, WebView};
use tao::event_loop::EventLoop;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use tracing::{info, debug};
use ulid::Ulid;

/// Wry window wrapper
pub struct WryWindow {
    id: WindowHandle,
    config: WindowConfig,
    webview: Option<WebView>,
    tabs: Arc<RwLock<HashMap<TabId, Arc<WryTab>>>>,
    active_tab: Option<TabId>,
}

impl WryWindow {
    pub async fn new(id: WindowHandle, config: WindowConfig, event_loop: Option<EventLoop<()>>) -> OxideResult<Self> {
        info!("Creating wry window: {}", id.0);
        
        // Create webview
        let webview = Self::create_webview(&config, event_loop)?;
        
        Ok(Self {
            id,
            config,
            webview: Some(webview),
            tabs: Arc::new(RwLock::new(HashMap::new())),
            active_tab: None,
        })
    }

    fn create_webview(config: &WindowConfig, event_loop: Option<EventLoop<()>>) -> OxideResult<WebView> {
        let builder = WebViewBuilder::new()
            .with_title(&config.title)
            .with_inner_size(config.width, config.height)
            .with_decorations(config.decorations)
            .with_transparent(config.transparent)
            .with_maximized(config.maximized)
            .with_fullscreen(config.fullscreen)
            .with_always_on_top(config.always_on_top);
        
        // Set position if specified
        if let (Some(x), Some(y)) = (config.x, config.y) {
            builder.with_position(x, y);
        }
        
        // Build webview
        let webview = if let Some(event_loop) = event_loop {
            builder.build(&event_loop)?
        } else {
            builder.build()?
        };
        
        Ok(webview)
    }

    pub async fn create_tab(&self, tab_id: TabId, config: TabConfig) -> OxideResult<Arc<WryTab>> {
        let tab = WryTab::new(tab_id, config, self.webview.as_ref().unwrap().clone()).await?;
        let tab_arc = Arc::new(tab);
        
        self.tabs.write().await.insert(tab_id, tab_arc.clone());
        
        if self.active_tab.is_none() {
            // Would activate this tab
        }
        
        Ok(tab_arc)
    }

    pub async fn close_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.tabs.write().await.remove(&tab_id);
        Ok(())
    }

    pub async fn activate_tab(&self, tab_id: TabId) -> OxideResult<()> {
        // In a real implementation, this would switch the webview's content
        // For wry, we'd need to manage multiple webviews or use a single webview with navigation
        self.active_tab = Some(tab_id);
        Ok(())
    }

    pub async fn close(&self) -> OxideResult<()> {
        info!("Closing wry window: {}", self.id.0);
        // Webview cleanup would happen here
        Ok(())
    }
}
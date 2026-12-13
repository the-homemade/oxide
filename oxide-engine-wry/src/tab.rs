//! Wry Tab implementation

use oxide_core::{OxideError, OxideResult, TabId, TabConfig, TabState, ScriptWorld, ScriptResult, ScreenshotFormat, ScreenshotArea, PrintOptions, ResourceUsage, NavigationType};
use crate::webview_registry::{WebViewHandle, with_webview, with_webview_mut};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info};
use ulid::Ulid;

/// Wry tab wrapper - uses WebViewHandle instead of WebView directly
pub struct WryTab {
    id: TabId,
    config: TabConfig,
    webview_handle: WebViewHandle,
    state: Arc<tokio::sync::RwLock<TabState>>,
    navigation_history: Arc<tokio::sync::RwLock<Vec<String>>>,
    history_index: Arc<tokio::sync::RwLock<usize>>,
}

impl WryTab {
    pub async fn new(id: TabId, config: TabConfig, webview_handle: WebViewHandle) -> OxideResult<Self> {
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
        
        // Navigate to initial URL
        // webview.load_url(&initial_url); // Would be called here
        
        Ok(Self {
            id,
            config,
            webview_handle,
            state: Arc::new(tokio::sync::RwLock::new(state)),
            navigation_history: Arc::new(tokio::sync::RwLock::new(history)),
            history_index: Arc::new(tokio::sync::RwLock::new(0)),
        })
    }

    pub async fn navigate(&self, url: String, navigation_type: NavigationType) -> OxideResult<()> {
        debug!("Tab {} navigating to: {}", self.id.0, url);
        
        // Update state
        {
            let mut state = self.state.write().await;
            state.loading = true;
            state.url = url.clone();
        }
        
        // Perform navigation based on type
        match navigation_type {
            NavigationType::New => {
                // Load URL in webview
                let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
                    webview.load_url(&url);
                });
                self.add_to_history(url).await;
            }
            NavigationType::Back => {
                self.go_back_internal().await?;
            }
            NavigationType::Forward => {
                self.go_forward_internal().await?;
            }
            NavigationType::Reload | NavigationType::ReloadBypassCache => {
                let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
                    webview.reload();
                });
            }
        }
        
        Ok(())
    }

    async fn add_to_history(&self, url: String) {
        let mut history = self.navigation_history.write().await;
        let mut index = self.history_index.write().await;
        
        // Truncate forward history
        history.truncate(*index + 1);
        history.push(url);
        *index = history.len() - 1;
    }

    async fn go_back_internal(&self) -> OxideResult<()> {
        let mut history = self.navigation_history.write().await;
        let mut index = self.history_index.write().await;
        
        if *index > 0 {
            *index -= 1;
            let url = history[*index].clone();
            let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
                webview.load_url(&url);
            });
        }
        Ok(())
    }

    async fn go_forward_internal(&self) -> OxideResult<()> {
        let history = self.navigation_history.read().await;
        let mut index = self.history_index.write().await;
        
        if *index + 1 < history.len() {
            *index += 1;
            let url = history[*index].clone();
            let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
                webview.load_url(&url);
            });
        }
        Ok(())
    }

    pub async fn go_back(&self) -> OxideResult<()> {
        self.go_back_internal().await
    }

    pub async fn go_forward(&self) -> OxideResult<()> {
        self.go_forward_internal().await
    }

    pub async fn reload(&self, bypass_cache: bool) -> OxideResult<()> {
        let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            if bypass_cache {
                // webview.reload_bypass_cache(); // Not available in wry
                webview.reload();
            } else {
                webview.reload();
            }
        });
        Ok(())
    }

    pub async fn stop_loading(&self) -> OxideResult<()> {
        let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            webview.stop_loading();
        });
        Ok(())
    }

    pub async fn execute_script(&self, script: String, _world: ScriptWorld) -> OxideResult<ScriptResult> {
        let result = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            webview.evaluate_script(&script)
        });
        
        match result {
            Some(Ok(_)) => Ok(ScriptResult { value: Some(serde_json::json!(null)), exception: None }),
            Some(Err(e)) => Ok(ScriptResult { value: None, exception: Some(e.to_string()) }),
            None => Ok(ScriptResult { value: None, exception: Some("WebView not found".into()) }),
        }
    }

    pub async fn evaluate_script(&self, script: String, _world: ScriptWorld) -> OxideResult<serde_json::Value> {
        let result = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            // wry's evaluate_script takes a callback
            // We'll use a blocking channel to get the result
            let (tx, rx) = std::sync::mpsc::channel();
            webview.evaluate_script(&format!("({})();", script), move |result| {
                let _ = tx.send(result);
            });
            rx.recv().unwrap_or_else(|_| Err("Script evaluation failed".into()))
        });
        
        match result {
            Some(Ok(result)) => Ok(serde_json::json!(result)),
            Some(Err(e)) => Err(OxideError::Script(e)),
            None => Err(OxideError::Script("WebView not found".into())),
        }
    }

    pub async fn get_page_text(&self) -> OxideResult<String> {
        self.evaluate_script("document.body.innerText".into(), ScriptWorld::Main).await
            .map(|v| v.as_str().unwrap_or("").to_string())
    }

    pub async fn get_page_html(&self) -> OxideResult<String> {
        self.evaluate_script("document.documentElement.outerHTML".into(), ScriptWorld::Main).await
            .map(|v| v.as_str().unwrap_or("").to_string())
    }

    pub async fn screenshot(&self, format: ScreenshotFormat, area: Option<ScreenshotArea>) -> OxideResult<Vec<u8>> {
        // wry doesn't have built-in screenshot; would need platform-specific code
        Ok(vec![])
    }

    pub async fn print_to_pdf(&self, options: PrintOptions) -> OxideResult<Vec<u8>> {
        // wry supports printing to PDF on some platforms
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
        // Bring this tab to front
        Ok(())
    }

    pub async fn close(&self) -> OxideResult<()> {
        info!("Closing tab: {}", self.id.0);
        Ok(())
    }

    pub async fn open_devtools(&self) -> OxideResult<()> {
        let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            webview.open_devtools();
        });
        Ok(())
    }

    pub async fn close_devtools(&self) -> OxideResult<()> {
        let _ = crate::webview_registry::with_webview_mut(self.webview_handle, |webview| {
            webview.close_devtools();
        });
        Ok(())
    }

    pub async fn respond_permission(&self, _callback_id: u64, _allowed: bool) -> OxideResult<()> {
        // Handle permission response
        Ok(())
    }

    pub async fn get_resource_usage(&self) -> OxideResult<ResourceUsage> {
        // Only available on macOS with WKWebView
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
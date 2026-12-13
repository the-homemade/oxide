//! Wry Tab implementation

use oxide_core::{OxideError, OxideResult, TabId, TabConfig, TabState, ScriptWorld, ScriptResult, ScreenshotFormat, ScreenshotArea, PrintOptions, ResourceUsage, NavigationType};
use wry::WebView;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info};
use ulid::Ulid;

/// Wry tab wrapper
pub struct WryTab {
    id: TabId,
    config: TabConfig,
    webview: WebView,
    state: Arc<RwLock<TabState>>,
    navigation_history: Arc<RwLock<Vec<String>>>,
    history_index: Arc<RwLock<usize>>,
}

impl WryTab {
    pub async fn new(id: TabId, config: TabConfig, webview: WebView) -> OxideResult<Self> {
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
            webview,
            state: Arc::new(RwLock::new(state)),
            navigation_history: Arc::new(RwLock::new(history)),
            history_index: Arc::new(RwLock::new(0)),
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
                // webview.load_url(&url);
                self.add_to_history(url).await;
            }
            NavigationType::Back => {
                self.go_back_internal().await?;
            }
            NavigationType::Forward => {
                self.go_forward_internal().await?;
            }
            NavigationType::Reload | NavigationType::ReloadBypassCache => {
                // webview.reload();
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
            // webview.load_url(&url);
        }
        Ok(())
    }

    async fn go_forward_internal(&self) -> OxideResult<()> {
        let history = self.navigation_history.read().await;
        let mut index = self.history_index.write().await;
        
        if *index + 1 < history.len() {
            *index += 1;
            let url = history[*index].clone();
            // webview.load_url(&url);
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
        // if bypass_cache { webview.reload_bypass_cache(); } else { webview.reload(); }
        Ok(())
    }

    pub async fn stop_loading(&self) -> OxideResult<()> {
        // webview.stop_loading();
        Ok(())
    }

    pub async fn execute_script(&self, script: String, world: ScriptWorld) -> OxideResult<ScriptResult> {
        // In wry, we'd use webview.evaluate_script()
        // For now, return a placeholder
        Ok(ScriptResult { value: None, exception: None })
    }

    pub async fn evaluate_script(&self, script: String, world: ScriptWorld) -> OxideResult<serde_json::Value> {
        // webview.evaluate_script(&script) returns a Result<String, ...>
        // We'd parse the JSON result
        Ok(serde_json::json!(null))
    }

    pub async fn get_page_text(&self) -> OxideResult<String> {
        // Inject script to get text content
        // webview.evaluate_script("document.body.innerText")
        Ok("Page text content".into())
    }

    pub async fn get_page_html(&self) -> OxideResult<String> {
        // webview.evaluate_script("document.documentElement.outerHTML")
        Ok("<html><body>Page HTML</body></html>".into())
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
        // webview.open_devtools();
        Ok(())
    }

    pub async fn close_devtools(&self) -> OxideResult<()> {
        // webview.close_devtools();
        Ok(())
    }

    pub async fn respond_permission(&self, callback_id: u64, allowed: bool) -> OxideResult<()> {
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
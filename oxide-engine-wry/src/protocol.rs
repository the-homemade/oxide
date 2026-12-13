//! Custom protocol handlers for oxide:// scheme

use oxide_core::{OxideError, OxideResult, ProtocolHandler, ProtocolRequest, ProtocolResponse};
use wry::{WebView, http::Response as HttpResponse};
use std::sync::Arc;
use std::collections::HashMap;
use tokio::sync::RwLock;
use tracing::{debug, info};
use mime_guess::from_path;

/// Protocol manager for custom schemes
pub struct ProtocolManager {
    handlers: Arc<RwLock<HashMap<String, Box<dyn ProtocolHandler>>>>,
    webview: Arc<WebView>,
}

impl ProtocolManager {
    pub fn new(webview: Arc<WebView>) -> Self {
        Self {
            handlers: Arc::new(RwLock::new(HashMap::new())),
            webview,
        }
    }

    /// Register a protocol handler
    pub async fn register(&self, scheme: String, handler: Box<dyn ProtocolHandler>) {
        info!("Registering protocol handler: {}://", scheme);
        self.handlers.write().await.insert(scheme, handler);
    }

    /// Handle a protocol request
    pub async fn handle_request(&self, request: ProtocolRequest) -> OxideResult<ProtocolResponse> {
        let url = url::Url::parse(&request.url)
            .map_err(|e| OxideError::Engine(format!("Invalid URL: {}", e)))?;
        
        let scheme = url.scheme();
        
        let handlers = self.handlers.read().await;
        if let Some(handler) = handlers.get(scheme) {
            handler.handle(request).await
        } else {
            Err(OxideError::Engine(format!("No handler for protocol: {}", scheme)))
        }
    }

    /// Set up the oxide:// protocol handler
    pub async fn setup_oxide_protocol(&self) -> OxideResult<()> {
        // In wry, custom protocols are registered via WebViewBuilder::with_custom_protocol
        // This would be done at webview creation time
        info!("Setting up oxide:// protocol");
        Ok(())
    }
}

/// Built-in oxide:// protocol handler
pub struct OxideProtocolHandler {
    webview: Arc<WebView>,
}

impl OxideProtocolHandler {
    pub fn new(webview: Arc<WebView>) -> Self {
        Self { webview }
    }
}

#[async_trait::async_trait]
impl ProtocolHandler for OxideProtocolHandler {
    async fn handle(&self, request: ProtocolRequest) -> OxideResult<ProtocolResponse> {
        let url = url::Url::parse(&request.url)
            .map_err(|e| OxideError::Engine(format!("Invalid URL: {}", e)))?;
        
        let path = url.path();
        
        match path {
            "/newtab" => self.handle_new_tab().await,
            "/settings" => self.handle_settings().await,
            "/history" => self.handle_history().await,
            "/bookmarks" => self.handle_bookmarks().await,
            "/downloads" => self.handle_downloads().await,
            "/extensions" => self.handle_extensions().await,
            "/about" => self.handle_about().await,
            "/resources" => self.handle_resources().await,
            _ if path.startsWith("/theme/") => self.handle_theme(path).await,
            _ => Err(OxideError::Engine(format!("Unknown oxide:// path: {}", path))),
        }
    }
}

impl OxideProtocolHandler {
    async fn handle_new_tab(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/newtab.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_settings(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/settings.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_history(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/history.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_bookmarks(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/bookmarks.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_downloads(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/downloads.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_extensions(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/extensions.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_about(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/about.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_resources(&self) -> OxideResult<ProtocolResponse> {
        let html = include_str!("../../../oxide-webview/resources.html");
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/html; charset=utf-8".into());
                h
            },
            body: html.as_bytes().to_vec(),
        })
    }

    async fn handle_theme(&self, path: &str) -> OxideResult<ProtocolResponse> {
        let theme_name = &path["/theme/".len()..];
        let css = self.get_theme_css(theme_name).await?;
        
        Ok(ProtocolResponse {
            status: 200,
            headers: {
                let mut h = HashMap::new();
                h.insert("Content-Type".into(), "text/css; charset=utf-8".into());
                h.insert("Cache-Control".into(), "public, max-age=31536000, immutable".into());
                h
            },
            body: css.as_bytes().to_vec(),
        })
    }

    async fn get_theme_css(&self, theme_name: &str) -> OxideResult<String> {
        // Return theme CSS variables
        match theme_name {
            "autumn" => Ok(include_str!("../../../oxide-webview/themes/autumn.css").to_string()),
            "blossom" => Ok(include_str!("../../../oxide-webview/themes/blossom.css").to_string()),
            "sunny-coast" => Ok(include_str!("../../../oxide-webview/themes/sunny-coast.css").to_string()),
            "frost" => Ok(include_str!("../../../oxide-webview/themes/frost.css").to_string()),
            "cybercore" => Ok(include_str!("../../../oxide-webview/themes/cybercore.css").to_string()),
            _ => Err(OxideError::Engine(format!("Unknown theme: {}", theme_name))),
        }
    }
}

/// Static file handler for webview assets
pub struct StaticFileHandler {
    files: HashMap<String, Vec<u8>>,
}

impl StaticFileHandler {
    pub fn new() -> Self {
        let mut files = HashMap::new();
        
        // These would be embedded at compile time
        // For now, empty - real implementation would use include_bytes!
        
        Self { files }
    }

    pub fn add_file(&mut self, path: String, content: Vec<u8>) {
        self.files.insert(path, content);
    }

    pub fn get_file(&self, path: &str) -> Option<&Vec<u8>> {
        self.files.get(path)
    }

    pub fn get_mime_type(&self, path: &str) -> String {
        from_path(path).first_or_octet_stream().to_string()
    }
}
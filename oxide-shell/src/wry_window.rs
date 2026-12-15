//! Wry Window Implementation - Creates native windows with webview using wry

use oxide_core::{OxideError, OxideResult, WindowConfig, WindowId, TabId, ipc::IpcMessage};
use oxide_webview::{get_main_html, get_ipc_script, get_theme_css, get_main_css};
use wry::{
    WebViewBuilder, WebView,
};
use tao::{
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget},
    window::{WindowBuilder, Window},
    dpi::LogicalSize,
};
use std::sync::{Arc, Mutex};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio::sync::Mutex as AsyncMutex;
use tracing::{info, debug, error, warn};
use crate::ipc_handler::IpcHandler;

/// Manages wry-based windows with webviews
pub struct WryWindowManager {
    windows: Arc<Mutex<HashMap<WindowId, WryWindow>>>,
    event_loop_proxy: Arc<Mutex<Option<EventLoopProxy<UserEvent>>>>,
    ipc_tx: mpsc::UnboundedSender<WryIpcMessage>,
    ipc_rx: Arc<AsyncMutex<mpsc::UnboundedReceiver<WryIpcMessage>>>,
    ipc_handler: Option<Arc<IpcHandler>>,
}

/// Events sent from the event loop thread to the async runtime
#[derive(Debug)]
enum UserEvent {
    NewWindow {
        window_id: WindowId,
        config: WindowConfig,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    CloseWindow {
        window_id: WindowId,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    SendToWebview {
        window_id: WindowId,
        message: IpcMessage,
    },
}

/// Messages from webview to Rust (via IPC)
#[derive(Debug)]
struct WryIpcMessage {
    window_id: WindowId,
    message: IpcMessage,
}

/// Wry window state
struct WryWindow {
    id: WindowId,
    config: WindowConfig,
    window: Arc<tao::window::Window>,
    webview: Arc<WebView>,
    tabs: HashMap<TabId, TabState>,
    active_tab: Option<TabId>,
}

/// Tab state within a wry window
struct TabState {
    id: TabId,
    url: String,
    title: String,
}

impl WryWindow {
    /// Send a message to the webview
    fn send_message(&self, message: IpcMessage) -> OxideResult<()> {
        let json = serde_json::to_string(&message)
            .map_err(|e| OxideError::Ipc(format!("Failed to serialize message: {}", e)))?;
        
        // Use evaluate_script to send message to webview
        self.webview.evaluate_script(&format!(
            "window.__oxide_receive({})",
            json
        )).map_err(|e| OxideError::Ipc(format!("Failed to send to webview: {}", e)))?;
        
        Ok(())
    }
    
    /// Set the WebView2 zoom factor
    fn set_zoom_factor(&self, zoom: f64) -> OxideResult<()> {
        // Use JavaScript to set WebView2 zoom factor
        // This sets the zoom on the WebView2 control itself
        let script = format!(
            "if (window.chrome?.webview) {{ window.chrome.webview.postMessage({{ type: 'command', payload: {{ cmd: 'set_zoom_factor', data: {{ zoom_factor: {} }}, correlation_id: 'rust' }}); }}",
            zoom
        );
        self.webview.evaluate_script(&script)
            .map_err(|e| OxideError::Ipc(format!("Failed to set zoom: {}", e)))?;
        Ok(())
    }
}

impl WryWindowManager {
    pub fn new() -> OxideResult<Self> {
        let (ipc_tx, ipc_rx) = mpsc::unbounded_channel();
        
        Ok(Self {
            windows: Arc::new(Mutex::new(HashMap::new())),
            event_loop_proxy: Arc::new(Mutex::new(None)),
            ipc_tx,
            ipc_rx: Arc::new(AsyncMutex::new(ipc_rx)),
            ipc_handler: None,
        })
    }

    /// Set the IPC handler for processing messages from webviews
    pub fn set_ipc_handler(&mut self, handler: Arc<IpcHandler>) {
        self.ipc_handler = Some(handler);
    }

    /// Get the IPC sender for sending messages to webviews
    pub fn ipc_sender(&self) -> mpsc::UnboundedSender<WryIpcMessage> {
        self.ipc_tx.clone()
    }

    /// Get the IPC receiver for processing messages from webviews
    pub fn ipc_receiver(&self) -> Arc<AsyncMutex<mpsc::UnboundedReceiver<WryIpcMessage>>> {
        self.ipc_rx.clone()
    }

    /// Create a new window with webview
    pub async fn create_window(&self, window_id: WindowId, config: WindowConfig) -> OxideResult<()> {
        info!("Creating wry window: {}", window_id);
        
        let proxy = self.event_loop_proxy.lock().unwrap().clone()
            .ok_or_else(|| OxideError::Window("Event loop not started".into()))?;
        
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        
        proxy.send_event(UserEvent::NewWindow {
            window_id,
            config,
            response_tx,
        }).map_err(|_| OxideError::Window("Failed to send window creation event".into()))?;
        
        response_rx.await.map_err(|_| OxideError::Window("Window creation response failed".into()))??;
        
        Ok(())
    }

    /// Close a window
    pub async fn close_window(&self, window_id: WindowId) -> OxideResult<()> {
        info!("Closing wry window: {}", window_id);
        
        let proxy = self.event_loop_proxy.lock().unwrap().clone()
            .ok_or_else(|| OxideError::Window("Event loop not started".into()))?;
        
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        
        proxy.send_event(UserEvent::CloseWindow {
            window_id,
            response_tx,
        }).map_err(|_| OxideError::Window("Failed to send close event".into()))?;
        
        response_rx.await.map_err(|_| OxideError::Window("Close response failed".into()))??;
        
        // Remove from local state
        self.windows.lock().unwrap().remove(&window_id);
        
        Ok(())
    }

    /// Send a message to a webview
    pub async fn send_to_webview(&self, window_id: WindowId, message: IpcMessage) -> OxideResult<()> {
        let proxy = self.event_loop_proxy.lock().unwrap().clone()
            .ok_or_else(|| OxideError::Window("Event loop not started".into()))?;
        
        proxy.send_event(UserEvent::SendToWebview { window_id, message })
            .map_err(|_| OxideError::Window("Failed to send webview message".into()))?;
        
        Ok(())
    }
    
    /// Get a thread-safe sender for sending messages to webviews
    /// This only uses the event loop proxy which is Send + Sync
    pub fn webview_sender(&self) -> Arc<dyn Fn(WindowId, IpcMessage) -> std::pin::Pin<Box<dyn std::future::Future<Output = OxideResult<()>> + Send>> + Send + Sync> {
        let proxy = Arc::new(self.event_loop_proxy.clone());
        Arc::new(move |window_id, message| {
            let proxy = proxy.clone();
            Box::pin(async move {
                let proxy_guard = proxy.lock().unwrap();
                if let Some(proxy) = proxy_guard.as_ref() {
                    proxy.send_event(UserEvent::SendToWebview { window_id, message })
                        .map_err(|_| OxideError::Window("Failed to send webview message".into()))?;
                } else {
                    return Err(OxideError::Window("Event loop not started".into()));
                }
                Ok(())
            })
        })
    }

    /// Start the event loop (call this from the main thread)
    pub fn run_event_loop(&self, initial_window_id: WindowId, initial_config: WindowConfig, ipc_handler: Arc<IpcHandler>) -> OxideResult<()> {
        let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
        let proxy = event_loop.create_proxy();
        
        *self.event_loop_proxy.lock().unwrap() = Some(proxy);
        
        // Clone necessary data for the event loop (must be 'static)
        let windows = self.windows.clone();
        let ipc_tx = self.ipc_sender();
        
        // Start a Tokio runtime in a separate thread for async IPC processing
        let ipc_handler = ipc_handler.clone();
        let ipc_rx = self.ipc_rx.clone();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("Failed to create Tokio runtime");
            runtime.block_on(async move {
                loop {
                    let msg = ipc_rx.lock().await.recv().await;
                    match msg {
                        Some(msg) => {
                            if let Err(e) = ipc_handler.handle_message(msg.window_id, msg.message).await {
                                error!("Failed to handle IPC message: {}", e);
                            }
                        }
                        None => break, // Channel closed
                    }
                }
            });
        });
        
        // We'll create the initial window when we receive the Init event
        let initial_window_created = Arc::new(Mutex::new(false));
        let initial_window_created_clone = initial_window_created.clone();
        
        // Run the event loop on the main thread (blocks until all windows are closed)
        event_loop.run(move |event, event_loop, control_flow| {
            *control_flow = ControlFlow::Wait;
            
            match event {
                Event::NewEvents(StartCause::Init) => {
                    info!("Wry event loop initialized");
                    
                    // Create initial window on first init
                    if !(*initial_window_created_clone.lock().unwrap()) {
                        *initial_window_created_clone.lock().unwrap() = true;
                        if let Err(e) = create_initial_window(
                            initial_window_id, 
                            initial_config.clone(), 
                            &event_loop,
                            windows.clone(),
                            ipc_tx.clone()
                        ) {
                            error!("Failed to create initial window: {}", e);
                        }
                    }
                }
                Event::UserEvent(user_event) => {
                    match user_event {
                        UserEvent::NewWindow { window_id, config, response_tx } => {
                            // For now, we only support one window
                            // In a real implementation, we'd create additional windows here
                            let _ = response_tx.send(Err(OxideError::Window("Multiple windows not yet supported".into())));
                        }
                        UserEvent::CloseWindow { window_id, response_tx } => {
                            let mut windows = windows.lock().unwrap();
                            if let Some(window) = windows.remove(&window_id) {
                                // Window will be dropped, closing it
                                drop(window);
                                let _ = response_tx.send(Ok(()));
                            } else {
                                let _ = response_tx.send(Err(OxideError::Window("Window not found".into())));
                            }
                        }
                        UserEvent::SendToWebview { window_id, message } => {
                            let windows = windows.lock().unwrap();
                            if let Some(window) = windows.get(&window_id) {
                                if let Err(e) = window.send_message(message) {
                                    error!("Failed to send message to webview: {}", e);
                                }
                            } else {
                                warn!("Window not found for message: {}", window_id);
                            }
                        }
                    }
                }
                Event::WindowEvent { window_id: _tao_window_id, event, .. } => {
                    match event {
                        WindowEvent::CloseRequested => {
                            // Note: In a real implementation, we'd track the tao window ID
                            // For now, we'll just close the first window (simplified)
                            let mut windows = windows.lock().unwrap();
                            if let Some((id, _)) = windows.iter().next() {
                                let id = *id;
                                windows.remove(&id);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        });
        
        Ok(())
    }
}
 
/// Create the initial window with webview (called before event loop runs)
fn create_initial_window(
    window_id: WindowId,
    config: WindowConfig,
    window_target: &EventLoopWindowTarget<UserEvent>,
    windows: Arc<Mutex<HashMap<WindowId, WryWindow>>>,
    ipc_tx: mpsc::UnboundedSender<WryIpcMessage>,
) -> OxideResult<()> {
    // Get HTML and CSS
    let html = get_main_html();
    let ipc_script = get_ipc_script();
    let theme_css = get_theme_css("autumn").unwrap_or("");
    let main_css = get_main_css();
    
    // Combine HTML with injected scripts and styles
    let full_html = inject_assets(html, &ipc_script, &main_css, &theme_css);
    
    // Build the window
    let window_builder = WindowBuilder::new()
        .with_title("Oxide")
        .with_inner_size(LogicalSize::new(
            config.width as f64,
            config.height as f64,
        ))
        .with_visible(true)
        .with_resizable(true)
        .with_decorations(true);
    
    let window = window_builder.build(window_target)
        .map_err(|e| OxideError::Window(format!("Failed to create window: {}", e)))?;
    
    // Ensure window is visible and focused
    window.set_visible(true);
    window.request_user_attention(None);
    
    // Build the webview
    let webview = WebViewBuilder::new()
        .with_html(full_html)
        .with_ipc_handler(move |request| {
            // Handle IPC messages from webview
            let msg_str = request.body();
            if let Ok(ipc_msg) = serde_json::from_str::<IpcMessage>(msg_str) {
                // Send to async runtime via channel
                let _ = ipc_tx.send(WryIpcMessage { window_id, message: ipc_msg });
            }
        })
        .build(&window)
        .map_err(|e| OxideError::Window(format!("Failed to create webview: {}", e)))?;
    
    let window_arc = Arc::new(window);
    let webview_arc = Arc::new(webview);
    
    let wry_window = WryWindow {
        id: window_id,
        config,
        window: window_arc,
        webview: webview_arc,
        tabs: HashMap::new(),
        active_tab: None,
    };
    
    windows.lock().unwrap().insert(window_id, wry_window);
    
    Ok(())
}

/// Inject IPC script, CSS into HTML
fn inject_assets(html: &str, ipc_script: &str, main_css: &str, theme_css: &str) -> String {
    let css = format!("<style>{}</style><style>{}</style>", main_css, theme_css);
    let script = format!("<script>{}</script>", ipc_script);
    
    // Inject into head
    if let Some(pos) = html.find("</head>") {
        let mut result = String::with_capacity(html.len() + css.len() + script.len());
        result.push_str(&html[..pos]);
        result.push_str(&css);
        result.push_str(&script);
        result.push_str(&html[pos..]);
        result
    } else {
        // Fallback: prepend
        format!("{}{}{}", css, script, html)
    }
}
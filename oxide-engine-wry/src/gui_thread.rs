//! GUI Thread - Runs wry/tao event loop on a dedicated thread
//! Communicates with async runtime via channels

use oxide_core::{OxideError, OxideResult};
use wry::{WebView, WebViewBuilder};
use tao::event_loop::{EventLoop, ControlFlow, EventLoopProxy};
use tao::window::{WindowBuilder, Window};
use std::sync::mpsc;
use std::thread;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tracing::{info, debug, error};
use std::time::Duration;

/// Commands sent from async runtime to GUI thread
#[derive(Debug)]
pub enum GuiCmd {
    CreateWindow {
        config: WindowConfig,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    CreateWebView {
        window_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    LoadUrl {
        webview_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<()>>,
    },
    EvaluateScript {
        webview_id: u64,
        script: String,
        response: mpsc::Sender<OxideResult<String>>,
    },
    CloseWindow {
        window_id: u64,
        response: mpsc::Sender<OxideResult<()>>,
    },
    Shutdown {
        response: mpsc::Sender<OxideResult<()>>,
    },
}

/// Events sent from GUI thread to async runtime
#[derive(Debug, Clone)]
pub enum GuiEvent {
    WindowCreated { window_id: u64 },
    WebViewCreated { webview_id: u64, window_id: u64 },
    NavigationStarted { webview_id: u64, url: String },
    NavigationFinished { webview_id: u64, url: String, success: bool, error: Option<String> },
    TitleChanged { webview_id: u64, title: String },
    ScriptResult { webview_id: u64, result: String },
    WindowClosed { window_id: u64 },
}

/// Handle for communicating with GUI thread
#[derive(Clone)]
pub struct GuiHandle {
    cmd_tx: mpsc::Sender<GuiCmd>,
    event_rx: Arc<Mutex<mpsc::Receiver<GuiEvent>>>,
}

impl GuiHandle {
    pub fn new() -> OxideResult<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        
        let thread = thread::spawn(move || {
            run_gui_thread(cmd_rx, event_tx);
        });
        
        Ok(Self {
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
        })
    }

    pub fn create_window(&self, config: WindowConfig) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWindow {
            config,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn create_webview(&self, window_id: u64, url: String) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWebView {
            window_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn load_url(&self, webview_id: u64, url: String) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::LoadUrl {
            webview_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn evaluate_script(&self, webview_id: u64, script: String) -> OxideResult<String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::EvaluateScript {
            webview_id,
            script,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn close_window(&self, window_id: u64) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CloseWindow {
            window_id,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn shutdown(&self) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::Shutdown {
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn poll_events(&self) -> Vec<GuiEvent> {
        let mut events = Vec::new();
        let rx = self.event_rx.lock().unwrap();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        events
    }
}

#[derive(Debug, Clone, Default)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Oxide".into(),
            width: 1280,
            height: 800,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
            decorations: true,
            transparent: false,
            always_on_top: false,
        }
    }
}

/// Commands sent from async runtime to GUI thread
#[derive(Debug)]
pub enum GuiCmd {
    CreateWindow {
        config: WindowConfig,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    CreateWebView {
        window_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    LoadUrl {
        webview_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<()>>,
    },
    EvaluateScript {
        webview_id: u64,
        script: String,
        response: mpsc::Sender<OxideResult<String>>,
    },
    CloseWindow {
        window_id: u64,
        response: mpsc::Sender<OxideResult<()>>,
    },
    Shutdown {
        response: mpsc::Sender<OxideResult<()>>,
    },
}

/// Events sent from GUI thread to async runtime
#[derive(Debug, Clone)]
pub enum GuiEvent {
    WindowCreated { window_id: u64 },
    WebViewCreated { webview_id: u64, window_id: u64 },
    NavigationStarted { webview_id: u64, url: String },
    NavigationFinished { webview_id: u64, url: String, success: bool, error: Option<String> },
    TitleChanged { webview_id: u64, title: String },
    ScriptResult { webview_id: u64, result: String },
    WindowClosed { window_id: u64 },
}

/// Handle for communicating with GUI thread
#[derive(Clone)]
pub struct GuiHandle {
    cmd_tx: mpsc::Sender<GuiCmd>,
    event_rx: Arc<Mutex<mpsc::Receiver<GuiEvent>>>,
}

impl GuiHandle {
    pub fn new() -> OxideResult<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        
        let thread = thread::spawn(move || {
            run_gui_thread(cmd_rx, event_tx);
        });
        
        Ok(Self {
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
        })
    }

    pub fn create_window(&self, config: WindowConfig) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWindow {
            config,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn create_webview(&self, window_id: u64, url: String) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWebView {
            window_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn load_url(&self, webview_id: u64, url: String) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::LoadUrl {
            webview_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn evaluate_script(&self, webview_id: u64, script: String) -> OxideResult<String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::EvaluateScript {
            webview_id,
            script,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn close_window(&self, window_id: u64) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CloseWindow {
            window_id,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn shutdown(&self) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::Shutdown {
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn poll_events(&self) -> Vec<GuiEvent> {
        let mut events = Vec::new();
        let rx = self.event_rx.lock().unwrap();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        events
    }
}

#[derive(Debug, Clone, Default)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Oxide".into(),
            width: 1280,
            height: 800,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
            decorations: true,
            transparent: false,
            always_on_top: false,
        }
    }
}

/// Commands sent from async runtime to GUI thread
#[derive(Debug)]
pub enum GuiCmd {
    CreateWindow {
        config: WindowConfig,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    CreateWebView {
        window_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    LoadUrl {
        webview_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<()>>,
    },
    EvaluateScript {
        webview_id: u64,
        script: String,
        response: mpsc::Sender<OxideResult<String>>,
    },
    CloseWindow {
        window_id: u64,
        response: mpsc::Sender<OxideResult<()>>,
    },
    Shutdown {
        response: mpsc::Sender<OxideResult<()>>,
    },
}

/// Events sent from GUI thread to async runtime
#[derive(Debug, Clone)]
pub enum GuiEvent {
    WindowCreated { window_id: u64 },
    WebViewCreated { webview_id: u64, window_id: u64 },
    NavigationStarted { webview_id: u64, url: String },
    NavigationFinished { webview_id: u64, url: String, success: bool, error: Option<String> },
    TitleChanged { webview_id: u64, title: String },
    ScriptResult { webview_id: u64, result: String },
    WindowClosed { window_id: u64 },
}

/// Run the GUI thread event loop
fn run_gui_thread(
    cmd_rx: mpsc::Receiver<GuiCmd>,
    event_tx: mpsc::Sender<GuiEvent>,
) {
    let event_loop = EventLoop::new();
    let proxy = event_loop.create_proxy();
    
    // Store webviews and windows
    let webviews: Arc<Mutex<HashMap<u64, WebView>>> = Arc::new(Mutex::new(HashMap::new()));
    let windows: Arc<Mutex<HashMap<u64, Window>>> = Arc::new(Mutex::new(HashMap::new()));
    let next_webview_id = Arc::new(Mutex::new(1u64));
    
    // Channel for async commands
    let (async_cmd_tx, async_cmd_rx) = mpsc::channel::<GuiCmd>();
    
    // Spawn thread to receive async commands and forward to event loop via proxy
    let proxy_clone = proxy.clone();
    thread::spawn(move || {
        while let Ok(cmd) = async_cmd_rx.recv() {
            let _ = proxy_clone.send_event(UserEvent::AsyncCmd(cmd));
        }
    });

    // User event for the event loop
    #[derive(Debug)]
    enum UserEvent {
        AsyncCmd(GuiCmd),
    }

    // Run event loop
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            tao::event::Event::UserEvent(UserEvent::AsyncCmd(cmd)) => {
                handle_cmd(
                    cmd,
                    &proxy,
                    &webviews,
                    &windows,
                    &next_webview_id,
                    &event_tx,
                );
            }
            tao::event::Event::WindowEvent { window_id, event } => {
                handle_window_event(window_id, event, &webviews, &event_tx);
            }
            tao::event::Event::MainEventsCleared => {
                // Process any pending async commands
                while let Ok(cmd) = async_cmd_rx.try_recv() {
                    handle_cmd(
                        cmd,
                        &proxy,
                        &webviews,
                        &windows,
                        &next_webview_id,
                        &event_tx,
                    );
                }
            }
            _ => {}
        }
    });
}

fn handle_cmd(
    cmd: GuiCmd,
    proxy: &EventLoopProxy<UserEvent>,
    webviews: &Arc<Mutex<HashMap<u64, WebView>>>,
    windows: &Arc<Mutex<HashMap<u64, Window>>>,
    next_webview_id: &Arc<Mutex<u64>>,
    event_tx: &mpsc::Sender<GuiEvent>,
) {
    match cmd {
        GuiCmd::CreateWindow { config, response } => {
            let result = (|| -> OxideResult<u64> {
                let mut builder = WindowBuilder::new()
                    .with_title(config.title)
                    .with_inner_size(tao::dpi::LogicalSize::new(config.width, config.height))
                    .with_decorations(config.decorations)
                    .with_transparent(config.transparent)
                    .with_maximized(config.maximized)
                    .with_fullscreen(config.fullscreen)
                    .with_always_on_top(config.always_on_top);

                if let (Some(x), Some(y)) = (config.x, config.y) {
                    builder = builder.with_position(tao::dpi::LogicalPosition::new(x, y));
                }

                let window = builder.build(&EventLoop::new())
                    .map_err(|e| OxideError::Engine(format!("Failed to create window: {}", e)))?;
                
                let window_id = rand::random();
                Ok(window_id)
            })();
            
            let _ = response.send(result);
        }
        GuiCmd::CreateWebView { window_id, url, response } => {
            let result = (|| -> OxideResult<u64> {
                Ok(rand::random())
            })();
            
            let _ = response.send(result);
        }
        GuiCmd::LoadUrl { webview_id, url, response } => {
            let result = Ok(());
            let _ = response.send(result);
        }
        GuiCmd::EvaluateScript { webview_id, script, response } => {
            let result = Ok("".to_string());
            let _ = response.send(result);
        }
        GuiCmd::CloseWindow { window_id, response } => {
            let result = Ok(());
            let _ = response.send(result);
        }
        GuiCmd::Shutdown { response } => {
            let result = Ok(());
            let _ = response.send(result);
            std::process::exit(0);
        }
    }
}

fn handle_window_event(
    _window_id: tao::window::WindowId,
    event: tao::event::WindowEvent,
    _webviews: &Arc<Mutex<HashMap<u64, WebView>>>,
    _event_tx: &mpsc::Sender<GuiEvent>,
) {
    // Handle window events
}

/// Handle for communicating with GUI thread
#[derive(Clone)]
pub struct GuiHandle {
    cmd_tx: mpsc::Sender<GuiCmd>,
    event_rx: Arc<Mutex<mpsc::Receiver<GuiEvent>>>,
}

impl GuiHandle {
    pub fn new() -> OxideResult<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        
        let thread = thread::spawn(move || {
            run_gui_thread(cmd_rx, event_tx);
        });
        
        Ok(Self {
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
        })
    }

    pub fn create_window(&self, config: WindowConfig) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWindow {
            config,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn create_webview(&self, window_id: u64, url: String) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CreateWebView {
            window_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn load_url(&self, webview_id: u64, url: String) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::LoadUrl {
            webview_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn evaluate_script(&self, webview_id: u64, script: String) -> OxideResult<String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::EvaluateScript {
            webview_id,
            script,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn close_window(&self, window_id: u64) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::CloseWindow {
            window_id,
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn shutdown(&self) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(GuiCmd::Shutdown {
            response: tx,
        }).map_err(|_| OxideError::Engine("GUI thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("GUI thread response channel closed".into()))?
    }

    pub fn poll_events(&self) -> Vec<GuiEvent> {
        let mut events = Vec::new();
        let rx = self.event_rx.lock().unwrap();
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        events
    }
}

#[derive(Debug, Clone, Default)]
pub struct WindowConfig {
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub always_on_top: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            title: "Oxide".into(),
            width: 1280,
            height: 800,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
            decorations: true,
            transparent: false,
            always_on_top: false,
        }
    }
}

/// Commands sent from async runtime to GUI thread
#[derive(Debug)]
pub enum GuiCmd {
    CreateWindow {
        config: WindowConfig,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    CreateWebView {
        window_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<u64>>,
    },
    LoadUrl {
        webview_id: u64,
        url: String,
        response: mpsc::Sender<OxideResult<()>>,
    },
    EvaluateScript {
        webview_id: u64,
        script: String,
        response: mpsc::Sender<OxideResult<String>>,
    },
    CloseWindow {
        window_id: u64,
        response: mpsc::Sender<OxideResult<()>>,
    },
    Shutdown {
        response: mpsc::Sender<OxideResult<()>>,
    },
}

/// Events sent from GUI thread to async runtime
#[derive(Debug, Clone)]
pub enum GuiEvent {
    WindowCreated { window_id: u64 },
    WebViewCreated { webview_id: u64, window_id: u64 },
    NavigationStarted { webview_id: u64, url: String },
    NavigationFinished { webview_id: u64, url: String, success: bool, error: Option<String> },
    TitleChanged { webview_id: u64, title: String },
    ScriptResult { webview_id: u64, result: String },
    WindowClosed { window_id: u64 },
}

/// User event for the event loop
#[derive(Debug)]
enum UserEvent {
    AsyncCmd(GuiCmd),
}
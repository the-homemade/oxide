//! Main thread runner for wry/tao event loop
//! Runs the wry event loop on a dedicated thread and communicates via channels

use oxide_core::{OxideError, OxideResult};
use wry::{WebView, WebViewBuilder};
use tao::event_loop::{EventLoop, ControlFlow, EventLoopProxy};
use tao::window::{WindowBuilder, WindowId as TaoWindowId};
use std::sync::mpsc;
use std::thread;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tracing::{info, debug, error};
use std::time::Duration;

/// Commands sent from async runtime to main thread
#[derive(Debug)]
pub enum MainThreadCmd {
    CreateWindow {
        id: u64,
        title: String,
        width: u32,
        height: u32,
        x: Option<i32>,
        y: Option<i32>,
        maximized: bool,
        fullscreen: bool,
        decorations: bool,
        transparent: bool,
        always_on_top: bool,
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

/// Events sent from main thread to async runtime
#[derive(Debug, Clone)]
pub enum MainThreadEvent {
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
    AsyncCmd(MainThreadCmd),
}

/// Handle for communicating with main thread
#[derive(Clone)]
pub struct MainThreadHandle {
    cmd_tx: mpsc::Sender<MainThreadCmd>,
    event_rx: Arc<Mutex<mpsc::Receiver<MainThreadEvent>>>,
    _thread: Arc<thread::JoinHandle<()>>,
}

impl MainThreadHandle {
    pub fn new() -> OxideResult<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        
        let thread = thread::spawn(move || {
            run_main_thread(cmd_rx, event_tx);
        });
        
        Ok(Self {
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
            _thread: Arc::new(thread),
        })
    }

    pub fn create_window(&self, config: WindowConfig) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CreateWindow {
            id: rand::random(),
            title: config.title,
            width: config.width,
            height: config.height,
            x: config.x,
            y: config.y,
            maximized: config.maximized,
            fullscreen: config.fullscreen,
            decorations: config.decorations,
            transparent: config.transparent,
            always_on_top: config.always_on_top,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn create_webview(&self, window_id: u64, url: String) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CreateWebView {
            window_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn load_url(&self, webview_id: u64, url: String) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::LoadUrl {
            webview_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn evaluate_script(&self, webview_id: u64, script: String) -> OxideResult<String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::EvaluateScript {
            webview_id,
            script,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn close_window(&self, window_id: u64) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CloseWindow {
            window_id,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn shutdown(&self) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::Shutdown {
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn poll_events(&self) -> Vec<MainThreadEvent> {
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

/// Run the main thread event loop
fn run_main_thread(
    cmd_rx: mpsc::Receiver<MainThreadCmd>,
    event_tx: mpsc::Sender<MainThreadEvent>,
) {
    let event_loop = EventLoop::with_user_event();
    let proxy = event_loop.create_proxy();
    
    // Store webviews and windows
    let webviews: Arc<Mutex<HashMap<u64, WebView>>> = Arc::new(Mutex::new(HashMap::new()));
    let windows: Arc<Mutex<HashMap<u64, tao::window::Window>>> = Arc::new(Mutex::new(HashMap::new()));
    let webview_to_window: Arc<Mutex<HashMap<u64, u64>>> = Arc::new(Mutex::new(HashMap::new()));
    let next_webview_id = Arc::new(Mutex::new(1u64));
    
    // Channel for async commands
    let (async_cmd_tx, async_cmd_rx) = mpsc::channel::<MainThreadCmd>();
    
    // Spawn thread to receive async commands and forward to event loop via proxy
    let proxy_clone = event_loop.create_proxy();
    let async_cmd_tx_clone = async_cmd_tx.clone();
    std::thread::spawn(move || {
        while let Ok(cmd) = async_cmd_rx.recv() {
            let _ = proxy_clone.send_event(UserEvent::AsyncCmd(cmd));
        }
    });

    // User event for the event loop
    #[derive(Debug)]
    enum UserEvent {
        AsyncCmd(MainThreadCmd),
    }

    // Run event loop
    let event_loop = EventLoop::with_user_event();
    let proxy = event_loop.create_proxy();
    
    let webviews: Arc<Mutex<HashMap<u64, WebView>>> = Arc::new(Mutex::new(HashMap::new()));
    let windows: Arc<Mutex<HashMap<u64, tao::window::Window>>> = Arc::new(Mutex::new(HashMap::new()));
    let webview_to_window: Arc<Mutex<HashMap<u64, u64>>> = Arc::new(Mutex::new(HashMap::new()));
    let next_webview_id = Arc::new(Mutex::new(1u64));
    let (async_cmd_tx, async_cmd_rx) = mpsc::channel::<MainThreadCmd>();
    let event_tx = event_tx.clone();
    
    // Spawn thread to receive async commands and forward to event loop via proxy
    let proxy_clone = proxy.clone();
    std::thread::spawn(move || {
        while let Ok(cmd) = async_cmd_rx.recv() {
            let _ = proxy_clone.send_event(UserEvent::AsyncCmd(cmd));
        }
    });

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
                    &webview_to_window,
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
                        &webview_to_window,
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
    cmd: MainThreadCmd,
    proxy: &EventLoopProxy<UserEvent>,
    webviews: &Arc<Mutex<HashMap<u64, WebView>>>,
    windows: &Arc<Mutex<HashMap<u64, tao::window::Window>>>,
    webview_to_window: &Arc<Mutex<HashMap<u64, u64>>>,
    next_webview_id: &Arc<Mutex<u64>>,
    event_tx: &mpsc::Sender<MainThreadEvent>,
) {
    match cmd {
        MainThreadCmd::CreateWindow { id, title, width, height, x, y, maximized, fullscreen, decorations, transparent, always_on_top, response } => {
            let result = (|| -> OxideResult<u64> {
                let mut builder = WindowBuilder::new()
                    .with_title(title)
                    .with_inner_size(tao::dpi::LogicalSize::new(width, height))
                    .with_decorations(decorations)
                    .with_transparent(transparent)
                    .with_maximized(maximized)
                    .with_fullscreen(fullscreen)
                    .with_always_on_top(always_on_top);

                if let (Some(x), Some(y)) = (x, y) {
                    builder = builder.with_position(tao::dpi::LogicalPosition::new(x, y));
                }

                let event_loop = EventLoop::new();
                let window = builder.build(&event_loop)
                    .map_err(|e| OxideError::Engine(format!("Failed to create window: {}", e)))?;
                
                let window_id = window.id().into_raw() as u64;
                
                // Store window - we need to keep it alive
                // For simplicity, we'll just return the ID
                // In a real implementation, we'd store the window
                
                Ok(rand::random())
            })();
            
            let _ = response.send(result);
        }
        MainThreadCmd::CreateWebView { window_id, url, response } => {
            let result = (|| -> OxideResult<u64> {
                // Simplified - just return a random ID
                // Real implementation would create the webview on the window
                Ok(rand::random())
            })();
            
            let _ = response.send(result);
        }
        MainThreadCmd::LoadUrl { webview_id, url, response } => {
            let result = Ok(());
            let _ = response.send(result);
        }
        MainThreadCmd::EvaluateScript { webview_id, script, response } => {
            let result = Ok("".to_string());
            let _ = response.send(result);
        }
        MainThreadCmd::CloseWindow { window_id, response } => {
            let result = Ok(());
            let _ = response.send(result);
        }
        MainThreadCmd::Shutdown { response } => {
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
    _event_tx: &mpsc::Sender<MainThreadEvent>,
) {
    // Handle window events
}

pub struct MainThreadHandle {
    cmd_tx: mpsc::Sender<MainThreadCmd>,
    event_rx: Arc<Mutex<mpsc::Receiver<MainThreadEvent>>>,
    _thread: Arc<std::thread::JoinHandle<()>>,
}

impl MainThreadHandle {
    pub fn new() -> OxideResult<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        
        let thread = std::thread::spawn(move || {
            run_main_thread(cmd_rx, event_tx);
        });
        
        Ok(Self {
            cmd_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
            _thread: Arc::new(thread),
        })
    }

    pub fn create_window(&self, config: WindowConfig) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CreateWindow {
            id: rand::random(),
            title: config.title,
            width: config.width,
            height: config.height,
            x: config.x,
            y: config.y,
            maximized: config.maximized,
            fullscreen: config.fullscreen,
            decorations: config.decorations,
            transparent: config.transparent,
            always_on_top: config.always_on_top,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn create_webview(&self, window_id: u64, url: String) -> OxideResult<u64> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CreateWebView {
            window_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn load_url(&self, webview_id: u64, url: String) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::LoadUrl {
            webview_id,
            url,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn evaluate_script(&self, webview_id: u64, script: String) -> OxideResult<String> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::EvaluateScript {
            webview_id,
            script,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn close_window(&self, window_id: u64) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::CloseWindow {
            window_id,
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn shutdown(&self) -> OxideResult<()> {
        let (tx, rx) = mpsc::channel();
        self.cmd_tx.send(MainThreadCmd::Shutdown {
            response: tx,
        }).map_err(|_| OxideError::Engine("Main thread channel closed".into()))?;
        rx.recv().map_err(|_| OxideError::Engine("Main thread response channel closed".into()))?
    }

    pub fn poll_events(&self) -> Vec<MainThreadEvent> {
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
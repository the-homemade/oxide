//! Main application struct and event loop

use oxide_core::{Config, Engine, EngineInfo, OxideError, OxideResult, WindowConfig, TabConfig, TabId, WindowId, NavigationId, TabBarPosition};
use oxide_engine_cef::CefEngine;
use crate::window::WindowManager;
use crate::ipc_handler::IpcHandler;
use crate::hotkeys::HotkeyManager;
use tokio::sync::mpsc;
use std::sync::Arc;
use tracing::{info, error, debug};
use std::collections::HashMap;

/// Main application state
pub struct OxideApp {
    config: Config,
    engine: Arc<dyn Engine>,
    window_manager: WindowManager,
    ipc_handler: IpcHandler,
    hotkey_manager: HotkeyManager,
    command_tx: mpsc::UnboundedSender<AppCommand>,
    command_rx: mpsc::UnboundedReceiver<AppCommand>,
    next_window_id: u64,
    window_engine_map: HashMap<WindowId, Arc<dyn Engine>>,
}

impl OxideApp {
    /// Create a new application instance
    pub async fn new(config: Config) -> OxideResult<Self> {
        // Create the CEF engine
        let engine = Arc::new(CefEngine::new()?);
        
        info!("Engine initialized: {}", engine.info().name);
        
        // Create channels for internal commands
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        
        // Create window manager
        let window_manager = WindowManager::new(command_tx.clone());
        
        // Create IPC handler
        let ipc_handler = IpcHandler::new(
            engine.clone(),
            window_manager.clone(),
            command_tx.clone(),
        );
        
        // Create hotkey manager
        let hotkey_manager = HotkeyManager::new(&config, command_tx.clone())?;
        
        Ok(Self {
            config,
            engine,
            window_manager,
            ipc_handler,
            hotkey_manager,
            command_tx,
            command_rx,
            next_window_id: 1,
            window_engine_map: HashMap::new(),
        })
    }

    /// Run the main event loop
    pub async fn run(mut self) -> OxideResult<()> {
        info!("Starting event loop");
        
        // Create initial window if configured
        if self.config.general.startup_behavior != oxide_core::config::StartupBehavior::NewTabPage 
            || self.config.general.restore_session {
            self.create_initial_window().await?;
        }
        
        // Main event loop
        while let Some(command) = self.command_rx.recv().await {
            if let Err(e) = self.handle_command(command).await {
                error!("Command error: {}", e);
            }
            
            // Check if all windows closed
            if self.window_manager.window_count() == 0 {
                info!("All windows closed, shutting down");
                break;
            }
        }
        
        // Shutdown engine
        self.engine.shutdown().await?;
        
        info!("Application shutdown complete");
        Ok(())
    }

    /// Create the initial window on startup
    async fn create_initial_window(&mut self) -> OxideResult<()> {
        let mut window_config = WindowConfig::default();
        window_config.tab_bar_position = self.config.tabs.tab_bar_position;
        window_config.show_tab_bar = true;
        window_config.show_toolbar = true;
        window_config.show_bookmarks_bar = self.config.toolbar.show_bookmarks_bar;
        
        let window_id = self.create_window(window_config).await?;
        
        // Create initial tab
        let tab_config = TabConfig {
            url: Some(self.get_startup_url()),
            ..Default::default()
        };
        
        self.create_tab(window_id, tab_config).await?;
        
        Ok(())
    }

    fn get_startup_url(&self) -> String {
        match self.config.general.startup_behavior {
            oxide_core::config::StartupBehavior::Homepage => self.config.toolbar.home_url.clone(),
            oxide_core::config::StartupBehavior::NewTabPage => "oxide://newtab".into(),
            _ => "oxide://newtab".into(),
        }
    }

    /// Handle internal commands
    async fn handle_command(&mut self, command: AppCommand) -> OxideResult<()> {
        use AppCommand::*;
        
        match command {
            CreateWindow { config, response_tx } => {
                let window_id = self.create_window(config).await?;
                let _ = response_tx.send(Ok(window_id));
            }
            CloseWindow { window_id, response_tx } => {
                let result = self.close_window(window_id).await;
                let _ = response_tx.send(result);
            }
            CreateTab { window_id, config, response_tx } => {
                let result = self.create_tab(window_id, config).await;
                let _ = response_tx.send(result);
            }
            CloseTab { window_id, tab_id, response_tx } => {
                let result = self.close_tab(window_id, tab_id).await;
                let _ = response_tx.send(result);
            }
            Navigate { window_id, tab_id, url, response_tx } => {
                let result = self.navigate(window_id, tab_id, url).await;
                let _ = response_tx.send(result);
            }
            Shutdown { response_tx } => {
                let _ = response_tx.send(Ok(()));
                // Signal shutdown by closing all windows
                let windows = self.window_manager.get_all_windows().await;
                for window_id in windows {
                    let _ = self.close_window(window_id).await;
                }
            }
            HandleIpcMessage { window_id, message, response_tx } => {
                let result = self.ipc_handler.handle_message(window_id, message).await;
                let _ = response_tx.send(result);
            }
            HotkeyTriggered { action, response_tx } => {
                let result = self.handle_hotkey(action).await;
                let _ = response_tx.send(result);
            }
        }
        
        Ok(())
    }

    /// Create a new window
    async fn create_window(&mut self, config: WindowConfig) -> OxideResult<WindowId> {
        let window_id = WindowId(ulid::Ulid::new());
        
        // Create window through window manager
        self.window_manager.create_window(window_id, config.clone(), self.engine.clone()).await?;
        
        // Track engine for this window
        self.window_engine_map.insert(window_id, self.engine.clone());
        
        Ok(window_id)
    }

    /// Close a window
    async fn close_window(&mut self, window_id: WindowId) -> OxideResult<()> {
        self.window_manager.close_window(window_id).await?;
        self.window_engine_map.remove(&window_id);
        Ok(())
    }

    /// Create a new tab
    async fn create_tab(&mut self, window_id: WindowId, config: TabConfig) -> OxideResult<TabId> {
        let engine = self.window_engine_map.get(&window_id)
            .ok_or_else(|| OxideError::Window("Window not found".into()))?;
        
        engine.create_tab(window_id, config).await
    }

    /// Close a tab
    async fn close_tab(&mut self, window_id: WindowId, tab_id: TabId) -> OxideResult<()> {
        let engine = self.window_engine_map.get(&window_id)
            .ok_or_else(|| OxideError::Window("Window not found".into()))?;
        
        engine.close_tab(window_id, tab_id).await
    }

    /// Navigate a tab
    async fn navigate(&mut self, window_id: WindowId, tab_id: TabId, url: String) -> OxideResult<NavigationId> {
        let engine = self.window_engine_map.get(&window_id)
            .ok_or_else(|| OxideError::Window("Window not found".into()))?;
        
        engine.navigate(window_id, tab_id, url, oxide_core::engine::NavigationType::New).await
    }

    /// Handle hotkey actions
    async fn handle_hotkey(&mut self, action: HotkeyAction) -> OxideResult<()> {
        use HotkeyAction::*;
        
        match action {
            PanicLock => {
                // Trigger panic lock
                self.ipc_handler.trigger_panic_lock().await?;
            }
            CommandBar => {
                // Show command bar in focused window
                if let Some(window_id) = self.window_manager.get_focused_window().await {
                    self.ipc_handler.send_event(window_id, oxide_core::ipc::IpcEvent::Error {
                        code: "command_bar".into(),
                        message: "Toggle command bar".into(),
                        recoverable: true,
                    }).await?;
                }
            }
            NewWindow => {
                self.create_window(WindowConfig::default()).await?;
            }
            NewPrivateWindow => {
                let mut config = WindowConfig::default();
                config.is_private = true;
                self.create_window(config).await?;
            }
        }
        
        Ok(())
    }

    /// Get a sender for sending commands to the app
    pub fn command_sender(&self) -> mpsc::UnboundedSender<AppCommand> {
        self.command_tx.clone()
    }
}

/// Internal application commands
#[derive(Debug)]
pub enum AppCommand {
    CreateWindow {
        config: WindowConfig,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<WindowId>>,
    },
    CloseWindow {
        window_id: WindowId,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    CreateTab {
        window_id: WindowId,
        config: TabConfig,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<TabId>>,
    },
    CloseTab {
        window_id: WindowId,
        tab_id: TabId,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    Navigate {
        window_id: WindowId,
        tab_id: TabId,
        url: String,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<NavigationId>>,
    },
    Shutdown {
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    HandleIpcMessage {
        window_id: WindowId,
        message: oxide_core::ipc::IpcMessage,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
    HotkeyTriggered {
        action: HotkeyAction,
        response_tx: tokio::sync::oneshot::Sender<OxideResult<()>>,
    },
}

/// Hotkey actions
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    PanicLock,
    CommandBar,
    NewWindow,
    NewPrivateWindow,
}
//! IPC Handler — Routes messages between webview and engine

use oxide_core::{Engine, OxideError, OxideResult, WindowId, TabId, TabConfig, NavigationId, TabGroupId, TabGroupChanges, ScriptWorld, ScreenshotFormat, ScreenshotArea, PrintOptions, NavigationType, RequestRule, ProtocolRequest, ProtocolResponse, WindowConfig};
use oxide_core::ipc::{IpcCommand, IpcEvent, IpcMessage, IpcResponse, IpcHandler as IpcHandlerTrait};
use crate::window::WindowManager;
use tokio::sync::mpsc;
use std::sync::Arc;
use tracing::{debug, error, info, warn};
use serde_json;
use std::collections::HashMap;
use crate::app::AppCommand;

/// IPC message handler
pub struct IpcHandler {
    engine: Arc<dyn Engine>,
    window_manager: WindowManager,
    app_command_tx: mpsc::UnboundedSender<AppCommand>,
    pending_requests: Arc<tokio::sync::RwLock<HashMap<String, tokio::sync::oneshot::Sender<IpcResponse>>>>,
}

impl IpcHandler {
    pub fn new(
        engine: Arc<dyn Engine>,
        window_manager: WindowManager,
        app_command_tx: mpsc::UnboundedSender<AppCommand>,
    ) -> Self {
        Self {
            engine,
            window_manager,
            app_command_tx,
            pending_requests: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
        }
    }

    /// Handle an incoming IPC message from the webview
    pub async fn handle_message(&self, window_id: WindowId, message: IpcMessage) -> OxideResult<()> {
        match message {
            IpcMessage::Command(command) => {
                self.handle_command(window_id, command).await?;
            }
            IpcMessage::Event(_event) => {
                // Events from webview are less common; handle if needed
                debug!("Received event from webview: {:?}", _event);
            }
            IpcMessage::Response(response) => {
                // Handle response to a command we sent
                self.handle_response(response).await?;
            }
        }
        Ok(())
    }

    async fn handle_command(&self, window_id: WindowId, command: IpcCommand) -> OxideResult<()> {
        // Generate correlation ID for response
        let correlation_id = ulid::Ulid::new().to_string();
        
        // Create response channel
        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        self.pending_requests.write().await.insert(correlation_id.clone(), response_tx);
        
        // Forward to engine/app as AppCommand
        let app_command = self.convert_command(window_id, command, correlation_id.clone())?;
        
        self.app_command_tx.send(app_command)
            .map_err(|_| OxideError::Ipc("App command channel closed".into()))?;
        
        // Wait for response
        let response = response_rx.await
            .map_err(|_| OxideError::Ipc("Response channel closed".into()))?;
        
        // Send response back to webview
        self.send_to_webview(window_id, IpcMessage::Response(response)).await?;
        
        Ok(())
    }

    fn convert_command(&self, window_id: WindowId, command: IpcCommand, correlation_id: String) -> OxideResult<AppCommand> {
        use IpcCommand::*;
        use crate::app::AppCommand;
        
        let app_cmd = match command {
            WindowCreate { config } => AppCommand::CreateWindow {
                config,
                response_tx: self.create_response_sender(correlation_id),
            },
            WindowClose { window_id: wid } => AppCommand::CloseWindow {
                window_id: wid,
                response_tx: self.create_response_sender(correlation_id),
            },
            TabCreate { window_id: wid, config } => AppCommand::CreateTab {
                window_id: wid,
                config,
                response_tx: self.create_response_sender(correlation_id),
            },
            TabClose { window_id: wid, tab_id } => AppCommand::CloseTab {
                window_id: wid,
                tab_id,
                response_tx: self.create_response_sender(correlation_id),
            },
            Navigate { window_id: wid, tab_id, url } => AppCommand::Navigate {
                window_id: wid,
                tab_id,
                url,
                response_tx: self.create_response_sender(correlation_id),
            },
            // For other commands, handle directly via engine
            _ => {
                // Handle directly
                tokio::spawn(self.handle_engine_command(window_id, command, correlation_id));
                return Ok(AppCommand::Shutdown { response_tx: tokio::sync::oneshot::channel().0 }); // dummy
            }
        };
        
        Ok(app_cmd)
    }

    fn create_response_sender(&self, correlation_id: String) -> tokio::sync::oneshot::Sender<OxideResult<()>> {
        let (tx, _rx) = tokio::sync::oneshot::channel();
        tx
    }

    async fn handle_engine_command(&self, window_id: WindowId, command: IpcCommand, correlation_id: String) {
        let response = match self.execute_engine_command(window_id, command).await {
            Ok(data) => IpcResponse::ok(correlation_id, data).unwrap_or_else(|e| IpcResponse::err(correlation_id, e.to_string())),
            Err(e) => IpcResponse::err(correlation_id, e.to_string()),
        };
        
        let _ = self.send_to_webview(window_id, IpcMessage::Response(response)).await;
    }

    async fn execute_engine_command(&self, window_id: WindowId, command: IpcCommand) -> OxideResult<serde_json::Value> {
        use IpcCommand::*;
        use oxide_core::engine::{TabConfig as EngineTabConfig, TabGroupChanges as EngineTabGroupChanges};
        
        match command {
            TabActivate { window_id: wid, tab_id } => {
                self.engine.activate_tab(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabMove { window_id: wid, tab_id, index, group_id } => {
                self.engine.move_tab(wid, tab_id, index, group_id).await?;
                Ok(serde_json::json!({}))
            }
            TabPin { window_id: wid, tab_id, pinned } => {
                self.engine.set_tab_pinned(wid, tab_id, pinned).await?;
                Ok(serde_json::json!({}))
            }
            TabMute { window_id: wid, tab_id, muted } => {
                self.engine.set_tab_muted(wid, tab_id, muted).await?;
                Ok(serde_json::json!({}))
            }
            TabDiscard { window_id: wid, tab_id, discarded } => {
                self.engine.set_tab_discarded(wid, tab_id, discarded).await?;
                Ok(serde_json::json!({}))
            }
            TabReload { window_id: wid, tab_id, bypass_cache } => {
                self.engine.reload(wid, tab_id, bypass_cache).await?;
                Ok(serde_json::json!({}))
            }
            TabGoBack { window_id: wid, tab_id } => {
                self.engine.go_back(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabGoForward { window_id: wid, tab_id } => {
                self.engine.go_forward(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabStop { window_id: wid, tab_id } => {
                self.engine.stop_loading(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            ExecuteScript { window_id: wid, tab_id, script, world } => {
                let result = self.engine.execute_script(wid, tab_id, script, world).await?;
                Ok(serde_json::to_value(result)?)
            }
            EvaluateScript { window_id: wid, tab_id, script, world } => {
                let result = self.engine.evaluate_script(wid, tab_id, script, world).await?;
                Ok(result)
            }
            GetPageText { window_id: wid, tab_id } => {
                let text = self.engine.get_page_text(wid, tab_id).await?;
                Ok(serde_json::json!({ "text": text }))
            }
            GetPageHtml { window_id: wid, tab_id } => {
                let html = self.engine.get_page_html(wid, tab_id).await?;
                Ok(serde_json::json!({ "html": html }))
            }
            Screenshot { window_id: wid, tab_id, format, area } => {
                let data = self.engine.screenshot(wid, tab_id, format, area).await?;
                Ok(serde_json::json!({ "data": data }))
            }
            PrintToPdf { window_id: wid, tab_id, options } => {
                let data = self.engine.print_to_pdf(wid, tab_id, options).await?;
                Ok(serde_json::json!({ "data": data }))
            }
            OpenDevTools { window_id: wid, tab_id } => {
                self.engine.open_devtools(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            CloseDevTools { window_id: wid, tab_id } => {
                self.engine.close_devtools(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabGroupCreate { window_id: wid, label, color, tab_ids } => {
                let group_id = self.engine.create_tab_group(wid, label, color, tab_ids).await?;
                Ok(serde_json::json!({ "group_id": group_id }))
            }
            TabGroupUpdate { window_id: wid, group_id, changes } => {
                self.engine.update_tab_group(wid, group_id, changes).await?;
                Ok(serde_json::json!({}))
            }
            TabGroupClose { window_id: wid, group_id } => {
                self.engine.close_tab_group(wid, group_id).await?;
                Ok(serde_json::json!({}))
            }
            _ => Err(OxideError::Ipc("Command not implemented".into())),
        }
    }

    async fn handle_response(&self, response: IpcResponse) -> OxideResult<()> {
        if let Some(sender) = self.pending_requests.write().await.remove(&response.id) {
            let _ = sender.send(response);
        }
        Ok(())
    }

    /// Send an event to the webview
    pub async fn send_event(&self, window_id: WindowId, event: IpcEvent) -> OxideResult<()> {
        self.send_to_webview(window_id, IpcMessage::Event(event)).await
    }

    /// Send a message to the webview
    async fn send_to_webview(&self, window_id: WindowId, message: IpcMessage) -> OxideResult<()> {
        // In a real implementation, this would use wry's IPC mechanism
        // For now, we'll use the window manager to get the webview and send
        debug!("Sending to webview {}: {:?}", window_id, message);
        
        // This would be implemented with wry's `webview.evaluate_script` or custom protocol
        // For now, we just log
        Ok(())
    }

    /// Trigger panic lock
    pub async fn trigger_panic_lock(&self) -> OxideResult<()> {
        info!("PANIC LOCK TRIGGERED");
        self.send_event_all(IpcEvent::PanicLockTriggered).await?;
        // Additional panic lock logic would go here
        Ok(())
    }

    async fn send_event_all(&self, event: IpcEvent) -> OxideResult<()> {
        let windows = self.window_manager.get_all_windows().await;
        for window_id in windows {
            self.send_event(window_id, event.clone()).await?;
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl IpcHandlerTrait for IpcHandler {
    async fn handle_command(&self, command: IpcCommand, correlation_id: String) -> OxideResult<IpcResponse> {
        // This is used for direct command handling
        let window_id = WindowId(ulid::Ulid::new()); // Would need actual window ID
        self.execute_engine_command(window_id, command).await
            .map(|data| IpcResponse::ok(correlation_id, data).unwrap())
            .unwrap_or_else(|e| IpcResponse::err(correlation_id, e.to_string()))
    }

    async fn handle_event(&self, event: IpcEvent) -> OxideResult<()> {
        // Broadcast to all windows
        self.send_event_all(event).await
    }
}
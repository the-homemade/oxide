//! IPC Handler — Routes messages between webview and engine

use oxide_core::{Engine, OxideError, OxideResult, WindowId, TabId, TabConfig, TabGroupId, TabGroupChanges, ScriptWorld, ScreenshotFormat, ScreenshotArea, PrintOptions, NavigationType, RequestRule, ProtocolRequest, ProtocolResponse, WindowConfig};
use oxide_core::engine::{NavigationId, TabState, TabCloseReason};
use oxide_core::ipc::{IpcCommand, IpcEvent, IpcMessage, IpcResponse, IpcHandler as IpcHandlerTrait};
use crate::window::WindowManager;
use tokio::sync::mpsc;
use std::sync::Arc;
use tracing::{debug, error, info, warn};
use serde_json;
use std::collections::HashMap;
use crate::app::AppCommand;
use rand;

/// Type for sending messages to webviews
type WebviewSender = Arc<dyn Fn(WindowId, IpcMessage) -> std::pin::Pin<Box<dyn std::future::Future<Output = OxideResult<()>> + Send>> + Send + Sync>;

/// IPC message handler
#[derive(Clone)]
pub struct IpcHandler {
    engine: Arc<dyn Engine>,
    window_manager: WindowManager,
    app_command_tx: mpsc::UnboundedSender<AppCommand>,
    pending_requests: Arc<tokio::sync::RwLock<HashMap<String, tokio::sync::oneshot::Sender<IpcResponse>>>>,
    webview_sender: Option<WebviewSender>,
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
            webview_sender: None,
        }
    }

    /// Set the webview sender for sending messages back to the webview
    pub fn set_webview_sender(&mut self, sender: WebviewSender) {
        self.webview_sender = Some(sender);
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
        
        // Check if this is a standard command that goes through app.rs
        let is_standard = matches!(command, 
            IpcCommand::WindowCreate { .. } |
            IpcCommand::WindowClose { .. } |
            IpcCommand::TabCreate { .. } |
            IpcCommand::TabClose { .. } |
            IpcCommand::Navigate { .. }
        );
        
        if is_standard {
            // Create response channel for app.rs to send result back
            let (response_tx, response_rx) = tokio::sync::oneshot::channel();
            
            // Forward to engine/app as AppCommand with response channel
            let app_command = self.convert_command(window_id, command.clone(), correlation_id.clone(), response_tx)?;
            
            self.app_command_tx.send(app_command)
                .map_err(|_| OxideError::Ipc("App command channel closed".into()))?;
            
            // Wait for response from app.rs
            let response = response_rx.await
                .map_err(|_| OxideError::Ipc("Response channel closed".into()))?;
            
            // Send response back to webview
            self.send_to_webview(window_id, IpcMessage::Response(response)).await?;
            
            // Emit events for UI synchronization
            self.emit_command_events(window_id, &command).await?;
        } else {
            // Handle directly via engine using instance method (has access to webview sender)
            let correlation_id_for_engine = correlation_id.clone();
            let self_clone = self.clone();
            tokio::spawn(async move {
                let _ = self_clone.handle_engine_command(window_id, command, correlation_id_for_engine).await;
            });
            
            // Send empty response to webview (the real response will come from handle_engine_command)
            let response = IpcResponse::ok(correlation_id, serde_json::json!({})).unwrap();
            self.send_to_webview(window_id, IpcMessage::Response(response)).await?;
        }
        
        Ok(())
    }
    
    /// Emit events to webview for UI synchronization after command execution
    async fn emit_command_events(&self, window_id: WindowId, command: &IpcCommand) -> OxideResult<()> {
        use IpcCommand::*;
        use oxide_core::ipc::IpcEvent;
        
        match command {
            TabCreate { config, .. } => {
                // Tab was created - the webview needs to know the new tab ID
                // The response already contains the tab ID, but we also emit an event
                let event = IpcEvent::TabCreated {
                    window_id,
                    tab: oxide_core::engine::TabState {
                        id: oxide_core::types::TabId(ulid::Ulid::new()), // Placeholder, actual ID in response
                        index: 0,
                        title: config.url.clone().unwrap_or("New Tab".into()),
                        url: config.url.clone().unwrap_or("oxide://newtab".into()),
                        favicon: None,
                        loading: false,
                        muted: false,
                        pinned: config.pinned,
                        group_id: config.group_id,
                        is_private: config.private,
                        discarded: false,
                    },
                };
                self.send_event(window_id, event).await?;
            }
            TabClose { tab_id, .. } => {
                let event = IpcEvent::TabClosed { window_id, tab_id: *tab_id, reason: oxide_core::engine::TabCloseReason::User };
                self.send_event(window_id, event).await?;
            }
            TabActivate { tab_id, .. } => {
                let event = IpcEvent::TabActivated { window_id, tab_id: *tab_id };
                self.send_event(window_id, event).await?;
            }
            Navigate { tab_id, url, .. } => {
                // Emit navigation started event
                let event = IpcEvent::NavigationStarted {
                    window_id,
                    tab_id: *tab_id,
                    navigation_id: oxide_core::engine::NavigationId(rand::random()),
                    url: url.clone(),
                    is_main_frame: true,
                };
                self.send_event(window_id, event).await?;
                
                // Also emit navigation finished (since iframe navigation is handled by JS)
                // The webview JS will call navigateFrame locally
                let event = IpcEvent::NavigationFinished {
                    window_id,
                    tab_id: *tab_id,
                    navigation_id: oxide_core::engine::NavigationId(rand::random()),
                    url: url.clone(),
                    success: true,
                    error: None,
                };
                self.send_event(window_id, event).await?;
            }
            _ => {}
        }
        Ok(())
    }

    fn convert_command(&self, window_id: WindowId, command: IpcCommand, correlation_id: String, response_tx: tokio::sync::oneshot::Sender<IpcResponse>) -> OxideResult<AppCommand> {
        use IpcCommand::*;
        use crate::app::AppCommand;
        
        let app_cmd = match command {
            WindowCreate { config } => AppCommand::CreateWindow {
                config,
                response_tx,
            },
            WindowClose { window_id: wid } => AppCommand::CloseWindow {
                window_id: wid,
                response_tx,
            },
            TabCreate { window_id: wid, config } => AppCommand::CreateTab {
                window_id: wid,
                config,
                response_tx,
            },
            TabClose { window_id: wid, tab_id } => AppCommand::CloseTab {
                window_id: wid,
                tab_id,
                response_tx,
            },
            Navigate { window_id: wid, tab_id, url } => AppCommand::Navigate {
                window_id: wid,
                tab_id,
                url,
                response_tx,
            },
            // For other commands, handle directly via engine
            _ => {
                // Return a dummy command; handle_engine_command will be called by handle_command
                return Ok(AppCommand::Shutdown { response_tx: tokio::sync::oneshot::channel().0 }); // dummy
            }
        };
        
        Ok(app_cmd)
    }

    async fn handle_engine_command(&self, window_id: WindowId, command: IpcCommand, correlation_id: String) {
        let command_clone = command.clone();
        let response = match self.execute_engine_command(window_id, command).await {
            Ok(data) => IpcResponse::ok(correlation_id.clone(), data).unwrap_or_else(|e| IpcResponse::err(correlation_id, e.to_string())),
            Err(e) => IpcResponse::err(correlation_id, e.to_string()),
        };
        
        let _ = self.send_to_webview(window_id, IpcMessage::Response(response)).await;
        
        // Emit events for UI synchronization
        let _ = self.emit_engine_command_events(window_id, &command_clone).await;
    }
    
    /// Emit events for UI synchronization after engine command execution
    async fn emit_engine_command_events(&self, window_id: WindowId, command: &IpcCommand) -> OxideResult<()> {
        use IpcCommand::*;
        use oxide_core::ipc::IpcEvent;
        
        match command {
            TabActivate { tab_id, .. } => {
                let event = IpcEvent::TabActivated { window_id, tab_id: *tab_id };
                self.send_event(window_id, event).await?;
            }
            TabMove { tab_id, index, group_id, .. } => {
                let event = IpcEvent::TabMoved { window_id, tab_id: *tab_id, index: *index, group_id: group_id.clone() };
                self.send_event(window_id, event).await?;
            }
            TabPin { tab_id, pinned, .. } => {
                let event = IpcEvent::TabPinned { window_id, tab_id: *tab_id, pinned: *pinned };
                self.send_event(window_id, event).await?;
            }
            TabMute { tab_id, muted, .. } => {
                let event = IpcEvent::TabMuted { window_id, tab_id: *tab_id, muted: *muted };
                self.send_event(window_id, event).await?;
            }
            TabDiscard { tab_id, discarded, .. } => {
                let event = IpcEvent::TabDiscarded { window_id, tab_id: *tab_id, discarded: *discarded };
                self.send_event(window_id, event).await?;
            }
            TabReload { tab_id, .. } => {
                // Navigation started/finished will be emitted by the engine
                let _ = tab_id; // suppress unused warning
            }
            TabGoBack { tab_id, .. } | TabGoForward { tab_id, .. } => {
                // Navigation events will be emitted by the engine
                let _ = tab_id; // suppress unused warning
            }
            _ => {}
        }
        Ok(())
    }
    
    /// Static version for use in spawned tasks
    async fn handle_engine_command_static(engine: Arc<dyn oxide_core::Engine>, window_id: WindowId, command: IpcCommand, correlation_id: String) {
        let response = match Self::execute_engine_command_static(&engine, window_id, command).await {
            Ok(data) => IpcResponse::ok(correlation_id.clone(), data).unwrap_or_else(|e| IpcResponse::err(correlation_id, e.to_string())),
            Err(e) => IpcResponse::err(correlation_id, e.to_string()),
        };
        
        // Note: Can't send to webview without IpcHandler reference
        // In a real implementation, this would use a channel to send back to IpcHandler
        // For now, we just log
        tracing::debug!("Engine command completed: {:?}", response);
    }
    
    /// Static version of execute_engine_command
    async fn execute_engine_command_static(engine: &Arc<dyn oxide_core::Engine>, window_id: WindowId, command: IpcCommand) -> OxideResult<serde_json::Value> {
        use IpcCommand::*;
        
        match command {
            TabActivate { window_id: wid, tab_id } => {
                engine.activate_tab(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabMove { window_id: wid, tab_id, index, group_id } => {
                engine.move_tab(wid, tab_id, index, group_id).await?;
                Ok(serde_json::json!({}))
            }
            TabPin { window_id: wid, tab_id, pinned } => {
                engine.set_tab_pinned(wid, tab_id, pinned).await?;
                Ok(serde_json::json!({}))
            }
            TabMute { window_id: wid, tab_id, muted } => {
                engine.set_tab_muted(wid, tab_id, muted).await?;
                Ok(serde_json::json!({}))
            }
            TabDiscard { window_id: wid, tab_id, discarded } => {
                engine.set_tab_discarded(wid, tab_id, discarded).await?;
                Ok(serde_json::json!({}))
            }
            TabReload { window_id: wid, tab_id, bypass_cache } => {
                engine.reload(wid, tab_id, bypass_cache).await?;
                Ok(serde_json::json!({}))
            }
            TabGoBack { window_id: wid, tab_id } => {
                engine.go_back(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabGoForward { window_id: wid, tab_id } => {
                engine.go_forward(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            TabStop { window_id: wid, tab_id } => {
                engine.stop_loading(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            ExecuteScript { window_id: wid, tab_id, script, world } => {
                let result = engine.execute_script(wid, tab_id, script, world).await?;
                Ok(serde_json::to_value(result)?)
            }
            EvaluateScript { window_id: wid, tab_id, script, world } => {
                let result = engine.evaluate_script(wid, tab_id, script, world).await?;
                Ok(result)
            }
            GetPageText { window_id: wid, tab_id } => {
                let text = engine.get_page_text(wid, tab_id).await?;
                Ok(serde_json::json!({ "text": text }))
            }
            GetPageHtml { window_id: wid, tab_id } => {
                let html = engine.get_page_html(wid, tab_id).await?;
                Ok(serde_json::json!({ "html": html }))
            }
            Screenshot { window_id: wid, tab_id, format, area } => {
                let data = engine.screenshot(wid, tab_id, format, area).await?;
                Ok(serde_json::json!({ "data": data }))
            }
            PrintToPdf { window_id: wid, tab_id, options } => {
                let data = engine.print_to_pdf(wid, tab_id, options).await?;
                Ok(serde_json::json!({ "data": data }))
            }
            OpenDevTools { window_id: wid, tab_id } => {
                engine.open_devtools(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            CloseDevTools { window_id: wid, tab_id } => {
                engine.close_devtools(wid, tab_id).await?;
                Ok(serde_json::json!({}))
            }
            SetZoomFactor { window_id: wid, tab_id, zoom_factor } => {
                // Note: WebView2 zoom is typically controlled from the webview side
                // This is a placeholder - actual implementation would set WebView2 ZoomFactor
                // For now, we just acknowledge the command
                tracing::info!("SetZoomFactor requested: window={}, tab={}, zoom={}", wid, tab_id, zoom_factor);
                Ok(serde_json::json!({ "zoom_factor": zoom_factor }))
            }
            AdblockGetStats { window_id: wid } => {
                let stats = engine.adblock_get_stats(wid).await?;
                Ok(serde_json::to_value(stats)?)
            }
            AdblockSetEnabled { window_id: wid, enabled } => {
                let _ = engine.set_request_interceptor(wid, enabled, vec![]).await?;
                Ok(serde_json::json!({ "enabled": enabled }))
            }
            AdblockAddRule { window_id: wid, rule } => {
                engine.adblock_add_rule(wid, rule).await?;
                Ok(serde_json::json!({}))
            }
            AdblockRemoveRule { window_id: wid, rule_id } => {
                engine.adblock_remove_rule(wid, rule_id).await?;
                Ok(serde_json::json!({}))
            }
            AdblockAddAllowlist { window_id: wid, domain } => {
                engine.adblock_add_allowlist(wid, domain).await?;
                Ok(serde_json::json!({}))
            }
            AdblockRemoveAllowlist { window_id: wid, domain } => {
                engine.adblock_remove_allowlist(wid, domain).await?;
                Ok(serde_json::json!({}))
            }
            TabGroupCreate { window_id: wid, label, color, tab_ids } => {
                let group_id = engine.create_tab_group(wid, label, color, tab_ids).await?;
                Ok(serde_json::json!({ "group_id": group_id }))
            }
            TabGroupUpdate { window_id: wid, group_id, changes } => {
                engine.update_tab_group(wid, group_id, changes).await?;
                Ok(serde_json::json!({}))
            }
            TabGroupClose { window_id: wid, group_id } => {
                engine.close_tab_group(wid, group_id).await?;
                Ok(serde_json::json!({}))
            }
            _ => Err(oxide_core::OxideError::Ipc("Command not implemented".into())),
        }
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
            SetZoomFactor { window_id: wid, tab_id, zoom_factor } => {
                // Note: WebView2 zoom is typically controlled from the webview side
                // This is a placeholder - actual implementation would set WebView2 ZoomFactor
                tracing::info!("SetZoomFactor requested: window={}, tab={}, zoom={}", wid, tab_id, zoom_factor);
                Ok(serde_json::json!({ "zoom_factor": zoom_factor }))
            }
            AdblockGetStats { window_id: wid } => {
                let stats = self.engine.adblock_get_stats(wid).await?;
                Ok(serde_json::to_value(stats)?)
            }
            AdblockSetEnabled { window_id: wid, enabled } => {
                let _ = self.engine.set_request_interceptor(wid, enabled, vec![]).await?;
                Ok(serde_json::json!({ "enabled": enabled }))
            }
            AdblockAddRule { window_id: wid, rule } => {
                self.engine.adblock_add_rule(wid, rule).await?;
                Ok(serde_json::json!({}))
            }
            AdblockRemoveRule { window_id: wid, rule_id } => {
                self.engine.adblock_remove_rule(wid, rule_id).await?;
                Ok(serde_json::json!({}))
            }
            AdblockAddAllowlist { window_id: wid, domain } => {
                self.engine.adblock_add_allowlist(wid, domain).await?;
                Ok(serde_json::json!({}))
            }
            AdblockRemoveAllowlist { window_id: wid, domain } => {
                self.engine.adblock_remove_allowlist(wid, domain).await?;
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
        if let Some(sender) = &self.webview_sender {
            sender(window_id, message).await
        } else {
            debug!("No webview sender configured, dropping message to {}: {:?}", window_id, message);
            Ok(())
        }
    }

    /// Receive a message from the webview (called from CEF/wry message handler)
    /// This is the entry point for webview → Rust communication
    pub async fn receive_from_webview(&self, window_id: WindowId, raw_message: String) -> OxideResult<()> {
        debug!("Received from webview {}: {}", window_id, raw_message);
        
        // Parse the message
        let message: IpcMessage = serde_json::from_str(&raw_message)
            .map_err(|e| OxideError::Ipc(format!("Failed to parse webview message: {}", e)))?;
        
        // Handle the message
        self.handle_message(window_id, message).await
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
        let cid = correlation_id.clone();
        Ok(self.execute_engine_command(window_id, command).await
            .map(|data| IpcResponse::ok(cid, data).unwrap())
            .unwrap_or_else(|e| IpcResponse::err(correlation_id, e.to_string())))
    }

    async fn handle_event(&self, event: IpcEvent) -> OxideResult<()> {
        // Broadcast to all windows
        self.send_event_all(event).await
    }
}
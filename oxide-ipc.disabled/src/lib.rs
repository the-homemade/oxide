//! Oxide IPC — Rust-side IPC utilities and webview injection script

pub mod runtime;
pub mod invoke;
pub mod events;

use oxide_core::ipc::{IpcMessage, IpcCommand, IpcEvent, IpcResponse, IpcInvokeArgs, IpcListenArgs, IpcUnlistenArgs};
use oxide_core::{OxideError, OxideResult};
use serde_json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// IPC runtime for the Rust side (handles message routing)
pub struct IpcRuntime {
    command_handlers: Arc<RwLock<HashMap<String, Box<dyn CommandHandler>>>>,
    event_listeners: Arc<RwLock<HashMap<String, Vec<Box<dyn EventListener>>>>>,
}

impl IpcRuntime {
    pub fn new() -> Self {
        Self {
            command_handlers: Arc::new(RwLock::new(HashMap::new())),
            event_listeners: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Register a command handler
    pub async fn on_command<H>(&self, cmd: &str, handler: H)
    where
        H: CommandHandler + 'static,
    {
        self.command_handlers.write().await.insert(cmd.to_string(), Box::new(handler));
    }

    /// Register an event listener
    pub async fn on_event<L>(&self, event: &str, listener: L)
    where
        L: EventListener + 'static,
    {
        self.event_listeners.write().await
            .entry(event.to_string())
            .or_default()
            .push(Box::new(listener));
    }

    /// Handle an incoming message
    pub async fn handle_message(&self, message: IpcMessage) -> OxideResult<Option<IpcResponse>> {
        match message {
            IpcMessage::Command(command) => {
                self.handle_command(command).await
            }
            IpcMessage::Event(event) => {
                self.handle_event(event).await?;
                Ok(None)
            }
            IpcMessage::Response(_) => {
                // Responses are handled by the invoke system
                Ok(None)
            }
        }
    }

    async fn handle_command(&self, command: IpcCommand) -> OxideResult<Option<IpcResponse>> {
        let cmd_name = command_name(&command);
        let handlers = self.command_handlers.read().await;
        
        if let Some(handler) = handlers.get(&cmd_name) {
            handler.handle(command).await
        } else {
            Err(OxideError::Ipc(format!("No handler for command: {}", cmd_name)))
        }
    }

    async fn handle_event(&self, event: IpcEvent) -> OxideResult<()> {
        let event_name = event_name(&event);
        let listeners = self.event_listeners.read().await;
        
        if let Some(listeners) = listeners.get(&event_name) {
            for listener in listeners {
                listener.handle(event.clone()).await?;
            }
        }
        Ok(())
    }
}

fn command_name(cmd: &IpcCommand) -> String {
    match cmd {
        oxide_core::ipc::IpcCommand::WindowCreate { .. } => "window:create",
        oxide_core::ipc::IpcCommand::WindowClose { .. } => "window:close",
        oxide_core::ipc::IpcCommand::TabCreate { .. } => "tab:create",
        oxide_core::ipc::IpcCommand::TabClose { .. } => "tab:close",
        oxide_core::ipc::IpcCommand::TabActivate { .. } => "tab:activate",
        oxide_core::ipc::IpcCommand::Navigate { .. } => "navigate",
        _ => "unknown",
    }.to_string()
}

fn event_name(event: &IpcEvent) -> String {
    match event {
        oxide_core::ipc::IpcEvent::TabCreated { .. } => "tab:created",
        oxide_core::ipc::IpcEvent::TabUpdated { .. } => "tab:updated",
        oxide_core::ipc::IpcEvent::TabClosed { .. } => "tab:closed",
        oxide_core::ipc::IpcEvent::NavigationStarted { .. } => "nav:started",
        oxide_core::ipc::IpcEvent::NavigationFinished { .. } => "nav:finished",
        _ => "unknown",
    }.to_string()
}

/// Trait for command handlers
#[async_trait::async_trait]
pub trait CommandHandler: Send + Sync {
    async fn handle(&self, command: IpcCommand) -> OxideResult<Option<IpcResponse>>;
}

/// Trait for event listeners
#[async_trait::async_trait]
pub trait EventListener: Send + Sync {
    async fn handle(&self, event: IpcEvent) -> OxideResult<()>;
}

/// Generate the JavaScript IPC injection script
pub fn generate_ipc_script() -> String {
    include_str!("../ipc.js").to_string()
}

/// Generate the TypeScript definitions for IPC
pub fn generate_typescript_defs() -> String {
    include_str!("../ipc.d.ts").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_ipc_runtime() {
        let runtime = IpcRuntime::new();
        
        runtime.on_command("test", |_cmd| async move {
            Ok(Some(oxide_core::ipc::IpcResponse::ok("test-id", serde_json::json!({"ok": true}))?))
        }).await;
        
        let msg = IpcMessage::Command(oxide_core::ipc::IpcCommand::WindowCreate { 
            config: Default::default() 
        });
        
        let result = runtime.handle_message(msg).await;
        assert!(result.is_ok());
    }
}
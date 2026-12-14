//! IPC Invoke - Webview-side invocation utilities

use oxide_core::ipc::{IpcInvokeArgs, IpcListenArgs, IpcUnlistenArgs, IpcCommand, IpcResponse, IpcMessage};
use oxide_core::{OxideError, OxideResult};
use serde_json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};

/// IPC invoke manager for the Rust side (handles command invocation from webview)
pub struct IpcInvoke {
    pending: Arc<RwLock<HashMap<String, tokio::sync::oneshot::Sender<IpcResponse>>>>,
    command_tx: tokio::sync::mpsc::UnboundedSender<IpcMessage>,
}

impl IpcInvoke {
    pub fn new(command_tx: tokio::sync::mpsc::UnboundedSender<IpcMessage>) -> Self {
        Self {
            pending: Arc::new(RwLock::new(HashMap::new())),
            command_tx,
        }
    }

    /// Invoke a command and wait for response
    pub async fn invoke(&self, args: IpcInvokeArgs) -> OxideResult<IpcResponse> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.pending.write().await.insert(args.correlation_id.clone(), tx);
        
        // Parse the command string into an IpcCommand
        let command = self.parse_command(&args.cmd, args.data)?;
        let message = IpcMessage::Command(command);
        self.command_tx.send(message)
            .map_err(|_| OxideError::Ipc("Command channel closed".into()))?;
        
        let response = rx.await.map_err(|_| OxideError::Ipc("Response channel closed".into()))?;
        Ok(response)
    }

    fn parse_command(&self, cmd: &str, data: serde_json::Value) -> OxideResult<oxide_core::ipc::IpcCommand> {
        // This is a simplified parser - in a real implementation you'd have a proper parser
        match cmd {
            "window:create" => Ok(oxide_core::ipc::IpcCommand::WindowCreate { 
                config: serde_json::from_value(data).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            "window:close" => Ok(oxide_core::ipc::IpcCommand::WindowClose { 
                window_id: serde_json::from_value(data).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            "tab:create" => Ok(oxide_core::ipc::IpcCommand::TabCreate { 
                window_id: serde_json::from_value(data.get("window_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))?,
                config: serde_json::from_value(data.get("config").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            "tab:close" => Ok(oxide_core::ipc::IpcCommand::TabClose { 
                window_id: serde_json::from_value(data.get("window_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))?,
                tab_id: serde_json::from_value(data.get("tab_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            "tab:activate" => Ok(oxide_core::ipc::IpcCommand::TabActivate { 
                window_id: serde_json::from_value(data.get("window_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))?,
                tab_id: serde_json::from_value(data.get("tab_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            "navigate" => Ok(oxide_core::ipc::IpcCommand::Navigate { 
                window_id: serde_json::from_value(data.get("window_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))?,
                tab_id: serde_json::from_value(data.get("tab_id").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))?,
                url: serde_json::from_value(data.get("url").cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| OxideError::Ipc(e.to_string()))? 
            }),
            _ => Err(OxideError::Ipc(format!("Unknown command: {}", cmd))),
        }
    }

    /// Handle a response from the engine
    pub async fn handle_response(&self, response: IpcResponse) {
        if let Some(tx) = self.pending.write().await.remove(&response.id) {
            let _ = tx.send(response);
        }
    }

    /// Listen for events
    pub async fn listen(&self, _args: IpcListenArgs) -> OxideResult<()> {
        // In a real implementation, this would register an event listener
        Ok(())
    }

    /// Unlisten for events
    pub async fn unlisten(&self, _args: IpcUnlistenArgs) -> OxideResult<()> {
        // In a real implementation, this would unregister an event listener
        Ok(())
    }
}
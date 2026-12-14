//! IPC Events - Event definitions and utilities

use oxide_core::ipc::{IpcEvent, IpcCommand, IpcResponse, IpcMessage};
use oxide_core::{OxideError, OxideResult};
use serde_json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{mpsc, RwLock};
use async_trait::async_trait;
use crate::runtime::EventListener;

/// Event dispatcher for broadcasting events to listeners
pub struct EventDispatcher {
    listeners: Arc<RwLock<HashMap<String, Vec<Box<dyn EventListener>>>>>,
    event_tx: tokio::sync::mpsc::UnboundedSender<IpcEvent>,
}

impl EventDispatcher {
    pub fn new(event_tx: tokio::sync::mpsc::UnboundedSender<IpcEvent>) -> Self {
        Self {
            listeners: Arc::new(RwLock::new(HashMap::new())),
            event_tx,
        }
    }

    /// Register an event listener
    pub async fn on<L>(&self, event: &str, listener: L)
    where
        L: EventListener + 'static,
    {
        self.listeners.write().await
            .entry(event.to_string())
            .or_default()
            .push(Box::new(listener));
    }

    /// Emit an event to all listeners
    pub async fn emit(&self, event: IpcEvent) -> oxide_core::OxideResult<()> {
        let event_name = event_name(&event);
        let listeners = self.listeners.read().await;
        
        if let Some(listeners) = listeners.get(&event_name) {
            for listener in listeners {
                listener.handle(event.clone()).await?;
            }
        }
        
        // Also send to the main event channel
        let _ = self.event_tx.send(event);
        
        Ok(())
    }
}

/// Public function to get event name (re-exported from runtime)
pub use crate::runtime::event_name;
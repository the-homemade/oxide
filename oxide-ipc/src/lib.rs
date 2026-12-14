//! Oxide IPC — Rust-side IPC utilities and webview injection script

pub mod runtime;
pub mod invoke;
pub mod events;

// Re-export from modules
pub use runtime::{IpcRuntime, CommandHandler, EventListener};
pub use invoke::IpcInvoke;
pub use events::EventDispatcher;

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
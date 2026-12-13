//! Oxide Core — Engine trait, types, config, and IPC protocol definitions.
//! This crate contains NO implementation, only the contracts that all engines and UI must follow.

pub mod engine;
pub mod ipc;
pub mod types;
pub mod config;
pub mod error;

pub use engine::{
    Engine, EngineCapabilities, EngineInfo, EngineEvent, NavigationId,
    WindowConfig, TabConfig, TabBarPosition, ScriptWorld, ScriptResult,
    ScreenshotFormat, ScreenshotArea, PrintOptions, NavigationType,
    RequestRule, RequestAction, ResourceType, ConsoleLevel, PermissionType,
    TabState, TabGroup, TabGroupChanges, TabCloseReason, TabChanges,
    DownloadId, ContextMenuParams, ProtocolRequest, ProtocolResponse,
    ProtocolHandler, WindowHandle, Workspace, AsyncResult,
};
pub use types::*;
pub use config::*;
pub use error::{OxideError, OxideResult};
pub use ipc::{IpcMessage, IpcCommand, IpcEvent, IpcResponse};

/// Oxide version
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Default user agent string
pub const USER_AGENT: &str = concat!("Oxide/", env!("CARGO_PKG_VERSION"), " (", env!("CARGO_PKG_NAME"), ")");
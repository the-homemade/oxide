//! Oxide Browser — Main Entry Point

use oxide_core::{Config, Engine, OxideResult, WindowConfig, WindowId};
use oxide_engine_cef::CefEngine;
use oxide_shell::{WryWindowManager, init_logging, window::WindowManager};
use oxide_shell::ipc_handler::IpcHandler;
use tracing::info;
use ulid::Ulid;
use std::sync::Arc;

// Set DPI awareness at the very beginning (before any window creation)
#[cfg(windows)]
unsafe fn set_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
}

#[cfg(not(windows))]
fn set_dpi_awareness() {}

fn main() -> OxideResult<()> {
    // CRITICAL: Set DPI awareness BEFORE any window creation
    unsafe { set_dpi_awareness(); }
    
    // Load configuration first (needed for logging config)
    let config = Config::load()?;
    
    // Initialize logging
    init_logging(&config)?;
    
    info!("Starting Oxide Browser v{}", env!("CARGO_PKG_VERSION"));
    info!("Config loaded from: {:?}", config.config_dir);
    
    // Create CEF engine
    let engine = Arc::new(CefEngine::new()?);
    
    info!("Engine initialized: {}", engine.info().name);
    
    // Create window manager
    let window_manager = Arc::new(WryWindowManager::new()?);
    
    // Create initial window config (window will be created inside event loop)
    let initial_window_id = WindowId(ulid::Ulid::new());
    let initial_config = WindowConfig::default();
    
    // Create IPC handler
    let window_manager_for_ipc = WindowManager::new(
        tokio::sync::mpsc::unbounded_channel().0
    );
    let mut ipc_handler = IpcHandler::new(
        engine.clone(),
        window_manager_for_ipc,
        tokio::sync::mpsc::unbounded_channel().0,
    );
    
    // Set up webview sender using WryWindowManager's thread-safe sender
    ipc_handler.set_webview_sender(window_manager.webview_sender());
    
    let ipc_handler = Arc::new(ipc_handler);
    
    info!("Starting event loop...");
    
    // Run the event loop (this blocks until all windows are closed)
    // The initial window will be created inside the event loop's Init event handler
    window_manager.as_ref().run_event_loop(initial_window_id, initial_config, ipc_handler)?;
    
    info!("Oxide Browser shutdown complete");
    Ok(())
}
//! Oxide Shell — Main application entry point, window management, event loop

pub mod app;
pub mod window;
pub mod wry_window;
pub mod ipc_handler;
pub mod hotkeys;
pub mod logging;

pub use app::OxideApp;
pub use window::WindowManager;
pub use wry_window::WryWindowManager;
pub use logging::init_logging;

use oxide_core::{Config, OxideResult};
use std::sync::Arc;

/// Initialize the application
pub async fn init() -> OxideResult<OxideApp> {
    // Load configuration
    let config = Config::load()?;
    
    // Initialize logging
    init_logging(&config)?;
    
    tracing::info!("Starting Oxide v{}", oxide_core::VERSION);
    tracing::info!("Config loaded from: {:?}", config.config_dir);
    
    // Create app
    let app = OxideApp::new(config).await?;
    
    Ok(app)
}

/// Run the application event loop
pub async fn run(app: OxideApp) -> OxideResult<()> {
    app.run().await
}
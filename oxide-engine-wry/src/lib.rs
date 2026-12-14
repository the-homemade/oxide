//! Oxide Engine — wry/WebView2 implementation

pub mod engine;
pub mod window;
pub mod tab;
pub mod script;
pub mod protocol;
pub mod gui_thread;

pub use engine::WryEngine;
pub use window::WryWindow;
pub use tab::WryTab;
pub use gui_thread::{GuiHandle, GuiEvent, GuiCmd, WindowConfig};

use oxide_core::{Engine, EngineInfo, EngineCapabilities, OxideResult};
use std::sync::Arc;

/// Create a new wry engine instance
pub fn create_engine() -> OxideResult<Arc<dyn Engine>> {
    Ok(Arc::new(WryEngine::new()?))
}
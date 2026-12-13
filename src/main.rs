//! Oxide Browser — Main Entry Point (minimal)

use oxide_core::{OxideError, OxideResult};
use oxide_webview::{get_main_html, get_main_css, get_newtab_html, get_theme_css};
use tracing::info;

fn main() -> OxideResult<()> {
    // Initialize logging early
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    
    info!("Starting Oxide Browser v{}", env!("CARGO_PKG_VERSION"));
    
    // Test that webview assets load correctly
    let _html = get_main_html();
    let _css = get_main_css();
    let _newtab = get_newtab_html();
    let _theme = get_theme_css("autumn");
    
    info!("Oxide Browser core and webview assets loaded successfully!");
    info!("Next steps: integrate with oxide-shell (when ready) for full browser");
    
    Ok(())
}
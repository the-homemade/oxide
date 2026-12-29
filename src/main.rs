//! Oxide browser entry point.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod adblock_engine;
mod app;
mod brand;
mod config;
mod context_menu;
mod downloads;
mod ext_popup;
mod extensions;
mod ipc;
mod layout;
#[cfg_attr(not(test), allow(dead_code))]
mod palette;
mod popup;
mod reader;
mod storage;
mod themes;
mod tabs;
mod updater;
mod url;
mod vault;
mod webview;

fn main() {
    init_tracing();
    // Non-elevated MSI lock waiter (Windows): hold the update file locked until
    // msiexec finishes, then exit.
    if let Some(code) = updater::install::maybe_run_msi_lock_waiter() {
        std::process::exit(code);
    }
    let started = std::time::Instant::now();
    let private = std::env::args().skip(1).any(|a| a == "--private");
    tracing::info!(brand = brand::BRAND_NAME, version = env!("CARGO_PKG_VERSION"), "starting");
    let result = app::run(private);
    tracing::debug!(elapsed_ms = started.elapsed().as_millis() as u64, "event loop finished");
    if let Err(e) = result {
        tracing::error!(error = %e, "fatal error");
        std::process::exit(1);
    }
}

/// Local logging only (stderr). No telemetry of any kind.
fn init_tracing() {
    use tracing_subscriber::{fmt, EnvFilter};
    let filter = EnvFilter::try_from_env("OXIDE_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = fmt().with_env_filter(filter).with_target(false).try_init();
}

//! Logging initialization

use oxide_core::{Config, OxideError, OxideResult, config::LogLevel};
use tracing_subscriber::{fmt, EnvFilter, layer::SubscriberExt, util::SubscriberInitExt, Layer};
use tracing_appender::rolling;
use std::sync::Once;

static INIT: Once = Once::new();

/// Initialize logging based on config
pub fn init_logging(config: &Config) -> OxideResult<()> {
    INIT.call_once(|| {
        let log_level = config.advanced.log_level;
        let log_dir = get_log_dir().unwrap_or_else(|_| std::env::temp_dir().join("oxide-logs"));
        
        // File appender with rotation
        let file_appender = rolling::daily(&log_dir, "oxide.log");
        let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
        
        // Build env filter
        let env_filter = EnvFilter::new(match log_level {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        });
        
        // Console layer
        let console_layer = fmt::layer()
            .with_target(false)
            .with_thread_ids(true)
            .with_thread_names(true)
            .with_filter(env_filter.clone());
        
        // File layer with JSON format
        let file_layer = fmt::layer()
            .json()
            .with_target(true)
            .with_thread_ids(true)
            .with_thread_names(true)
            .with_writer(non_blocking)
            .with_filter(env_filter);
        
        tracing_subscriber::registry()
            .with(console_layer)
            .with(file_layer)
            .init();
    });
    
    Ok(())
}

fn get_log_dir() -> OxideResult<std::path::PathBuf> {
    let data_dir = Config::data_dir()?;
    let log_dir = data_dir.join("logs");
    std::fs::create_dir_all(&log_dir)?;
    Ok(log_dir)
}
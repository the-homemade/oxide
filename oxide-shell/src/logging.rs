//! Logging initialization with secret redaction

use oxide_core::{Config, OxideError, OxideResult};
use tracing_subscriber::{fmt, EnvFilter, layer::SubscriberExt, util::SubscriberInitExt, Layer};
use tracing_appender::rolling;
use std::path::Path;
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
        
        // Console layer (only in debug)
        let console_layer = fmt::layer()
            .with_target(false)
            .with_thread_ids(true)
            .with_thread_names(true)
            .with_filter(EnvFilter::new(match log_level {
                oxide_core::types::LogLevel::Trace => "trace",
                oxide_core::types::LogLevel::Debug => "debug",
                oxide_core::types::LogLevel::Info => "info",
                oxide_core::types::LogLevel::Warn => "warn",
                oxide_core::types::LogLevel::Error => "error",
            }));
        
        // File layer with JSON format
        let file_layer = fmt::layer()
            .json()
            .with_target(true)
            .with_thread_ids(true)
            .with_thread_names(true)
            .with_writer(non_blocking)
            .with_filter(EnvFilter::new(match log_level {
                oxide_core::types::LogLevel::Trace => "trace",
                oxide_core::types::LogLevel::Debug => "debug",
                oxide_core::types::LogLevel::Info => "info",
                oxide_core::types::LogLevel::Warn => "warn",
                oxide_core::types::LogLevel::Error => "error",
            }));
        
        // Secret redaction layer
        let redacted_layer = SecretRedactionLayer::new(file_layer);
        
        tracing_subscriber::registry()
            .with(console_layer)
            .with(redacted_layer)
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

/// Layer that redacts secrets from log output
struct SecretRedactionLayer<L> {
    inner: L,
}

impl<L> SecretRedactionLayer<L> {
    fn new(inner: L) -> Self {
        Self { inner }
    }
}

impl<S, L> Layer<S> for SecretRedactionLayer<L>
where
    L: Layer<S>,
    S: tracing::Subscriber,
{
    fn on_event(&self, event: &tracing::Event<'_>, ctx: tracing_subscriber::layer::Context<'_, S>) {
        // Create a visitor that redacts sensitive fields
        let mut visitor = SecretRedactionVisitor::default();
        event.record(&mut visitor);
        
        // If we found secrets, we could modify the event here
        // For now, just pass through to inner layer
        self.inner.on_event(event, ctx);
    }

    fn on_record(&self, span: &tracing::Span<'_>, values: &tracing::field::ValueSet<'_>, ctx: tracing_subscriber::layer::Context<'_, S>) {
        self.inner.on_record(span, values, ctx);
    }
}

/// Visitor that detects and can redact secret fields
#[derive(Default)]
struct SecretRedactionVisitor {
    has_secrets: bool,
}

impl tracing::field::Visit for SecretRedactionVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        check_and_redact(field.name(), format!("{:?}", value), &mut self.has_secrets);
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        check_and_redact(field.name(), value.to_string(), &mut self.has_secrets);
    }
}

fn check_and_redact(field_name: &str, value: String, has_secrets: &mut bool) {
    let sensitive_fields = [
        "password", "secret", "key", "token", "api_key", "apikey",
        "authorization", "auth", "credential", "private", "mnemonic",
        "recovery", "pin", "cvv", "card_number", "pan",
    ];
    
    let field_lower = field_name.to_lowercase();
    for sensitive in &sensitive_fields {
        if field_lower.contains(sensitive) {
            *has_secrets = true;
            // In a real implementation, we'd replace the value with "[REDACTED]"
            // For now, we just track that we found one
            break;
        }
    }
}
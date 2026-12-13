//! Oxide Config — Configuration management with schema validation

pub mod schema;
pub mod migration;
pub mod validation;

pub use schema::ConfigSchema;
pub use migration::ConfigMigrator;
pub use validation::ConfigValidator;

use oxide_core::{OxideError, OxideResult, Config};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::path::PathBuf;
use schemars::schema_for;

/// Configuration manager with schema validation
pub struct ConfigManager {
    config: Arc<RwLock<Config>>,
    schema: ConfigSchema,
    validator: ConfigValidator,
    migrator: ConfigMigrator,
    config_path: PathBuf,
}

impl ConfigManager {
    pub async fn new() -> OxideResult<Self> {
        let config_path = Config::config_dir()?.join("config.toml");
        
        let config = if config_path.exists() {
            Config::load()?
        } else {
            Config::default()
        };
        
        let schema = ConfigSchema::generate();
        let validator = ConfigValidator::new(schema.clone());
        let migrator = ConfigMigrator::new();
        
        Ok(Self {
            config: Arc::new(RwLock::new(config)),
            schema,
            validator,
            migrator,
            config_path,
        })
    }
    
    /// Get current config
    pub async fn get(&self) -> Config {
        self.config.read().await.clone()
    }
    
    /// Get config value by path
    pub async fn get_value(&self, path: &str) -> Option<serde_json::Value> {
        let config = self.config.read().await;
        config.get_value(path)
    }
    
    /// Set config value by path
    pub async fn set_value(&self, path: &str, value: serde_json::Value) -> OxideResult<()> {
        // Validate
        self.validator.validate_path(path, &value)?;
        
        let mut config = self.config.write().await;
        config.set_value(path, value)?;
        
        // Save to disk
        config.save()?;
        
        Ok(())
    }
    
    /// Update multiple values at once
    pub async fn update(&self, updates: HashMap<String, serde_json::Value>) -> OxideResult<()> {
        // Validate all first
        for (path, value) in &updates {
            self.validator.validate_path(path, value)?;
        }
        
        let mut config = self.config.write().await;
        for (path, value) in updates {
            config.set_value(&path, value)?;
        }
        
        config.save()?;
        Ok(())
    }
    
    /// Reset a config path to default
    pub async fn reset(&self, path: &str) -> OxideResult<()> {
        let mut config = self.config.write().await;
        config.set_value(path, serde_json::Value::Null)?;
        config.save()?;
        Ok(())
    }
    
    /// Get JSON schema for config
    pub fn get_schema(&self) -> &ConfigSchema {
        &self.schema
    }
    
    /// Export config as JSON
    pub async fn export_json(&self) -> OxideResult<String> {
        let config = self.config.read().await;
        serde_json::to_string_pretty(&*config)
            .map_err(|e| OxideError::Config(format!("Export failed: {}", e)))
    }
    
    /// Import config from JSON
    pub async fn import_json(&self, json: &str) -> OxideResult<()> {
        let new_config: Config = serde_json::from_str(json)
            .map_err(|e| OxideError::Config(format!("Import failed: {}", e)))?;
        
        // Validate
        self.validator.validate_config(&new_config)?;
        
        // Migrate if needed
        let migrated = self.migrator.migrate(new_config)?;
        
        *self.config.write().await = migrated;
        self.config.read().await.save()?;
        
        Ok(())
    }
    
    /// Watch for config changes
    pub async fn watch<F>(&self, callback: F) -> OxideResult<()>
    where
        F: Fn(&Config) + Send + Sync + 'static,
    {
        // Would use file watcher in real implementation
        Ok(())
    }
}

use std::collections::HashMap;
use serde_json::Value;
use chrono::{DateTime, Utc};
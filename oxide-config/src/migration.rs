//! Configuration Migration

use oxide_core::{OxideError, OxideResult, Config, CONFIG_VERSION};
use serde_json::Value;

/// Configuration migrator
pub struct ConfigMigrator {
    migrations: Vec<Box<dyn Migration>>,
}

impl ConfigMigrator {
    pub fn new() -> Self {
        let mut migrator = Self { migrations: Vec::new() };
        
        // Register migrations
        migrator.add_migration(Box::new(V1ToV2));
        // Add more migrations as needed
        
        migrator
    }
    
    fn add_migration(&mut self, migration: Box<dyn Migration>) {
        self.migrations.push(migration);
    }
    
    /// Migrate config to current version
    pub fn migrate(&self, mut config: Config) -> OxideResult<Config> {
        while config.version < CONFIG_VERSION {
            let from_version = config.version;
            let to_version = from_version + 1;
            
            if let Some(migration) = self.migrations.iter().find(|m| m.from_version() == from_version && m.to_version() == to_version) {
                config = migration.migrate(config)?;
                config.version = to_version;
                tracing::info!("Migrated config from v{} to v{}", from_version, to_version);
            } else {
                // No migration needed, just bump version
                config.version = to_version;
            }
        }
        
        Ok(config)
    }
}

/// Migration trait
trait Migration {
    fn from_version(&self) -> u32;
    fn to_version(&self) -> u32;
    fn migrate(&self, config: Config) -> OxideResult<Config>;
}

/// Migration from v1 to v2 (example)
struct V1ToV2;

impl Migration for V1ToV2 {
    fn from_version(&self) -> u32 { 1 }
    fn to_version(&self) -> u32 { 2 }
    
    fn migrate(&self, mut config: Config) -> OxideResult<Config> {
        // Example migration: rename a field
        if let Some(old_value) = config.advanced.experimental_flags.remove("old_flag") {
            config.advanced.experimental_flags.insert("new_flag".into(), old_value);
        }
        Ok(config)
    }
}
//! Oxide Extensions — Own JS/WASM extension API

pub mod loader;
pub mod api;
pub mod manager;
pub mod permissions;

pub use loader::{ExtensionLoader, LoadedExtension};
pub use api::{ExtensionApi, ExtensionContext};
pub use manager::ExtensionManager;
pub use permissions::PermissionManager;

use oxide_core::{OxideError, OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use ulid::Ulid;
use chrono::{DateTime, Utc};

/// Extension manager
pub struct ExtensionManager {
    loader: Arc<ExtensionLoader>,
    api: Arc<ExtensionApi>,
    permissions: Arc<PermissionManager>,
    extensions: Arc<RwLock<HashMap<String, LoadedExtension>>>,
    config: ExtensionConfig,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionConfig {
    pub enabled: bool,
    pub developer_mode: bool,
    pub allow_local_files: bool,
    pub extensions_dir: Option<String>,
}

impl Default for ExtensionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            developer_mode: false,
            allow_local_files: false,
            extensions_dir: None,
        }
    }
}

impl ExtensionManager {
    pub async fn new(config: ExtensionConfig) -> OxideResult<Self> {
        let loader = Arc::new(ExtensionLoader::new(config.extensions_dir.clone())?);
        let api = Arc::new(ExtensionApi::new());
        let permissions = Arc::new(PermissionManager::new());
        
        Ok(Self {
            loader,
            api,
            permissions,
            extensions: Arc::new(RwLock::new(HashMap::new())),
            config,
        })
    }
    
    /// Install extension from file
    pub async fn install_from_file(&self, path: &str) -> OxideResult<String> {
        if !self.config.enabled {
            return Err(OxideError::Extension("Extensions are disabled".into()));
        }
        
        let extension = self.loader.load_from_file(path).await?;
        let id = extension.manifest.id.clone();
        
        self.extensions.write().await.insert(id.clone(), extension);
        
        Ok(id)
    }
    
    /// Install extension from URL
    pub async fn install_from_url(&self, url: &str) -> OxideResult<String> {
        // Download and install
        Err(OxideError::Extension("Not implemented".into()))
    }
    
    /// Enable/disable extension
    pub async fn set_enabled(&self, id: &str, enabled: bool) -> OxideResult<()> {
        let mut extensions = self.extensions.write().await;
        if let Some(ext) = extensions.get_mut(id) {
            ext.enabled = enabled;
            Ok(())
        } else {
            Err(OxideError::Extension("Extension not found".into()))
        }
    }
    
    /// Uninstall extension
    pub async fn uninstall(&self, id: &str) -> OxideResult<()> {
        self.extensions.write().await.remove(id);
        Ok(())
    }
    
    /// Get all extensions
    pub async fn get_all(&self) -> OxideResult<Vec<LoadedExtension>> {
        Ok(self.extensions.read().await.values().cloned().collect())
    }
    
    /// Get extension by ID
    pub async fn get(&self, id: &str) -> OxideResult<Option<LoadedExtension>> {
        Ok(self.extensions.read().await.get(id).cloned())
    }
    
    /// Call extension API
    pub async fn call_api(&self, extension_id: &str, method: &str, args: serde_json::Value) -> OxideResult<serde_json::Value> {
        let extensions = self.extensions.read().await;
        if let Some(ext) = extensions.get(extension_id) {
            self.api.call(ext, method, args).await
        } else {
            Err(OxideError::Extension("Extension not found".into()))
        }
    }
}
//! Extension Permissions Manager

use oxide_core::{OxideError, OxideResult, types::ExtensionPermission};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Permission manager for extensions
pub struct PermissionManager {
    granted: Arc<RwLock<HashMap<String, Vec<ExtensionPermission>>>>, // extension_id -> permissions
    optional: Arc<RwLock<HashMap<String, Vec<ExtensionPermission>>>>, // extension_id -> optional permissions
}

impl PermissionManager {
    pub fn new() -> Self {
        Self {
            granted: Arc::new(RwLock::new(HashMap::new())),
            optional: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    /// Grant permissions to an extension
    pub async fn grant(&self, extension_id: &str, permissions: Vec<ExtensionPermission>) -> OxideResult<()> {
        let mut granted = self.granted.write().await;
        granted.insert(extension_id.to_string(), permissions);
        Ok(())
    }
    
    /// Revoke permissions from an extension
    pub async fn revoke(&self, extension_id: &str, permissions: Vec<ExtensionPermission>) -> OxideResult<()> {
        let mut granted = self.granted.write().await;
        if let Some(perms) = granted.get_mut(extension_id) {
            perms.retain(|p| !permissions.contains(p));
        }
        Ok(())
    }
    
    /// Check if extension has permission
    pub async fn has_permission(&self, extension_id: &str, permission: ExtensionPermission) -> bool {
        let granted = self.granted.read().await;
        granted.get(extension_id)
            .map(|perms| perms.contains(&permission))
            .unwrap_or(false)
    }
    
    /// Get all granted permissions for an extension
    pub async fn get_permissions(&self, extension_id: &str) -> Vec<ExtensionPermission> {
        let granted = self.granted.read().await;
        granted.get(extension_id).cloned().unwrap_or_default()
    }
    
    /// Request optional permission (would show UI prompt)
    pub async fn request_permission(&self, extension_id: &str, permission: ExtensionPermission) -> OxideResult<bool> {
        // In real implementation, would show permission prompt to user
        // For now, auto-grant if it's in optional permissions
        let optional = self.optional.read().await;
        if optional.get(extension_id).map(|p| p.contains(&permission)).unwrap_or(false) {
            drop(optional);
            let mut granted = self.granted.write().await;
            granted.entry(extension_id.to_string()).or_default().push(permission);
            Ok(true)
        } else {
            Ok(false)
        }
    }
    
    /// Set optional permissions for an extension
    pub async fn set_optional_permissions(&self, extension_id: &str, permissions: Vec<ExtensionPermission>) {
        let mut optional = self.optional.write().await;
        optional.insert(extension_id.to_string(), permissions);
    }
}
//! Oxide Privacy — Ad blocker, Vault, and Encrypted Sync

pub mod adblock;
pub mod vault;
pub mod sync;
pub mod panic_lock;

pub use adblock::{AdBlocker, AdBlockStats, RequestRule};
pub use vault::{Vault, VaultEntry, VaultStatus};
pub use sync::{SyncManager, SyncConfig, SyncStatus, SyncKeys};
pub use panic_lock::{PanicLock, PanicLockConfig, PanicLockStatus};

use oxide_core::{OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;

/// Privacy subsystem manager
pub struct PrivacyManager {
    adblocker: Arc<AdBlocker>,
    vault: Arc<Vault>,
    sync: Arc<SyncManager>,
    panic_lock: Arc<PanicLock>,
}

impl PrivacyManager {
    pub async fn new(config: PrivacyConfig) -> OxideResult<Self> {
        let adblocker = Arc::new(AdBlocker::new(config.adblock).await?);
        let vault = Arc::new(Vault::new(config.vault).await?);
        let sync = Arc::new(SyncManager::new(config.sync).await?);
        let panic_lock = Arc::new(PanicLock::new(config.panic_lock).await?);
        
        Ok(Self {
            adblocker,
            vault,
            sync,
            panic_lock,
        })
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PrivacyConfig {
    pub adblock: AdBlockConfig,
    pub vault: VaultConfig,
    pub sync: SyncConfig,
    pub panic_lock: PanicLockConfig,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct AdBlockConfig {
    pub enabled: bool,
    pub lists: Vec<String>,
    pub custom_rules: Vec<RequestRule>,
    pub allowlist: Vec<String>,
    pub block_cookie_banners: bool,
}

impl Default for AdBlockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lists: vec!["easylist".into(), "easyprivacy".into()],
            custom_rules: vec![],
            allowlist: vec![],
            block_cookie_banners: true,
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct VaultConfig {
    pub enabled: bool,
    pub unlock_method: VaultUnlockMethod,
    pub auto_lock_minutes: Option<u32>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(tag = "method")]
pub enum VaultUnlockMethod {
    Password,
    Biometric,
    DeviceCredential,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            unlock_method: VaultUnlockMethod::DeviceCredential,
            auto_lock_minutes: Some(15),
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SyncConfig {
    pub enabled: bool,
    pub server_url: String,
    pub username: String,
    pub encrypt_local: bool,
    pub sync_passwords: bool,
    pub sync_cards: bool,
    pub sync_bookmarks: bool,
    pub sync_history: bool,
    pub sync_tabs: bool,
    pub sync_notes: bool,
    pub sync_settings: bool,
    pub sync_extensions: bool,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server_url: "https://sync.oxide-browser.example".into(),
            username: String::new(),
            encrypt_local: true,
            sync_passwords: true,
            sync_cards: true,
            sync_bookmarks: true,
            sync_history: true,
            sync_tabs: true,
            sync_notes: true,
            sync_settings: false,
            sync_extensions: false,
        }
    }
}
//! Encrypted Sync — End-to-end encrypted synchronization

use oxide_core::{OxideError, OxideResult, types::*};
use sqlx::SqlitePool;
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::{Aead, OsRng, Payload}};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::{SaltString, rand_core::OsRng as ArgonRng}};
use x25519_dalek::{StaticSecret, PublicKey, EphemeralSecret};
use bip39::{Mnemonic, Language};
use zeroize::Zeroize;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use ulid::Ulid;
use base64::{Engine as _, engine::general_purpose};
use reqwest::Client;

/// Sync manager for end-to-end encrypted synchronization
pub struct SyncManager {
    pool: SqlitePool,
    config: Arc<RwLock<SyncConfig>>,
    keys: Arc<RwLock<Option<SyncKeys>>>,
    status: Arc<RwLock<SyncStatus>>,
    http_client: Client,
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

/// Sync encryption keys
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SyncKeys {
    pub identity_keypair: X25519KeyPair,
    pub encryption_key: [u8; 32],
    pub recovery_mnemonic: String,
    pub created_at: DateTime<Utc>,
    pub rotated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct X25519KeyPair {
    pub private: [u8; 32],
    pub public: [u8; 32],
}

/// Sync status
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SyncStatus {
    pub state: SyncState,
    pub last_synced: Option<DateTime<Utc>>,
    pub pending: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    Disconnected,
    Connecting,
    Connected,
    Syncing,
    Error,
    Paused,
}

/// Sync data types
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncType {
    Passwords,
    Cards,
    Bookmarks,
    History,
    Tabs,
    Notes,
    Settings,
    Extensions,
}

impl SyncManager {
    pub async fn new(config: SyncConfig) -> OxideResult<Self> {
        let data_dir = crate::get_data_dir()?;
        let db_path = data_dir.join("sync.db");
        
        let pool = SqlitePool::connect(&format!("sqlite://{}", db_path.display()))
            .await
            .map_err(|e| OxideError::Sync(format!("Failed to open sync database: {}", e)))?;
        
        let http_client = Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| OxideError::Sync(format!("Failed to create HTTP client: {}", e)))?;
        
        let manager = Self {
            pool,
            config: Arc::new(RwLock::new(config)),
            keys: Arc::new(RwLock::new(None)),
            status: Arc::new(RwLock::new(SyncStatus {
                state: SyncState::Disconnected,
                last_synced: None,
                pending: 0,
                error: None,
            })),
            http_client,
        };
        
        // Run migrations
        sqlx::migrate!("./migrations/sync")
            .run(&pool)
            .await
            .map_err(|e| OxideError::Sync(format!("Failed to run sync migrations: {}", e)))?;
        
        // Load keys if exist
        manager.load_keys().await?;
        
        Ok(manager)
    }
    
    /// Start sync for specified types
    pub async fn start_sync(&self, types: Vec<SyncType>) -> OxideResult<()> {
        let mut status = self.status.write().await;
        status.state = SyncState::Connecting;
        status.error = None;
        drop(status);
        
        let config = self.config.read().await;
        if !config.enabled {
            return Err(OxideError::Sync("Sync is disabled".into()));
        }
        
        if config.username.is_empty() {
            return Err(OxideError::Sync("Not signed in".into()));
        }
        
        // Ensure keys exist
        self.ensure_keys().await?;
        
        status.state = SyncState::Syncing;
        
        // Sync each type
        for sync_type in types {
            self.sync_type(sync_type).await?;
        }
        
        status.state = SyncState::Connected;
        status.last_synced = Some(Utc::now());
        status.pending = 0;
        
        Ok(())
    }
    
    /// Get sync status
    pub async fn get_status(&self) -> OxideResult<SyncStatus> {
        Ok(self.status.read().await.clone())
    }
    
    /// Get sync keys (for display/backup)
    pub async fn get_keys(&self) -> OxideResult<SyncKeys> {
        let keys = self.keys.read().await;
        keys.clone().ok_or(OxideError::Sync("Keys not initialized".into()))
    }
    
    /// Rotate encryption keys
    pub async fn rotate_keys(&self) -> OxideResult<()> {
        let mut keys = self.keys.write().await;
        
        // Generate new keys
        let new_keys = Self::generate_keys()?;
        *keys = Some(new_keys);
        
        // Save to database
        self.save_keys(&keys).await?;
        
        // Re-encrypt all local data with new keys
        self.reencrypt_local_data().await?;
        
        // Upload new keys to server
        self.upload_keys().await?;
        
        Ok(())
    }
    
    /// Show recovery key (12-word mnemonic)
    pub async fn show_recovery_key(&self) -> OxideResult<String> {
        let keys = self.keys.read().await;
        keys.as_ref()
            .map(|k| k.recovery_mnemonic.clone())
            .ok_or(OxideError::Sync("Keys not initialized".into()))
    }
    
    /// Sign in to sync
    pub async fn sign_in(&self, username: String, password: String) -> OxideResult<()> {
        // Authenticate with server
        let config = self.config.read().await;
        let url = format!("{}/api/auth/login", config.server_url);
        
        let response = self.http_client
            .post(&url)
            .json(&serde_json::json!({ "username": username, "password": password }))
            .send()
            .await
            .map_err(|e| OxideError::Sync(format!("Auth request failed: {}", e)))?;
        
        if !response.status().is_success() {
            return Err(OxideError::Sync("Authentication failed".into()));
        }
        
        // Generate or load keys
        let keys = self.ensure_keys().await?;
        
        // Save credentials (hashed)
        self.save_credentials(username, password).await?;
        
        // Update config
        let mut config = self.config.write().await;
        config.enabled = true;
        config.username = username;
        
        // Initial sync
        self.start_sync(vec![
            SyncType::Passwords,
            SyncType::Cards,
            SyncType::Bookmarks,
            SyncType::History,
            SyncType::Tabs,
            SyncType::Notes,
        ]).await?;
        
        Ok(())
    }
    
    fn ensure_keys(&self) -> OxideResult<SyncKeys> {
        // This would be async in real implementation
        // For now, return a placeholder
        Err(OxideError::Sync("Keys not loaded".into()))
    }
    
    fn generate_keys() -> OxideResult<SyncKeys> {
        // Generate X25519 keypair
        let private = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&private);
        
        // Generate encryption key
        let mut encryption_key = [0u8; 32];
        OsRng.fill(&mut encryption_key);
        
        // Generate BIP39 mnemonic
        let entropy: [u8; 16] = OsRng.gen();
        let mnemonic = Mnemonic::from_entropy(&entropy, Language::English)
            .map_err(|e| OxideError::Sync(format!("Failed to generate mnemonic: {}", e)))?;
        
        Ok(SyncKeys {
            identity_keypair: X25519KeyPair {
                private: private.to_bytes(),
                public: public.to_bytes(),
            },
            encryption_key,
            recovery_mnemonic: mnemonic.to_string(),
            created_at: Utc::now(),
            rotated_at: None,
        })
    }
    
    async fn load_keys(&self) -> OxideResult<()> {
        // Load keys from database
        Ok(())
    }
    
    async fn save_keys(&self, keys: &SyncKeys) -> OxideResult<()> {
        // Save keys to database
        Ok(())
    }
    
    async fn save_credentials(&self, username: String, password: String) -> OxideResult<()> {
        // Save hashed credentials
        Ok(())
    }
    
    async fn sync_type(&self, sync_type: SyncType) -> OxideResult<()> {
        // Sync specific data type
        Ok(())
    }
    
    async fn upload_keys(&self) -> OxideResult<()> {
        // Upload public key to server
        Ok(())
    }
    
    async fn reencrypt_local_data(&self) -> OxideResult<()> {
        // Re-encrypt all local data with new keys
        Ok(())
    }
}
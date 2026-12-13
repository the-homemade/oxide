//! Vault — Encrypted password and payment manager

use oxide_core::{OxideError, OxideResult, types::*};
use sqlx::{SqlitePool, Row};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::{Aead, OsRng, Payload}};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::{SaltString, rand_core::OsRng as ArgonRng}};
use x25519_dalek::{StaticSecret, PublicKey};
use zeroize::Zeroize;
use keyring::Entry;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use ulid::Ulid;
use base64::{Engine as _, engine::general_purpose};

/// Vault manager for passwords, cards, passkeys, and secure notes
pub struct Vault {
    pool: SqlitePool,
    master_key: Arc<RwLock<Option<[u8; 32]>>>,
    config: VaultConfig,
    unlocked: Arc<RwLock<bool>>,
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

impl Vault {
    pub async fn new(config: VaultConfig) -> OxideResult<Self> {
        // Create database
        let data_dir = crate::get_data_dir()?;
        let db_path = data_dir.join("vault.db");
        
        let pool = SqlitePool::connect(&format!("sqlite://{}", db_path.display()))
            .await
            .map_err(|e| OxideError::Vault(format!("Failed to open vault database: {}", e)))?;
        
        // Run migrations
        sqlx::migrate!("./migrations/vault")
            .run(&pool)
            .await
            .map_err(|e| OxideError::Vault(format!("Failed to run vault migrations: {}", e)))?;
        
        let vault = Self {
            pool,
            master_key: Arc::new(RwLock::new(None)),
            config,
            unlocked: Arc::new(RwLock::new(false)),
        };
        
        Ok(vault)
    }
    
    /// Unlock the vault with a password
    pub async fn unlock_password(&self, password: &str) -> OxideResult<()> {
        // Get stored hash
        let hash = self.get_password_hash().await?;
        
        // Verify password
        let argon2 = Argon2::default();
        argon2.verify_password(password.as_bytes(), &hash)
            .map_err(|_| OxideError::Vault("Invalid password".into()))?;
        
        // Derive master key
        let master_key = self.derive_master_key(password)?;
        *self.master_key.write().await = Some(master_key);
        *self.unlocked.write().await = true;
        
        Ok(())
    }
    
    /// Unlock with biometric (Windows Hello, Touch ID, etc.)
    pub async fn unlock_biometric(&self) -> OxideResult<()> {
        // Use keyring to get stored master key encrypted with biometric
        let entry = Entry::new("Oxide", "vault.master_key")
            .map_err(|e| OxideError::Vault(format!("Keyring error: {}", e)))?;
        
        let encrypted_key = entry.get_password()
            .map_err(|_| OxideError::Vault("No biometric key found".into()))?;
        
        // Decrypt using platform biometric
        // This is platform-specific - would use Windows Hello, Touch ID, etc.
        let master_key = self.decrypt_with_biometric(&encrypted_key)?;
        
        *self.master_key.write().await = Some(master_key);
        *self.unlocked.write().await = true;
        
        Ok(())
    }
    
    /// Unlock with device credential (Windows Hello PIN, etc.)
    pub async fn unlock_device_credential(&self) -> OxideResult<()> {
        // Similar to biometric but uses device credential
        self.unlock_biometric().await
    }
    
    /// Lock the vault
    pub async fn lock(&self) -> OxideResult<()> {
        // Zero out master key
        if let Some(mut key) = self.master_key.write().await.take() {
            key.zeroize();
        }
        *self.unlocked.write().await = false;
        Ok(())
    }
    
    /// Check if vault is unlocked
    pub async fn is_unlocked(&self) -> bool {
        *self.unlocked.read().await
    }
    
    /// Get vault status
    pub async fn get_status(&self) -> OxideResult<VaultStatus> {
        Ok(VaultStatus {
            locked: !self.is_unlocked().await,
            unlock_method: None, // Would track last unlock method
        })
    }
    
    /// Create a new vault entry
    pub async fn create_entry(&self, entry: VaultEntry) -> OxideResult<VaultEntry> {
        self.ensure_unlocked()?;
        let key = self.master_key.read().await.ok_or(OxideError::Vault("Vault locked".into()))?;
        
        let encrypted = self.encrypt_entry(&entry, key)?;
        
        sqlx::query(
            "INSERT INTO vault_entries (id, type, encrypted_data, created_at, updated_at) VALUES (?, ?, ?, ?, ?)"
        )
        .bind(entry.id.to_string())
        .bind(entry.type_name())
        .bind(&encrypted)
        .bind(entry.created_at())
        .bind(entry.updated_at())
        .execute(&self.pool)
        .await
        .map_err(|e| OxideError::Vault(format!("Failed to create entry: {}", e)))?;
        
        Ok(entry)
    }
    
    /// Get all entries of a type
    pub async fn get_entries(&self, entry_type: Option<&str>) -> OxideResult<Vec<VaultEntry>> {
        self.ensure_unlocked()?;
        let key = self.master_key.read().await.ok_or(OxideError::Vault("Vault locked".into()))?;
        
        let query = if let Some(t) = entry_type {
            sqlx::query("SELECT encrypted_data FROM vault_entries WHERE type = ?")
                .bind(t)
        } else {
            sqlx::query("SELECT encrypted_data FROM vault_entries")
        };
        
        let rows = query.fetch_all(&self.pool).await
            .map_err(|e| OxideError::Vault(format!("Failed to fetch entries: {}", e)))?;
        
        let mut entries = Vec::new();
        for row in rows {
            let encrypted: Vec<u8> = row.get("encrypted_data");
            let entry = self.decrypt_entry(&encrypted, key)?;
            entries.push(entry);
        }
        
        Ok(entries)
    }
    
    /// Update an entry
    pub async fn update_entry(&self, id: Ulid, changes: VaultEntryChanges) -> OxideResult<()> {
        self.ensure_unlocked()?;
        let key = self.master_key.read().await.ok_or(OxideError::Vault("Vault locked".into()))?;
        
        // Get existing entry
        let row = sqlx::query("SELECT encrypted_data FROM vault_entries WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| OxideError::Vault(format!("Failed to fetch entry: {}", e)))?;
        
        let Some(row) = row else {
            return Err(OxideError::Vault("Entry not found".into()));
        };
        
        let encrypted: Vec<u8> = row.get("encrypted_data");
        let mut entry = self.decrypt_entry(&encrypted, key)?;
        
        // Apply changes
        entry.apply_changes(changes);
        entry.set_updated_at(chrono::Utc::now());
        
        // Re-encrypt and save
        let new_encrypted = self.encrypt_entry(&entry, key)?;
        
        sqlx::query("UPDATE vault_entries SET encrypted_data = ?, updated_at = ? WHERE id = ?")
            .bind(&new_encrypted)
            .bind(entry.updated_at())
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| OxideError::Vault(format!("Failed to update entry: {}", e)))?;
        
        Ok(())
    }
    
    /// Delete an entry
    pub async fn delete_entry(&self, id: Ulid) -> OxideResult<()> {
        self.ensure_unlocked()?;
        
        sqlx::query("DELETE FROM vault_entries WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(|e| OxideError::Vault(format!("Failed to delete entry: {}", e)))?;
        
        Ok(())
    }
    
    /// Generate a secure password
    pub async fn generate_password(&self, options: PasswordGeneratorOptions) -> OxideResult<String> {
        use rand::Rng;
        let mut rng = rand::thread_rng();
        
        let mut charset = String::new();
        if options.uppercase { charset.push_str("ABCDEFGHIJKLMNOPQRSTUVWXYZ"); }
        if options.lowercase { charset.push_str("abcdefghijklmnopqrstuvwxyz"); }
        if options.numbers { charset.push_str("0123456789"); }
        if options.symbols { charset.push_str("!@#$%^&*()_+-=[]{}|;:,.<>?"); }
        
        if options.exclude_similar {
            charset = charset.chars().filter(|c| !"il1Lo0O".contains(*c)).collect();
        }
        if options.exclude_ambiguous {
            charset = charset.chars().filter(|c| !"{}[]()/\'\"`~,;:.<>".contains(*c)).collect();
        }
        
        if charset.is_empty() {
            return Err(OxideError::Vault("No valid characters for password generation".into()));
        }
        
        let password: String = (0..options.length)
            .map(|_| charset.chars().nth(rng.gen_range(0..charset.len())).unwrap())
            .collect();
        
        Ok(password)
    }
    
    /// Autofill credentials for a site
    pub async fn autofill(&self, tab_id: TabId, origin: String) -> OxideResult<Option<VaultEntry>> {
        self.ensure_unlocked()?;
        
        // Find matching credentials
        let entries = self.get_entries(Some("password")).await?;
        
        for entry in entries {
            if let VaultEntry::Password { origin: entry_origin, .. } = &entry {
                if self.origin_matches(origin, entry_origin) {
                    return Ok(Some(entry));
                }
            }
        }
        
        Ok(None)
    }
    
    fn ensure_unlocked(&self) -> OxideResult<()> {
        if !self.is_unlocked() {
            return Err(OxideError::Vault("Vault is locked".into()));
        }
        Ok(())
    }
    
    fn derive_master_key(&self, password: &str) -> OxideResult<[u8; 32]> {
        let salt = SaltString::generate(&mut ArgonRng);
        let argon2 = Argon2::default();
        let hash = argon2.hash_password(password.as_bytes(), &salt)
            .map_err(|e| OxideError::Vault(format!("Key derivation failed: {}", e)))?;
        
        // Extract key from hash (simplified - in reality use proper KDF)
        let mut key = [0u8; 32];
        let hash_bytes = hash.hash.unwrap().as_bytes();
        key.copy_from_slice(&hash_bytes[..32.min(hash_bytes.len())]);
        Ok(key)
    }
    
    fn encrypt_entry(&self, entry: &VaultEntry, key: &[u8; 32]) -> OxideResult<Vec<u8>> {
        let cipher = ChaCha20Poly1305::new(key.into());
        let nonce = chacha20poly1305::aead::generic_array::GenericArray::from_slice(&OsRng.gen::<[u8; 12]>());
        
        let data = serde_json::to_vec(entry)
            .map_err(|e| OxideError::Vault(format!("Serialization failed: {}", e)))?;
        
        let ciphertext = cipher.encrypt(nonce, Payload { msg: &data, aad: b"" })
            .map_err(|e| OxideError::Vault(format!("Encryption failed: {}", e)))?;
        
        // Prepend nonce to ciphertext
        let mut result = nonce.to_vec();
        result.extend(ciphertext);
        Ok(result)
    }
    
    fn decrypt_entry(&self, encrypted: &[u8], key: &[u8; 32]) -> OxideResult<VaultEntry> {
        if encrypted.len() < 12 {
            return Err(OxideError::Vault("Invalid encrypted data".into()));
        }
        
        let cipher = ChaCha20Poly1305::new(key.into());
        let nonce = chacha20poly1305::aead::generic_array::GenericArray::from_slice(&encrypted[..12]);
        let ciphertext = &encrypted[12..];
        
        let plaintext = cipher.decrypt(nonce, Payload { msg: ciphertext, aad: b"" })
            .map_err(|e| OxideError::Vault(format!("Decryption failed: {}", e)))?;
        
        let entry: VaultEntry = serde_json::from_slice(&plaintext)
            .map_err(|e| OxideError::Vault(format!("Deserialization failed: {}", e)))?;
        
        Ok(entry)
    }
    
    fn decrypt_with_biometric(&self, encrypted_key: &str) -> OxideResult<[u8; 32]> {
        // Platform-specific biometric decryption
        // Would use Windows Hello, Touch ID, etc.
        Err(OxideError::Vault("Biometric decryption not implemented".into()))
    }
    
    fn origin_matches(&self, origin: String, pattern: &str) -> bool {
        // Simplified origin matching
        origin.contains(pattern)
    }
    
    async fn get_password_hash(&self) -> OxideResult<argon2::password_hash::PasswordHashString> {
        // Get stored hash from keyring or database
        let entry = Entry::new("Oxide", "vault.password_hash")
            .map_err(|e| OxideError::Vault(format!("Keyring error: {}", e)))?;
        
        let hash_str = entry.get_password()
            .map_err(|_| OxideError::Vault("Vault not initialized".into()))?;
        
        argon2::password_hash::PasswordHashString::new(&hash_str)
            .map_err(|e| OxideError::Vault(format!("Invalid hash: {}", e)))
    }
}
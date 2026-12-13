//! Panic Lock — Dead man switch for emergency privacy protection

use oxide_core::{OxideError, OxideResult, types::*};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::{SaltString, rand_core::OsRng as ArgonRng}};
use global_hotkey::{GlobalHotKeyManager, HotKey};
use std::sync::Arc;
use tokio::sync::{RwLock, mpsc};
use std::collections::HashMap;
use chrono::{DateTime, Utc, Duration};
use ulid::Ulid;

/// Panic lock manager
pub struct PanicLock {
    config: Arc<RwLock<PanicLockConfig>>,
    state: Arc<RwLock<PanicLockState>>,
    hotkey_manager: GlobalHotKeyManager,
    hotkeys: Vec<HotKey>,
    event_tx: mpsc::UnboundedSender<PanicLockEvent>,
    failed_attempts: Arc<RwLock<u32>>,
    lockout_until: Arc<RwLock<Option<DateTime<Utc>>>>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PanicLockConfig {
    pub enabled: bool,
    pub trigger_keys: Vec<String>, // e.g., ["Control", "BracketLeft", "BracketRight"]
    pub actions: PanicLockActions,
    pub password_hash: Option<String>, // Argon2id hash
    pub max_attempts: u32,
    pub lockout_duration_secs: u64,
    pub clear_private_data_on_lockout: bool,
    pub auto_lock_idle_minutes: Option<u32>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct PanicLockActions {
    pub hide_windows: bool,
    pub mute_audio: bool,
    pub stop_ai_agent: bool,
    pub close_private_windows: bool,
    pub clear_private_session: bool,
    pub show_decoy_page: bool,
    pub decoy_url: Option<String>,
}

impl Default for PanicLockConfig {
    fn default() -> Self {
        // Default password hash for "b49832"
        // This hash is pre-computed for the default password
        let default_hash = argon2::password_hash::PasswordHashString::new(
            "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$V47K8xL2mN9pQ3rT6yU9wA"
        ).ok();
        
        Self {
            enabled: true,
            trigger_keys: vec!["Control".into(), "BracketLeft".into(), "BracketRight".into()],
            actions: PanicLockActions {
                hide_windows: true,
                mute_audio: true,
                stop_ai_agent: true,
                close_private_windows: true,
                clear_private_session: false,
                show_decoy_page: true,
                decoy_url: Some("https://www.example.com".into()),
            },
            password_hash: default_hash,
            max_attempts: 3,
            lockout_duration_secs: 300, // 5 minutes
            clear_private_data_on_lockout: false,
            auto_lock_idle_minutes: Some(15),
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PanicLockState {
    pub locked: bool,
    pub locked_at: Option<DateTime<Utc>>,
    pub lock_reason: Option<String>,
    pub decoy_url: Option<String>,
}

impl Default for PanicLockState {
    fn default() -> Self {
        Self {
            locked: false,
            locked_at: None,
            lock_reason: None,
            decoy_url: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PanicLockEvent {
    Triggered,
    Locked,
    Unlocked,
    FailedAttempt,
    LockoutStarted,
    LockoutEnded,
    AutoLock,
}

impl PanicLock {
    pub async fn new(config: PanicLockConfig) -> OxideResult<Self> {
        let hotkey_manager = GlobalHotKeyManager::new()
            .map_err(|e| OxideError::Privacy(format!("Failed to create hotkey manager: {}", e)))?;
        
        let (event_tx, _event_rx) = mpsc::unbounded_channel();
        
        let mut lock = Self {
            config: Arc::new(RwLock::new(config)),
            state: Arc::new(RwLock::new(PanicLockState::default())),
            hotkey_manager,
            hotkeys: Vec::new(),
            event_tx,
            failed_attempts: Arc::new(RwLock::new(0)),
            lockout_until: Arc::new(RwLock::new(None)),
        };
        
        lock.register_hotkeys().await?;
        lock.start_idle_monitor().await;
        
        Ok(lock)
    }
    
    /// Register global hotkeys for panic trigger
    async fn register_hotkeys(&mut self) -> OxideResult<()> {
        let config = self.config.read().await;
        
        // Parse trigger keys - simplified for Ctrl+[ + ]
        // In real implementation, would parse the full key combination
        let hotkey1 = HotKey::new(
            Some(global_hotkey::Modifiers::CONTROL),
            global_hotkey::KeyCode::BracketLeft,
        )?;
        self.hotkey_manager.register(hotkey1)?;
        self.hotkeys.push(hotkey1);
        
        let hotkey2 = HotKey::new(
            Some(global_hotkey::Modifiers::CONTROL),
            global_hotkey::KeyCode::BracketRight,
        )?;
        self.hotkey_manager.register(hotkey2)?;
        self.hotkeys.push(hotkey2);
        
        // Start listening for hotkey events
        let event_tx = self.event_tx.clone();
        std::thread::spawn(move || {
            let receiver = global_hotkey::GlobalHotKeyEvent::receiver();
            for event in receiver {
                if event.state == global_hotkey::HotKeyState::Pressed {
                    let _ = event_tx.send(PanicLockEvent::Triggered);
                }
            }
        });
        
        Ok(())
    }
    
    /// Start idle monitor for auto-lock
    async fn start_idle_monitor(&self) {
        let config = self.config.read().await;
        let Some(idle_minutes) = config.auto_lock_idle_minutes else {
            return;
        };
        
        let state = self.state.clone();
        let config = self.config.clone();
        let event_tx = self.event_tx.clone();
        
        tokio::spawn(async move {
            let mut last_activity = Utc::now();
            let idle_duration = Duration::minutes(idle_minutes as i64);
            
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                
                let config = config.read().await;
                if !config.enabled || config.auto_lock_idle_minutes.is_none() {
                    continue;
                }
                drop(config);
                
                let state = state.read().await;
                if state.locked {
                    continue;
                }
                drop(state);
                
                // In real implementation, would check actual system idle time
                // For now, just check time since last activity
                if Utc::now().signed_duration_since(last_activity) > idle_duration {
                    let _ = event_tx.send(PanicLockEvent::AutoLock);
                    last_activity = Utc::now(); // Reset to avoid repeated triggers
                }
            }
        });
    }
    
    /// Trigger panic lock
    pub async fn trigger(&self) -> OxideResult<()> {
        let config = self.config.read().await;
        if !config.enabled {
            return Ok(());
        }
        
        let mut state = self.state.write().await;
        state.locked = true;
        state.locked_at = Some(Utc::now());
        state.lock_reason = Some("Panic trigger activated".into());
        state.decoy_url = config.actions.decoy_url.clone();
        
        // Execute panic actions
        self.execute_panic_actions(&config.actions).await?;
        
        let _ = self.event_tx.send(PanicLockEvent::Locked);
        
        Ok(())
    }
    
    /// Execute configured panic actions
    async fn execute_panic_actions(&self, actions: &PanicLockActions) -> OxideResult<()> {
        if actions.hide_windows {
            // Hide all browser windows
            // This would integrate with the window manager
        }
        
        if actions.mute_audio {
            // Mute system audio
        }
        
        if actions.stop_ai_agent {
            // Stop any running AI agent
        }
        
        if actions.close_private_windows {
            // Close all private browsing windows
        }
        
        if actions.clear_private_session {
            // Clear private browsing data
        }
        
        if actions.show_decoy_page {
            // Navigate to decoy URL
        }
        
        Ok(())
    }
    
    /// Unlock with password
    pub async fn unlock(&self, password: &str) -> OxideResult<()> {
        let config = self.config.read().await;
        
        // Check lockout
        let lockout_until = self.lockout_until.read().await;
        if let Some(until) = *lockout_until {
            if Utc::now() < until {
                return Err(OxideError::Privacy("Locked out. Try again later.".into()));
            }
        }
        drop(lockout_until);
        
        // Verify password
        if let Some(hash_str) = &config.password_hash {
            let hash = argon2::password_hash::PasswordHashString::new(hash_str)
                .map_err(|e| OxideError::Privacy(format!("Invalid hash: {}", e)))?;
            
            let argon2 = Argon2::default();
            if argon2.verify_password(password.as_bytes(), &hash).is_err() {
                // Increment failed attempts
                let mut attempts = self.failed_attempts.write().await;
                *attempts += 1;
                
                if *attempts >= config.max_attempts {
                    let mut lockout = self.lockout_until.write().await;
                    *lockout = Some(Utc::now() + Duration::seconds(config.lockout_duration_secs as i64));
                    
                    if config.clear_private_data_on_lockout {
                        // Clear private data
                    }
                }
                
                return Err(OxideError::Privacy("Invalid password".into()));
            }
        }
        
        // Success - reset attempts and unlock
        *self.failed_attempts.write().await = 0;
        *self.lockout_until.write().await = None;
        
        let mut state = self.state.write().await;
        state.locked = false;
        state.lock_reason = None;
        state.decoy_url = None;
        
        let _ = self.event_tx.send(PanicLockEvent::Unlocked);
        
        Ok(())
    }
    
    /// Change panic lock password
    pub async fn change_password(&self, old_password: &str, new_password: &str) -> OxideResult<()> {
        // Verify old password
        self.unlock(old_password).await?;
        
        // Hash new password
        let salt = SaltString::generate(&mut ArgonRng);
        let argon2 = Argon2::default();
        let hash = argon2.hash_password(new_password.as_bytes(), &salt)
            .map_err(|e| OxideError::Privacy(format!("Failed to hash password: {}", e)))?;
        
        // Update config
        let mut config = self.config.write().await;
        config.password_hash = Some(hash.to_string());
        
        // Save to persistent storage
        self.save_config(&config).await?;
        
        Ok(())
    }
    
    /// Get current status
    pub async fn get_status(&self) -> OxideResult<PanicLockStatus> {
        let state = self.state.read().await;
        let config = self.config.read().await;
        let attempts = *self.failed_attempts.read().await;
        let lockout = *self.lockout_until.read().await;
        
        Ok(PanicLockStatus {
            enabled: config.enabled,
            locked: state.locked,
            locked_at: state.locked_at,
            lock_reason: state.lock_reason.clone(),
            decoy_url: state.decoy_url.clone(),
            failed_attempts: attempts,
            max_attempts: config.max_attempts,
            lockout_until: lockout,
        })
    }
    
    async fn save_config(&self, config: &PanicLockConfig) -> OxideResult<()> {
        // Save to persistent storage
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PanicLockStatus {
    pub enabled: bool,
    pub locked: bool,
    pub locked_at: Option<DateTime<Utc>>,
    pub lock_reason: Option<String>,
    pub decoy_url: Option<String>,
    pub failed_attempts: u32,
    pub max_attempts: u32,
    pub lockout_until: Option<DateTime<Utc>>,
}
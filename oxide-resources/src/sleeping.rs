//! Tab Sleeping - Discard inactive tabs to save memory

use oxide_core::{OxideError, OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use chrono::{DateTime, Utc, Duration};
use ulid::Ulid;

/// Tab sleeper for discarding inactive tabs
pub struct TabSleeper {
    config: SleepConfig,
    sleeping_tabs: Arc<RwLock<HashMap<TabId, SleepingTab>>>,
    tab_last_active: Arc<RwLock<HashMap<TabId, DateTime<Utc>>>>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SleepConfig {
    pub enabled: bool,
    pub threshold_minutes: u32,
    pub memory_threshold_mb: u64,
    pub aggressive_mode: bool,
}

impl Default for SleepConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_minutes: 30,
            memory_threshold_mb: 512,
            aggressive_mode: false,
        }
    }
}

#[derive(Debug, Clone)]
struct SleepingTab {
    tab_id: TabId,
    url: String,
    title: String,
    favicon: Option<String>,
    slept_at: DateTime<Utc>,
    memory_before_sleep: u64,
    scroll_position: (f64, f64),
    form_data: serde_json::Value,
}

impl TabSleeper {
    pub fn new(config: SleepConfig) -> Self {
        Self {
            config,
            sleeping_tabs: Arc::new(RwLock::new(HashMap::new())),
            tab_last_active: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    /// Mark tab as active (reset sleep timer)
    pub async fn mark_active(&self, tab_id: TabId) -> OxideResult<()> {
        self.tab_last_active.write().await.insert(tab_id, Utc::now());
        Ok(())
    }
    
    /// Put a tab to sleep
    pub async fn sleep_tab(&self, tab_id: TabId) -> OxideResult<()> {
        // In real implementation, would:
        // 1. Get tab state from engine (url, title, scroll, form data)
        // 2. Tell engine to discard tab process
        // 3. Store state for restoration
        
        let mut sleeping = self.sleeping_tabs.write().await;
        sleeping.insert(tab_id, SleepingTab {
            tab_id,
            url: String::new(),      // Would get from engine
            title: String::new(),
            favicon: None,
            slept_at: Utc::now(),
            memory_before_sleep: 0,
            scroll_position: (0.0, 0.0),
            form_data: serde_json::Value::Null,
        });
        
        // Tell engine to discard
        // engine.set_tab_discarded(tab_id, true).await?;
        
        Ok(())
    }
    
    /// Wake a sleeping tab
    pub async fn wake_tab(&self, tab_id: TabId) -> OxideResult<()> {
        let mut sleeping = self.sleeping_tabs.write().await;
        if let Some(sleeping_tab) = sleeping.remove(&tab_id) {
            // Restore tab state
            // engine.set_tab_discarded(tab_id, false).await?;
            // engine.restore_tab_state(tab_id, sleeping_tab).await?;
        }
        Ok(())
    }
    
    /// Sleep inactive tabs based on criteria
    pub async fn sleep_inactive_tabs(&self, threshold_minutes: u32, memory_threshold_mb: u64) -> OxideResult<usize> {
        if !self.config.enabled {
            return Ok(0);
        }
        
        let now = Utc::now();
        let threshold = Duration::minutes(threshold_minutes as i64);
        let mut count = 0;
        
        let last_active = self.tab_last_active.read().await;
        let mut to_sleep = Vec::new();
        
        for (tab_id, last_active) in last_active.iter() {
            let inactive_duration = now.signed_duration_since(*last_active);
            if inactive_duration > threshold {
                to_sleep.push(*tab_id);
            }
        }
        
        drop(last_active);
        
        for tab_id in to_sleep {
            if let Err(e) = self.sleep_tab(tab_id).await {
                tracing::warn!("Failed to sleep tab {}: {}", tab_id, e);
            } else {
                count += 1;
            }
        }
        
        Ok(count)
    }
    
    /// Check if tab is sleeping
    pub async fn is_sleeping(&self, tab_id: TabId) -> bool {
        self.sleeping_tabs.read().await.contains_key(&tab_id)
    }
    
    /// Get list of sleeping tabs
    pub async fn get_sleeping_tabs(&self) -> Vec<SleepingTab> {
        self.sleeping_tabs.read().await.values().cloned().collect()
    }
    
    /// Restore all sleeping tabs (e.g., on startup)
    pub async fn restore_all(&self) -> OxideResult<()> {
        let sleeping = self.sleeping_tabs.read().await;
        for tab in sleeping.values() {
            self.wake_tab(tab.tab_id).await?;
        }
        Ok(())
    }
}
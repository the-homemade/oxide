//! Oxide Resources — System and per-tab resource monitoring

pub mod monitor;
pub mod tab_monitor;
pub mod process;
pub mod sleeping;

pub use monitor::{ResourceMonitor, ResourceUsage, SystemResources};
pub use tab_monitor::TabResourceMonitor;
pub use process::ProcessMonitor;
pub use sleeping::{TabSleeper, SleepConfig};

use oxide_core::{OxideError, OxideResult, types::*};
use sysinfo::{System, SystemExt, ProcessExt, PidExt, CpuExt, DiskExt, NetworkExt};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use chrono::{DateTime, Utc};
use ulid::Ulid;

/// Resource monitor for system and per-tab resources
pub struct ResourceMonitor {
    system: Arc<RwLock<System>>,
    tab_monitor: Arc<TabResourceMonitor>,
    process_monitor: Arc<ProcessMonitor>,
    sleeper: Arc<TabSleeper>,
    config: ResourceConfig,
    last_update: Arc<RwLock<Instant>>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ResourceConfig {
    pub enabled: bool,
    pub update_interval_ms: u64,
    pub memory_warning_mb: u64,
    pub cpu_warning_percent: f32,
    pub auto_sleep_enabled: bool,
    pub sleep_threshold_minutes: u32,
    pub sleep_memory_threshold_mb: u64,
}

impl Default for ResourceConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            update_interval_ms: 5000,
            memory_warning_mb: 1024, // 1 GB
            cpu_warning_percent: 80.0,
            auto_sleep_enabled: true,
            sleep_threshold_minutes: 30,
            sleep_memory_threshold_mb: 512,
        }
    }
}

impl ResourceMonitor {
    pub async fn new(config: ResourceConfig) -> OxideResult<Self> {
        let mut system = System::new_all();
        system.refresh_all();
        
        let tab_monitor = Arc::new(TabResourceMonitor::new());
        let process_monitor = Arc::new(ProcessMonitor::new());
        let sleeper = Arc::new(TabSleeper::new(SleepConfig::default()));
        
        let monitor = Self {
            system: Arc::new(RwLock::new(system)),
            tab_monitor,
            process_monitor,
            sleeper,
            config,
            last_update: Arc::new(RwLock::new(Instant::now())),
        };
        
        // Start monitoring loop
        monitor.start_monitoring().await;
        
        Ok(monitor)
    }
    
    /// Get system-wide resources
    pub async fn get_system_resources(&self) -> OxideResult<SystemResources> {
        let mut system = self.system.write().await;
        system.refresh_all();
        
        let total_memory = system.total_memory();
        let used_memory = system.used_memory();
        let total_swap = system.total_swap();
        let used_swap = system.used_swap();
        
        let cpus = system.cpus();
        let cpu_count = cpus.len();
        let avg_cpu = cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpu_count.max(1) as f32;
        
        let networks = system.networks();
        let (net_rx, net_tx) = networks.iter()
            .map(|(_, data)| (data.received(), data.transmitted()))
            .fold((0u64, 0u64), |(rx, tx), (r, t)| (rx + r, tx + t));
        
        Ok(SystemResources {
            total_memory,
            used_memory,
            available_memory: total_memory - used_memory,
            total_swap,
            used_swap,
            cpu_count,
            avg_cpu_percent: avg_cpu,
            network_rx_bytes: net_rx,
            network_tx_bytes: net_tx,
            timestamp: Utc::now(),
        })
    }
    
    /// Get per-tab resource usage
    pub async fn get_tab_resources(&self) -> OxideResult<HashMap<TabId, ResourceUsage>> {
        self.tab_monitor.get_all().await
    }
    
    /// Get resources for specific tab
    pub async fn get_tab_resource(&self, tab_id: TabId) -> OxideResult<Option<ResourceUsage>> {
        self.tab_monitor.get(tab_id).await
    }
    
    /// Sleep a tab (discard process, keep state)
    pub async fn sleep_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.sleeper.sleep_tab(tab_id).await
    }
    
    /// Wake a sleeping tab
    pub async fn wake_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.sleeper.wake_tab(tab_id).await
    }
    
    /// Kill a tab process
    pub async fn kill_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.process_monitor.kill_tab(tab_id).await
    }
    
    /// Check for memory pressure and sleep tabs if needed
    pub async fn check_memory_pressure(&self) -> OxideResult<()> {
        if !self.config.auto_sleep_enabled {
            return Ok(());
        }
        
        let system = self.get_system_resources().await?;
        let available_mb = system.available_memory / 1024 / 1024;
        
        if available_mb < self.config.memory_warning_mb as u64 {
            // Memory pressure - sleep inactive tabs
            self.sleeper.sleep_inactive_tabs(
                self.config.sleep_threshold_minutes,
                self.config.sleep_memory_threshold_mb,
            ).await?;
        }
        
        Ok(())
    }
    
    /// Start monitoring loop
    async fn start_monitoring(&self) {
        let monitor = self.clone_for_monitoring();
        
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(monitor.config.update_interval_ms));
            
            loop {
                interval.tick().await;
                
                if !monitor.config.enabled {
                    continue;
                }
                
                // Update system resources
                if let Err(e) = monitor.update_resources().await {
                    tracing::warn!("Resource update failed: {}", e);
                }
                
                // Check memory pressure
                if let Err(e) = monitor.check_memory_pressure().await {
                    tracing::warn!("Memory pressure check failed: {}", e);
                }
            }
        });
    }
    
    fn clone_for_monitoring(&self) -> Self {
        // In real implementation, would use Arc<Self>
        // Simplified for this example
        Self {
            system: self.system.clone(),
            tab_monitor: self.tab_monitor.clone(),
            process_monitor: self.process_monitor.clone(),
            sleeper: self.sleeper.clone(),
            config: self.config.clone(),
            last_update: self.last_update.clone(),
        }
    }
    
    async fn update_resources(&self) -> OxideResult<()> {
        // Update tab resources from process monitor
        let process_resources = self.process_monitor.get_all().await?;
        self.tab_monitor.update_from_processes(process_resources).await?;
        
        *self.last_update.write().await = Instant::now();
        Ok(())
    }
}

/// System-wide resources
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SystemResources {
    pub total_memory: u64,
    pub used_memory: u64,
    pub available_memory: u64,
    pub total_swap: u64,
    pub used_swap: u64,
    pub cpu_count: usize,
    pub avg_cpu_percent: f32,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
    pub timestamp: DateTime<Utc>,
}
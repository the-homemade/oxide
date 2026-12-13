//! Resource Monitor - System monitoring

use oxide_core::{OxideError, OxideResult, types::*};
use sysinfo::{System, SystemExt, ProcessExt, PidExt, CpuExt, DiskExt, NetworkExt};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use chrono::{DateTime, Utc};
use ulid::Ulid;

/// System resource monitor
pub struct SystemMonitor {
    system: Arc<RwLock<System>>,
    update_interval: Duration,
}

impl SystemMonitor {
    pub fn new(update_interval: Duration) -> Self {
        let mut system = System::new_all();
        system.refresh_all();
        
        Self {
            system: Arc::new(RwLock::new(system)),
            update_interval,
        }
    }
    
    pub async fn refresh(&self) -> OxideResult<()> {
        let mut system = self.system.write().await;
        system.refresh_all();
        Ok(())
    }
    
    pub async fn get_memory_info(&self) -> OxideResult<(u64, u64)> {
        let system = self.system.read().await;
        Ok((system.total_memory(), system.used_memory()))
    }
    
    pub async fn get_cpu_info(&self) -> OxideResult<(usize, f32)> {
        let system = self.system.read().await;
        let cpus = system.cpus();
        let cpu_count = cpus.len();
        let avg_cpu = if cpu_count > 0 {
            cpus.iter().map(|c| c.cpu_usage()).sum::<f32>() / cpu_count as f32
        } else {
            0.0
        };
        Ok((cpu_count, avg_cpu))
    }
    
    pub async fn get_network_info(&self) -> OxideResult<(u64, u64)> {
        let system = self.system.read().await;
        let networks = system.networks();
        let (rx, tx) = networks.iter()
            .map(|(_, data)| (data.received(), data.transmitted()))
            .fold((0u64, 0u64), |(rx, tx), (r, t)| (rx + r, tx + t));
        Ok((rx, tx))
    }
    
    pub async fn get_disk_info(&self) -> OxideResult<Vec<DiskInfo>> {
        let system = self.system.read().await;
        let disks = system.disks();
        Ok(disks.iter().map(|d| DiskInfo {
            name: d.name().to_string_lossy().to_string(),
            mount_point: d.mount_point().to_string_lossy().to_string(),
            total_space: d.total_space(),
            available_space: d.available_space(),
            file_system: d.file_system().to_string_lossy().to_string(),
        }).collect())
    }
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub total_space: u64,
    pub available_space: u64,
    pub file_system: String,
}
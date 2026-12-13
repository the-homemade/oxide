//! Tab Resource Monitor - Per-tab resource tracking

use oxide_core::{OxideError, OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use ulid::Ulid;

/// Tab resource monitor
pub struct TabResourceMonitor {
    resources: Arc<RwLock<HashMap<TabId, ResourceUsage>>>,
    tab_process_map: Arc<RwLock<HashMap<TabId, u32>>>, // TabId -> PID
}

impl TabResourceMonitor {
    pub fn new() -> Self {
        Self {
            resources: Arc::new(RwLock::new(HashMap::new())),
            tab_process_map: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    /// Register a tab with its process ID
    pub async fn register_tab(&self, tab_id: TabId, pid: u32) -> OxideResult<()> {
        self.tab_process_map.write().await.insert(tab_id, pid);
        Ok(())
    }
    
    /// Unregister a tab
    pub async fn unregister_tab(&self, tab_id: TabId) -> OxideResult<()> {
        self.tab_process_map.write().await.remove(&tab_id);
        self.resources.write().await.remove(&tab_id);
        Ok(())
    }
    
    /// Update resources from process data
    pub async fn update_from_processes(&self, process_data: HashMap<u32, ProcessResourceData>) -> OxideResult<()> {
        let tab_map = self.tab_process_map.read().await;
        let mut resources = self.resources.write().await;
        
        for (tab_id, pid) in tab_map.iter() {
            if let Some(proc_data) = process_data.get(pid) {
                resources.insert(*tab_id, ResourceUsage {
                    cpu_percent: proc_data.cpu_percent,
                    memory_bytes: proc_data.memory_bytes,
                    gpu_memory_bytes: proc_data.gpu_memory_bytes,
                    network_rx_bytes: proc_data.network_rx_bytes,
                    network_tx_bytes: proc_data.network_tx_bytes,
                });
            }
        }
        Ok(())
    }
    
    /// Get resource usage for a tab
    pub async fn get(&self, tab_id: TabId) -> OxideResult<Option<ResourceUsage>> {
        Ok(self.resources.read().await.get(&tab_id).cloned())
    }
    
    /// Get all tab resources
    pub async fn get_all(&self) -> OxideResult<HashMap<TabId, ResourceUsage>> {
        Ok(self.resources.read().await.clone())
    }
    
    /// Get tabs sorted by memory usage
    pub async fn get_sorted_by_memory(&self, descending: bool) -> OxideResult<Vec<(TabId, ResourceUsage)>> {
        let mut tabs: Vec<_> = self.resources.read().await.iter()
            .map(|(id, usage)| (*id, usage.clone()))
            .collect();
        
        tabs.sort_by(|a, b| {
            if descending {
                b.1.memory_bytes.cmp(&a.1.memory_bytes)
            } else {
                a.1.memory_bytes.cmp(&b.1.memory_bytes)
            }
        });
        
        Ok(tabs)
    }
    
    /// Get tabs sorted by CPU usage
    pub async fn get_sorted_by_cpu(&self, descending: bool) -> OxideResult<Vec<(TabId, ResourceUsage)>> {
        let mut tabs: Vec<_> = self.resources.read().await.iter()
            .map(|(id, usage)| (*id, usage.clone()))
            .collect();
        
        tabs.sort_by(|a, b| {
            if descending {
                b.1.cpu_percent.partial_cmp(&a.1.cpu_percent).unwrap()
            } else {
                a.1.cpu_percent.partial_cmp(&b.1.cpu_percent).unwrap()
            }
        });
        
        Ok(tabs)
    }
}

/// Process resource data from sysinfo
#[derive(Debug, Clone)]
pub struct ProcessResourceData {
    pub pid: u32,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub gpu_memory_bytes: u64,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
}
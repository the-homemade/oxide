//! Process Monitor - System process monitoring

use oxide_core::{OxideError, OxideResult, types::*};
use sysinfo::{System, SystemExt, ProcessExt, PidExt};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;

/// Process monitor for tracking browser processes
pub struct ProcessMonitor {
    system: Arc<RwLock<System>>,
    browser_pids: Arc<RwLock<HashMap<u32, ProcessInfo>>>,
}

#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub is_renderer: bool,
    pub tab_id: Option<TabId>,
}

impl ProcessMonitor {
    pub fn new() -> Self {
        let mut system = System::new_all();
        system.refresh_all();
        
        Self {
            system: Arc::new(RwLock::new(system)),
            browser_pids: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    /// Refresh process list
    pub async fn refresh(&self) -> OxideResult<()> {
        let mut system = self.system.write().await;
        system.refresh_processes();
        Ok(())
    }
    
    /// Get all process resource data
    pub async fn get_all(&self) -> OxideResult<HashMap<u32, ProcessResourceData>> {
        let system = self.system.read().await;
        let mut result = HashMap::new();
        
        for (pid, process) in system.processes() {
            let data = ProcessResourceData {
                pid: pid.as_u32(),
                cpu_percent: process.cpu_usage(),
                memory_bytes: process.memory(),
                gpu_memory_bytes: 0, // Would need platform-specific code
                network_rx_bytes: 0, // Would need platform-specific code
                network_tx_bytes: 0,
            };
            result.insert(pid.as_u32(), data);
        }
        
        Ok(result)
    }
    
    /// Register a renderer process for a tab
    pub async fn register_renderer(&self, pid: u32, tab_id: TabId) -> OxideResult<()> {
        let mut pids = self.browser_pids.write().await;
        pids.insert(pid, ProcessInfo {
            pid,
            name: "renderer".into(),
            cpu_percent: 0.0,
            memory_bytes: 0,
            is_renderer: true,
            tab_id: Some(tab_id),
        });
        Ok(())
    }
    
    /// Unregister a renderer process
    pub async fn unregister_renderer(&self, pid: u32) -> OxideResult<()> {
        self.browser_pids.write().await.remove(&pid);
        Ok(())
    }
    
    /// Kill a process
    pub async fn kill(&self, pid: u32) -> OxideResult<()> {
        let system = self.system.read().await;
        if let Some(process) = system.process(pid.into()) {
            process.kill();
            Ok(())
        } else {
            Err(OxideError::Resource(format!("Process {} not found", pid)))
        }
    }
    
    /// Get process info
    pub async fn get_process_info(&self, pid: u32) -> OxideResult<Option<ProcessInfo>> {
        let pids = self.browser_pids.read().await;
        Ok(pids.get(&pid).cloned())
    }
    
    /// Get processes by memory usage
    pub async fn get_sorted_by_memory(&self, limit: usize) -> OxideResult<Vec<ProcessResourceData>> {
        let mut processes = self.get_all().await?;
        let mut vec: Vec<_> = processes.into_values().collect();
        vec.sort_by(|a, b| b.memory_bytes.cmp(&a.memory_bytes));
        vec.truncate(limit);
        Ok(vec)
    }
    
    /// Get processes by CPU usage
    pub async fn get_sorted_by_cpu(&self, limit: usize) -> OxideResult<Vec<ProcessResourceData>> {
        let mut processes = self.get_all().await?;
        let mut vec: Vec<_> = processes.into_values().collect();
        vec.sort_by(|a, b| b.cpu_percent.partial_cmp(&a.cpu_percent).unwrap());
        vec.truncate(limit);
        Ok(vec)
    }
}

/// Process resource data
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ProcessResourceData {
    pub pid: u32,
    pub cpu_percent: f32,
    pub memory_bytes: u64,
    pub gpu_memory_bytes: u64,
    pub network_rx_bytes: u64,
    pub network_tx_bytes: u64,
}
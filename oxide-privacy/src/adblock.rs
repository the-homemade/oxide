//! Ad Blocker using adblock-rust crate

use oxide_core::{OxideError, OxideResult, types::*};
use adblock::{Engine as AdblockEngine, FilterSet, FilterList, FilterListSource, Metadata};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use chrono::{DateTime, Utc};
use ulid::Ulid;

/// Ad blocker manager
pub struct AdBlocker {
    engine: Arc<RwLock<AdblockEngine>>,
    config: Arc<RwLock<AdBlockConfig>>,
    stats: Arc<RwLock<AdBlockStats>>,
    last_update: Arc<RwLock<Option<Instant>>>,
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

impl AdBlocker {
    pub async fn new(config: AdBlockConfig) -> OxideResult<Self> {
        // Create adblock engine with default filter lists
        let mut engine = AdblockEngine::new();
        
        // Add EasyList and EasyPrivacy
        for list_name in &config.lists {
            match list_name.as_str() {
                "easylist" => {
                    let list = FilterList::new(
                        FilterListSource::Builtin(adblock::BuiltinFilterList::EasyList),
                        Metadata::default(),
                    );
                    engine.add_filter_list(list);
                }
                "easyprivacy" => {
                    let list = FilterList::new(
                        FilterListSource::Builtin(adblock::BuiltinFilterList::EasyPrivacy),
                        Metadata::default(),
                    );
                    engine.add_filter_list(list);
                }
                _ => {}
            }
        }
        
        // Compile the engine
        engine.compile()
            .map_err(|e| OxideError::Privacy(format!("Failed to compile adblock engine: {}", e)))?;
        
        let blocker = Self {
            engine: Arc::new(RwLock::new(engine)),
            config: Arc::new(RwLock::new(config)),
            stats: Arc::new(RwLock::new(AdBlockStats::default())),
            last_update: Arc::new(RwLock::new(None)),
        };
        
        // Load custom rules
        blocker.load_custom_rules().await?;
        
        Ok(blocker)
    }
    
    /// Check if a URL should be blocked
    pub async fn check_url(&self, url: &str, source_url: &str, resource_type: ResourceType) -> OxideResult<bool> {
        let config = self.config.read().await;
        if !config.enabled {
            return Ok(false);
        }
        
        // Check allowlist
        let url_parsed = url::Url::parse(url).ok();
        if let Some(parsed) = url_parsed {
            let domain = parsed.host_str().unwrap_or("");
            if config.allowlist.iter().any(|allowed| domain.ends_with(allowed)) {
                return Ok(false);
            }
        }
        
        // Check with adblock engine
        let engine = self.engine.read().await;
        let request = adblock::Request::new(url, source_url, resource_type.into());
        let result = engine.check_network_request(&request);
        
        // Update stats
        if result.matched {
            let mut stats = self.stats.write().await;
            stats.total_blocked += 1;
            match result.filter_type {
                adblock::FilterType::Blocking => stats.ads_blocked += 1,
                adblock::FilterType::Tracking => stats.trackers_blocked += 1,
                _ => {}
            }
            
            // Per-domain stats
            if let Some(parsed) = url_parsed {
                let domain = parsed.host_str().unwrap_or("").to_string();
                let domain_stats = stats.per_domain.entry(domain).or_default();
                domain_stats.blocked += 1;
            }
        }
        
        Ok(result.matched)
    }
    
    /// Get cosmetic filters for a URL
    pub async fn get_cosmetic_filters(&self, url: &str) -> OxideResult<Vec<String>> {
        let engine = self.engine.read().await;
        let url_parsed = url::Url::parse(url).ok();
        if let Some(parsed) = url_parsed {
            let filters = engine.get_cosmetic_filters(&parsed);
            let mut result = Vec::new();
            for filter in filters {
                result.push(filter.to_string());
            }
            Ok(result)
        } else {
            Ok(vec![])
        }
    }
    
    /// Get current stats
    pub async fn get_stats(&self) -> OxideResult<AdBlockStats> {
        let stats = self.stats.read().await;
        Ok(stats.clone())
    }
    
    /// Add a custom rule
    pub async fn add_rule(&self, rule: RequestRule) -> OxideResult<()> {
        let mut config = self.config.write().await;
        config.custom_rules.push(rule.clone());
        
        // Recompile engine with new rule
        self.recompile_engine(&config).await?;
        
        Ok(())
    }
    
    /// Remove a custom rule
    pub async fn remove_rule(&self, rule_id: &str) -> OxideResult<()> {
        let mut config = self.config.write().await;
        config.custom_rules.retain(|r| r.id != rule_id);
        self.recompile_engine(&config).await?;
        Ok(())
    }
    
    /// Add domain to allowlist
    pub async fn add_allowlist(&self, domain: String) -> OxideResult<()> {
        let mut config = self.config.write().await;
        if !config.allowlist.contains(&domain) {
            config.allowlist.push(domain);
        }
        Ok(())
    }
    
    /// Remove domain from allowlist
    pub async fn remove_allowlist(&self, domain: &str) -> OxideResult<()> {
        let mut config = self.config.write().await;
        config.allowlist.retain(|d| d != domain);
        Ok(())
    }
    
    /// Update filter lists from upstream
    pub async fn update_lists(&self) -> OxideResult<()> {
        // In a real implementation, this would download updated filter lists
        // and recompile the engine
        let mut last_update = self.last_update.write().await;
        *last_update = Some(Instant::now());
        Ok(())
    }
    
    async fn load_custom_rules(&self) -> OxideResult<()> {
        let config = self.config.read().await;
        self.recompile_engine(&config).await
    }
    
    async fn recompile_engine(&self, config: &AdBlockConfig) -> OxideResult<()> {
        // In a real implementation, we'd rebuild the engine with custom rules
        // For now, just note that recompilation is needed
        tracing::info!("AdBlocker engine recompilation needed for {} custom rules", config.custom_rules.len());
        Ok(())
    }
}

impl From<ResourceType> for adblock::ResourceType {
    fn from(rt: ResourceType) -> Self {
        match rt {
            ResourceType::MainFrame => adblock::ResourceType::MainFrame,
            ResourceType::SubFrame => adblock::ResourceType::SubFrame,
            ResourceType::Stylesheet => adblock::ResourceType::Stylesheet,
            ResourceType::Script => adblock::ResourceType::Script,
            ResourceType::Image => adblock::ResourceType::Image,
            ResourceType::Font => adblock::ResourceType::Font,
            ResourceType::Object => adblock::ResourceType::Object,
            ResourceType::XmlHttpRequest => adblock::ResourceType::XmlHttpRequest,
            ResourceType::Ping => adblock::ResourceType::Ping,
            ResourceType::CspReport => adblock::ResourceType::CspReport,
            ResourceType::Media => adblock::ResourceType::Media,
            ResourceType::WebSocket => adblock::ResourceType::WebSocket,
            ResourceType::WebTransport => adblock::ResourceType::WebTransport,
            ResourceType::Other => adblock::ResourceType::Other,
        }
    }
}
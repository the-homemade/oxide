//! Oxide Themes — Seasonal and time-of-day themes

pub mod manager;
pub mod seasonal;
pub mod time;
pub mod effects;

pub use manager::ThemeManager;
pub use seasonal::SeasonalTheme;
pub use time::TimeTheme;
pub use effects::SeasonalEffects;

use oxide_core::{OxideError, OxideResult, types::*};
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use chrono::{DateTime, Utc, Timelike, Datelike};
use ulid::Ulid;

/// Theme manager
pub struct ThemeManager {
    themes: Arc<RwLock<HashMap<String, Theme>>>,
    current_theme: Arc<RwLock<String>>,
    config: ThemeConfig,
    seasonal: Arc<SeasonalTheme>,
    time: Arc<TimeTheme>,
    effects: Arc<SeasonalEffects>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ThemeConfig {
    pub mode: ThemeMode,
    pub theme_id: String,
    pub custom_theme: Option<ThemeOverride>,
    pub seasonal_effects: bool,
    pub theme_priority: ThemePriority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Light,
    Dark,
    System,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePriority {
    SeasonOverTime,
    TimeOverSeason,
    ManualOnly,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize, Default)]
pub struct ThemeOverride {
    pub variables: HashMap<String, String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            mode: ThemeMode::System,
            theme_id: "autumn".into(),
            custom_theme: None,
            seasonal_effects: true,
            theme_priority: ThemePriority::SeasonOverTime,
        }
    }
}

impl ThemeManager {
    pub async fn new(config: ThemeConfig) -> OxideResult<Self> {
        let seasonal = Arc::new(SeasonalTheme::new());
        let time = Arc::new(TimeTheme::new());
        let effects = Arc::new(SeasonalEffects::new());
        
        // Built-in themes
        let mut themes = HashMap::new();
        themes.insert("autumn".into(), Self::autumn_theme());
        themes.insert("blossom".into(), Self::blossom_theme());
        themes.insert("sunny-coast".into(), Self::sunny_coast_theme());
        themes.insert("frost".into(), Self::frost_theme());
        themes.insert("cybercore".into(), Self::cybercore_theme());
        
        let manager = Self {
            themes: Arc::new(RwLock::new(themes)),
            current_theme: Arc::new(RwLock::new(config.theme_id.clone())),
            config,
            seasonal,
            time,
            effects,
        };
        
        // Auto-update theme based on time/season
        manager.start_auto_updater().await;
        
        Ok(manager)
    }
    
    /// Get current theme
    pub async fn get_current(&self) -> OxideResult<Theme> {
        let theme_id = self.current_theme.read().await;
        let themes = self.themes.read().await;
        themes.get(&theme_id)
            .cloned()
            .ok_or_else(|| OxideError::Theme("Theme not found".into()))
    }
    
    /// Set theme manually
    pub async fn set_theme(&self, theme_id: &str) -> OxideResult<()> {
        let themes = self.themes.read().await;
        if !themes.contains_key(theme_id) {
            return Err(OxideError::Theme("Theme not found".into()));
        }
        
        *self.current_theme.write().await = theme_id.to_string();
        Ok(())
    }
    
    /// Get all themes
    pub async fn get_all(&self) -> OxideResult<Vec<Theme>> {
        Ok(self.themes.read().await.values().cloned().collect())
    }
    
    /// Import theme
    pub async fn import(&self, theme: Theme) -> OxideResult<()> {
        let mut themes = self.themes.write().await;
        themes.insert(theme.id.clone(), theme);
        Ok(())
    }
    
    /// Export theme
    pub async fn export(&self, theme_id: &str) -> OxideResult<Theme> {
        let themes = self.themes.read().await;
        themes.get(theme_id)
            .cloned()
            .ok_or_else(|| OxideError::Theme("Theme not found".into()))
    }
    
    /// Delete theme
    pub async fn delete(&self, theme_id: &str) -> OxideResult<()> {
        let mut themes = self.themes.write().await;
        if themes.remove(theme_id).is_none() {
            return Err(OxideError::Theme("Theme not found".into()));
        }
        Ok(())
    }
    
    /// Get CSS variables for current theme
    pub async fn get_css_variables(&self) -> OxideResult<HashMap<String, String>> {
        let theme = self.get_current().await?;
        Ok(theme.variables)
    }
    
    /// Get CSS variables for specific theme
    pub async fn get_theme_variables(&self, theme_id: &str) -> OxideResult<HashMap<String, String>> {
        let themes = self.themes.read().await;
        themes.get(theme_id)
            .map(|t| t.variables.clone())
            .ok_or_else(|| OxideError::Theme("Theme not found".into()))
    }
    
    /// Start auto theme updater
    async fn start_auto_updater(&self) {
        let current_theme = self.current_theme.clone();
        let config = self.config.clone();
        let seasonal = self.seasonal.clone();
        let time = self.time.clone();
        let themes = self.themes.clone();
        
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(60)).await;
                
                let config = config.clone(); // Would need to be shared
                if config.mode != ThemeMode::System {
                    continue;
                }
                
                let now = Utc::now();
                let theme_id = if config.theme_priority == ThemePriority::SeasonOverTime {
                    seasonal.get_theme(now).await
                } else {
                    time.get_theme(now).await
                };
                
                if let Ok(themes) = themes.try_read() {
                    if themes.contains_key(&theme_id) {
                        *current_theme.write().await = theme_id;
                    }
                }
            }
        });
    }
    
    // Built-in themes
    fn autumn_theme() -> Theme {
        Theme {
            id: "autumn".into(),
            name: "Autumn".into(),
            description: Some("Warm autumn dark theme".into()),
            author: Some("Oxide".into()),
            version: "1.0".into(),
            variables: [
                ("--bg".into(), "#1E1510".into()),
                ("--bg-elevated".into(), "#2A1D14".into()),
                ("--surface".into(), "#2A1D14".into()),
                ("--surface-hover".into(), "#34251A".into()),
                ("--surface-active".into(), "#3D2A1D".into()),
                ("--sidebar".into(), "#150E0A".into()),
                ("--sidebar-hover".into(), "#1D120D".into()),
                ("--border".into(), "#54402E".into()),
                ("--border-light".into(), "#6B5138".into()),
                ("--text".into(), "#F4E8D8".into()),
                ("--text-muted".into(), "#BFA98F".into()),
                ("--text-dim".into(), "#8B7355".into()),
                ("--accent".into(), "#EE8434".into()),
                ("--accent-hover".into(), "#F59B5A".into()),
                ("--accent-muted".into(), "#EE843420".into()),
                ("--danger".into(), "#EF4444".into()),
                ("--danger-hover".into(), "#F87171".into()),
                ("--danger-muted".into(), "#EF444420".into()),
                ("--success".into(), "#22C55E".into()),
                ("--success-hover".into(), "#4ADE80".into()),
                ("--success-muted".into(), "#22C55E20".into()),
                ("--warning".into(), "#F59E0B".into()),
                ("--warning-hover".into(), "#FBBF24".into()),
                ("--warning-muted".into(), "#F59E0B20".into()),
                ("--info".into(), "#3B82F6".into()),
                ("--info-hover".into(), "#60A5FA".into()),
                ("--info-muted".into(), "#3B82F620".into()),
                ("--font-ui".into(), "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-heading".into(), "'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-mono".into(), "'JetBrains Mono', 'Fira Code', 'Consolas', monospace".into()),
            ].into_iter().collect(),
            seasonal_variants: None,
            time_variants: None,
        }
    }
    
    fn blossom_theme() -> Theme {
        Theme {
            id: "blossom".into(),
            name: "Blossom".into(),
            description: Some("Spring blossom theme".into()),
            author: Some("Oxide".into()),
            version: "1.0".into(),
            variables: [
                ("--bg".into(), "#1A1620".into()),
                ("--bg-elevated".into(), "#241E30".into()),
                ("--surface".into(), "#241E30".into()),
                ("--surface-hover".into(), "#2E263D".into()),
                ("--surface-active".into(), "#382E4A".into()),
                ("--sidebar".into(), "#12101A".into()),
                ("--sidebar-hover".into(), "#1A1624".into()),
                ("--border".into(), "#5A4A7A".into()),
                ("--border-light".into(), "#6D5C8C".into()),
                ("--text".into(), "#F0E8FF".into()),
                ("--text-muted".into(), "#C8B8E8".into()),
                ("--text-dim".into(), "#9B8BA8".into()),
                ("--accent".into(), "#D67ADB".into()),
                ("--accent-hover".into(), "#E095E5".into()),
                ("--accent-muted".into(), "#D67ADB20".into()),
                ("--danger".into(), "#EF4444".into()),
                ("--danger-hover".into(), "#F87171".into()),
                ("--danger-muted".into(), "#EF444420".into()),
                ("--success".into(), "#22C55E".into()),
                ("--success-hover".into(), "#4ADE80".into()),
                ("--success-muted".into(), "#22C55E20".into()),
                ("--warning".into(), "#F59E0B".into()),
                ("--warning-hover".into(), "#FBBF24".into()),
                ("--warning-muted".into(), "#F59E0B20".into()),
                ("--info".into(), "#3B82F6".into()),
                ("--info-hover".into(), "#60A5FA".into()),
                ("--info-muted".into(), "#3B82F620".into()),
                ("--font-ui".into(), "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-heading".into(), "'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-mono".into(), "'JetBrains Mono', 'Fira Code', 'Consolas', monospace".into()),
            ].into_iter().collect(),
            seasonal_variants: None,
            time_variants: None,
        }
    }
    
    fn sunny_coast_theme() -> Theme {
        Theme {
            id: "sunny-coast".into(),
            name: "Sunny Coast".into(),
            description: Some("Bright summer coastal theme".into()),
            author: Some("Oxide".into()),
            version: "1.0".into(),
            variables: [
                ("--bg".into(), "#0D1B1F".into()),
                ("--bg-elevated".into(), "#14282E".into()),
                ("--surface".into(), "#14282E".into()),
                ("--surface-hover".into(), "#1A343C".into()),
                ("--surface-active".into(), "#20404A".into()),
                ("--sidebar".into(), "#081215".into()),
                ("--sidebar-hover".into(), "#0C1A1F".into()),
                ("--border".into(), "#2A6B7A".into()),
                ("--border-light".into(), "#348596".into()),
                ("--text".into(), "#E0F5F8".into()),
                ("--text-muted".into(), "#A0D8E0".into()),
                ("--text-dim".into(), "#70B0B8".into()),
                ("--accent".into(), "#00D4AA".into()),
                ("--accent-hover".into(), "#2AE8C4".into()),
                ("--accent-muted".into(), "#00D4AA20".into()),
                ("--danger".into(), "#EF4444".into()),
                ("--danger-hover".into(), "#F87171".into()),
                ("--danger-muted".into(), "#EF444420".into()),
                ("--success".into(), "#22C55E".into()),
                ("--success-hover".into(), "#4ADE80".into()),
                ("--success-muted".into(), "#22C55E20".into()),
                ("--warning".into(), "#F59E0B".into()),
                ("--warning-hover".into(), "#FBBF24".into()),
                ("--warning-muted".into(), "#F59E0B20".into()),
                ("--info".into(), "#3B82F6".into()),
                ("--info-hover".into(), "#60A5FA".into()),
                ("--info-muted".into(), "#3B82F620".into()),
                ("--font-ui".into(), "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-heading".into(), "'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-mono".into(), "'JetBrains Mono', 'Fira Code', 'Consolas', monospace".into()),
            ].into_iter().collect(),
            seasonal_variants: None,
            time_variants: None,
        }
    }
    
    fn frost_theme() -> Theme {
        Theme {
            id: "frost".into(),
            name: "Frost".into(),
            description: Some("Cool winter frost theme".into()),
            author: Some("Oxide".into()),
            version: "1.0".into(),
            variables: [
                ("--bg".into(), "#0F1419".into()),
                ("--bg-elevated".into(), "#18202A".into()),
                ("--surface".into(), "#18202A".into()),
                ("--surface-hover".into(), "#1E2A36".into()),
                ("--surface-active".into(), "#243442".into()),
                ("--sidebar".into(), "#0A0E12".into()),
                ("--sidebar-hover".into(), "#0F141A".into()),
                ("--border".into(), "#3A5A6E".into()),
                ("--border-light".into(), "#4A7088".into()),
                ("--text".into(), "#E8F0F8".into()),
                ("--text-muted".into(), "#A8C8E0".into()),
                ("--text-dim".into(), "#7898B0".into()),
                ("--accent".into(), "#60C4E8".into()),
                ("--accent-hover".into(), "#80D0F0".into()),
                ("--accent-muted".into(), "#60C4E820".into()),
                ("--danger".into(), "#EF4444".into()),
                ("--danger-hover".into(), "#F87171".into()),
                ("--danger-muted".into(), "#EF444420".into()),
                ("--success".into(), "#22C55E".into()),
                ("--success-hover".into(), "#4ADE80".into()),
                ("--success-muted".into(), "#22C55E20".into()),
                ("--warning".into(), "#F59E0B".into()),
                ("--warning-hover".into(), "#FBBF24".into()),
                ("--warning-muted".into(), "#F59E0B20".into()),
                ("--info".into(), "#3B82F6".into()),
                ("--info-hover".into(), "#60A5FA".into()),
                ("--info-muted".into(), "#3B82F620".into()),
                ("--font-ui".into(), "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-heading".into(), "'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-mono".into(), "'JetBrains Mono', 'Fira Code', 'Consolas', monospace".into()),
            ].into_iter().collect(),
            seasonal_variants: None,
            time_variants: None,
        }
    }
    
    fn cybercore_theme() -> Theme {
        Theme {
            id: "cybercore".into(),
            name: "Cybercore".into(),
            description: Some("Neon night cyberpunk theme".into()),
            author: Some("Oxide".into()),
            version: "1.0".into(),
            variables: [
                ("--bg".into(), "#0A0A0F".into()),
                ("--bg-elevated".into(), "#12121A".into()),
                ("--surface".into(), "#12121A".into()),
                ("--surface-hover".into(), "#1A1A24".into()),
                ("--surface-active".into(), "#222230".into()),
                ("--sidebar".into(), "#060608".into()),
                ("--sidebar-hover".into(), "#0A0A0C".into()),
                ("--border".into(), "#2A2A4A".into()),
                ("--border-light".into(), "#3A3A5A".into()),
                ("--text".into(), "#E0E0F0".into()),
                ("--text-muted".into(), "#A0A0C0".into()),
                ("--text-dim".into(), "#707090".into()),
                ("--accent".into(), "#00FFFF".into()),
                ("--accent-hover".into(), "#40FFFF".into()),
                ("--accent-muted".into(), "#00FFFF20".into()),
                ("--danger".into(), "#FF0066".into()),
                ("--danger-hover".into(), "#FF3385".into()),
                ("--danger-muted".into(), "#FF006620".into()),
                ("--success".into(), "#00FF88".into()),
                ("--success-hover".into(), "#33FF9F".into()),
                ("--success-muted".into(), "#00FF8820".into()),
                ("--warning".into(), "#FFCC00".into()),
                ("--warning-hover".into(), "#FFD633".into()),
                ("--warning-muted".into(), "#FFCC0020".into()),
                ("--info".into(), "#00AAFF".into()),
                ("--info-hover".into(), "#33BBFF".into()),
                ("--info-muted".into(), "#00AAFF20".into()),
                ("--font-ui".into(), "'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-heading".into(), "'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif".into()),
                ("--font-mono".into(), "'JetBrains Mono', 'Fira Code', 'Consolas', monospace".into()),
            ].into_iter().collect(),
            seasonal_variants: None,
            time_variants: None,
        }
    }
}
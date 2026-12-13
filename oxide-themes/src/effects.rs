//! Seasonal Visual Effects

use chrono::{DateTime, Utc};

/// Seasonal effects renderer
pub struct SeasonalEffects {
    enabled: bool,
}

impl SeasonalEffects {
    pub fn new() -> Self {
        Self { enabled: true }
    }
    
    /// Get effect configuration for current season/time
    pub fn get_effect_config(&self, now: DateTime<Utc>) -> EffectConfig {
        let month = now.month();
        let hour = now.hour();
        
        match (month, hour) {
            // Spring - falling petals
            (3..=5, _) => EffectConfig {
                effect_type: EffectType::Petals,
                particle_count: 30,
                colors: vec!["#FFB7C5", "#FF9AA8", "#FFD1DC", "#F8BBD0"],
                speed_range: (0.5, 1.5),
                size_range: (4.0, 12.0),
            },
            
            // Summer - fireflies
            (6..=8, 19..=23) | (6..=8, 0..=5) => EffectConfig {
                effect_type: EffectType::Fireflies,
                particle_count: 20,
                colors: vec!["#FFFF99", "#FFF9C4", "#FFF59D", "#FFF176"],
                speed_range: (0.3, 1.0),
                size_range: (2.0, 6.0),
            },
            
            // Autumn - falling leaves
            (9..=11, _) => EffectConfig {
                effect_type: EffectType::Leaves,
                particle_count: 40,
                colors: vec!["#EE8434", "#D67A2E", "#C46A1A", "#B05A14", "#9E4E10"],
                speed_range: (0.8, 2.0),
                size_range: (8.0, 20.0),
            },
            
            // Winter - snow
            (12..=12, _) | (1..=2, _) => EffectConfig {
                effect_type: EffectType::Snow,
                particle_count: 50,
                colors: vec!["#FFFFFF", "#F5F5F5", "#E8E8E8", "#E0E0E0"],
                speed_range: (0.5, 1.5),
                size_range: (2.0, 8.0),
            },
            
            // Night - subtle stars/glow
            (_, 21..=23) | (_, 0..=4) => EffectConfig {
                effect_type: EffectType::Stars,
                particle_count: 15,
                colors: vec!["#FFFFFF", "#E0E0FF", "#FFFFE0"],
                speed_range: (0.1, 0.3),
                size_range: (1.0, 3.0),
            },
            
            // Default - no effect
            _ => EffectConfig {
                effect_type: EffectType::None,
                particle_count: 0,
                colors: vec![],
                speed_range: (0.0, 0.0),
                size_range: (0.0, 0.0),
            },
        }
    }
    
    /// Check if effects should run (respects prefers-reduced-motion)
    pub fn should_run(&self, prefers_reduced_motion: bool) -> bool {
        self.enabled && !prefers_reduced_motion
    }
}

#[derive(Debug, Clone)]
pub struct EffectConfig {
    pub effect_type: EffectType,
    pub particle_count: usize,
    pub colors: Vec<String>,
    pub speed_range: (f32, f32),
    pub size_range: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectType {
    None,
    Petals,
    Fireflies,
    Leaves,
    Snow,
    Stars,
}

impl EffectConfig {
    pub fn is_active(&self) -> bool {
        self.effect_type != EffectType::None && self.particle_count > 0
    }
}
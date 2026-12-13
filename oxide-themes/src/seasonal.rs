//! Seasonal Theme Detection

use chrono::{DateTime, Utc, Datelike};

/// Seasonal theme detector
pub struct SeasonalTheme;

impl SeasonalTheme {
    pub fn new() -> Self {
        Self
    }
    
    /// Get theme for current season
    pub async fn get_theme(&self, now: DateTime<Utc>) -> String {
        let month = now.month();
        let day = now.day();
        
        // Northern hemisphere seasons
        match (month, day) {
            (3, 20..=31) | (4..=5, _) | (6, 1..=20) => "blossom",      // Spring
            (6, 21..=30) | (7..=8, _) | (9, 1..=22) => "sunny-coast",   // Summer
            (9, 23..=30) | (10..=11, _) | (12, 1..=20) => "autumn",     // Autumn
            _ => "frost",                                                 // Winter
        }.to_string()
    }
    
    /// Get current season
    pub fn get_season(&self, now: DateTime<Utc>) -> Season {
        let month = now.month();
        let day = now.day();
        
        match (month, day) {
            (3, 20..=31) | (4..=5, _) | (6, 1..=20) => Season::Spring,
            (6, 21..=30) | (7..=8, _) | (9, 1..=22) => Season::Summer,
            (9, 23..=30) | (10..=11, _) | (12, 1..=20) => Season::Autumn,
            _ => Season::Winter,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub fn theme_id(&self) -> &'static str {
        match self {
            Season::Spring => "blossom",
            Season::Summer => "sunny-coast",
            Season::Autumn => "autumn",
            Season::Winter => "frost",
        }
    }
    
    pub fn name(&self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}
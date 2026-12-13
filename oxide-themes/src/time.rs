//! Time-of-Day Theme Detection

use chrono::{DateTime, Utc, Timelike};

/// Time-of-day theme detector
pub struct TimeTheme;

impl TimeTheme {
    pub fn new() -> Self {
        Self
    }
    
    /// Get theme for current time of day
    pub async fn get_theme(&self, now: DateTime<Utc>) -> String {
        let hour = now.hour();
        
        match hour {
            5..=7 => "blossom",      // Dawn
            8..=16 => "autumn",      // Daylight
            17..=18 => "sunny-coast", // Golden Hour
            19..=20 => "frost",      // Blue Hour
            _ => "cybercore",        // Night (21-4)
        }.to_string()
    }
    
    /// Get current time period
    pub fn get_period(&self, now: DateTime<Utc>) -> TimePeriod {
        let hour = now.hour();
        
        match hour {
            5..=7 => TimePeriod::Dawn,
            8..=16 => TimePeriod::Daylight,
            17..=18 => TimePeriod::GoldenHour,
            19..=20 => TimePeriod::BlueHour,
            _ => TimePeriod::Cybercore,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimePeriod {
    Dawn,        // 5:00-7:59
    Daylight,    // 8:00-16:59
    GoldenHour,  // 17:00-18:59
    BlueHour,    // 19:00-20:59
    Cybercore,   // 21:00-4:59
}

impl TimePeriod {
    pub fn theme_id(&self) -> &'static str {
        match self {
            TimePeriod::Dawn => "blossom",
            TimePeriod::Daylight => "autumn",
            TimePeriod::GoldenHour => "sunny-coast",
            TimePeriod::BlueHour => "frost",
            TimePeriod::Cybercore => "cybercore",
        }
    }
    
    pub fn name(&self) -> &'static str {
        match self {
            TimePeriod::Dawn => "Dawn",
            TimePeriod::Daylight => "Daylight",
            TimePeriod::GoldenHour => "Golden Hour",
            TimePeriod::BlueHour => "Blue Hour",
            TimePeriod::Cybercore => "Cybercore",
        }
    }
    
    pub fn time_range(&self) -> &'static str {
        match self {
            TimePeriod::Dawn => "5:00-7:59",
            TimePeriod::Daylight => "8:00-16:59",
            TimePeriod::GoldenHour => "17:00-18:59",
            TimePeriod::BlueHour => "19:00-20:59",
            TimePeriod::Cybercore => "21:00-4:59",
        }
    }
}
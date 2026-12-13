//! Configuration Validation

use oxide_core::{OxideError, OxideResult, Config};
use schemars::Schema;
use serde_json::Value;
use std::collections::HashMap;

/// Configuration validator
pub struct ConfigValidator {
    schema: Schema,
    path_validators: HashMap<String, Box<dyn PathValidator>>,
}

impl ConfigValidator {
    pub fn new(schema: Schema) -> Self {
        let mut validator = Self {
            schema,
            path_validators: HashMap::new(),
        };
        
        // Register built-in validators
        validator.register_validator("general.startup_behavior", Box::new(EnumValidator::new(vec![
            "new_tab_page", "homepage", "restore_session", "last_opened_tabs"
        ])));
        
        validator.register_validator("appearance.theme_mode", Box::new(EnumValidator::new(vec![
            "light", "dark", "system", "custom"
        ]));
        
        validator.register_validator("appearance.density", Box::new(EnumValidator::new(vec![
            "compact", "normal", "spacious"
        ]));
        
        validator.register_validator("tabs.tab_bar_position", Box::new(EnumValidator::new(vec![
            "top", "left", "right"
        ]));
        
        validator.register_validator("privacy.ad_blocker_lists", Box::new(ArrayValidator::new()));
        
        validator.register_validator("ai.temperature", Box::new(RangeValidator::new(0.0, 2.0)));
        validator.register_validator("ai.max_tokens", Box::new(RangeValidator::new(1.0, 32768.0)));
        
        validator
    }
    
    fn register_validator(&mut self, path: &str, validator: Box<dyn PathValidator>) {
        self.path_validators.insert(path.to_string(), validator);
    }
    
    /// Validate a specific config path
    pub fn validate_path(&self, path: &str, value: &Value) -> OxideResult<()> {
        if let Some(validator) = self.path_validators.get(path) {
            validator.validate(value)?;
        }
        Ok(())
    }
    
    /// Validate entire config
    pub fn validate_config(&self, config: &Config) -> OxideResult<()> {
        let value = serde_json::to_value(config)
            .map_err(|e| OxideError::Config(format!("Serialization failed: {}", e)))?;
        
        // Validate against schema
        // In a real implementation, would use jsonschema crate
        
        // Validate specific paths
        for (path, validator) in &self.path_validators {
            if let Some(value) = self.get_value_at_path(&value, path) {
                validator.validate(&value)?;
            }
        }
        
        Ok(())
    }
    
    fn get_value_at_path(&self, value: &Value, path: &str) -> Option<&Value> {
        path.split('.').fold(Some(value), |v, key| v.and_then(|v| v.get(key)))
    }
}

/// Trait for path validators
trait PathValidator: Send + Sync {
    fn validate(&self, value: &Value) -> OxideResult<()>;
}

/// Enum validator
struct EnumValidator {
    allowed: Vec<String>,
}

impl EnumValidator {
    fn new(allowed: Vec<String>) -> Self {
        Self { allowed }
    }
}

impl PathValidator for EnumValidator {
    fn validate(&self, value: &Value) -> OxideResult<()> {
        let str_val = value.as_str()
            .ok_or_else(|| OxideError::Config("Expected string value".into()))?;
        
        if !self.allowed.contains(&str_val.to_string()) {
            return Err(OxideError::Config(format!(
                "Invalid value '{}'. Allowed: {:?}",
                str_val, self.allowed
            )));
        }
        Ok(())
    }
}

/// Range validator for numbers
struct RangeValidator {
    min: f64,
    max: f64,
}

impl RangeValidator {
    fn new(min: f64, max: f64) -> Self {
        Self { min, max }
    }
}

impl PathValidator for RangeValidator {
    fn validate(&self, value: &Value) -> OxideResult<()> {
        let num = value.as_f64()
            .ok_or_else(|| OxideError::Config("Expected number".into()))?;
        
        if num < self.min || num > self.max {
            return Err(OxideError::Config(format!(
                "Value {} out of range [{}, {}]",
                num, self.min, self.max
            )));
        }
        Ok(())
    }
}

/// Array validator
struct ArrayValidator;

impl PathValidator for ArrayValidator {
    fn validate(&self, value: &Value) -> OxideResult<()> {
        if !value.is_array() {
            return Err(OxideError::Config("Expected array".into()));
        }
        Ok(())
    }
}
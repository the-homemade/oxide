//! Configuration Schema Generation

use oxide_core::Config;
use schemars::{schema_for, Schema, SchemaGenerator, JsonSchema};
use std::collections::HashMap;

/// Configuration schema
pub struct ConfigSchema {
    schema: Schema,
}

impl ConfigSchema {
    pub fn generate() -> Self {
        let mut generator = SchemaGenerator::default();
        let schema = generator.into_root_schema_for::<Config>();
        Self { schema }
    }
    
    pub fn get_schema(&self) -> &Schema {
        &self.schema
    }
    
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(&self.schema).unwrap_or_default()
    }
    
    pub fn to_json_string(&self) -> String {
        serde_json::to_string_pretty(&self.schema).unwrap_or_default()
    }
}

/// Generate schema for a specific config section
pub fn generate_section_schema<T: JsonSchema>() -> Schema {
    let mut generator = SchemaGenerator::default();
    generator.into_root_schema_for::<T>()
}
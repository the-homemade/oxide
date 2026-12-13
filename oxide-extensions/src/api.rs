//! Extension API — JavaScript/WASM bindings

use oxide_core::{OxideError, OxideResult, types::*};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::RwLock;
use std::collections::HashMap;
use boa_engine::{Context, Source, JsValue, JsObject, JsString, property::Attribute};
use chrono::{DateTime, Utc};
use ulid::Ulid;

/// Extension API context
pub struct ExtensionContext {
    extension_id: String,
    permissions: Vec<ExtensionPermission>,
    js_context: Arc<RwLock<Context>>,
}

impl ExtensionContext {
    pub fn new(extension_id: String, permissions: Vec<ExtensionPermission>) -> OxideResult<Self> {
        let mut js_context = Context::default();
        
        // Set up global API
        Self::setup_global_api(&mut js_context)?;
        
        Ok(Self {
            extension_id,
            permissions,
            js_context: Arc::new(RwLock::new(js_context)),
        })
    }
    
    fn setup_global_api(context: &mut Context) -> OxideResult<()> {
        // Create chrome namespace
        let chrome = JsObject::new(context);
        
        // tabs API
        let tabs = Self::create_tabs_api(context)?;
        chrome.set(JsString::from("tabs"), tabs.into(), true, context)?;
        
        // runtime API
        let runtime = Self::create_runtime_api(context)?;
        chrome.set(JsString::from("runtime"), runtime.into(), true, context)?;
        
        // storage API
        let storage = Self::create_storage_api(context)?;
        chrome.set(JsString::from("storage"), storage.into(), true, context)?;
        
        // Set chrome global
        context.global_object().set(JsString::from("chrome"), chrome.into(), true, context)?;
        
        // browser alias
        context.global_object().set(JsString::from("browser"), JsValue::Object(chrome), true, context)?;
        
        Ok(())
    }
    
    fn create_tabs_api(context: &mut Context) -> OxideResult<JsObject> {
        let tabs = JsObject::new(context);
        
        // create method
        let create_fn = JsObject::function(context, |this, args, context| {
            // Implementation would call host via message passing
            Ok(JsValue::Undefined)
        });
        tabs.set(JsString::from("create"), create_fn.into(), true, context)?;
        
        // query method
        let query_fn = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        tabs.set(JsString::from("query"), query_fn.into(), true, context)?;
        
        // update method
        let update_fn = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        tabs.set(JsString::from("update"), update_fn.into(), true, context)?;
        
        // remove method
        let remove_fn = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        tabs.set(JsString::from("remove"), remove_fn.into(), true, context)?;
        
        Ok(tabs)
    }
    
    fn create_runtime_api(context: &mut Context) -> OxideResult<JsObject> {
        let runtime = JsObject::new(context);
        
        // sendMessage
        let send_message = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        runtime.set(JsString::from("sendMessage"), send_message.into(), true, context)?;
        
        // onMessage
        let on_message = JsObject::new(context);
        let add_listener = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        on_message.set(JsString::from("addListener"), add_listener.into(), true, context)?;
        runtime.set(JsString::from("onMessage"), on_message.into(), true, context)?;
        
        // getManifest
        let get_manifest = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        runtime.set(JsString::from("getManifest"), get_manifest.into(), true, context)?;
        
        // getURL
        let get_url = JsObject::function(context, |this, args, context| {
            Ok(JsValue::Undefined)
        });
        runtime.set(JsString::from("getURL"), get_url.into(), true, context)?;
        
        Ok(runtime)
    }
    
    fn create_storage_api(context: &mut Context) -> OxideResult<JsObject> {
        let storage = JsObject::new(context);
        
        // local storage
        let local = JsObject::new(context);
        let get = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let set = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let remove = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let clear = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        local.set(JsString::from("get"), get.into(), true, context)?;
        local.set(JsString::from("set"), set.into(), true, context)?;
        local.set(JsString::from("remove"), remove.into(), true, context)?;
        local.set(JsString::from("clear"), clear.into(), true, context)?;
        storage.set(JsString::from("local"), local.into(), true, context)?;
        
        // sync storage
        let sync = JsObject::new(context);
        let get_sync = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let set_sync = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let remove_sync = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        let clear_sync = JsObject::function(context, |this, args, context| Ok(JsValue::Undefined));
        sync.set(JsString::from("get"), get_sync.into(), true, context)?;
        sync.set(JsString::from("set"), set_sync.into(), true, context)?;
        sync.set(JsString::from("remove"), remove_sync.into(), true, context)?;
        sync.set(JsString::from("clear"), clear_sync.into(), true, context)?;
        storage.set(JsString::from("sync"), sync.into(), true, context)?;
        
        Ok(storage)
    }
    
    /// Execute a script in the extension context
    pub async fn execute_script(&self, script: &str) -> OxideResult<Value> {
        let context = self.js_context.read().await;
        let result = context.eval(Source::from_bytes(script))
            .map_err(|e| OxideError::Extension(format!("Script execution failed: {}", e)))?;
        
        // Convert JsValue to serde_json::Value
        Self::js_value_to_json(&result, &context)
    }
    
    fn js_value_to_json(value: &JsValue, context: &Context) -> OxideResult<Value> {
        match value {
            JsValue::Undefined | JsValue::Null => Ok(Value::Null),
            JsValue::Boolean(b) => Ok(Value::Bool(*b)),
            JsValue::Integer(i) => Ok(Value::Number((*i).into())),
            JsValue::Float(f) => Ok(Value::Number(serde_json::Number::from_f64(*f).unwrap_or(serde_json::Number::from(0)))),
            JsValue::String(s) => Ok(Value::String(s.to_std_string()?)),
            JsValue::Symbol(_) => Ok(Value::Null),
            JsValue::BigInt(_) => Ok(Value::Null),
            JsValue::Object(obj) => {
                if obj.is_array() {
                    let arr = obj.as_array().unwrap();
                    let mut vec = Vec::new();
                    for i in 0..arr.len() {
                        let val = arr.get(i, &*context)?;
                        vec.push(Self::js_value_to_json(&val, &*context)?);
                    }
                    Ok(Value::Array(vec))
                } else {
                    let mut map = serde_json::Map::new();
                    for key in obj.get_property_names(&*context)? {
                        let key_str = key.to_string();
                        let val = obj.get(key, &*context)?;
                        map.insert(key_str, Self::js_value_to_json(&val, &*context)?);
                    }
                    Ok(Value::Object(map))
                }
            }
        }
    }
}

/// Extension API host
pub struct ExtensionApi {
    contexts: Arc<RwLock<HashMap<String, ExtensionContext>>>,
}

impl ExtensionApi {
    pub fn new() -> Self {
        Self {
            contexts: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    
    pub async fn register_extension(&self, extension_id: String, permissions: Vec<ExtensionPermission>) -> OxideResult<()> {
        let context = ExtensionContext::new(extension_id.clone(), permissions)?;
        self.contexts.write().await.insert(extension_id, context);
        Ok(())
    }
    
    pub async fn unregister_extension(&self, extension_id: &str) -> OxideResult<()> {
        self.contexts.write().await.remove(extension_id);
        Ok(())
    }
    
    pub async fn call(&self, extension_id: &str, method: &str, args: Value) -> OxideResult<Value> {
        let contexts = self.contexts.read().await;
        if let Some(context) = contexts.get(extension_id) {
            // Call method in extension context
            let script = format!("chrome.{}({})", method, serde_json::to_string(&args)?);
            context.execute_script(&script).await
        } else {
            Err(OxideError::Extension("Extension not found".into()))
        }
    }
    
    pub async fn inject_content_script(&self, extension_id: &str, tab_id: TabId, script: &str) -> OxideResult<()> {
        // Would inject into webview
        Ok(())
    }
}

use std::collections::HashMap;
use serde_json::Value;
use chrono::{DateTime, Utc};
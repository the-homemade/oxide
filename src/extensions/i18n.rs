//! Extension i18n: `_locales/<lang>/messages.json` and `__MSG_key__` substitution.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;

/// Loaded message catalog for one extension.
#[derive(Debug, Clone, Default)]
pub struct MessageCatalog {
    pub default_locale: Option<String>,
    /// locale -> key -> message
    locales: HashMap<String, HashMap<String, String>>,
}

impl MessageCatalog {
    pub fn load(ext_dir: &Path, default_locale: Option<&str>) -> Self {
        let mut catalog = Self {
            default_locale: default_locale.map(|s| s.to_string()),
            locales: HashMap::new(),
        };
        let locales_dir = ext_dir.join("_locales");
        let Ok(entries) = std::fs::read_dir(&locales_dir) else {
            return catalog;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(lang) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let messages_path = path.join("messages.json");
            if let Ok(map) = read_messages(&messages_path) {
                catalog.locales.insert(normalize_locale(lang), map);
            }
        }
        catalog
    }

    pub fn get_message(&self, key: &str, ui_lang: &str) -> Option<String> {
        let key = key.trim();
        if key.is_empty() {
            return None;
        }
        for locale in locale_fallback_chain(ui_lang, self.default_locale.as_deref()) {
            if let Some(map) = self.locales.get(&locale) {
                if let Some(msg) = map.get(key) {
                    return Some(msg.clone());
                }
            }
        }
        None
    }

    /// Replaces `__MSG_key__` placeholders. Unknown keys are left unchanged.
    pub fn substitute(&self, input: &str, ui_lang: &str) -> String {
        let mut out = String::with_capacity(input.len());
        let bytes = input.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if input[i..].starts_with("__MSG_") {
                if let Some(end) = input[i + 6..].find("__") {
                    let key = &input[i + 6..i + 6 + end];
                    if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '@')
                    {
                        if let Some(msg) = self.get_message(key, ui_lang) {
                            out.push_str(&msg);
                        } else {
                            out.push_str(&input[i..i + 6 + end + 2]);
                        }
                        i += 6 + end + 2;
                        continue;
                    }
                }
            }
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        out
    }

    pub fn messages_for_ui(&self, ui_lang: &str) -> HashMap<String, String> {
        let mut out = HashMap::new();
        for locale in locale_fallback_chain(ui_lang, self.default_locale.as_deref())
            .into_iter()
            .rev()
        {
            if let Some(map) = self.locales.get(&locale) {
                for (k, v) in map {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        out
    }
}

fn read_messages(path: &Path) -> Result<HashMap<String, String>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let raw = strip_bom(&raw);
    let value: Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let Some(obj) = value.as_object() else {
        return Err("messages.json must be an object".into());
    };
    let mut map = HashMap::new();
    for (k, v) in obj {
        if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
            map.insert(k.clone(), msg.to_string());
        }
    }
    Ok(map)
}

pub fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

fn normalize_locale(lang: &str) -> String {
    lang.replace('-', "_").to_ascii_lowercase()
}

fn locale_fallback_chain(ui_lang: &str, default_locale: Option<&str>) -> Vec<String> {
    let mut chain = Vec::new();
    let ui = normalize_locale(ui_lang);
    if !ui.is_empty() {
        chain.push(ui.clone());
        if let Some((base, _)) = ui.split_once('_') {
            chain.push(base.to_string());
        }
    }
    if let Some(def) = default_locale {
        let d = normalize_locale(def);
        if !chain.contains(&d) {
            chain.push(d.clone());
        }
        if let Some((base, _)) = d.split_once('_') {
            let b = base.to_string();
            if !chain.contains(&b) {
                chain.push(b);
            }
        }
    }
    if !chain.iter().any(|l| l == "en") {
        chain.push("en".into());
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn substitutes_messages_and_falls_back() {
        let dir = std::env::temp_dir().join(format!("oxide-i18n-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("_locales/en")).unwrap();
        fs::write(
            dir.join("_locales/en/messages.json"),
            r#"{ "extName": { "message": "Sample" }, "hello": { "message": "Hello" } }"#,
        )
        .unwrap();
        let cat = MessageCatalog::load(&dir, Some("en"));
        assert_eq!(cat.substitute("__MSG_extName__", "en_US"), "Sample");
        assert_eq!(cat.get_message("hello", "fr").as_deref(), Some("Hello"));
        assert_eq!(cat.substitute("keep __MSG_missing__", "en"), "keep __MSG_missing__");
        let _ = fs::remove_dir_all(&dir);
    }
}

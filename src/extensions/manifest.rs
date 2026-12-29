//! Unified MV2 / MV3 extension manifest parsing and permission allowlisting.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::i18n::{strip_bom, MessageCatalog};
use super::match_pattern::parse_match_pattern;

/// Largest `manifest.json` accepted.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Hard cap on bytes read from disk before rejecting a manifest.
pub const MAX_MANIFEST_READ_BYTES: usize = 2 * 1024 * 1024;

const ALLOWED_PERMISSIONS: &[&str] = &["storage", "activeTab", "tabs", "scripting"];
const DANGEROUS_PERMISSIONS: &[&str] = &[
    "nativeMessaging",
    "debugger",
    "proxy",
    "cookies",
    "webRequestBlocking",
    "webRequest",
    "declarativeNetRequest",
    "declarativeNetRequestFeedback",
    "history",
    "downloads",
    "management",
    "privacy",
    "clipboardRead",
    "clipboardWrite",
    "geolocation",
    "identity",
];

/// How the extension may run in private windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IncognitoMode {
    Spanning,
    Split,
    #[default]
    NotAllowed,
}

/// When a content script runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum RunAt {
    DocumentStart,
    #[default]
    DocumentEnd,
    DocumentIdle,
}

/// One content script declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentScriptDecl {
    pub matches: Vec<String>,
    #[serde(default)]
    pub exclude_matches: Vec<String>,
    #[serde(default)]
    pub include_globs: Vec<String>,
    #[serde(default)]
    pub exclude_globs: Vec<String>,
    #[serde(default)]
    pub js: Vec<String>,
    #[serde(default)]
    pub css: Vec<String>,
    #[serde(default)]
    pub run_at: RunAt,
    #[serde(default)]
    pub all_frames: bool,
}

/// Normalized extension manifest used by the rest of the engine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub manifest_version: u8,
    pub name: String,
    pub version: String,
    pub description: String,
    pub default_locale: Option<String>,
    pub gecko_id: Option<String>,
    pub permissions: Vec<String>,
    pub host_permissions: Vec<String>,
    pub unsupported_permissions: Vec<String>,
    pub content_scripts: Vec<ContentScriptDecl>,
    pub icons: Vec<(u32, String)>,
    pub action_popup: Option<String>,
    pub action_default_icon: Option<String>,
    pub action_default_title: Option<String>,
    pub incognito: IncognitoMode,
    pub raw: Value,
}

impl ExtensionManifest {
    pub fn has_permission(&self, name: &str) -> bool {
        self.permissions.iter().any(|p| p == name)
    }

    pub fn has_broad_hosts(&self) -> bool {
        !self.broad_host_patterns().is_empty()
    }

    /// Host patterns that should trigger the install confirmation prompt.
    pub fn broad_host_patterns(&self) -> Vec<String> {
        let mut out = Vec::new();
        for p in &self.host_permissions {
            if super::match_pattern::is_broad_host_pattern(p) && !out.contains(p) {
                out.push(p.clone());
            }
        }
        for cs in &self.content_scripts {
            for p in &cs.matches {
                if super::match_pattern::is_broad_host_pattern(p) && !out.contains(p) {
                    out.push(p.clone());
                }
            }
        }
        out
    }

    /// Icon paths for a display size, starting with the smallest icon that is
    /// at least twice that size. Remaining icons are fallbacks.
    pub fn icon_candidates(&self, display_size: u32) -> Vec<String> {
        let mut icons = self.icons.clone();
        if icons.is_empty() {
            let action = self.raw.get("action")
                .or_else(|| self.raw.get("browser_action"))
                .or_else(|| self.raw.get("page_action"));
            icons = parse_icons(action.and_then(|a| a.get("default_icon")));
            if icons.is_empty() {
                return self.action_default_icon.iter().cloned().collect();
            }
        }
        let target = display_size.saturating_mul(2);
        icons.sort_by_key(|(size, _)| {
            if *size >= target {
                (false, *size)
            } else {
                (true, u32::MAX - *size)
            }
        });
        icons.into_iter().map(|(_, path)| path).collect()
    }
}

/// Reads and normalizes `manifest.json` from an extracted extension directory.
pub fn load_manifest(ext_dir: &Path) -> Result<ExtensionManifest, String> {
    let path = ext_dir.join("manifest.json");
    let file = std::fs::File::open(&path).map_err(|e| format!("manifest.json: {e}"))?;
    let mut limited = std::io::Read::take(file, (MAX_MANIFEST_READ_BYTES as u64) + 1);
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut limited, &mut bytes).map_err(|e| format!("manifest.json: {e}"))?;
    if bytes.len() > MAX_MANIFEST_READ_BYTES {
        return Err("manifest.json read exceeded 2 MiB".into());
    }
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err("manifest.json is larger than 256 KiB".into());
    }
    let text = String::from_utf8(bytes).map_err(|_| "manifest.json is not UTF-8".to_string())?;
    parse_manifest_str(strip_bom(&text), ext_dir)
}

pub fn parse_manifest_str(text: &str, ext_dir: &Path) -> Result<ExtensionManifest, String> {
    let raw: Value = serde_json::from_str(text).map_err(|e| format!("invalid manifest.json: {e}"))?;
    let obj = raw
        .as_object()
        .ok_or_else(|| "manifest.json must be an object".to_string())?;

    let manifest_version = obj
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| "manifest_version is required".to_string())?;
    if manifest_version != 2 && manifest_version != 3 {
        return Err("manifest_version must be 2 or 3".into());
    }
    let manifest_version = manifest_version as u8;

    let default_locale = obj
        .get("default_locale")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let catalog = MessageCatalog::load(ext_dir, default_locale.as_deref());
    let ui_lang = "en";

    let name = required_string(obj, "name")?;
    let name = catalog.substitute(&name, ui_lang);
    let version = required_string(obj, "version")?;
    let description = obj
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| catalog.substitute(s, ui_lang))
        .unwrap_or_default();

    let gecko_id = gecko_id_from(obj);

    let mut api_perms = BTreeSet::new();
    let mut host_perms = BTreeSet::new();
    let mut unsupported = BTreeSet::new();

    if let Some(list) = obj.get("permissions").and_then(|v| v.as_array()) {
        for item in list {
            let Some(p) = item.as_str() else { continue };
            classify_permission(p, manifest_version, &mut api_perms, &mut host_perms, &mut unsupported);
        }
    }
    if manifest_version == 3 {
        if let Some(list) = obj.get("host_permissions").and_then(|v| v.as_array()) {
            for item in list {
                let Some(p) = item.as_str() else { continue };
                if parse_match_pattern(p).is_some() || p == "<all_urls>" {
                    host_perms.insert(p.to_string());
                } else {
                    unsupported.insert(p.to_string());
                }
            }
        }
        if let Some(list) = obj.get("optional_host_permissions").and_then(|v| v.as_array()) {
            for item in list {
                if let Some(p) = item.as_str() {
                    unsupported.insert(format!("optional:{p}"));
                }
            }
        }
    }

    let content_scripts = parse_content_scripts(obj.get("content_scripts"))?;
    for cs in &content_scripts {
        for m in &cs.matches {
            if parse_match_pattern(m).is_none() {
                return Err(format!("invalid content script match pattern: {m}"));
            }
        }
    }

    let icons = parse_icons(obj.get("icons"));
    let (action_popup, action_default_icon, action_default_title) = parse_action(obj);

    let incognito = match obj.get("incognito").and_then(|v| v.as_str()) {
        Some("spanning") => IncognitoMode::Spanning,
        Some("split") => IncognitoMode::Split,
        Some("not_allowed") => IncognitoMode::NotAllowed,
        _ => IncognitoMode::Spanning,
    };

    Ok(ExtensionManifest {
        manifest_version,
        name,
        version,
        description,
        default_locale,
        gecko_id,
        permissions: api_perms.into_iter().collect(),
        host_permissions: host_perms.into_iter().collect(),
        unsupported_permissions: unsupported.into_iter().collect(),
        content_scripts,
        icons,
        action_popup,
        action_default_icon,
        action_default_title,
        incognito,
        raw,
    })
}

fn required_string(obj: &serde_json::Map<String, Value>, key: &str) -> Result<String, String> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{key} is required"))
}

fn gecko_id_from(obj: &serde_json::Map<String, Value>) -> Option<String> {
    obj.get("browser_specific_settings")
        .and_then(|v| v.get("gecko"))
        .and_then(|v| v.get("id"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            obj.get("applications")
                .and_then(|v| v.get("gecko"))
                .and_then(|v| v.get("id"))
                .and_then(|v| v.as_str())
        })
        .map(|s| s.to_string())
}

fn classify_permission(
    p: &str,
    manifest_version: u8,
    api: &mut BTreeSet<String>,
    hosts: &mut BTreeSet<String>,
    unsupported: &mut BTreeSet<String>,
) {
    if ALLOWED_PERMISSIONS.contains(&p) {
        api.insert(p.to_string());
        return;
    }
    if parse_match_pattern(p).is_some() || p == "<all_urls>" {
        // MV2 stores host patterns in `permissions`.
        if manifest_version == 2 || parse_match_pattern(p).is_some() {
            hosts.insert(p.to_string());
        }
        return;
    }
    if DANGEROUS_PERMISSIONS.contains(&p) || !p.is_empty() {
        unsupported.insert(p.to_string());
        tracing::warn!(permission = p, "ignoring unsupported extension permission");
    }
}

/// True for match patterns using the `file:` scheme (case-insensitive).
fn is_file_scheme_pattern(pattern: &str) -> bool {
    pattern
        .trim()
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
}

fn parse_content_scripts(value: Option<&Value>) -> Result<Vec<ContentScriptDecl>, String> {
    let Some(arr) = value.and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        let matches = string_list(item.get("matches"));
        if matches.is_empty() {
            return Err("content_scripts.matches is required".into());
        }
        // Oxide never injects into `file://` pages, so drop `file://` match
        // patterns (e.g. uBlock Origin lists `file://*/*`) instead of
        // rejecting the whole extension. Other unsupported or malformed
        // patterns are still rejected below.
        let matches: Vec<String> = matches
            .into_iter()
            .filter(|m| !is_file_scheme_pattern(m))
            .collect();
        if matches.is_empty() {
            continue;
        }
        let run_at = match item.get("run_at").and_then(|v| v.as_str()) {
            Some("document_start") => RunAt::DocumentStart,
            Some("document_idle") => RunAt::DocumentIdle,
            _ => RunAt::DocumentEnd,
        };
        out.push(ContentScriptDecl {
            matches,
            exclude_matches: string_list(item.get("exclude_matches"))
                .into_iter()
                .filter(|m| !is_file_scheme_pattern(m))
                .collect(),
            include_globs: string_list(item.get("include_globs")),
            exclude_globs: string_list(item.get("exclude_globs")),
            js: string_list(item.get("js"))
                .into_iter()
                .map(normalize_manifest_path)
                .collect(),
            css: string_list(item.get("css"))
                .into_iter()
                .map(normalize_manifest_path)
                .collect(),
            run_at,
            all_frames: item.get("all_frames").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    Ok(out)
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_icons(value: Option<&Value>) -> Vec<(u32, String)> {
    let Some(obj) = value.and_then(|v| v.as_object()) else {
        return Vec::new();
    };
    let mut icons = Vec::new();
    for (k, v) in obj {
        if let (Ok(size), Some(path)) = (k.parse::<u32>(), v.as_str()) {
            icons.push((size, normalize_manifest_path(path.to_string())));
        }
    }
    icons.sort_by_key(|(s, _)| *s);
    icons
}

fn parse_action(obj: &serde_json::Map<String, Value>) -> (Option<String>, Option<String>, Option<String>) {
    let action = obj
        .get("action")
        .or_else(|| obj.get("browser_action"))
        .or_else(|| obj.get("page_action"));
    let Some(action) = action.and_then(|v| v.as_object()) else {
        return (None, None, None);
    };
    let popup = action
        .get("default_popup")
        .and_then(|v| v.as_str())
        .map(|s| normalize_manifest_path(s.to_string()));
    let title = action
        .get("default_title")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let icon = match action.get("default_icon") {
        Some(Value::String(s)) => Some(normalize_manifest_path(s.clone())),
        Some(Value::Object(map)) => map
            .iter()
            .filter_map(|(k, v)| Some((k.parse::<u32>().ok()?, v.as_str()?.to_string())))
            .max_by_key(|(s, _)| *s)
            .map(|(_, p)| normalize_manifest_path(p)),
        _ => None,
    };
    (popup, icon, title)
}

/// Normalizes a manifest-declared file path. WebExtension manifests may write
/// extension-root-relative paths with a single leading `/` (e.g. uBlock
/// Origin's `/js/vapi.js`); strip at most one leading `/`. Paths that are
/// still unsafe afterwards (`//etc/passwd` -> `/etc/passwd`, `/../x`, `/`)
/// are returned unchanged so validation rejects them as before.
pub fn normalize_extension_relpath(raw: &str) -> Option<String> {
    let rest = match raw.strip_prefix('/') {
        Some(rest) if !rest.starts_with('/') => rest,
        _ => raw,
    };
    if is_safe_extension_relpath(rest) {
        Some(rest.to_string())
    } else {
        None
    }
}

fn normalize_manifest_path(raw: String) -> String {
    normalize_extension_relpath(&raw).unwrap_or(raw)
}

/// True when a relative extension path stays inside the extension root.
pub fn is_safe_extension_relpath(rel: &str) -> bool {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return false;
    }
    if rel.starts_with('/') || rel.starts_with('\\') {
        return false;
    }
    if rel.len() >= 2 && rel.as_bytes()[1] == b':' {
        return false;
    }
    let path = Path::new(rel);
    path.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oxide-man-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_mv3_and_splits_permissions() {
        let dir = temp_dir("mv3");
        let json = r#"{
            "manifest_version": 3,
            "name": "MV3",
            "version": "1.0",
            "permissions": ["storage", "nativeMessaging", "tabs"],
            "host_permissions": ["https://example.com/*", "<all_urls>"],
            "action": { "default_popup": "popup.html" },
            "content_scripts": [{ "matches": ["https://example.com/*"], "js": ["cs.js"] }]
        }"#;
        fs::write(dir.join("manifest.json"), json).unwrap();
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.manifest_version, 3);
        assert!(m.has_permission("storage"));
        assert!(m.has_permission("tabs"));
        assert!(m.unsupported_permissions.iter().any(|p| p == "nativeMessaging"));
        assert!(m.host_permissions.iter().any(|p| p == "<all_urls>"));
        assert_eq!(m.action_popup.as_deref(), Some("popup.html"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_mv2_host_patterns_from_permissions() {
        let dir = temp_dir("mv2");
        let json = r#"{
            "manifest_version": 2,
            "name": "MV2",
            "version": "0.1",
            "permissions": ["storage", "https://*.example.com/*", "debugger"],
            "browser_action": { "default_popup": "popup.html" },
            "browser_specific_settings": { "gecko": { "id": "mv2@example" } }
        }"#;
        fs::write(dir.join("manifest.json"), json).unwrap();
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.manifest_version, 2);
        assert_eq!(m.gecko_id.as_deref(), Some("mv2@example"));
        assert!(m.host_permissions.iter().any(|p| p.contains("example.com")));
        assert!(m.unsupported_permissions.iter().any(|p| p == "debugger"));
        assert_eq!(m.action_popup.as_deref(), Some("popup.html"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strips_utf8_bom() {
        let dir = temp_dir("bom");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"manifest_version":3,"name":"Bom","version":"1"}"#);
        fs::write(dir.join("manifest.json"), bytes).unwrap();
        let m = load_manifest(&dir).unwrap();
        assert_eq!(m.name, "Bom");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_script_all_urls_is_broad() {
        let dir = temp_dir("broad-cs");
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Broad","version":"1","content_scripts":[{"matches":["<all_urls>"],"js":["cs.js"]}]}"#,
        )
        .unwrap();
        fs::write(dir.join("cs.js"), "").unwrap();
        let m = load_manifest(&dir).unwrap();
        assert!(m.has_broad_hosts());
        assert!(m.broad_host_patterns().iter().any(|p| p == "<all_urls>"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_oversized_manifest_read() {
        let dir = temp_dir("huge-man");
        let mut bytes = br#"{"manifest_version":3,"name":"H","version":"1","pad":""#.to_vec();
        bytes.extend(std::iter::repeat_n(b'a', MAX_MANIFEST_BYTES + 8));
        bytes.extend_from_slice(br#""}"#);
        fs::write(dir.join("manifest.json"), bytes).unwrap();
        assert!(load_manifest(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_scheme_content_script_matches_are_skipped() {
        let dir = temp_dir("file-cs");
        let m = parse_manifest_str(
            r#"{"manifest_version":2,"name":"uBO-like","version":"1","content_scripts":[
                {"matches":["http://*/*","https://*/*","file://*/*"],"exclude_matches":["FILE://*/secret*","https://example.com/*"],"js":["cs.js"]},
                {"matches":["file://*/*"],"js":["only-file.js"]}
            ]}"#,
            &dir,
        )
        .unwrap();
        assert_eq!(m.content_scripts.len(), 1, "file-only entry is skipped");
        assert_eq!(m.content_scripts[0].matches, vec!["http://*/*", "https://*/*"]);
        assert_eq!(m.content_scripts[0].exclude_matches, vec!["https://example.com/*"]);
        assert!(super::super::match_pattern::parse_match_pattern("file://*/*").is_none());
        assert!(!super::super::match_pattern::content_script_matches(
            "file:///tmp/x.html",
            &m.content_scripts[0].matches,
            &m.content_scripts[0].exclude_matches,
            &[],
            &[],
        ));
        // Genuinely malformed or unsupported patterns are still rejected.
        for bad in ["not-a-pattern", "javascript:*", "ftp://*/*"] {
            let json = format!(
                r#"{{"manifest_version":2,"name":"Bad","version":"1","content_scripts":[{{"matches":["https://*/*","{bad}"],"js":["cs.js"]}}]}}"#
            );
            assert!(parse_manifest_str(&json, &dir).is_err(), "{bad} should be rejected");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn selects_smallest_icon_at_twice_display_size() {
        let dir = temp_dir("icon-selection");
        let parse = |json: &str| parse_manifest_str(json, &dir).unwrap();
        let m = parse(r#"{"manifest_version":3,"name":"Icons","version":"1",
            "icons":{"128":"128.png","48":"48.png","16":"16.png","32":"32.png"}}"#);
        assert_eq!(m.icon_candidates(16)[0], "32.png");
        assert_eq!(m.icon_candidates(20), vec!["48.png", "128.png", "32.png", "16.png"]);
        assert_eq!(m.icon_candidates(32)[0], "128.png");

        let small = parse(r#"{"manifest_version":3,"name":"Icons","version":"1",
            "icons":{"16":"16.png","48":"48.png"}}"#);
        assert_eq!(small.icon_candidates(32)[0], "48.png");

        let action = parse(r#"{"manifest_version":2,"name":"Icons","version":"1",
            "browser_action":{"default_icon":{"19":"/19.png","48":"/48.png","128":"/128.png"}}}"#);
        assert_eq!(action.icon_candidates(20)[0], "48.png");
        assert_eq!(action.icon_candidates(32)[0], "128.png");

        let single = parse(r#"{"manifest_version":3,"name":"Icons","version":"1",
            "action":{"default_icon":"icon.svg"}}"#);
        assert_eq!(single.icon_candidates(20), vec!["icon.svg"]);
        let none = parse(r#"{"manifest_version":3,"name":"Icons","version":"1"}"#);
        assert!(none.icon_candidates(20).is_empty());
    }

    #[test]
    fn rejects_unsafe_relpaths() {
        assert!(is_safe_extension_relpath("popup.html"));
        assert!(is_safe_extension_relpath("js/app.js"));
        assert!(!is_safe_extension_relpath("../secret"));
        assert!(!is_safe_extension_relpath("/etc/passwd"));
        assert!(!is_safe_extension_relpath("foo\\bar"));
    }

    #[test]
    fn leading_slash_manifest_paths_are_root_relative() {
        assert_eq!(normalize_extension_relpath("/js/vapi.js").as_deref(), Some("js/vapi.js"));
        assert_eq!(normalize_extension_relpath("js/vapi.js").as_deref(), Some("js/vapi.js"));
        for bad in ["//etc/passwd", "/../etc/passwd", "/", "", "\\js\\vapi.js", "C:/foo.js", "/C:/foo.js"] {
            assert!(normalize_extension_relpath(bad).is_none(), "{bad:?} should be rejected");
        }

        let dir = temp_dir("lead-slash");
        fs::create_dir_all(dir.join("js")).unwrap();
        fs::create_dir_all(dir.join("img")).unwrap();
        for f in ["js/vapi.js", "js/contentscript.css", "img/icon.png", "popup.html"] {
            fs::write(dir.join(f), "").unwrap();
        }
        let m = parse_manifest_str(
            r#"{"manifest_version":2,"name":"uBO-like","version":"1",
                "icons":{"16":"/img/icon.png"},
                "browser_action":{"default_popup":"/popup.html","default_icon":"/img/icon.png"},
                "content_scripts":[{"matches":["http://*/*","https://*/*","file://*/*"],
                    "js":["/js/vapi.js"],"css":["/js/contentscript.css"]}]}"#,
            &dir,
        )
        .unwrap();
        assert_eq!(m.content_scripts[0].js, vec!["js/vapi.js"]);
        assert_eq!(m.content_scripts[0].css, vec!["js/contentscript.css"]);
        assert_eq!(m.action_popup.as_deref(), Some("popup.html"));
        assert_eq!(m.action_default_icon.as_deref(), Some("img/icon.png"));
        assert_eq!(m.icons[0].1, "img/icon.png");
        super::super::package::validate_referenced_files(&dir, &m).unwrap();

        for bad in ["//etc/passwd", "/../etc/passwd", "/", "\\js\\vapi.js", "C:/foo.js"] {
            let json = serde_json::json!({
                "manifest_version": 2, "name": "Bad", "version": "1",
                "content_scripts": [{"matches": ["https://*/*"], "js": [bad]}]
            })
            .to_string();
            let m = parse_manifest_str(&json, &dir).unwrap();
            assert!(
                super::super::package::validate_referenced_files(&dir, &m).is_err(),
                "{bad:?} should be rejected"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }
}

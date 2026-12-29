//! Builds safe CSS + JS injection payloads for matching `http(s)` pages.

use serde_json::json;

use super::manifest::{ContentScriptDecl, RunAt};
use super::match_pattern::content_script_matches;
use super::package::read_inside;
use super::ExtensionRecord;

/// CSS + JS to evaluate after a page finishes loading.
#[derive(Debug, Clone, Default)]
pub struct PageInjections {
    pub scripts: Vec<String>,
}

/// Builds `document_start` initialization scripts for a tab webview.
pub fn document_start_scripts(records: &[ExtensionRecord], private: bool) -> Vec<String> {
    let mut out = Vec::new();
    for rec in records {
        if !rec.active_in(private) {
            continue;
        }
        for cs in &rec.manifest.content_scripts {
            if cs.run_at != RunAt::DocumentStart {
                continue;
            }
            if let Ok(js) = build_guarded_script(rec, cs, true) {
                out.push(js);
            }
        }
    }
    out
}

/// Builds CSS/JS injections for `document_end` and `document_idle`.
pub fn page_load_injections(records: &[ExtensionRecord], url: &str, private: bool) -> PageInjections {
    let mut scripts = Vec::new();
    if !super::match_pattern::is_injectable_url(url) {
        return PageInjections { scripts };
    }
    for rec in records {
        if !rec.active_in(private) {
            continue;
        }
        for cs in &rec.manifest.content_scripts {
            if cs.run_at == RunAt::DocumentStart {
                continue;
            }
            if !content_script_matches(
                url,
                &cs.matches,
                &cs.exclude_matches,
                &cs.include_globs,
                &cs.exclude_globs,
            ) {
                continue;
            }
            if let Ok(css) = build_css_injection(rec, cs) {
                if !css.is_empty() {
                    scripts.push(css);
                }
            }
            if let Ok(js) = build_content_script(rec, cs, false) {
                scripts.push(js);
            }
        }
    }
    PageInjections { scripts }
}

fn build_guarded_script(
    rec: &ExtensionRecord,
    cs: &ContentScriptDecl,
    document_start: bool,
) -> Result<String, String> {
    let mut inner = String::new();
    if document_start {
        if let Ok(css) = build_css_injection(rec, cs) {
            inner.push_str(&css);
        }
    }
    inner.push_str(&build_content_script(rec, cs, document_start)?);
    let matches = serde_json::to_string(&cs.matches).unwrap_or_else(|_| "[]".into());
    let exclude = serde_json::to_string(&cs.exclude_matches).unwrap_or_else(|_| "[]".into());
    let include_globs = serde_json::to_string(&cs.include_globs).unwrap_or_else(|_| "[]".into());
    let exclude_globs = serde_json::to_string(&cs.exclude_globs).unwrap_or_else(|_| "[]".into());
    let all_frames = if cs.all_frames { "true" } else { "false" };
    Ok(format!(
        r#"(function(){{
  try {{
    var href = String(window.location.href || "");
    if (!/^https?:/i.test(href)) return;
    try {{
      var host = String((new URL(href)).hostname || "").toLowerCase();
      if (host === "oxide.localhost" || host === "oxide-ext" || host.indexOf("oxide-ext.") === 0) return;
    }} catch (e) {{ return; }}
    if (!{all_frames} && window !== window.top) return;
    if (!matchUrl(href, {matches}, {exclude}, {include_globs}, {exclude_globs})) return;
    {inner}
  }} catch (e) {{}}
  function globMatch(pat, text) {{
    pat = String(pat); text = String(text);
    var pi = 0, ti = 0, star = -1, mark = 0;
    while (ti < text.length) {{
      if (pi < pat.length && (pat.charAt(pi) === text.charAt(ti) || pat.charAt(pi) === "?")) {{ pi++; ti++; }}
      else if (pi < pat.length && pat.charAt(pi) === "*") {{ star = pi; mark = ti; pi++; }}
      else if (star !== -1) {{ pi = star + 1; mark++; ti = mark; }}
      else return false;
    }}
    while (pi < pat.length && pat.charAt(pi) === "*") pi++;
    return pi === pat.length;
  }}
  function parsePat(raw) {{
    if (raw === "<all_urls>") return {{ all: true }};
    var i = raw.indexOf("://");
    if (i < 0) return null;
    var scheme = raw.slice(0, i);
    if (scheme !== "*" && scheme !== "http" && scheme !== "https") return null;
    var rest = raw.slice(i + 3);
    var slash = rest.indexOf("/");
    var host = slash < 0 ? rest : rest.slice(0, slash);
    var path = slash < 0 ? "/*" : rest.slice(slash);
    return {{ scheme: scheme, host: host, path: path }};
  }}
  function hostOk(pat, host) {{
    host = String(host || "").toLowerCase();
    if (pat === "*") return !!host;
    if (pat.indexOf("*.") === 0) {{
      var base = pat.slice(2).toLowerCase();
      return host === base || host.slice(-(base.length + 1)) === "." + base;
    }}
    return host === String(pat).toLowerCase();
  }}
  function oneMatch(raw, href) {{
    var p = parsePat(raw);
    if (!p) return false;
    try {{
      var u = new URL(href);
      if (u.protocol !== "http:" && u.protocol !== "https:") return false;
      var hostName = String(u.hostname || "").toLowerCase();
      if (hostName === "oxide.localhost" || hostName === "oxide-ext" || hostName.indexOf("oxide-ext.") === 0) return false;
      if (p.all) return true;
      if (p.scheme !== "*" && u.protocol !== p.scheme + ":") return false;
      if (!hostOk(p.host, u.hostname)) return false;
      return globMatch(p.path, u.pathname || "/");
    }} catch (e) {{ return false; }}
  }}
  function matchUrl(href, matches, exclude, includeGlobs, excludeGlobs) {{
    var ok = false;
    for (var i = 0; i < matches.length; i++) if (oneMatch(matches[i], href)) ok = true;
    if (!ok) return false;
    for (var j = 0; j < exclude.length; j++) if (oneMatch(exclude[j], href)) return false;
    if (includeGlobs.length) {{
      var g = false;
      for (var k = 0; k < includeGlobs.length; k++) if (globMatch(includeGlobs[k], href)) g = true;
      if (!g) return false;
    }}
    for (var n = 0; n < excludeGlobs.length; n++) if (globMatch(excludeGlobs[n], href)) return false;
    return true;
  }}
}})();"#
    ))
}

fn build_css_injection(rec: &ExtensionRecord, cs: &ContentScriptDecl) -> Result<String, String> {
    let mut css = String::new();
    for rel in &cs.css {
        let bytes = read_inside(&rec.install_path, rel)?;
        css.push_str(&String::from_utf8_lossy(&bytes));
        css.push('\n');
    }
    if css.trim().is_empty() {
        return Ok(String::new());
    }
    let css_json = serde_json::to_string(&css)
        .unwrap_or_else(|_| "\"\"".into())
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let id_json = serde_json::to_string(&rec.id).unwrap_or_else(|_| "\"\"".into());
    Ok(format!(
        "(function(){{var c={css_json};var s=document.createElement('style');\
s.setAttribute('data-oxide-ext',{id_json});s.textContent=c;\
(document.head||document.documentElement).appendChild(s);}})();"
    ))
}

fn build_content_script(
    rec: &ExtensionRecord,
    cs: &ContentScriptDecl,
    _document_start: bool,
) -> Result<String, String> {
    let mut body = String::new();
    body.push_str(&content_api_shim(rec));
    body.push_str("const browser = api;\nconst chrome = api;\n");
    for rel in &cs.js {
        let bytes = read_inside(&rec.install_path, rel)?;
        body.push_str(&String::from_utf8_lossy(&bytes));
        body.push('\n');
    }
    let idle = cs.run_at == RunAt::DocumentIdle;
    let wrapped = format!("(function(){{ \"use strict\";\n{body}\n}})();");
    if idle {
        Ok(format!(
            "(function(){{var run=function(){{{wrapped}}};\
if(document.readyState==='complete'){{setTimeout(run,0);}}\
else{{window.addEventListener('load',function(){{setTimeout(run,0);}});}}}})();"
        ))
    } else {
        Ok(wrapped)
    }
}

/// Builds the content-script API object. Callers must lexically bind `browser`/`chrome`.
/// This never assigns `window.browser` or `window.chrome`.
pub fn content_api_shim(rec: &ExtensionRecord) -> String {
    let empty = serde_json::Map::new();
    let (local, sync) = if rec.manifest.has_permission("storage") {
        (&rec.storage_local, &rec.storage_sync)
    } else {
        (&empty, &empty)
    };
    let payload = json!({
        "id": rec.id,
        "manifest": rec.manifest.raw,
        "messages": rec.messages,
        "local": local,
        "sync": sync,
        "uiLanguage": rec.ui_language,
    });
    let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    format!(
        r#"var P = {json};
  function clone(v) {{ try {{ return JSON.parse(JSON.stringify(v)); }} catch (e) {{ return v; }} }}
  function pick(store, keys) {{
    store = store || {{}};
    if (keys == null) return clone(store);
    if (typeof keys === "string") {{
      var o = {{}}; if (Object.prototype.hasOwnProperty.call(store, keys)) o[keys] = clone(store[keys]); return o;
    }}
    if (Array.isArray(keys)) {{
      var a = {{}}; keys.forEach(function(k){{ if (Object.prototype.hasOwnProperty.call(store, k)) a[k] = clone(store[k]); }}); return a;
    }}
    if (typeof keys === "object") {{
      var d = clone(keys);
      Object.keys(keys).forEach(function(k){{ if (Object.prototype.hasOwnProperty.call(store, k)) d[k] = clone(store[k]); }});
      return d;
    }}
    return clone(store);
  }}
  function storageArea(data) {{
    return {{
      get: function(keys, cb) {{
        if (typeof keys === "function") {{ cb = keys; keys = null; }}
        var result = pick(data, keys);
        if (typeof cb === "function") {{ try {{ cb(result); }} catch (e) {{}} }}
        return Promise.resolve(result);
      }}
    }};
  }}
  function getMessage(key, subs) {{
    var msg = (P.messages && P.messages[key]) || "";
    if (!subs) return msg;
    var arr = Array.isArray(subs) ? subs : [subs];
    arr.forEach(function(s, i) {{ msg = msg.split("$" + (i + 1)).join(String(s)); }});
    return msg;
  }}
  var runtime = {{
    id: P.id,
    getManifest: function() {{ return clone(P.manifest); }},
    getURL: function(path) {{
      path = String(path || "").replace(/^\/+/, "");
      return "oxide-ext://" + P.id + "/" + path;
    }},
    lastError: undefined
  }};
  var i18n = {{
    getMessage: getMessage,
    getUILanguage: function() {{ return P.uiLanguage || "en"; }}
  }};
  var storage = {{ local: storageArea(P.local), sync: storageArea(P.sync) }};
  var api = {{ runtime: runtime, i18n: i18n, storage: storage }};
"#
    )
}

/// Shared popup API shim. `ext_id` is informational; Rust binds the real id.
pub fn popup_api_shim(rec: &ExtensionRecord) -> String {
    let payload = json!({
        "id": rec.id,
        "manifest": rec.manifest.raw,
        "messages": rec.messages,
        "uiLanguage": rec.ui_language,
        "permissions": rec.manifest.permissions,
    });
    let json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    format!(
        r#"(function(){{
  var P = {json};
  var pending = {{}};
  var nextId = 1;
  var lastError = undefined;
  var changeListeners = [];
  function send(cmd, fields) {{
    fields = fields || {{}};
    var id = String(nextId++);
    fields.cmd = cmd;
    fields.request_id = id;
    return new Promise(function(resolve, reject) {{
      pending[id] = {{ resolve: resolve, reject: reject }};
      try {{ window.ipc.postMessage(JSON.stringify(fields)); }}
      catch (e) {{ delete pending[id]; reject(e); }}
    }});
  }}
  window.__OXIDE_EXT_REPLY__ = function(id, result, error) {{
    var p = pending[id];
    if (!p) return;
    delete pending[id];
    if (error) {{ lastError = {{ message: String(error) }}; p.reject(new Error(String(error))); }}
    else {{ lastError = undefined; p.resolve(result); }}
  }};
  window.__OXIDE_EXT_STORAGE_CHANGED__ = function(changes, area) {{
    changeListeners.forEach(function(fn) {{ try {{ fn(changes, area); }} catch (e) {{}} }});
  }};
  function withCb(promise, cb) {{
    if (typeof cb === "function") {{
      promise.then(function(v) {{ lastError = undefined; cb(v); }}, function(err) {{ lastError = {{ message: String(err && err.message || err) }}; cb(); }});
    }}
    return promise;
  }}
  function storageArea(area) {{
    return {{
      get: function(keys, cb) {{
        if (typeof keys === "function") {{ cb = keys; keys = null; }}
        return withCb(send("StorageGet", {{ area: area, keys: keys }}), cb);
      }},
      set: function(items, cb) {{ return withCb(send("StorageSet", {{ area: area, items: items || {{}} }}), cb); }},
      remove: function(keys, cb) {{
        if (typeof keys === "string") keys = [keys];
        return withCb(send("StorageRemove", {{ area: area, keys: keys || [] }}), cb);
      }},
      clear: function(cb) {{ return withCb(send("StorageClear", {{ area: area }}), cb); }},
      getBytesInUse: function(keys, cb) {{
        if (typeof keys === "function") {{ cb = keys; keys = null; }}
        return withCb(send("StorageBytesInUse", {{ area: area, keys: keys }}), cb);
      }}
    }};
  }}
  function getMessage(key, subs) {{
    var msg = (P.messages && P.messages[key]) || "";
    if (!subs) return msg;
    var arr = Array.isArray(subs) ? subs : [subs];
    arr.forEach(function(s, i) {{ msg = msg.split("$" + (i + 1)).join(String(s)); }});
    return msg;
  }}
  var runtime = {{
    id: P.id,
    get lastError() {{ return lastError; }},
    getManifest: function() {{ return JSON.parse(JSON.stringify(P.manifest)); }},
    getURL: function(path) {{
      path = String(path || "").replace(/^\/+/, "");
      return "oxide-ext://" + P.id + "/" + path;
    }}
  }};
  var i18n = {{ getMessage: getMessage, getUILanguage: function() {{ return P.uiLanguage || "en"; }} }};
  var storage = {{
    local: storageArea("local"),
    sync: storageArea("sync"),
    onChanged: {{ addListener: function(fn) {{ if (typeof fn === "function") changeListeners.push(fn); }} }}
  }};
  var tabs = {{
    query: function(query, cb) {{
      if (typeof query === "function") {{ cb = query; query = {{}}; }}
      return withCb(send("TabsQuery", {{ query: query || {{}} }}), cb);
    }},
    create: function(props, cb) {{
      props = props || {{}};
      return withCb(send("TabsCreate", {{ url: String(props.url || "") }}), cb);
    }}
  }};
  var action = {{
    setBadgeText: function(details, cb) {{
      details = details || {{}};
      var payload = {{ color: details.color == null ? null : details.color }};
      if (Object.prototype.hasOwnProperty.call(details, "text")) payload.text = details.text == null ? "" : String(details.text);
      return withCb(send("ActionSetBadge", payload), cb);
    }},
    setBadgeBackgroundColor: function(details, cb) {{
      details = details || {{}};
      return withCb(send("ActionSetBadge", {{ color: details.color == null ? null : details.color }}), cb);
    }}
  }};
  var api = {{ runtime: runtime, i18n: i18n, storage: storage, tabs: tabs, action: action, browserAction: action }};
  try {{ window.browser = api; }} catch (e) {{}}
  try {{
    if (window.chrome && typeof window.chrome === "object") {{
      window.chrome.runtime = Object.assign(window.chrome.runtime || {{}}, runtime);
      window.chrome.i18n = Object.assign(window.chrome.i18n || {{}}, i18n);
      window.chrome.storage = storage;
      window.chrome.tabs = tabs;
      window.chrome.action = action;
      window.chrome.browserAction = action;
    }} else {{
      window.chrome = api;
    }}
  }} catch (e) {{}}
  function reportSize() {{
    try {{
      var w = Math.max(document.documentElement.scrollWidth, document.body ? document.body.scrollWidth : 0, 200);
      var h = Math.max(document.documentElement.scrollHeight, document.body ? document.body.scrollHeight : 0, 100);
      window.ipc.postMessage(JSON.stringify({{ cmd: "PopupResize", width: w, height: h }}));
    }} catch (e) {{}}
  }}
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", reportSize);
  else reportSize();
  window.addEventListener("load", reportSize);
}})();
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::manifest::parse_manifest_str;
    use std::fs;

    #[test]
    fn css_injection_escapes_and_js_is_wrapped() {
        let dir = std::env::temp_dir().join(format!("oxide-inj-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"I","version":"1","content_scripts":[{"matches":["https://example.com/*"],"js":["cs.js"],"css":["cs.css"]}]}"#,
        )
        .unwrap();
        fs::write(dir.join("cs.js"), "window.__sample = 1;").unwrap();
        fs::write(dir.join("cs.css"), "body{color:red}</style><script>alert(1)</script>").unwrap();
        let manifest = parse_manifest_str(
            &fs::read_to_string(dir.join("manifest.json")).unwrap(),
            &dir,
        )
        .unwrap();
        let rec = ExtensionRecord {
            id: "abc123".into(),
            source: crate::extensions::ExtensionSource::Unpacked,
            enabled: true,
            pinned: false,
            allow_private: false,
            install_path: dir.clone(),
            manifest,
            messages: serde_json::Map::new(),
            storage_local: serde_json::Map::new(),
            storage_sync: serde_json::Map::new(),
            ui_language: "en".into(),
            badge_text: String::new(),
            badge_color: None,
            icon_data_url: None,
            icon_sources: Default::default(),
        };
        let inj = page_load_injections(std::slice::from_ref(&rec), "https://example.com/x", false);
        assert!(inj.scripts.iter().any(|s| s.contains("data-oxide-ext")));
        assert!(inj.scripts.iter().any(|s| s.contains("use strict")));
        assert!(inj.scripts.iter().any(|s| s.contains("const chrome = api")));
        assert!(inj.scripts.iter().any(|s| s.contains("const browser = api")));
        assert!(!inj.scripts.iter().any(|s| s.contains("window.browser = api")));
        assert!(!inj.scripts.iter().any(|s| s.contains("window.chrome = api")));
        assert!(!inj.scripts.iter().any(|s| s.contains("</style><script>")));
        let blocked = page_load_injections(std::slice::from_ref(&rec), "oxide://settings", false);
        assert!(blocked.scripts.is_empty());
        let mapped = page_load_injections(std::slice::from_ref(&rec), "http://oxide.localhost/ui/index.html", false);
        assert!(mapped.scripts.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_shim_is_lexical_and_omits_storage_without_permission() {
        let dir = std::env::temp_dir().join(format!("oxide-inj-shim-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("manifest.json"),
            r#"{"manifest_version":3,"name":"I","version":"1","content_scripts":[{"matches":["https://example.com/*"],"js":["cs.js"],"css":["cs.css"],"run_at":"document_start"}]}"#,
        )
        .unwrap();
        fs::write(dir.join("cs.js"), "chrome.runtime.id;").unwrap();
        fs::write(dir.join("cs.css"), "body{color:blue}").unwrap();
        let manifest = parse_manifest_str(
            &fs::read_to_string(dir.join("manifest.json")).unwrap(),
            &dir,
        )
        .unwrap();
        let mut rec = ExtensionRecord {
            id: "abc123".into(),
            source: crate::extensions::ExtensionSource::Unpacked,
            enabled: true,
            pinned: false,
            allow_private: false,
            install_path: dir.clone(),
            manifest,
            messages: serde_json::Map::new(),
            storage_local: {
                let mut m = serde_json::Map::new();
                m.insert("secret".into(), serde_json::json!("nope"));
                m
            },
            storage_sync: serde_json::Map::new(),
            ui_language: "en".into(),
            badge_text: String::new(),
            badge_color: None,
            icon_data_url: None,
            icon_sources: Default::default(),
        };
        let shim = content_api_shim(&rec);
        assert!(!shim.contains("window.browser"));
        assert!(!shim.contains("window.chrome"));
        assert!(!shim.contains("secret"));
        rec.manifest.permissions.push("storage".into());
        let shim = content_api_shim(&rec);
        assert!(shim.contains("secret"));
        let start = document_start_scripts(std::slice::from_ref(&rec), false);
        assert!(start.iter().any(|s| s.contains("data-oxide-ext")));
        assert!(start.iter().any(|s| s.contains("const chrome = api")));
        let _ = fs::remove_dir_all(&dir);
    }
}

//! Custom Oxide right-click menu for tab webviews.
//!
//! Tab webviews stay zero-IPC: the native engine reports the right-click
//! (WebView2 \`ContextMenuRequested\` on Windows, the WebKitGTK \`context-menu\`
//! signal on Linux), Rust builds the menu model here, and the chrome UI renders
//! it in the floating popup that already paints toolbar menus over the page.
//! Every page-provided string (selection, URLs) is treated as untrusted.

use serde::Serialize;

/// Longest selection kept for Copy / Search.
pub const MAX_SELECTION_CHARS: usize = 10_000;
/// Longest selection excerpt shown in the "Search the web for …" label.
pub const MAX_SEARCH_LABEL_CHARS: usize = 32;
/// Longest URL accepted from a page.
pub const MAX_URL_LEN: usize = 8 * 1024;

/// What the user right-clicked on, as reported by the native engine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageContext {
    pub page_url: String,
    pub link_url: Option<String>,
    pub image_url: Option<String>,
    pub selection: String,
    pub editable: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// DevTools are compiled in (debug builds only).
    pub devtools: bool,
}

/// Menu actions. Ids are stable strings exchanged with the chrome UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Back,
    Forward,
    Reload,
    OpenLinkNewTab,
    CopyLink,
    OpenImageNewTab,
    CopyImage,
    SaveImage,
    Cut,
    Copy,
    Paste,
    SelectAll,
    SearchSelection,
    SavePage,
    Print,
    ViewSource,
    Inspect,
}

impl MenuAction {
    pub fn id(self) -> &'static str {
        match self {
            MenuAction::Back => "back",
            MenuAction::Forward => "forward",
            MenuAction::Reload => "reload",
            MenuAction::OpenLinkNewTab => "open-link-new-tab",
            MenuAction::CopyLink => "copy-link",
            MenuAction::OpenImageNewTab => "open-image-new-tab",
            MenuAction::CopyImage => "copy-image",
            MenuAction::SaveImage => "save-image",
            MenuAction::Cut => "cut",
            MenuAction::Copy => "copy",
            MenuAction::Paste => "paste",
            MenuAction::SelectAll => "select-all",
            MenuAction::SearchSelection => "search-selection",
            MenuAction::SavePage => "save-page",
            MenuAction::Print => "print",
            MenuAction::ViewSource => "view-source",
            MenuAction::Inspect => "inspect",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "back" => MenuAction::Back,
            "forward" => MenuAction::Forward,
            "reload" => MenuAction::Reload,
            "open-link-new-tab" => MenuAction::OpenLinkNewTab,
            "copy-link" => MenuAction::CopyLink,
            "open-image-new-tab" => MenuAction::OpenImageNewTab,
            "copy-image" => MenuAction::CopyImage,
            "save-image" => MenuAction::SaveImage,
            "cut" => MenuAction::Cut,
            "copy" => MenuAction::Copy,
            "paste" => MenuAction::Paste,
            "select-all" => MenuAction::SelectAll,
            "search-selection" => MenuAction::SearchSelection,
            "save-page" => MenuAction::SavePage,
            "print" => MenuAction::Print,
            "view-source" => MenuAction::ViewSource,
            "inspect" => MenuAction::Inspect,
            _ => return None,
        })
    }
}

/// One rendered row of the menu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MenuEntry {
    /// \`"item"\` or \`"separator"\`.
    pub kind: &'static str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub action: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub shortcut: &'static str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

fn item(action: MenuAction, label: impl Into<String>, shortcut: &'static str, enabled: bool) -> MenuEntry {
    MenuEntry {
        kind: "item",
        action: action.id(),
        label: label.into(),
        shortcut,
        disabled: !enabled,
    }
}

fn separator() -> MenuEntry {
    MenuEntry {
        kind: "separator",
        action: "",
        label: String::new(),
        shortcut: "",
        disabled: false,
    }
}

/// True for absolute \`http:\` / \`https:\` URLs without control characters that a
/// tab may be opened on. Internal UI origins (\`oxide.localhost\`), extension
/// origins (\`oxide-ext.*\`) and view-source documents are refused, matching
/// the URLs the browser accepts for new tabs.
pub fn is_web_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_URL_LEN || url.chars().any(|c| c.is_control()) {
        return false;
    }
    let Ok(u) = url::Url::parse(url) else {
        return false;
    };
    if !matches!(u.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = u.host_str().filter(|h| !h.is_empty()) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if host == "oxide.localhost"
        || host == "oxide-ext"
        || host.starts_with("oxide-ext.")
        || is_view_source_host(&host)
    {
        return false;
    }
    crate::app::tabs_create_url_allowed(url)
}

/// True when a URL may be copied to the clipboard: absolute, no control
/// characters, and not a script-bearing scheme.
pub fn is_copyable_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_URL_LEN || url.chars().any(|c| c.is_control()) {
        return false;
    }
    match url::Url::parse(url) {
        Ok(u) => !matches!(u.scheme(), "javascript" | "vbscript"),
        Err(_) => false,
    }
}

/// Collapses whitespace and trims a selection for use as a search query.
pub fn normalize_selection(selection: &str) -> String {
    let collapsed = selection.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_SELECTION_CHARS).collect()
}

/// Short, single-line excerpt of a selection for the menu label.
pub fn search_label(selection: &str) -> String {
    let normalized = normalize_selection(selection);
    let mut excerpt: String = normalized.chars().take(MAX_SEARCH_LABEL_CHARS).collect();
    if normalized.chars().count() > MAX_SEARCH_LABEL_CHARS {
        excerpt.push('…');
    }
    format!("Search the web for “{excerpt}”")
}

/// Builds the context-aware menu model.
pub fn build_menu(ctx: &PageContext) -> Vec<MenuEntry> {
    let mut out = Vec::new();
    let selection = normalize_selection(&ctx.selection);
    let has_selection = !selection.is_empty();

    if ctx.editable {
        out.push(item(MenuAction::Cut, "Cut", "Ctrl+X", has_selection));
        out.push(item(MenuAction::Copy, "Copy", "Ctrl+C", has_selection));
        out.push(item(MenuAction::Paste, "Paste", "Ctrl+V", true));
        out.push(item(MenuAction::SelectAll, "Select all", "Ctrl+A", true));
        out.push(separator());
    }

    if let Some(link) = ctx.link_url.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        let mut any = false;
        if is_web_url(link) {
            out.push(item(MenuAction::OpenLinkNewTab, "Open link in new tab", "", true));
            any = true;
        }
        if is_copyable_url(link) {
            out.push(item(MenuAction::CopyLink, "Copy link address", "", true));
            any = true;
        }
        if any {
            out.push(separator());
        }
    }

    if let Some(image) = ctx.image_url.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
        let mut any = false;
        if is_web_url(image) {
            out.push(item(MenuAction::OpenImageNewTab, "Open image in new tab", "", true));
            any = true;
        }
        if is_copyable_url(image) {
            out.push(item(MenuAction::CopyImage, "Copy image address", "", true));
            any = true;
        }
        if is_web_url(image) {
            out.push(item(MenuAction::SaveImage, "Save image as…", "", true));
            any = true;
        }
        if any {
            out.push(separator());
        }
    }

    if has_selection && !ctx.editable {
        out.push(item(MenuAction::Copy, "Copy", "Ctrl+C", true));
        out.push(item(MenuAction::SearchSelection, search_label(&selection), "", true));
        out.push(separator());
    } else if has_selection && ctx.editable {
        out.push(item(MenuAction::SearchSelection, search_label(&selection), "", true));
        out.push(separator());
    }

    out.push(item(MenuAction::Back, "Back", "Alt+Left", ctx.can_go_back));
    out.push(item(MenuAction::Forward, "Forward", "Alt+Right", ctx.can_go_forward));
    out.push(item(MenuAction::Reload, "Reload", "Ctrl+R", true));
    out.push(separator());
    out.push(item(MenuAction::SavePage, "Save page as…", "Ctrl+S", true));
    out.push(item(MenuAction::Print, "Print…", "Ctrl+P", true));
    out.push(item(MenuAction::ViewSource, "View page source", "Ctrl+U", true));
    if ctx.devtools {
        out.push(separator());
        out.push(item(MenuAction::Inspect, "Inspect", "", true));
    }
    out
}

/// True when \`action\` is present and enabled in \`menu\`.
pub fn menu_allows(menu: &[MenuEntry], action: MenuAction) -> bool {
    menu.iter()
        .any(|e| e.kind == "item" && e.action == action.id() && !e.disabled)
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Largest source document shown by "View page source".
pub const MAX_SOURCE_CHARS: usize = 5 * 1024 * 1024;

/// HTML document that displays \`source\` as escaped plain text (view-source).
pub fn view_source_document(page_url: &str, source: &str) -> String {
    let mut body: String = source.chars().take(MAX_SOURCE_CHARS).collect();
    if source.chars().count() > MAX_SOURCE_CHARS {
        body.push_str("\n\n… (truncated)");
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>view-source:{title}</title>\
         <style>html,body{{margin:0;background:#1E1510;color:#F4E8D8}}\
         pre{{margin:0;padding:16px 20px;white-space:pre-wrap;word-break:break-word;\
         font:12.5px/1.5 ui-monospace,\"Cascadia Code\",Consolas,Menlo,monospace}}</style></head>\
         <body><pre>{body}</pre></body></html>",
        title = escape_html(page_url),
        body = escape_html(&body),
    )
}

/// Script that returns the page source as a JSON string. The result is capped
/// in the page (at \`MAX_SOURCE_CHARS\` UTF-16 units) before it crosses into Rust.
pub const PAGE_SOURCE_JS: &str =
    "(function(){try{var d=document.doctype;var dt='';if(d){dt='<!DOCTYPE '+d.name+(d.publicId?' PUBLIC \"'+d.publicId+'\"':'')+(!d.publicId&&d.systemId?' SYSTEM':'')+(d.systemId?' \"'+d.systemId+'\"':'')+'>\\n';}var s=dt+document.documentElement.outerHTML;var m=5242880;if(s.length>m){s=s.slice(0,m);var c=s.charCodeAt(s.length-1);if(c>=0xD800&&c<=0xDBFF){s=s.slice(0,-1);}}return s;}catch(e){return '';}})()";

/// Script that returns \`{selection, editable}\` for the current focus/selection.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const SELECTION_PROBE_JS: &str = "(function(){try{var s=window.getSelection?String(window.getSelection()):'';if(s.length>10000){s=s.slice(0,10000);}var ae=document.activeElement;var ed=false;if(ae){var tag=(ae.tagName||'').toLowerCase();if(ae.isContentEditable){ed=true;}else if(tag==='textarea'){ed=!ae.readOnly&&!ae.disabled;if(!s&&ae.selectionStart!=null&&ae.selectionEnd>ae.selectionStart){s=ae.value.substring(ae.selectionStart,Math.min(ae.selectionEnd,ae.selectionStart+10000));}}else if(tag==='input'){var t=(ae.type||'text').toLowerCase();ed=!ae.readOnly&&!ae.disabled&&['text','search','url','tel','email','password','number'].indexOf(t)>=0;try{if(!s&&ae.selectionStart!=null&&ae.selectionEnd>ae.selectionStart){s=ae.value.substring(ae.selectionStart,Math.min(ae.selectionEnd,ae.selectionStart+10000));}}catch(e){}}}return JSON.stringify({selection:s,editable:ed});}catch(e){return JSON.stringify({selection:'',editable:false});}})()";

/// Script inserting \`text\` at the caret of the focused editable element.
pub fn insert_text_script(text: &str) -> String {
    let json = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    let json = json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    format!(
        "(function(t){{try{{if(document.execCommand('insertText',false,t))return;\
         var ae=document.activeElement;if(!ae)return;\
         if(ae.tagName==='TEXTAREA'||ae.tagName==='INPUT'){{var s=ae.selectionStart||0,e=ae.selectionEnd||0;\
         ae.value=ae.value.slice(0,s)+t+ae.value.slice(e);ae.selectionStart=ae.selectionEnd=s+t.length;\
         ae.dispatchEvent(new Event('input',{{bubbles:true}}));}}}}catch(e){{}}}})({json});"
    )
}

/// Script running an editing command in the page.
pub fn edit_command_script(command: &str) -> String {
    let json = serde_json::to_string(command).unwrap_or_else(|_| "\"\"".into());
    format!("(function(){{try{{document.execCommand({json});}}catch(e){{}}}})();")
}

// ---------------------------------------------------------------------------------------------
// View source (served from memory, never written to disk)
// ---------------------------------------------------------------------------------------------

/// Custom scheme that serves "View page source" documents from memory. Only
/// view-source tab webviews register it, and they stay zero-IPC.
pub const VIEW_SOURCE_SCHEME: &str = "oxide-src";

/// Host of the Windows/Android rewrite of the view-source scheme
/// (`http://oxide-src.localhost/...`).
pub const VIEW_SOURCE_MAPPED_HOST: &str = "oxide-src.localhost";

fn is_view_source_host(host: &str) -> bool {
    host.eq_ignore_ascii_case(VIEW_SOURCE_MAPPED_HOST)
}

struct ViewSourceDoc {
    window: u64,
    tab: u64,
    html: String,
}

static VIEW_SOURCE_DOCS: std::sync::Mutex<Option<std::collections::HashMap<String, ViewSourceDoc>>> =
    std::sync::Mutex::new(None);

fn view_source_token_valid(token: &str) -> bool {
    token.len() == 32 && token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Stores `html` in memory under a fresh 128-bit random token and returns the
/// token. The document stays available (so the tab can reload) until
/// `forget_view_source_tab` drops it.
pub fn store_view_source(window: u64, tab: u64, html: String) -> Option<String> {
    let mut bytes = [0u8; 16];
    rand::RngCore::try_fill_bytes(&mut rand::rngs::OsRng, &mut bytes).ok()?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let mut guard = VIEW_SOURCE_DOCS.lock().ok()?;
    let map = guard.get_or_insert_with(Default::default);
    // A tab shows at most one source document.
    map.retain(|_, d| !(d.window == window && d.tab == tab));
    map.insert(token.clone(), ViewSourceDoc { window, tab, html });
    Some(token)
}

/// URL a view-source tab loads for `token`.
pub fn view_source_url(token: &str) -> String {
    format!("{VIEW_SOURCE_SCHEME}://localhost/{token}")
}

/// Extracts the token from a view-source URL or protocol request URI, on every
/// platform form (`oxide-src://localhost/<t>`, `oxide-src://<t>`,
/// `http(s)://oxide-src.localhost/<t>`).
pub fn view_source_token_from_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    if parsed.query().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let scheme = parsed.scheme();
    let ok = (scheme == VIEW_SOURCE_SCHEME && (host == "localhost" || host.is_empty()))
        || (matches!(scheme, "http" | "https")
            && crate::webview::maps_custom_scheme_to_localhost()
            && is_view_source_host(&host));
    if !ok {
        return None;
    }
    let token = parsed.path().strip_prefix('/')?.to_ascii_lowercase();
    view_source_token_valid(&token).then_some(token)
}

/// True for any URL that belongs to the view-source scheme (with or without a token).
pub fn is_view_source_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with(&format!("{VIEW_SOURCE_SCHEME}://")) {
        return true;
    }
    let Ok(parsed) = url::Url::parse(&lower) else {
        return false;
    };
    matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some_and(is_view_source_host)
}

/// Drops the in-memory source document(s) shown by a tab.
pub fn forget_view_source_tab(window: u64, tab: u64) {
    if let Ok(mut guard) = VIEW_SOURCE_DOCS.lock() {
        if let Some(map) = guard.as_mut() {
            map.retain(|_, d| !(d.window == window && d.tab == tab));
        }
    }
}

/// Drops every in-memory source document of a window.
pub fn forget_view_source_window(window: u64) {
    if let Ok(mut guard) = VIEW_SOURCE_DOCS.lock() {
        if let Some(map) = guard.as_mut() {
            map.retain(|_, d| d.window != window);
        }
    }
}

fn lookup_view_source(token: &str) -> Option<String> {
    let guard = VIEW_SOURCE_DOCS.lock().ok()?;
    guard.as_ref()?.get(token).map(|d| d.html.clone())
}

/// Protocol handler for the view-source scheme: serves the stored document for
/// the token in the request path, or 404.
pub fn handle_view_source_request(
    request: &wry::http::Request<Vec<u8>>,
) -> wry::http::Response<std::borrow::Cow<'static, [u8]>> {
    use std::borrow::Cow;
    use wry::http::{Response, StatusCode};
    let build = |status: StatusCode, mime: &'static str, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .header("Content-Type", mime)
            .header(
                "Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'",
            )
            .header("X-Content-Type-Options", "nosniff")
            .header("Cache-Control", "no-store")
            .header("Referrer-Policy", "no-referrer")
            .body(Cow::Owned(body))
            .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
    };
    if request.method() != wry::http::Method::GET {
        return build(StatusCode::METHOD_NOT_ALLOWED, "text/plain; charset=utf-8", b"method not allowed".to_vec());
    }
    match view_source_token_from_url(&request.uri().to_string()).and_then(|t| lookup_view_source(&t)) {
        Some(html) => build(StatusCode::OK, "text/html; charset=utf-8", html.into_bytes()),
        None => build(StatusCode::NOT_FOUND, "text/plain; charset=utf-8", b"not found".to_vec()),
    }
}

// ---------------------------------------------------------------------------------------------
// Clipboard
// ---------------------------------------------------------------------------------------------

#[cfg(target_os = "linux")]
pub fn clipboard_write(text: &str) -> bool {
    let cb = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
    cb.set_text(text);
    cb.store();
    true
}

#[cfg(target_os = "linux")]
pub fn clipboard_read() -> Option<String> {
    let cb = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
    cb.wait_for_text().map(|s| s.to_string())
}

#[cfg(target_os = "windows")]
pub fn clipboard_write(text: &str) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let mut wide: Vec<u16> = text.encode_utf16().filter(|c| *c != 0).collect();
    wide.push(0);
    let bytes = wide.len() * 2;
    // SAFETY: standard Win32 clipboard sequence; the allocation is owned by the
    // clipboard after SetClipboardData succeeds.
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let mut ok = false;
        if EmptyClipboard().is_ok() {
            if let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                let ptr = GlobalLock(mem) as *mut u16;
                if !ptr.is_null() {
                    std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                    let _ = GlobalUnlock(mem);
                    let handle = HANDLE(mem.0);
                    ok = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(handle)).is_ok();
                }
                if !ok {
                    let _ = windows::Win32::Foundation::GlobalFree(Some(mem));
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(target_os = "windows")]
pub fn clipboard_read() -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    // SAFETY: standard Win32 clipboard read; the handle stays owned by the clipboard.
    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let mem = HGLOBAL(handle.0);
            let size = GlobalSize(mem) / 2;
            let ptr = GlobalLock(mem) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let slice = std::slice::from_raw_parts(ptr, size);
            let len = slice.iter().position(|c| *c == 0).unwrap_or(slice.len());
            let text = String::from_utf16_lossy(&slice[..len]);
            let _ = GlobalUnlock(mem);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn clipboard_write(_text: &str) -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn clipboard_read() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(menu: &[MenuEntry]) -> Vec<&str> {
        menu.iter()
            .map(|e| if e.kind == "separator" { "|" } else { e.action })
            .collect()
    }

    #[test]
    fn plain_page_menu() {
        let menu = build_menu(&PageContext::default());
        assert_eq!(
            ids(&menu),
            vec!["back", "forward", "reload", "|", "save-page", "print", "view-source"]
        );
        assert!(menu[0].disabled, "back disabled without history");
        assert!(menu[1].disabled, "forward disabled without history");
        assert!(!menu[2].disabled);
    }

    #[test]
    fn history_flags_enable_back_forward_and_devtools_adds_inspect() {
        let menu = build_menu(&PageContext {
            can_go_back: true,
            can_go_forward: true,
            devtools: true,
            ..Default::default()
        });
        assert!(!menu[0].disabled && !menu[1].disabled);
        assert_eq!(ids(&menu).last(), Some(&"inspect"));
    }

    #[test]
    fn link_menu_only_opens_web_urls() {
        let menu = build_menu(&PageContext {
            link_url: Some("https://example.com/a".into()),
            ..Default::default()
        });
        assert_eq!(
            ids(&menu),
            vec!["open-link-new-tab", "copy-link", "|", "back", "forward", "reload", "|", "save-page", "print", "view-source"]
        );
        let js = build_menu(&PageContext {
            link_url: Some("javascript:alert(1)".into()),
            ..Default::default()
        });
        assert!(!ids(&js).contains(&"open-link-new-tab"));
        assert!(!ids(&js).contains(&"copy-link"));
        let mail = build_menu(&PageContext {
            link_url: Some("mailto:a@example.com".into()),
            ..Default::default()
        });
        assert!(!ids(&mail).contains(&"open-link-new-tab"));
        assert!(ids(&mail).contains(&"copy-link"));
    }

    #[test]
    fn image_and_selection_menu() {
        let menu = build_menu(&PageContext {
            image_url: Some("https://example.com/p.png".into()),
            link_url: Some("https://example.com/".into()),
            selection: "  rust   lang \n".into(),
            ..Default::default()
        });
        assert_eq!(
            ids(&menu),
            vec![
                "open-link-new-tab",
                "copy-link",
                "|",
                "open-image-new-tab",
                "copy-image",
                "save-image",
                "|",
                "copy",
                "search-selection",
                "|",
                "back",
                "forward",
                "reload",
                "|",
                "save-page",
                "print",
                "view-source"
            ]
        );
        let search = menu.iter().find(|e| e.action == "search-selection").unwrap();
        assert_eq!(search.label, "Search the web for “rust lang”");
    }

    #[test]
    fn editable_menu_has_edit_commands() {
        let menu = build_menu(&PageContext {
            editable: true,
            ..Default::default()
        });
        assert_eq!(
            ids(&menu),
            vec!["cut", "copy", "paste", "select-all", "|", "back", "forward", "reload", "|", "save-page", "print", "view-source"]
        );
        assert!(menu[0].disabled && menu[1].disabled, "cut/copy need a selection");
        assert!(!menu[2].disabled);
    }

    #[test]
    fn web_url_validation() {
        assert!(is_web_url("https://example.com/"));
        assert!(is_web_url("http://example.com/a?b=c"));
        assert!(!is_web_url("javascript:alert(1)"));
        assert!(!is_web_url("data:text/html,hi"));
        assert!(!is_web_url("file:///etc/passwd"));
        assert!(!is_web_url("oxide://settings"));
        assert!(!is_web_url("blob:https://example.com/uuid"));
        assert!(!is_web_url("/relative"));
        assert!(!is_web_url("https://"));
        assert!(!is_web_url("https://exa\nmple.com/"));
        assert!(!is_web_url(""));
        // Internal UI, extension and view-source origins are never opened from the menu.
        assert!(!is_web_url("https://oxide.localhost/ui/index.html"));
        assert!(!is_web_url("http://oxide.localhost/settings"));
        assert!(!is_web_url("https://OXIDE.LOCALHOST/"));
        assert!(!is_web_url("http://oxide-ext.abcdef/popup.html"));
        assert!(!is_web_url("https://oxide-src.localhost/0123456789abcdef0123456789abcdef"));
        assert!(is_web_url("https://oxide.localhost.example.com/"));
    }

    #[test]
    fn view_source_tokens_round_trip_and_reject_garbage() {
        let token = store_view_source(1, 7, "<p>hi</p>".into()).unwrap();
        assert!(view_source_token_valid(&token));
        let url = view_source_url(&token);
        assert_eq!(view_source_token_from_url(&url), Some(token.clone()));
        assert_eq!(lookup_view_source(&token).as_deref(), Some("<p>hi</p>"));
        assert_eq!(view_source_token_from_url("oxide-src://localhost/xyz"), None);
        assert_eq!(view_source_token_from_url(&format!("{url}?x=1")), None);
        assert_eq!(view_source_token_from_url("https://example.com/0123456789abcdef0123456789abcdef"), None);
        assert_eq!(
            view_source_token_from_url(&format!("https://oxide-src.localhost/{token}")).is_some(),
            crate::webview::maps_custom_scheme_to_localhost()
        );
        assert!(is_view_source_url(&url));
        assert!(is_view_source_url(&format!("http://oxide-src.localhost/{token}")));
        assert!(!is_view_source_url("https://example.com/"));
        // Replacing a tab's document drops the previous token.
        let second = store_view_source(1, 7, "second".into()).unwrap();
        assert_eq!(lookup_view_source(&token), None);
        forget_view_source_tab(1, 7);
        assert_eq!(lookup_view_source(&second), None);
    }

    #[test]
    fn source_and_selection_scripts_cap_before_returning() {
        assert!(PAGE_SOURCE_JS.contains("s.slice(0,m)"));
        assert!(PAGE_SOURCE_JS.contains("m=5242880"));
        assert!(SELECTION_PROBE_JS.contains("s.slice(0,10000)"));
    }

    #[test]
    fn copyable_url_validation() {
        assert!(is_copyable_url("mailto:a@b.c"));
        assert!(is_copyable_url("data:image/png;base64,AAAA"));
        assert!(!is_copyable_url("javascript:alert(1)"));
        assert!(!is_copyable_url("JAVASCRIPT:alert(1)"));
        assert!(!is_copyable_url("not a url"));
    }

    #[test]
    fn search_label_truncates_and_collapses() {
        assert_eq!(search_label("a\t b"), "Search the web for “a b”");
        let long = "x".repeat(50);
        let label = search_label(&long);
        assert!(label.contains('…'));
        assert!(label.chars().count() < 60);
        // Untrusted markup stays literal; the UI renders labels with textContent.
        assert_eq!(
            search_label("<img src=x onerror=alert(1)>"),
            "Search the web for “<img src=x onerror=alert(1)>”"
        );
    }

    #[test]
    fn menu_allows_only_enabled_present_actions() {
        let menu = build_menu(&PageContext::default());
        assert!(menu_allows(&menu, MenuAction::Reload));
        assert!(!menu_allows(&menu, MenuAction::Back));
        assert!(!menu_allows(&menu, MenuAction::Paste));
        assert_eq!(MenuAction::from_id("reload"), Some(MenuAction::Reload));
        assert_eq!(MenuAction::from_id("rm -rf"), None);
    }

    #[test]
    fn view_source_document_escapes_markup() {
        let doc = view_source_document("https://x.test/?a=\"b\"", "<script>alert(1)</script>&");
        assert!(doc.contains("&lt;script&gt;alert(1)&lt;/script&gt;&amp;"));
        assert!(!doc.contains("<script>"));
        assert!(doc.contains("&quot;b&quot;"));
    }

    #[test]
    fn insert_text_script_encodes_text() {
        let js = insert_text_script("</script>\"\u{2028}");
        assert!(js.contains("\\u2028"));
        assert!(!js.contains('\u{2028}'));
        let _: serde_json::Value = serde_json::from_str(&js[js.rfind(")(").unwrap() + 2..js.len() - 2]).unwrap();
    }
}

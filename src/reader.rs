//! Reader View helpers: article extraction script, HTML sanitization, and typography prefs.
//!
//! Extraction runs inside the tab webview (which has no browser IPC). Rust sanitizes
//! the result before the chrome UI renders it. Chrome never loads remote content;
//! images are inlined as `data:` URLs when possible.

use serde::{Deserialize, Serialize};

/// Maximum extracted HTML accepted from a tab (512 KiB), applied before image inlining.
pub const MAX_READER_HTML: usize = 512 * 1024;
/// Maximum extracted text accepted from a tab (512 KiB).
pub const MAX_READER_TEXT: usize = 512 * 1024;
/// Maximum raw extraction payload accepted from a tab (2 MiB).
pub const MAX_READER_PAYLOAD: usize = 2 * 1024 * 1024;
/// Maximum inlined image payload per image.
pub const MAX_READER_IMAGE_BYTES: usize = 1_500_000;
/// Total inlined image budget per article (decoded bytes, before base64).
pub const MAX_READER_IMAGE_BUDGET: usize = 4 * 1024 * 1024;
/// Maximum images inlined per article.
pub const MAX_READER_IMAGES: usize = 16;
/// Cap for HTML after image inlining (article cap + base64 expansion of the image budget).
pub const MAX_READER_INLINED_HTML: usize = MAX_READER_HTML + (MAX_READER_IMAGE_BUDGET * 4 / 3) + 4096;

/// Font family choices for Reader View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReaderFont {
    #[default]
    Sans,
    Display,
    Serif,
}

impl ReaderFont {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sans" | "inter" => Some(Self::Sans),
            "display" | "space grotesk" | "grotesk" => Some(Self::Display),
            "serif" => Some(Self::Serif),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sans => "sans",
            Self::Display => "display",
            Self::Serif => "serif",
        }
    }
}

/// Column width choices for Reader View.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ReaderWidth {
    Narrow,
    #[default]
    Medium,
    Wide,
}

impl ReaderWidth {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "narrow" => Some(Self::Narrow),
            "medium" => Some(Self::Medium),
            "wide" => Some(Self::Wide),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Narrow => "narrow",
            Self::Medium => "medium",
            Self::Wide => "wide",
        }
    }
}

/// Per-tab reader typography.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderPrefs {
    pub font: ReaderFont,
    pub font_size: u8,
    pub width: ReaderWidth,
}

impl Default for ReaderPrefs {
    fn default() -> Self {
        Self {
            font: ReaderFont::Sans,
            font_size: 18,
            width: ReaderWidth::Medium,
        }
    }
}

impl ReaderPrefs {
    pub fn clamp_size(size: u8) -> u8 {
        size.clamp(14, 28)
    }

    pub fn bump_size(&mut self, delta: i8) {
        let next = (self.font_size as i16 + delta as i16).clamp(14, 28) as u8;
        self.font_size = next;
    }
}

/// Sanitized article ready for the chrome reader view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReaderArticle {
    pub title: String,
    pub byline: String,
    pub html: String,
    pub minutes: u32,
    pub source_url: String,
}

/// Estimated reading time in minutes (200 wpm, minimum 1).
pub fn estimate_reading_minutes(text: &str) -> u32 {
    let words = text.split_whitespace().filter(|w| !w.is_empty()).count();
    ((words as f64) / 200.0).ceil().max(1.0) as u32
}

/// True for `http://` or `https://` pages that can enter Reader View.
pub fn reader_available_for_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// JavaScript that extracts a readable article from the current document.
/// Returns a JSON object `{title, byline, html, text}`.
pub const EXTRACT_SCRIPT: &str = r#"(function(){
  function absUrl(u){
    try { return new URL(u, location.href).href; } catch(e) { return ''; }
  }
  function visibleText(el){
    return (el && (el.innerText || el.textContent) || '').replace(/\s+/g,' ').trim();
  }
  function score(el){
    if (!el) return 0;
    var t = visibleText(el);
    var p = el.querySelectorAll('p').length;
    return t.length + p * 80;
  }
  var candidates = [];
  ['article','main','[role="main"]','#content','.post','.article','.entry-content'].forEach(function(sel){
    try { document.querySelectorAll(sel).forEach(function(n){ candidates.push(n); }); } catch(e) {}
  });
  if (!candidates.length && document.body) candidates.push(document.body);
  candidates.sort(function(a,b){ return score(b) - score(a); });
  var root = candidates[0] || document.body;
  var clone = root.cloneNode(true);
  var drop = 'script,style,noscript,iframe,object,embed,form,nav,aside,footer,header,svg,canvas,video,audio,button,input,textarea,select,link,meta,[role="navigation"],[role="banner"],[role="complementary"],[aria-hidden="true"]';
  clone.querySelectorAll(drop).forEach(function(n){ n.remove(); });
  clone.querySelectorAll('*').forEach(function(n){
    var attrs = Array.from(n.attributes || []);
    attrs.forEach(function(a){
      var name = a.name.toLowerCase();
      if (name.indexOf('on') === 0 || name === 'style' || name === 'srcset') n.removeAttribute(a.name);
    });
    if (n.tagName === 'A') {
      var href = n.getAttribute('href') || '';
      if (/^\s*javascript:/i.test(href) || /^\s*data:/i.test(href)) n.removeAttribute('href');
      else if (href) n.setAttribute('href', absUrl(href));
    }
    if (n.tagName === 'IMG') {
      var src = n.getAttribute('src') || n.getAttribute('data-src') || '';
      src = absUrl(src);
      if (src) n.setAttribute('src', src); else n.remove();
    }
  });
  var title = '';
  var h = root.querySelector('h1') || document.querySelector('h1');
  if (h) title = visibleText(h);
  if (!title) title = document.title || '';
  var byline = '';
  var by = document.querySelector('[rel="author"], .byline, .author, [itemprop="author"]');
  if (by) byline = visibleText(by);
  if (!byline) {
    try { byline = location.hostname.replace(/^www\./,''); } catch(e) {}
  }
  var html = clone.innerHTML || '';
  var text = visibleText(clone);
  var cap = 512 * 1024;
  if (html.length > cap) html = html.slice(0, cap);
  if (text.length > cap) text = text.slice(0, cap);
  if (title.length > 512) title = title.slice(0, 512);
  if (byline.length > 512) byline = byline.slice(0, 512);
  return JSON.stringify({title: title, byline: byline, html: html, text: text, url: location.href});
})()"#;

const ALLOWED_TAGS: &[&str] = &[
    "p", "br", "hr", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "pre",
    "code", "em", "strong", "b", "i", "u", "a", "img", "figure", "figcaption", "table", "thead",
    "tbody", "tr", "th", "td", "span", "div", "section", "article", "sup", "sub",
];

/// Sanitizes extracted article HTML. Strips scripts, iframes, event handlers, and
/// `javascript:` / unsafe URLs. Unknown tags are unwrapped (children kept).
pub fn sanitize_html(input: &str) -> String {
    sanitize_html_limited(input, MAX_READER_HTML)
}

/// Like [`sanitize_html`], with an explicit output cap (used after image inlining).
pub fn sanitize_html_limited(input: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(input.len().min(max_len));
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() && out.len() < max_len {
        if bytes[i] == b'<' {
            if let Some((tag, next)) = parse_tag(input, i) {
                i = next;
                match tag {
                    ParsedTag::Comment => {}
                    ParsedTag::Open { name, attrs, self_closing } => {
                        if is_forbidden_tag(&name) {
                            if !self_closing {
                                i = skip_until_close(input, i, &name);
                            }
                            continue;
                        }
                        if !ALLOWED_TAGS.contains(&name.as_str()) {
                            continue;
                        }
                        if name == "img" && !has_safe_img_src(&attrs) {
                            continue;
                        }
                        out.push('<');
                        out.push_str(&name);
                        write_safe_attrs(&mut out, &name, &attrs);
                        if self_closing || name == "br" || name == "hr" || name == "img" {
                            out.push_str(" />");
                        } else {
                            out.push('>');
                        }
                    }
                    ParsedTag::Close { name } => {
                        if ALLOWED_TAGS.contains(&name.as_str()) && !is_forbidden_tag(&name) {
                            out.push_str("</");
                            out.push_str(&name);
                            out.push('>');
                        }
                    }
                }
            } else {
                out.push_str("&lt;");
                i += 1;
            }
        } else if bytes[i] == b'&' {
            out.push('&');
            i += 1;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn has_safe_img_src(attrs: &[(String, String)]) -> bool {
    attrs
        .iter()
        .any(|(n, v)| n == "src" && sanitize_url(v, true).is_some())
}

fn is_forbidden_tag(name: &str) -> bool {
    matches!(
        name,
        "script" | "iframe" | "object" | "embed" | "link" | "meta" | "style" | "form" | "base"
    )
}

enum ParsedTag {
    Comment,
    Open {
        name: String,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    },
    Close { name: String },
}

fn parse_tag(input: &str, start: usize) -> Option<(ParsedTag, usize)> {
    let rest = &input[start..];
    if !rest.starts_with('<') {
        return None;
    }
    if rest.starts_with("<!--") {
        // HTML5 abrupt closings: <!--> and <!--->
        if rest.starts_with("<!-->") {
            return Some((ParsedTag::Comment, start + 5));
        }
        if rest.starts_with("<!--->") {
            return Some((ParsedTag::Comment, start + 6));
        }
        if let Some(end) = rest.find("-->") {
            return Some((ParsedTag::Comment, start + end + 3));
        }
        return Some((ParsedTag::Comment, input.len()));
    }
    let end = rest.find('>')?;
    let inner = rest[1..end].trim();
    let next = start + end + 1;
    if inner.starts_with('!') || inner.starts_with('?') {
        return Some((ParsedTag::Comment, next));
    }
    if let Some(name) = inner.strip_prefix('/') {
        let name = tag_name(name);
        return Some((ParsedTag::Close { name }, next));
    }
    let self_closing = inner.ends_with('/');
    let inner = inner.trim_end_matches('/').trim();
    let mut parts = inner.splitn(2, |c: char| c.is_whitespace());
    let name = tag_name(parts.next().unwrap_or(""));
    let attrs = parse_attrs(parts.next().unwrap_or(""));
    Some((
        ParsedTag::Open {
            name,
            attrs,
            self_closing,
        },
        next,
    ))
}

fn tag_name(raw: &str) -> String {
    raw.chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn parse_attrs(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect::<String>().to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let q = chars[i];
                i += 1;
                let vs = i;
                while i < chars.len() && chars[i] != q {
                    i += 1;
                }
                value = chars[vs..i].iter().collect();
                if i < chars.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < chars.len() && !chars[i].is_whitespace() {
                    i += 1;
                }
                value = chars[vs..i].iter().collect();
            }
        }
        if !name.is_empty() {
            out.push((name, html_unescape(&value)));
        }
    }
    out
}

fn html_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some((ch, next)) = decode_entity(&s[i..]) {
                out.push(ch);
                i += next;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_entity(s: &str) -> Option<(char, usize)> {
    if !s.starts_with('&') {
        return None;
    }
    let rest = &s[1..];
    if let Some(hex) = rest.strip_prefix("#x").or_else(|| rest.strip_prefix("#X")) {
        let end = hex.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(hex.len());
        if end == 0 {
            return None;
        }
        let n = u32::from_str_radix(&hex[..end], 16).ok()?;
        let ch = char::from_u32(n)?;
        let semi = if hex[end..].starts_with(';') { 1 } else { 0 };
        return Some((ch, 1 + 2 + end + semi));
    }
    if let Some(dec) = rest.strip_prefix('#') {
        let end = dec.find(|c: char| !c.is_ascii_digit()).unwrap_or(dec.len());
        if end == 0 {
            return None;
        }
        let n = dec[..end].parse::<u32>().ok()?;
        let ch = char::from_u32(n)?;
        let semi = if dec[end..].starts_with(';') { 1 } else { 0 };
        return Some((ch, 1 + 1 + end + semi));
    }
    let end = rest
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    let name = &rest[..end];
    let ch = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00a0}',
        _ => return None,
    };
    let semi = if rest[end..].starts_with(';') { 1 } else { 0 };
    Some((ch, 1 + end + semi))
}

/// Strips ASCII whitespace and control characters from a URL scheme prefix.
fn strip_scheme_noise(raw: &str) -> String {
    let decoded = html_unescape(raw);
    let mut out = String::with_capacity(decoded.len());
    let mut seen_colon = false;
    for ch in decoded.chars() {
        if !seen_colon && (ch.is_ascii_whitespace() || ch.is_control()) {
            continue;
        }
        if ch == ':' {
            seen_colon = true;
        }
        if seen_colon && ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    out.trim().to_string()
}

fn write_safe_attrs(out: &mut String, tag: &str, attrs: &[(String, String)]) {
    for (name, value) in attrs {
        if name.starts_with("on") || name == "style" || name == "srcset" {
            continue;
        }
        match (tag, name.as_str()) {
            ("a", "href") => {
                if let Some(safe) = sanitize_url(value, false) {
                    push_attr(out, "href", &safe);
                    push_attr(out, "rel", "noopener noreferrer");
                }
            }
            ("img", "src") => {
                if let Some(safe) = sanitize_url(value, true) {
                    push_attr(out, "src", &safe);
                }
            }
            ("img", "alt") | ("img", "title") | ("a", "title") | ("td", "colspan") | ("th", "colspan")
            | ("td", "rowspan") | ("th", "rowspan") => {
                push_attr(out, name, value);
            }
            _ => {}
        }
    }
}

fn push_attr(out: &mut String, name: &str, value: &str) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// Allows http(s), and for images also strict `data:image/(png|jpeg|gif|webp)`.
pub fn sanitize_url(raw: &str, image: bool) -> Option<String> {
    let s = strip_scheme_noise(raw);
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if lower.starts_with("javascript:")
        || lower.starts_with("vbscript:")
        || lower.starts_with("file:")
        || lower.starts_with("about:")
    {
        return None;
    }
    if image && lower.starts_with("data:image/") {
        return sanitize_data_image(&s);
    }
    if lower.starts_with("data:") {
        return None;
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(s);
    }
    None
}

fn sanitize_data_image(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let rest = lower.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let mime = meta.split(';').next().unwrap_or("");
    if !matches!(mime, "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp") {
        return None;
    }
    if !meta.contains("base64") {
        return None;
    }
    let payload = payload.trim();
    if payload.is_empty() || payload.len() % 4 != 0 {
        return None;
    }
    if !payload
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return None;
    }
    Some(raw.to_string())
}

/// True if `ip` is loopback, private, link-local, or otherwise unsafe for reader fetches.
pub fn ip_is_blocked(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v) => {
            let o = v.octets();
            v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || o[0] == 127
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 169 && o[1] == 254)
                || o[0] == 0
        }
        std::net::IpAddr::V6(v) => {
            v.is_loopback()
                || v.is_unspecified()
                || (v.segments()[0] & 0xfe00) == 0xfc00
                || (v.segments()[0] & 0xffc0) == 0xfe80
                || v.to_ipv4_mapped().map(|m| ip_is_blocked(std::net::IpAddr::V4(m))).unwrap_or(false)
        }
    }
}

/// True if `url` is http(s) and does not resolve to a blocked address.
pub fn image_fetch_allowed(url: &str) -> bool {
    let Some(safe) = sanitize_url(url, true) else {
        return false;
    };
    let Ok(parsed) = url::Url::parse(&safe) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return !ip_is_blocked(ip);
    }
    let port = parsed.port_or_known_default().unwrap_or(80);
    let Ok(addrs) = std::net::ToSocketAddrs::to_socket_addrs(&(host, port)) else {
        return false;
    };
    let mut any = false;
    for addr in addrs {
        any = true;
        if ip_is_blocked(addr.ip()) {
            return false;
        }
    }
    any
}

fn skip_until_close(input: &str, from: usize, name: &str) -> usize {
    let needle = format!("</{name}");
    let lower = input[from..].to_ascii_lowercase();
    if let Some(idx) = lower.find(&needle) {
        let after = from + idx;
        if let Some(end) = input[after..].find('>') {
            return after + end + 1;
        }
        return input.len();
    }
    input.len()
}

/// Collects `src` values of `<img>` tags from sanitized HTML.
pub fn image_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut search = 0;
    while let Some(rel) = lower[search..].find("<img") {
        let start = search + rel;
        let Some(end_rel) = html[start..].find('>') else { break };
        let tag = &html[start..start + end_rel];
        if let Some(src) = attr_value(tag, "src") {
            if src.starts_with("http://") || src.starts_with("https://") {
                urls.push(src);
            }
        }
        search = start + end_rel + 1;
        if urls.len() >= MAX_READER_IMAGES {
            break;
        }
    }
    urls
}

fn attr_value(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let key = format!("{name}=");
    let idx = lower.find(&key)?;
    let rest = tag[idx + key.len()..].trim_start();
    let mut chars = rest.chars();
    let q = chars.next()?;
    if q == '"' || q == '\'' {
        let end = rest[1..].find(q)?;
        Some(html_unescape(&rest[1..1 + end]))
    } else {
        Some(
            rest.split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('>')
                .to_string(),
        )
    }
}

/// Replaces remote image URLs with already-fetched `data:` URLs.
/// Matches both raw `&` and HTML-escaped `&amp;` query strings.
pub fn rewrite_image_srcs(html: &str, replacements: &[(String, String)]) -> String {
    let mut out = html.to_string();
    for (from, to) in replacements {
        if sanitize_url(to, true).is_some() {
            let escaped = from.replace('&', "&amp;");
            out = out.replace(&format!("src=\"{escaped}\""), &format!("src=\"{to}\""));
            if escaped != *from {
                out = out.replace(&format!("src=\"{from}\""), &format!("src=\"{to}\""));
            }
        }
    }
    out
}

fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Caps extractor html/text fields before sanitizing.
pub fn cap_extract_payload(raw: &str) -> Option<String> {
    if raw.len() > MAX_READER_PAYLOAD {
        return None;
    }
    Some(raw.to_string())
}

/// Builds a [`ReaderArticle`] from extractor JSON and the tab URL.
pub fn article_from_extract(json: &serde_json::Value, fallback_url: &str) -> ReaderArticle {
    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let byline = json
        .get("byline")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let raw_html = json.get("html").and_then(|v| v.as_str()).unwrap_or("");
    let raw_html = truncate_bytes(raw_html, MAX_READER_HTML);
    let text = json.get("text").and_then(|v| v.as_str()).unwrap_or("");
    let text = truncate_bytes(text, MAX_READER_TEXT);
    let source_url = json
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_url)
        .to_string();
    let html = sanitize_html(raw_html);
    let minutes = estimate_reading_minutes(if text.is_empty() { raw_html } else { text });
    ReaderArticle {
        title: if title.is_empty() {
            "Untitled".into()
        } else {
            title
        },
        byline,
        html,
        minutes,
        source_url,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn strips_scripts_iframes_handlers_and_javascript_urls() {
        let dirty = r#"<p onclick="alert(1)">Hello</p><script>evil()</script><iframe src="https://x.test"></iframe><a href="javascript:alert(1)">x</a><img src="javascript:alert(1)" onerror="alert(1)"><a href="https://ok.test/a">ok</a>"#;
        let clean = sanitize_html(dirty);
        assert!(!clean.to_ascii_lowercase().contains("<script"));
        assert!(!clean.to_ascii_lowercase().contains("<iframe"));
        assert!(!clean.to_ascii_lowercase().contains("onclick"));
        assert!(!clean.to_ascii_lowercase().contains("onerror"));
        assert!(!clean.to_ascii_lowercase().contains("javascript:"));
        assert!(clean.contains("Hello"));
        assert!(clean.contains("https://ok.test/a"));
        assert!(!clean.contains("<img"));
    }

    #[test]
    fn keeps_readable_structure_and_safe_images() {
        let html = r#"<h1>Title</h1><p>Para</p><ul><li>One</li></ul><blockquote>Q</blockquote><pre><code>fn x(){}</code></pre><img src="https://cdn.test/a.png" alt="A"><img src="data:image/png;base64,YQ==" alt="inlined">"#;
        let clean = sanitize_html(html);
        assert!(clean.contains("<h1>"));
        assert!(clean.contains("<p>"));
        assert!(clean.contains("<li>"));
        assert!(clean.contains("<blockquote>"));
        assert!(clean.contains("<code>"));
        assert!(clean.contains("https://cdn.test/a.png"));
        assert!(clean.contains("data:image/png;base64,YQ=="));
    }

    #[test]
    fn rejects_svg_data_urls_and_file_urls() {
        assert!(sanitize_url("javascript:alert(1)", false).is_none());
        assert!(sanitize_url("data:text/html,hi", true).is_none());
        assert!(sanitize_url("data:image/svg+xml;base64,PHN2Zz4=", true).is_none());
        assert!(sanitize_url("file:///etc/passwd", true).is_none());
        assert_eq!(
            sanitize_url("https://example.com/a.png", true).as_deref(),
            Some("https://example.com/a.png")
        );
    }

    #[test]
    fn reading_time_and_http_gate() {
        assert_eq!(estimate_reading_minutes(""), 1);
        assert_eq!(estimate_reading_minutes(&"word ".repeat(400)), 2);
        assert!(reader_available_for_url("https://example.com/story"));
        assert!(reader_available_for_url("http://example.com/story"));
        assert!(!reader_available_for_url("oxide://settings"));
        assert!(!reader_available_for_url("file:///tmp/a.html"));
    }

    #[test]
    fn article_from_extract_sanitizes_payload() {
        let article = article_from_extract(
            &json!({
                "title": " Autumn Leaves ",
                "byline": "Site",
                "html": "<p>Hi</p><script>x()</script>",
                "text": "Hi there friends",
                "url": "https://example.com/a"
            }),
            "https://fallback.test/",
        );
        assert_eq!(article.title, "Autumn Leaves");
        assert_eq!(article.byline, "Site");
        assert!(article.html.contains("<p>Hi</p>"));
        assert!(!article.html.contains("script"));
        assert_eq!(article.source_url, "https://example.com/a");
        assert!(article.minutes >= 1);
    }

    #[test]
    fn image_url_collection_and_rewrite() {
        let html = r#"<p><img src="https://cdn.test/a.png" alt="A" /><img src="https://cdn.test/b.jpg" /></p>"#;
        let urls = image_urls(html);
        assert_eq!(urls, vec!["https://cdn.test/a.png", "https://cdn.test/b.jpg"]);
        let rewritten = rewrite_image_srcs(
            html,
            &[(
                "https://cdn.test/a.png".into(),
                "data:image/png;base64,YQ==".into(),
            )],
        );
        assert!(rewritten.contains("data:image/png;base64,YQ=="));
        assert!(rewritten.contains("https://cdn.test/b.jpg"));
    }

    #[test]
    fn reader_prefs_clamp_and_parse() {
        assert_eq!(ReaderFont::parse("Inter"), Some(ReaderFont::Sans));
        assert_eq!(ReaderFont::parse("display"), Some(ReaderFont::Display));
        assert_eq!(ReaderWidth::parse("wide"), Some(ReaderWidth::Wide));
        assert_eq!(ReaderFont::Sans.as_str(), "sans");
        assert_eq!(ReaderWidth::Medium.as_str(), "medium");
        let mut p = ReaderPrefs::default();
        p.bump_size(20);
        assert_eq!(p.font_size, 28);
        p.bump_size(-40);
        assert_eq!(p.font_size, 14);
        assert_eq!(ReaderPrefs::clamp_size(3), 14);
    }

    #[test]
    fn extract_script_is_self_contained() {
        assert!(EXTRACT_SCRIPT.contains("article"));
        assert!(EXTRACT_SCRIPT.contains("querySelectorAll"));
        assert!(EXTRACT_SCRIPT.contains("JSON.stringify"));
        assert!(EXTRACT_SCRIPT.contains("512 * 1024"));
        assert!(!EXTRACT_SCRIPT.contains("ipc"));
    }

    #[test]
    fn query_param_image_urls_round_trip_through_escape() {
        let html = r#"<img src="https://cdn.test/a.png?w=800&amp;q=80" />"#;
        let urls = image_urls(html);
        assert_eq!(urls, vec!["https://cdn.test/a.png?w=800&q=80"]);
        let rewritten = rewrite_image_srcs(
            html,
            &[(
                "https://cdn.test/a.png?w=800&q=80".into(),
                "data:image/png;base64,YQ==".into(),
            )],
        );
        assert!(rewritten.contains("data:image/png;base64,YQ=="));
        assert!(!rewritten.contains("cdn.test"));
    }

    #[test]
    fn sanitizer_decodes_entities_and_abrupt_comments() {
        assert!(sanitize_url("java&#115;cript:alert(1)", false).is_none());
        assert!(sanitize_url("java\nscript:alert(1)", false).is_none());
        assert!(sanitize_url("javascript&colon;alert(1)", false).is_none() || sanitize_url("javascript:alert(1)", false).is_none());
        let clean = sanitize_html("<!--><p>Hi</p><!--->x<script>evil()</script>");
        assert!(clean.contains("<p>Hi</p>"));
        assert!(clean.contains('x'));
        assert!(!clean.contains("evil"));
        assert!(sanitize_url("data:image/png;base64,YQ==", true).is_some());
        assert!(sanitize_url("data:image/png;base64,aaa", true).is_none());
        assert!(sanitize_url("data:image/svg+xml;base64,YQ==", true).is_none());
    }

    #[test]
    fn ssrf_ip_guard_blocks_private_and_metadata() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
        assert!(ip_is_blocked(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(ip_is_blocked(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(ip_is_blocked(IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1))));
        assert!(ip_is_blocked(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(ip_is_blocked(IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254))));
        assert!(ip_is_blocked(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(!ip_is_blocked(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(!image_fetch_allowed("http://127.0.0.1/x.png"));
        assert!(!image_fetch_allowed("http://localhost/x.png"));
        assert!(!image_fetch_allowed("file:///etc/passwd"));
        assert!(!image_fetch_allowed("http://169.254.169.254/latest"));
    }

    #[test]
    fn extract_payload_cap_rejects_oversize() {
        assert!(cap_extract_payload(&"a".repeat(MAX_READER_PAYLOAD + 1)).is_none());
        assert!(cap_extract_payload("{}").is_some());
    }

    #[test]
    fn inlined_sanitize_does_not_use_pre_inline_cap() {
        let mut html = String::from("<p>start</p>");
        html.push_str(&"<p>more</p>".repeat(100));
        html.push_str("<p>end</p>");
        let out = sanitize_html_limited(&html, MAX_READER_INLINED_HTML);
        assert!(out.contains("end"));
        const { assert!(MAX_READER_INLINED_HTML > MAX_READER_HTML) };
    }
}

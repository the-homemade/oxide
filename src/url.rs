//! Address-bar input resolution, `oxide://` internal pages and security state.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::brand::SCHEME;
use crate::config::SearchEngine;

#[allow(dead_code)]
/// Prefix of internal URLs, e.g. `oxide://`.
pub fn internal_scheme_prefix() -> String {
    format!("{SCHEME}://")
}

/// URL of the internal New Tab page (`oxide://newtab`).
#[cfg_attr(not(test), allow(dead_code))]
pub const NEWTAB_URL: &str = "oxide://newtab";

/// Built-in UI pages addressed as `oxide://<page>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InternalPage {
    NewTab,
    Settings,
    History,
    Bookmarks,
    Downloads,
    Passwords,
    /// Any other `oxide://` page, holding the page name.
    Other(String),
}

impl InternalPage {
    /// The page name used in the URL (`oxide://<name>`).
    pub fn name(&self) -> &str {
        match self {
            InternalPage::NewTab => "newtab",
            InternalPage::Settings => "settings",
            InternalPage::History => "history",
            InternalPage::Bookmarks => "bookmarks",
            InternalPage::Downloads => "downloads",
            InternalPage::Passwords => "passwords",
            InternalPage::Other(n) => n,
        }
    }

    /// Canonical internal URL for this page.
    pub fn url(&self) -> String {
        format!("{SCHEME}://{}", self.name())
    }

    fn from_name(name: &str) -> InternalPage {
        match name {
            "" | "newtab" | "new-tab" | "home" => InternalPage::NewTab,
            "settings" | "preferences" => InternalPage::Settings,
            "history" => InternalPage::History,
            "bookmarks" => InternalPage::Bookmarks,
            "downloads" => InternalPage::Downloads,
            "passwords" | "password" => InternalPage::Passwords,
            other => InternalPage::Other(other.to_string()),
        }
    }
}

/// What kind of destination an address-bar input resolved to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputKind {
    Url,
    Search,
    Internal,
}

/// Result of resolving address-bar input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedInput {
    pub url: String,
    pub kind: InputKind,
}

impl ResolvedInput {
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_search(&self) -> bool {
        self.kind == InputKind::Search
    }
}

impl fmt::Display for ResolvedInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

use std::fmt;

/// Security indicator for the address bar lock icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SecurityState {
    /// HTTPS page.
    Secure,
    /// Built-in `oxide://` page (served locally by the browser).
    Internal,
    /// HTTP, or anything else not known to be secure.
    Insecure,
    /// Local content (`file://`, `about:`, `data:`, `blob:`).
    Local,
}

/// True if `url` uses the `oxide:` scheme.
pub fn is_internal_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with(&format!("{SCHEME}:"))
}

/// Parses `oxide://page` (also accepts `oxide:page`) into an [`InternalPage`].
pub fn parse_internal_page(url: &str) -> Option<InternalPage> {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    let rest = lower.strip_prefix(&format!("{SCHEME}:"))?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let name = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    Some(InternalPage::from_name(&name))
}

fn is_local_host(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if h == "localhost" || h.ends_with(".localhost") || h == "::1" || h == "0.0.0.0" {
        return true;
    }
    // Parse IPv4 so public names like `127.example.com` are not treated as loopback.
    h.parse::<std::net::Ipv4Addr>()
        .map(|ip| ip.octets()[0] == 127)
        .unwrap_or(false)
}

/// True for localhost, `*.localhost`, loopback IPv4 (`127.0.0.0/8`) and `[::1]`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_local_hostname(host: &str) -> bool {
    is_local_host(host)
}

fn is_ipv4(host: &str) -> bool {
    host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// Splits `host[:port]` and validates the port if present.
fn split_host_port(s: &str) -> Option<(&str, Option<u16>)> {
    if let Some(rest) = s.strip_prefix('[') {
        // IPv6 literal.
        let end = rest.find(']')?;
        let host = &s[..end + 2];
        let after = &rest[end + 1..];
        if after.is_empty() {
            return Some((host, None));
        }
        let port = after.strip_prefix(':')?.parse::<u16>().ok()?;
        return Some((host, Some(port)));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => {
            if p.is_empty() {
                return Some((h, None));
            }
            Some((h, Some(p.parse::<u16>().ok()?)))
        }
        None => Some((s, None)),
    }
}

fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    })
}

/// Heuristic: does `input` look like a navigable host rather than a search query?
fn looks_like_host(input: &str) -> bool {
    if input.chars().any(char::is_whitespace) {
        return false;
    }
    let authority = input.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return false;
    }
    // user:pass@host
    let authority = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    let Some((host, _port)) = split_host_port(authority) else {
        return false;
    };
    if host.starts_with('[') {
        let inner = host.trim_matches(|c| c == '[' || c == ']');
        return inner.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let host_lower = host.to_ascii_lowercase();
    if is_local_host(&host_lower) {
        return true;
    }
    if is_ipv4(&host_lower) {
        return true;
    }
    // Must contain a dot and end with an alphabetic TLD (or punycode) of 2+ chars.
    let Some((_, tld)) = host_lower.rsplit_once('.') else {
        return false;
    };
    let tld_ok = tld.len() >= 2 && tld.chars().all(|c| c.is_alphabetic());
    tld_ok && valid_hostname(&host_lower) && !host_lower.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn has_explicit_scheme(input: &str) -> Option<String> {
    let idx = input.find(':')?;
    let scheme = &input[..idx];
    if scheme.is_empty()
        || !scheme.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let rest = &input[idx + 1..];
    if rest.starts_with("//") {
        return Some(scheme);
    }
    // Schemes that don't use "//".
    if matches!(
        scheme.as_str(),
        "about" | "data" | "blob" | "mailto" | "javascript" | "view-source"
    ) || scheme == SCHEME
    {
        return Some(scheme);
    }
    None
}

/// Schemes the address bar may navigate to directly.
pub fn is_allowed_navigation_scheme(scheme: &str) -> bool {
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "about" | "file"
    ) || scheme.eq_ignore_ascii_case(SCHEME)
}

/// True if `url` is safe to persist in history or as a New Tab shortcut.
/// `javascript:` and `data:` URLs are never stored.
pub fn is_storable_user_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_internal_url(trimmed) {
        return true;
    }
    match Url::parse(trimmed) {
        Ok(u) => matches!(u.scheme(), "http" | "https" | "about" | "file"),
        Err(_) => false,
    }
}

fn search_fallback(input: &str, search_engine: &SearchEngine) -> ResolvedInput {
    ResolvedInput {
        url: search_engine.search_url(input),
        kind: InputKind::Search,
    }
}

/// Upgrades `http://` to `https://` unless the host is local (localhost, *.localhost,
/// 127.0.0.0/8, ::1, 0.0.0.0), which stays on HTTP.
pub fn upgrade_to_https(url: &str) -> String {
    let Ok(mut parsed) = Url::parse(url) else {
        return url.to_string();
    };
    if parsed.scheme() != "http" {
        return url.to_string();
    }
    if parsed.host_str().map(is_local_host).unwrap_or(false) {
        return url.to_string();
    }
    if parsed.set_scheme("https").is_err() {
        return url.to_string();
    }
    parsed.to_string()
}

#[cfg_attr(not(test), allow(dead_code))]
/// Resolves address-bar text into a URL string.
///
/// * `oxide://...` and allowlisted schemes (`http://`, `https://`, `file://`,
///   `about:`) are kept as-is. `javascript:`, `data:`, `view-source:` and other
///   unknown schemes are treated as search queries.
/// * Bare hosts (`example.com`, `rust-lang.org/learn`, `localhost:3000`,
///   `192.168.1.1`) get `https://` prepended, or `http://` for local/LAN hosts
///   (localhost, IPs) when `https_only` is false.
/// * Anything else becomes a search URL for `search_engine`.
/// * Empty input resolves to `oxide://newtab`.
/// * When `https_only` is true, `http://` URLs are upgraded to `https://`
///   (except local hosts).
pub fn resolve_input(input: &str, search_engine: &SearchEngine, https_only: bool) -> String {
    resolve_input_detailed(input, search_engine, https_only).url
}

/// Like [`resolve_input`], but also reports whether the input was a URL, search or internal page.
pub fn resolve_input_detailed(
    input: &str,
    search_engine: &SearchEngine,
    https_only: bool,
) -> ResolvedInput {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return ResolvedInput {
            url: format!("{SCHEME}://newtab"),
            kind: InputKind::Internal,
        };
    }

    if let Some(scheme) = has_explicit_scheme(trimmed) {
        if scheme == SCHEME {
            let page = parse_internal_page(trimmed).unwrap_or(InternalPage::NewTab);
            return ResolvedInput {
                url: page.url(),
                kind: InputKind::Internal,
            };
        }
        if !is_allowed_navigation_scheme(&scheme) {
            return search_fallback(trimmed, search_engine);
        }
        let mut url = trimmed.to_string();
        if scheme == "http" || scheme == "https" || scheme == "file" {
            // Normalize through the URL parser when possible.
            if let Ok(p) = Url::parse(trimmed) {
                url = p.to_string();
            }
        }
        if https_only {
            url = upgrade_to_https(&url);
        }
        return ResolvedInput {
            url,
            kind: InputKind::Url,
        };
    }

    if looks_like_host(trimmed) {
        let authority = trimmed.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
        let host = split_host_port(host_port).map(|(h, _)| h).unwrap_or(host_port);
        let local = is_local_host(host);
        let lan_or_local = local || is_ipv4(host) || host.starts_with('[');
        // Local hosts stay on HTTP even under HTTPS-only, including bare `localhost:3000`.
        let scheme = if local || (lan_or_local && !https_only) {
            "http"
        } else {
            "https"
        };
        let candidate = format!("{scheme}://{trimmed}");
        let url = Url::parse(&candidate)
            .map(|p| p.to_string())
            .unwrap_or(candidate);
        return ResolvedInput {
            url,
            kind: InputKind::Url,
        };
    }

    ResolvedInput {
        url: search_engine.search_url(trimmed),
        kind: InputKind::Search,
    }
}

/// True if `url` is HTTPS.
#[cfg_attr(not(test), allow(dead_code))]
pub fn is_https(url: &str) -> bool {
    Url::parse(url.trim())
        .map(|u| u.scheme() == "https")
        .unwrap_or(false)
}

/// Security state for the lock icon.
pub fn security_state(url: &str) -> SecurityState {
    if is_internal_url(url) {
        return SecurityState::Internal;
    }
    match Url::parse(url.trim()) {
        Ok(u) => match u.scheme() {
            "https" => SecurityState::Secure,
            "file" | "about" | "data" | "blob" => SecurityState::Local,
            _ => SecurityState::Insecure,
        },
        Err(_) => SecurityState::Insecure,
    }
}

/// Host shown in the address bar / shield popover (without `www.`), if any.
#[cfg_attr(not(test), allow(dead_code))]
pub fn display_host(url: &str) -> Option<String> {
    if is_internal_url(url) {
        return Some(format!("{SCHEME}://{}", parse_internal_page(url)?.name()));
    }
    let host = Url::parse(url.trim()).ok()?.host_str()?.to_string();
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(input: &str) -> String {
        resolve_input(input, &SearchEngine::DuckDuckGo, false)
    }

    #[test]
    fn full_urls_are_kept() {
        assert_eq!(r("https://example.com"), "https://example.com/");
        assert_eq!(r("http://example.com/path?q=1"), "http://example.com/path?q=1");
        assert_eq!(r("file:///tmp/a.html"), "file:///tmp/a.html");
        assert_eq!(r("about:blank"), "about:blank");
    }

    #[test]
    fn unsafe_schemes_become_searches() {
        for input in [
            "javascript:alert(1)",
            "data:text/plain,hello",
            "data:text/html,<script>alert(1)</script>",
            "view-source:https://example.com",
            "blob:https://example.com/abc",
            "mailto:user@example.com",
        ] {
            let resolved = resolve_input_detailed(input, &SearchEngine::DuckDuckGo, false);
            assert_eq!(resolved.kind, InputKind::Search, "{input}");
            assert!(resolved.url.starts_with("https://duckduckgo.com/?q="), "{input}");
            assert!(!resolved.url.to_ascii_lowercase().starts_with("javascript:"));
            assert!(!resolved.url.to_ascii_lowercase().starts_with("data:"));
        }
        assert!(is_allowed_navigation_scheme("https"));
        assert!(is_allowed_navigation_scheme("oxide"));
        assert!(!is_allowed_navigation_scheme("javascript"));
        assert!(!is_storable_user_url("javascript:alert(1)"));
        assert!(!is_storable_user_url("data:text/html,hi"));
        assert!(is_storable_user_url("https://example.com/"));
        assert!(is_storable_user_url("oxide://settings"));
    }

    #[test]
    fn bare_hosts_get_scheme() {
        assert_eq!(r("example.com"), "https://example.com/");
        assert_eq!(r("rust-lang.org/learn"), "https://rust-lang.org/learn");
        assert_eq!(r("  sub.example.co.uk/a?b=c "), "https://sub.example.co.uk/a?b=c");
        assert_eq!(r("localhost"), "http://localhost/");
        assert_eq!(r("localhost:3000"), "http://localhost:3000/");
        assert_eq!(r("127.0.0.1:8080"), "http://127.0.0.1:8080/");
        assert_eq!(r("192.168.1.1"), "http://192.168.1.1/");
        assert_eq!(r("[::1]:8000"), "http://[::1]:8000/");
        assert_eq!(r("example.com:8443/x"), "https://example.com:8443/x");
    }

    #[test]
    fn https_only_behaviour() {
        let se = SearchEngine::Google;
        assert_eq!(resolve_input("http://example.com/", &se, true), "https://example.com/");
        assert_eq!(resolve_input("http://localhost:3000/", &se, true), "http://localhost:3000/");
        assert_eq!(resolve_input("http://127.0.0.1/", &se, true), "http://127.0.0.1/");
        assert_eq!(resolve_input("localhost:3000", &se, true), "http://localhost:3000/");
        assert_eq!(resolve_input("app.localhost:3000", &se, true), "http://app.localhost:3000/");
        assert_eq!(resolve_input("[::1]:8000", &se, true), "http://[::1]:8000/");
        assert_eq!(resolve_input("example.com", &se, true), "https://example.com/");
        assert_eq!(upgrade_to_https("http://[::1]/x"), "http://[::1]/x");
        assert_eq!(upgrade_to_https("http://127.example.com/"), "https://127.example.com/");
        assert!(!is_local_hostname("127.example.com"));
        assert!(is_local_hostname("127.0.0.1"));
        assert!(is_local_hostname("127.1.2.3"));
        assert!(is_local_hostname("localhost"));
    }

    #[test]
    fn queries_become_searches() {
        assert_eq!(r("rust programming"), "https://duckduckgo.com/?q=rust+programming");
        assert_eq!(r("weather?"), "https://duckduckgo.com/?q=weather%3F");
        assert_eq!(r("rust"), "https://duckduckgo.com/?q=rust");
        assert_eq!(r("3.14"), "https://duckduckgo.com/?q=3.14");
        assert_eq!(r("what is example.com"), "https://duckduckgo.com/?q=what+is+example.com");
        assert_eq!(
            resolve_input("oxide browser", &SearchEngine::Bing, false),
            "https://www.bing.com/search?q=oxide+browser"
        );
        let d = resolve_input_detailed("hello world", &SearchEngine::Brave, false);
        assert_eq!(d.kind, InputKind::Search);
        assert!(d.is_search());
    }

    #[test]
    fn empty_input_is_newtab() {
        assert_eq!(r(""), NEWTAB_URL);
        assert_eq!(r("   "), NEWTAB_URL);
    }

    #[test]
    fn internal_urls() {
        assert!(is_internal_url("oxide://settings"));
        assert!(is_internal_url(" OXIDE://history"));
        assert!(!is_internal_url("https://oxide.example"));
        assert_eq!(parse_internal_page("oxide://settings"), Some(InternalPage::Settings));
        assert_eq!(parse_internal_page("oxide://newtab"), Some(InternalPage::NewTab));
        assert_eq!(parse_internal_page("oxide://"), Some(InternalPage::NewTab));
        assert_eq!(parse_internal_page("oxide://downloads/"), Some(InternalPage::Downloads));
        assert_eq!(parse_internal_page("oxide://passwords"), Some(InternalPage::Passwords));
        assert_eq!(InternalPage::Passwords.url(), "oxide://passwords");
        assert_eq!(parse_internal_page("oxide://bookmarks?x=1"), Some(InternalPage::Bookmarks));
        assert_eq!(
            parse_internal_page("oxide://foo"),
            Some(InternalPage::Other("foo".into()))
        );
        assert_eq!(parse_internal_page("https://example.com"), None);
        assert_eq!(InternalPage::History.url(), "oxide://history");
        assert_eq!(r("oxide://Settings"), "oxide://settings");
        assert_eq!(
            resolve_input_detailed("oxide://history", &SearchEngine::DuckDuckGo, false).kind,
            InputKind::Internal
        );
    }

    #[test]
    fn security_states() {
        assert!(is_https("https://example.com"));
        assert!(!is_https("http://example.com"));
        assert_eq!(security_state("https://example.com"), SecurityState::Secure);
        assert_eq!(security_state("http://example.com"), SecurityState::Insecure);
        assert_eq!(security_state("oxide://newtab"), SecurityState::Internal);
        assert_eq!(security_state("file:///tmp/x"), SecurityState::Local);
        assert_eq!(security_state("about:blank"), SecurityState::Local);
        assert_eq!(security_state("not a url"), SecurityState::Insecure);
        assert_eq!(
            serde_json::to_string(&SecurityState::Internal).unwrap(),
            "\"internal\""
        );
        assert_eq!(display_host("https://www.example.com/a"), Some("example.com".into()));
        assert_eq!(display_host("oxide://settings"), Some("oxide://settings".into()));
    }
}

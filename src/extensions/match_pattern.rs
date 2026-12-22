//! WebExtension URL match patterns without regular expressions.
//!
//! Only `http:` and `https:` URLs can match. Internal schemes (`oxide:`,
//! `oxide-ext:`, `about:`, `data:`, `blob:`, `file:`) never match.

use url::Url;

/// Parsed match pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPattern {
    AllUrls,
    Pattern {
        scheme: SchemePat,
        host: HostPat,
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemePat {
    Star,
    Http,
    Https,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostPat {
    Any,
    Exact(String),
    Subdomain(String),
}

/// True when `url` uses a scheme that content scripts may run on.
pub fn is_injectable_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url.trim()) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    !(host == "oxide.localhost" || host == "oxide-ext" || host.starts_with("oxide-ext."))
}

/// Parses a WebExtension match pattern. Returns `None` for invalid patterns
/// and for schemes other than `*`, `http`, and `https`.
pub fn parse_match_pattern(raw: &str) -> Option<MatchPattern> {
    let raw = raw.trim();
    if raw == "<all_urls>" {
        return Some(MatchPattern::AllUrls);
    }
    let (scheme, rest) = raw.split_once("://")?;
    let scheme = match scheme {
        "*" => SchemePat::Star,
        "http" => SchemePat::Http,
        "https" => SchemePat::Https,
        _ => return None,
    };
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/*"),
    };
    if host.is_empty() {
        return None;
    }
    let host = parse_host(host)?;
    if !path.starts_with('/') {
        return None;
    }
    Some(MatchPattern::Pattern {
        scheme,
        host,
        path: path.to_string(),
    })
}

fn parse_host(host: &str) -> Option<HostPat> {
    if host == "*" {
        return Some(HostPat::Any);
    }
    if let Some(rest) = host.strip_prefix("*.") {
        if rest.is_empty() || rest.contains('*') || rest.contains('/') {
            return None;
        }
        return Some(HostPat::Subdomain(rest.to_ascii_lowercase()));
    }
    if host.contains('*') || host.contains('/') {
        return None;
    }
    Some(HostPat::Exact(host.to_ascii_lowercase()))
}

/// Returns true if `url` matches `pattern`. Non-http(s) URLs never match.
pub fn pattern_matches(pattern: &MatchPattern, url: &str) -> bool {
    if !is_injectable_url(url) {
        return false;
    }
    let Ok(parsed) = Url::parse(url.trim()) else {
        return false;
    };
    match pattern {
        MatchPattern::AllUrls => true,
        MatchPattern::Pattern { scheme, host, path } => {
            scheme_ok(scheme, parsed.scheme())
                && host_ok(host, parsed.host_str().unwrap_or(""))
                && glob_match(path, parsed.path())
        }
    }
}

fn scheme_ok(pat: &SchemePat, scheme: &str) -> bool {
    match pat {
        SchemePat::Star => scheme == "http" || scheme == "https",
        SchemePat::Http => scheme == "http",
        SchemePat::Https => scheme == "https",
    }
}

fn host_ok(pat: &HostPat, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    match pat {
        HostPat::Any => !host.is_empty(),
        HostPat::Exact(h) => host == *h,
        HostPat::Subdomain(base) => host == *base || host.ends_with(&format!(".{base}")),
    }
}

/// Simple glob: `*` matches any substring, including empty.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    glob_match_bytes(pattern.as_bytes(), text.as_bytes())
}

fn glob_match_bytes(pat: &[u8], text: &[u8]) -> bool {
    let mut pi = 0;
    let mut ti = 0;
    let mut star_p = None;
    let mut star_t = 0;
    while ti < text.len() {
        if pi < pat.len() && (pat[pi] == text[ti] || pat[pi] == b'?') {
            pi += 1;
            ti += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

/// True if `url` is allowed by the content-script match lists.
pub fn content_script_matches(
    url: &str,
    matches: &[String],
    exclude_matches: &[String],
    include_globs: &[String],
    exclude_globs: &[String],
) -> bool {
    if !is_injectable_url(url) {
        return false;
    }
    let included = matches.iter().any(|m| {
        parse_match_pattern(m)
            .map(|p| pattern_matches(&p, url))
            .unwrap_or(false)
    });
    if !included {
        return false;
    }
    if exclude_matches.iter().any(|m| {
        parse_match_pattern(m)
            .map(|p| pattern_matches(&p, url))
            .unwrap_or(false)
    }) {
        return false;
    }
    if !include_globs.is_empty() && !include_globs.iter().any(|g| glob_match(g, url)) {
        return false;
    }
    if exclude_globs.iter().any(|g| glob_match(g, url)) {
        return false;
    }
    true
}

/// Broad host access that should prompt the user at install time.
pub fn is_broad_host_pattern(pattern: &str) -> bool {
    let p = pattern.trim();
    p == "<all_urls>"
        || p == "*://*/*"
        || p == "http://*/*"
        || p == "https://*/*"
        || p == "*://*"
        || p == "*://*/*"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_urls_matches_http_https_only() {
        let p = parse_match_pattern("<all_urls>").unwrap();
        assert!(pattern_matches(&p, "https://example.com/a"));
        assert!(pattern_matches(&p, "http://example.com/"));
        assert!(!pattern_matches(&p, "oxide://settings"));
        assert!(!pattern_matches(&p, "oxide-ext://abcd/popup.html"));
        assert!(!pattern_matches(&p, "about:blank"));
        assert!(!pattern_matches(&p, "data:text/html,hi"));
        assert!(!pattern_matches(&p, "blob:https://example.com/1"));
        assert!(!pattern_matches(&p, "file:///tmp/x"));
        assert!(!is_injectable_url("http://oxide.localhost/ui/index.html"));
        assert!(!is_injectable_url("https://oxide.localhost/x"));
        assert!(!is_injectable_url("http://oxide-ext.0123456789abcdef0123456789abcdef/popup.html"));
        assert!(is_injectable_url("https://example.com/"));
    }

    #[test]
    fn host_and_path_patterns() {
        let p = parse_match_pattern("https://*.example.com/foo*").unwrap();
        assert!(pattern_matches(&p, "https://example.com/foo"));
        assert!(pattern_matches(&p, "https://a.example.com/foobar"));
        assert!(!pattern_matches(&p, "http://example.com/foo"));
        assert!(!pattern_matches(&p, "https://example.org/foo"));
        assert!(!pattern_matches(&p, "https://example.com/bar"));
    }

    #[test]
    fn exclude_and_globs() {
        assert!(content_script_matches(
            "https://example.com/ok",
            &["https://example.com/*".into()],
            &["https://example.com/no".into()],
            &[],
            &[],
        ));
        assert!(!content_script_matches(
            "https://example.com/no",
            &["https://example.com/*".into()],
            &["https://example.com/no".into()],
            &[],
            &[],
        ));
        assert!(!content_script_matches(
            "oxide://newtab",
            &["<all_urls>".into()],
            &[],
            &[],
            &[],
        ));
        assert!(content_script_matches(
            "https://example.com/page",
            &["<all_urls>".into()],
            &[],
            &["*://example.com/*".into()],
            &[],
        ));
        assert!(!content_script_matches(
            "https://other.test/page",
            &["<all_urls>".into()],
            &[],
            &["*://example.com/*".into()],
            &[],
        ));
    }

    #[test]
    fn rejects_internal_and_file_schemes_in_patterns() {
        assert!(parse_match_pattern("file:///*").is_none());
        assert!(parse_match_pattern("oxide://*/*").is_none());
        assert!(parse_match_pattern("ftp://example.com/*").is_none());
    }

    #[test]
    fn glob_star() {
        assert!(glob_match("/foo*", "/foobar"));
        assert!(glob_match("/*", "/"));
        assert!(!glob_match("/foo", "/bar"));
    }
}

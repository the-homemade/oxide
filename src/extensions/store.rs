//! Direct installs from the Chrome Web Store and Firefox Add-ons.
//!
//! The chrome UI sends a store page URL (or a bare Chrome extension id). This
//! module validates it strictly, downloads the `.crx` / `.xpi` on a background
//! thread with HTTPS-only, host-allowlisted requests and a hard size cap, and
//! hands the saved temp file to the normal `prepare_install` flow (which runs
//! the pre-install security scanner).

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Hard cap for a downloaded extension package (100 MB).
pub const MAX_PACKAGE_BYTES: u64 = super::package::MAX_ARCHIVE_BYTES;
/// Cap for the Firefox Add-ons metadata JSON (2 MB).
pub const MAX_AMO_JSON_BYTES: u64 = 2 * 1024 * 1024;
/// Total wall-clock budget for one store install download. Shared across the
/// Firefox Add-ons metadata request and the package request, so a slow-drip
/// server cannot keep a download (and the in-progress flag) alive forever.
pub const DOWNLOAD_DEADLINE: Duration = Duration::from_secs(120);
/// Per-operation timeout (connect, each read). Shorter than the overall
/// deadline; in reqwest's blocking client this resets on every read, so the
/// wall-clock deadline above is what actually bounds the whole download.
pub const PER_READ_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT_MSG: &str = "The extension download timed out";
/// Subdirectory (under the app cache dir) holding store downloads.
const DOWNLOAD_DIR_NAME: &str = "store-downloads";
/// Leftover downloads older than this are swept before saving a new one.
const STALE_DOWNLOAD_AGE: Duration = Duration::from_secs(60 * 60);
const MAX_REDIRECTS: usize = 5;
const MAX_STORE_URL_LEN: usize = 2048;
const MAX_AMO_SLUG_LEN: usize = 128;
const USER_AGENT: &str = "Mozilla/5.0 (compatible; OxideBrowser)";

const BAD_URL_MSG: &str =
    "Paste a Chrome Web Store or Firefox Add-ons extension URL (https), or a 32-letter Chrome extension ID";

/// A validated store target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreTarget {
    ChromeWebStore { id: String },
    FirefoxAmo { slug: String },
}

impl StoreTarget {
    /// Short human label for toasts.
    pub fn store_name(&self) -> &'static str {
        match self {
            StoreTarget::ChromeWebStore { .. } => "Chrome Web Store",
            StoreTarget::FirefoxAmo { .. } => "Firefox Add-ons",
        }
    }
}

/// A downloaded package saved to a private temp file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedPackage {
    pub path: PathBuf,
}

fn is_chrome_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn is_valid_amo_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_AMO_SLUG_LEN
        && !slug.contains("..")
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// Splits an `https://` URL into (host, path) without pulling in a URL crate.
/// Rejects credentials, ports other than 443, backslashes, whitespace and
/// control characters. Query and fragment are dropped.
fn split_https_url(input: &str) -> Option<(String, String)> {
    if input.len() > MAX_STORE_URL_LEN
        || input
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == b'\\')
    {
        return None;
    }
    if !input.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
        return None;
    }
    let rest = &input[8..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let host = match authority.split_once(':') {
        Some((h, "443")) => h,
        Some(_) => return None,
        None => authority,
    };
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return None;
    }
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = &tail[..path_end];
    Some((host.to_ascii_lowercase(), path.to_string()))
}

fn path_segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}

/// Parses and strictly validates a store URL (or bare Chrome extension id).
pub fn parse_store_url(input: &str) -> Result<StoreTarget, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err(BAD_URL_MSG.into());
    }
    if is_chrome_id(input) {
        return Ok(StoreTarget::ChromeWebStore {
            id: input.to_string(),
        });
    }
    let Some((host, path)) = split_https_url(input) else {
        return Err(BAD_URL_MSG.into());
    };
    let segs = path_segments(&path);
    match host.as_str() {
        "chromewebstore.google.com" => {
            if segs.first() != Some(&"detail") || segs.len() < 2 {
                return Err("That Chrome Web Store link is not an extension page".into());
            }
            chrome_target_from_segments(&segs[1..])
        }
        "chrome.google.com" => {
            if segs.len() < 3 || segs[0] != "webstore" || segs[1] != "detail" {
                return Err("That Chrome Web Store link is not an extension page".into());
            }
            chrome_target_from_segments(&segs[2..])
        }
        "addons.mozilla.org" => {
            let Some(pos) = segs.iter().position(|s| *s == "addon") else {
                return Err("That Firefox Add-ons link is not an add-on page".into());
            };
            let Some(slug) = segs.get(pos + 1) else {
                return Err("That Firefox Add-ons link is not an add-on page".into());
            };
            if !is_valid_amo_slug(slug) {
                return Err("Invalid Firefox add-on name in that link".into());
            }
            Ok(StoreTarget::FirefoxAmo {
                slug: slug.to_string(),
            })
        }
        _ => Err(BAD_URL_MSG.into()),
    }
}

/// Legacy store URLs may append a tab segment (`/related`, `/reviews`,
/// `/support`) after the id, so use the last segment that is a valid id.
fn chrome_target_from_segments(segs: &[&str]) -> Result<StoreTarget, String> {
    match segs.iter().rev().find(|s| is_chrome_id(s)) {
        Some(id) => chrome_target(id),
        None => Err("Invalid Chrome extension ID in that link".into()),
    }
}

fn chrome_target(id: &str) -> Result<StoreTarget, String> {
    if !is_chrome_id(id) {
        return Err("Invalid Chrome extension ID in that link".into());
    }
    Ok(StoreTarget::ChromeWebStore { id: id.to_string() })
}

/// True when `url` is HTTPS and its host is a Google download host.
pub fn chrome_download_host_allowed(url: &str) -> bool {
    let Some((host, _)) = split_https_url(url) else {
        return false;
    };
    host == "google.com"
        || host.ends_with(".google.com")
        || host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
        || host == "gvt1.com"
        || host.ends_with(".gvt1.com")
}

/// True when `url` is HTTPS and its host is exactly a Mozilla add-on host.
pub fn amo_download_host_allowed(url: &str) -> bool {
    let Some((host, _)) = split_https_url(url) else {
        return false;
    };
    host == "addons.mozilla.org" || host == "addons.cdn.mozilla.net"
}

fn https_redirect_policy(
    allowed: fn(&str) -> bool,
) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            return attempt.error("too many redirects");
        }
        if allowed(attempt.url().as_str()) {
            attempt.follow()
        } else {
            attempt.error("redirect to a disallowed host")
        }
    })
}

/// Returns an error once the shared wall-clock `deadline` has passed.
fn check_deadline(deadline: Instant) -> Result<(), String> {
    if Instant::now() >= deadline {
        Err(TIMEOUT_MSG.into())
    } else {
        Ok(())
    }
}

fn client(allowed: fn(&str) -> bool) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(PER_READ_TIMEOUT)
        .connect_timeout(PER_READ_TIMEOUT)
        .redirect(https_redirect_policy(allowed))
        .user_agent(USER_AGENT)
        .https_only(true)
        .build()
        .map_err(|e| format!("could not start download: {e}"))
}

fn too_large_message(len: Option<u64>, cap: u64) -> String {
    let limit = cap as f64 / (1024.0 * 1024.0);
    match len {
        Some(len) => format!(
            "The store download is too large ({:.2} MB); the limit is {} MB",
            len as f64 / (1024.0 * 1024.0),
            limit
        ),
        None => format!("The store download is too large; the limit is {limit} MB"),
    }
}

/// Reads a response body in chunks, refusing anything over `cap` bytes
/// (checked while streaming, so an unbounded or lying response can never fill
/// memory) and aborting once the shared wall-clock `deadline` has passed.
fn read_capped(
    mut resp: reqwest::blocking::Response,
    cap: u64,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if len > cap {
            return Err(too_large_message(Some(len), cap));
        }
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        check_deadline(deadline)?;
        let n = match resp.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(if check_deadline(deadline).is_err() {
                    TIMEOUT_MSG.into()
                } else {
                    format!("download failed: {e}")
                });
            }
        };
        if n == 0 {
            break;
        }
        if buf.len() as u64 + n as u64 > cap {
            return Err(too_large_message(None, cap));
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    check_deadline(deadline)?;
    Ok(buf)
}

fn fetch(
    client: &reqwest::blocking::Client,
    url: &str,
    cap: u64,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    check_deadline(deadline)?;
    let resp = client.get(url).send().map_err(|e| {
        if e.is_timeout() || check_deadline(deadline).is_err() {
            TIMEOUT_MSG.to_string()
        } else {
            format!("download failed: {e}")
        }
    })?;
    check_deadline(deadline)?;
    if !resp.status().is_success() {
        return Err(format!(
            "The store returned an error (HTTP {})",
            resp.status().as_u16()
        ));
    }
    read_capped(resp, cap, deadline)
}

/// Private directory for store downloads: `<app cache dir>/store-downloads`.
/// Falls back to the temp dir only when no home/cache dir is known.
fn download_dir() -> PathBuf {
    let base = crate::config::project_dirs()
        .map(|d| d.cache_dir().to_path_buf())
        .unwrap_or_else(|| std::env::temp_dir().join(crate::brand::APP_DIR_NAME));
    base.join(DOWNLOAD_DIR_NAME)
}

/// Creates `dir` if needed and makes sure it is a real directory (not a
/// symlink) with `0700` permissions on Unix.
fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("could not save download: {e}");
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| fail(&e))?;
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(fail(&e)),
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| fail(&e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("could not save download: download folder is not a private directory".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(|e| fail(&e))?;
        }
    }
    Ok(())
}

/// Best-effort removal of downloads left behind by a crash or forced quit.
/// Only regular files older than [`STALE_DOWNLOAD_AGE`] are removed, so a
/// download another running instance is still installing is left alone.
fn sweep_stale_downloads(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let stale = meta
            .modified()
            .ok()
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age > STALE_DOWNLOAD_AGE);
        if stale {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Writes `bytes` to a fresh file with an unpredictable name inside the
/// private (`0700`) store download directory, with the given extension.
fn save_temp(bytes: &[u8], ext: &str) -> Result<PathBuf, String> {
    let dir = download_dir();
    ensure_private_dir(&dir)?;
    sweep_stale_downloads(&dir);
    let mut random = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut random);
    let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let path = dir.join(format!("{name}.{ext}"));
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&path)
        .map_err(|e| format!("could not save download: {e}"))?;
    if let Err(e) = f.write_all(bytes) {
        let _ = fs::remove_file(&path);
        return Err(format!("could not save download: {e}"));
    }
    Ok(path)
}

fn is_zip(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

fn is_crx(bytes: &[u8]) -> bool {
    bytes.starts_with(b"Cr24")
}

/// Chrome Web Store CRX download URL for a validated id.
pub fn chrome_download_url(id: &str) -> String {
    format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D{id}%26uc"
    )
}

fn download_chrome(id: &str, deadline: Instant) -> Result<DownloadedPackage, String> {
    if !is_chrome_id(id) {
        return Err("Invalid Chrome extension ID".into());
    }
    let client = client(chrome_download_host_allowed)?;
    let bytes = fetch(&client, &chrome_download_url(id), MAX_PACKAGE_BYTES, deadline)?;
    if bytes.is_empty() {
        return Err(
            "The Chrome Web Store has no download for this extension (it may be unlisted or unavailable)"
                .into(),
        );
    }
    if !(is_crx(&bytes) || is_zip(&bytes)) {
        return Err("The Chrome Web Store did not return an extension package".into());
    }
    Ok(DownloadedPackage {
        path: save_temp(&bytes, "crx")?,
    })
}

/// Extracts and validates `current_version.file.url` from AMO metadata JSON.
pub fn amo_file_url_from_json(json: &[u8]) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_slice(json)
        .map_err(|_| "Could not read the Firefox Add-ons response".to_string())?;
    let url = v
        .get("current_version")
        .and_then(|c| c.get("file"))
        .and_then(|f| f.get("url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| "This Firefox add-on has no downloadable file".to_string())?;
    if !amo_download_host_allowed(url) {
        return Err("Firefox Add-ons returned an unexpected download location".into());
    }
    Ok(url.to_string())
}

fn download_firefox(slug: &str, deadline: Instant) -> Result<DownloadedPackage, String> {
    if !is_valid_amo_slug(slug) {
        return Err("Invalid Firefox add-on name".into());
    }
    let client = client(amo_download_host_allowed)?;
    let meta_url = format!("https://addons.mozilla.org/api/v5/addons/addon/{slug}/");
    let meta = fetch(&client, &meta_url, MAX_AMO_JSON_BYTES, deadline)
        .map_err(|e| format!("Could not look up this add-on on Firefox Add-ons: {e}"))?;
    let file_url = amo_file_url_from_json(&meta)?;
    let bytes = fetch(&client, &file_url, MAX_PACKAGE_BYTES, deadline)?;
    if !is_zip(&bytes) {
        return Err("Firefox Add-ons did not return an extension package".into());
    }
    Ok(DownloadedPackage {
        path: save_temp(&bytes, "xpi")?,
    })
}

/// Downloads the package for `target`. Call from a background thread only.
pub fn download_store_package(target: &StoreTarget) -> Result<DownloadedPackage, String> {
    let deadline = Instant::now() + DOWNLOAD_DEADLINE;
    match target {
        StoreTarget::ChromeWebStore { id } => download_chrome(id, deadline),
        StoreTarget::FirefoxAmo { slug } => download_firefox(slug, deadline),
    }
}

/// Removes a downloaded temp file (best effort).
pub fn remove_download(path: &Path) {
    let _ = fs::remove_file(path);
}

/// Host part of the sentinel URL the store-page hook navigates to when the
/// user clicks the store's own install button.
pub const STORE_INSTALL_SENTINEL_HOST: &str = "install-from-store";

/// Document-start script for tab webviews. It does nothing unless the top
/// frame is `https://chromewebstore.google.com` or `https://addons.mozilla.org`.
/// There it catches clicks (capture phase) on the store's own install control
/// and navigates to the sentinel URL instead, so the click never reaches the
/// store's handler (which on WebView2 opens Edge's "Add to Microsoft Edge?"
/// prompt). The tab navigation handler cancels the sentinel navigation and
/// starts Oxide's normal store install (download -> scanner -> review modal).
/// No IPC is involved, so tabs stay zero-IPC.
pub const STORE_INSTALL_HOOK_SCRIPT: &str = r#"(function () {
  "use strict";
  try {
    if (window.top !== window) return;
    if (location.protocol !== "https:") return;
    var host = location.hostname;
    var isCws = host === "chromewebstore.google.com";
    var isAmo = host === "addons.mozilla.org";
    if (!isCws && !isAmo) return;
    if (window.__oxideStoreInstallHook) return;
    window.__oxideStoreInstallHook = true;

    var REMOVE_WORDS = /\b(remove|uninstall|entfernen|supprimer|eliminar|remover|rimuovere|usun|удалить)\b|削除|제거|移除|删除/i;
    var CWS_LABELS = [
      "add to chrome", "add to edge", "add extension", "add to chromium",
      "add to microsoft edge", "add to microsoftedge",
      "zu chrome hinzufügen", "zu chrome hinzufugen", "zu microsoft edge hinzufügen",
      "ajouter à chrome", "ajouter a chrome", "ajouter à microsoft edge",
      "añadir a chrome", "anadir a chrome", "añadir a microsoft edge",
      "adicionar ao chrome", "adicionar ao microsoft edge",
      "aggiungi a chrome", "aggiungi a microsoft edge",
      "dodaj do chrome", "toevoegen aan chrome",
      "добавить в chrome", "chrome に追加", "chrome에 추가", "添加至 chrome", "添加到 chrome"
    ];
    var AMO_LABELS = ["add to firefox", "install theme", "download file"];
    var lastSent = 0;
    var duplicateSent = false;

    function labelOf(el) {
      var t = (el.innerText || el.textContent || "").replace(/\s+/g, " ").trim().toLowerCase();
      var a = (el.getAttribute && el.getAttribute("aria-label")) || "";
      return (t + " " + a.trim().toLowerCase()).trim();
    }

    function isDetailPage() {
      var p = location.pathname;
      return isCws ? /\/detail\//.test(p) : /\/addon\//.test(p);
    }

    function installControlFrom(node) {
      if (!node || node.nodeType !== 1 || !node.closest) return null;
      var ctl = node.closest("button, a, [role='button']");
      if (!ctl) return null;
      var label = labelOf(ctl);
      if (REMOVE_WORDS.test(label)) return null;
      if (isCws) {
        if (ctl.closest(".kgmDH")) return ctl;
        for (var i = 0; i < CWS_LABELS.length; i++) {
          if (label === CWS_LABELS[i]) return ctl;
        }
        // Check the visible text and the accessible label separately, so a
        // button is still caught when its aria-label repeats the same action.
        var parts = [
          (ctl.innerText || ctl.textContent || ""),
          (ctl.getAttribute && ctl.getAttribute("aria-label")) || ""
        ];
        for (var k = 0; k < parts.length; k++) {
          var part = parts[k].replace(/\s+/g, " ").trim().toLowerCase();
          if (!part) continue;
          for (var m = 0; m < CWS_LABELS.length; m++) {
            if (part === CWS_LABELS[m]) return ctl;
          }
          if (/^(add to (microsoft edge|chrome|edge|chromium)|install extension)$/.test(part)) return ctl;
        }
        return null;
      }
      var cls = ctl.classList;
      if (cls && (cls.contains("InstallButtonWrapper-download-link") || cls.contains("AMInstallButton-button"))) {
        if (cls.contains("AMInstallButton-button--uninstall") || cls.contains("AMInstallButton-button--enable")) return null;
        return ctl;
      }
      for (var j = 0; j < AMO_LABELS.length; j++) {
        if (label === AMO_LABELS[j]) return ctl;
      }
      return null;
    }

    function findControl(e) {
      var path = typeof e.composedPath === "function" ? e.composedPath() : [e.target];
      for (var i = 0; i < path.length; i++) {
        var ctl = installControlFrom(path[i]);
        if (ctl) return ctl;
      }
      return null;
    }

    function send() {
      var now = Date.now();
      if (now - lastSent < 1500) {
        // Ask the browser to report the active install, without starting or
        // replacing one. Send this notification only once per interval.
        if (!duplicateSent) {
          duplicateSent = true;
          location.href = "https://oxide.localhost/install-from-store?duplicate=1&url=" + encodeURIComponent(location.href);
        }
        return;
      }
      lastSent = now;
      duplicateSent = false;
      location.href = "https://oxide.localhost/install-from-store?url=" + encodeURIComponent(location.href);
    }

    function onClick(e) {
      if (e.button !== undefined && e.button !== 0) return;
      if (!isDetailPage()) return;
      if (!findControl(e)) return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      send();
    }

    // Capture phase on window runs before the store's own delegated handlers.
    window.addEventListener("click", onClick, true);
    // Keep the press itself from reaching the store's or Edge's handlers.
    // The Oxide install starts only on click, so pressing and dragging away
    // does not start an install.
    function blockPress(e) {
      if (e.button !== undefined && e.button !== 0) return;
      if (!isDetailPage()) return;
      if (!findControl(e)) return;
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
    }
    window.addEventListener("pointerdown", blockPress, true);
    window.addEventListener("mousedown", blockPress, true);
  } catch (err) {
    /* never break the page */
  }
})();"#;

/// True when `url` is the store-install sentinel navigation, in any form a
/// platform may deliver it: `oxide://install-from-store?...` or, where wry maps
/// custom schemes (Windows), `http(s)://oxide.localhost/install-from-store?...`.
/// Also true for `oxide://localhost/install-from-store`.
pub fn is_store_install_sentinel(url: &str) -> bool {
    sentinel_parts(url).is_some()
}

/// Percent-decodes `path` once. Invalid escapes are kept literally. Returns
/// `None` if the decoded bytes are not UTF-8.
fn percent_decode_once(path: &str) -> Option<String> {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16);
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// True when `path` names the sentinel, comparing both the raw path and its
/// once percent-decoded form (so `/install%2Dfrom%2Dstore` is recognised and
/// always cancelled instead of being loaded).
fn is_sentinel_path(path: &str) -> bool {
    let matches = |p: &str| p == "/install-from-store" || p == "/install-from-store/";
    matches(path) || percent_decode_once(path).is_some_and(|d| d != path && matches(&d))
}

/// Same for the `oxide://install-from-store` host form.
fn is_sentinel_host(host: &str) -> bool {
    host == STORE_INSTALL_SENTINEL_HOST
        || percent_decode_once(host).is_some_and(|d| d == STORE_INSTALL_SENTINEL_HOST)
}

fn sentinel_parts(url: &str) -> Option<url::Url> {
    let trimmed = url.trim();
    if trimmed.len() > MAX_STORE_URL_LEN * 4 {
        return None;
    }
    let parsed = url::Url::parse(trimmed).ok()?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path();
    let ok = match parsed.scheme() {
        "oxide" => {
            (is_sentinel_host(&host) && (path.is_empty() || path == "/"))
                || (host == "localhost" && is_sentinel_path(path))
        }
        "http" | "https" => {
            parsed.port().is_none()
                && host == crate::webview::INTERNAL_MAPPED_HOST
                && is_sentinel_path(path)
        }
        _ => false,
    };
    ok.then_some(parsed)
}

/// Extracts the `url` query parameter from a sentinel URL.
pub fn store_install_sentinel_target(url: &str) -> Option<String> {
    let parsed = sentinel_parts(url)?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == "url")
        .map(|(_, v)| v.into_owned())
        .filter(|v| !v.is_empty())
}

/// True when `committed_url` is an HTTPS page whose host is exactly
/// `chromewebstore.google.com` or `addons.mozilla.org`.
pub fn is_store_page_url(committed_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(committed_url.trim()) else {
        return false;
    };
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.port().is_some_and(|p| p != 443) {
        return false;
    }
    matches!(
        parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
        Some("chromewebstore.google.com" | "addons.mozilla.org")
    )
}

/// Outcome of a sentinel navigation from a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreInstallRequest {
    /// Not a sentinel navigation.
    NotSentinel,
    /// Sentinel, but ignored (not on a store page, navigation pending,
    /// cooling down, or a review is already open).
    Rejected,
    /// Sentinel from a store page in a private window: ignore, tell the user.
    RejectedPrivate,
    /// Repeated request from a store page. Never starts an install.
    Duplicate,
    /// Start the store install flow for this store page URL. The install must
    /// always be confirmed by the user in the review modal.
    Install { url: String, store: &'static str },
}

/// Minimum time between two sentinel-triggered store installs in one tab.
pub const SENTINEL_INSTALL_COOLDOWN: Duration = Duration::from_secs(3);

/// Per-tab state a sentinel navigation is judged against.
#[derive(Debug, Clone, Copy)]
pub struct SentinelTabState<'a> {
    /// Committed top-level URL of the tab, or `None` while a browser-initiated
    /// navigation (address bar, Back/Forward) has not committed yet.
    pub committed_url: Option<&'a str>,
    pub private: bool,
    /// True while an extension install review is waiting for the user.
    pub review_pending: bool,
    /// True while this tab is inside its sentinel cooldown.
    pub cooling_down: bool,
}

/// The extension a store detail URL identifies, if it is one.
fn detail_target(url: &str) -> Option<StoreTarget> {
    if !is_store_page_url(url) {
        return None;
    }
    parse_store_url(url).ok()
}

fn url_host(url: &str) -> Option<String> {
    url::Url::parse(url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

/// Picks the store URL a sentinel install should download.
///
/// The `url` parameter is accepted only when the browser-reported page is an
/// extension detail page and both resolve to the same extension id/slug.
/// Otherwise the browser-reported page itself is used.
pub fn resolve_sentinel_store_url(target: &str, committed_url: &str) -> String {
    let committed = committed_url.trim();
    let Some(param) = store_install_sentinel_target(target) else {
        return committed.to_string();
    };
    let Some(param_target) = detail_target(&param) else {
        return committed.to_string();
    };
    let param_host = url_host(&param);
    if param_host.is_none() || param_host != url_host(committed) {
        return committed.to_string();
    }
    match detail_target(committed) {
        Some(committed_target) if committed_target == param_target => param,
        // Not a detail page, or a different extension: never take the
        // page-supplied parameter over the browser's own URL.
        _ => committed.to_string(),
    }
}

/// Chooses the store page URL a sentinel navigation is judged against.
///
/// `committed_url` is the URL of the last full top-level load. Store pages are
/// single-page apps, so after the user moves between extensions inside the
/// store it can still name the extension that was loaded first. `live_url` is
/// the webview's current source URL, which follows those in-page navigations.
/// The live URL is used only when it is an HTTPS page on the same exact store
/// host as the committed URL; otherwise the committed URL is kept, so the
/// committed-host check still decides whether the tab is on a store at all.
pub fn sentinel_page_url(committed_url: &str, live_url: Option<&str>) -> String {
    let committed = committed_url.trim();
    let Some(live) = live_url.map(str::trim).filter(|u| !u.is_empty()) else {
        return committed.to_string();
    };
    if is_store_install_sentinel(live) || !is_store_page_url(committed) || !is_store_page_url(live) {
        return committed.to_string();
    }
    if url_host(live).is_none() || url_host(live) != url_host(committed) {
        return committed.to_string();
    }
    live.to_string()
}

/// The page a new sentinel install is judged against: the live URL when it is
/// an extension detail page on the same store, otherwise the committed URL.
pub fn sentinel_detail_page_url(committed_url: &str, live_url: Option<&str>) -> String {
    let page = sentinel_page_url(committed_url, live_url);
    if detail_target(&page).is_some() {
        page
    } else {
        committed_url.trim().to_string()
    }
}

/// Decides what a tab navigation to `target` means.
///
/// The install only proceeds when no browser-initiated navigation is pending,
/// the tab's committed top-level URL is an HTTPS store page on an exact store
/// host, the window is not private, no review is already open and the tab is
/// not cooling down. The store URL is chosen by
/// [`resolve_sentinel_store_url`]. The caller always shows the review modal
/// for the result, Clean scans included.
pub fn store_install_request(target: &str, state: &SentinelTabState<'_>) -> StoreInstallRequest {
    if !is_store_install_sentinel(target) {
        return StoreInstallRequest::NotSentinel;
    }
    let Some(committed_url) = state.committed_url else {
        return StoreInstallRequest::Rejected;
    };
    if !is_store_page_url(committed_url) {
        return StoreInstallRequest::Rejected;
    }
    if state.private {
        return StoreInstallRequest::RejectedPrivate;
    }
    let duplicate = url::Url::parse(target.trim())
        .map(|u| u.query_pairs().any(|(k, v)| k == "duplicate" && v == "1"))
        .unwrap_or(false);
    // This flag can only reduce what the request does; it grants no access.
    if duplicate || state.review_pending || state.cooling_down {
        return StoreInstallRequest::Duplicate;
    }
    let url = resolve_sentinel_store_url(target, committed_url);
    let store = parse_store_url(&url)
        .map(|t| t.store_name())
        .unwrap_or_else(|_| {
            if url_host(committed_url).as_deref() == Some("addons.mozilla.org") {
                "Firefox Add-ons"
            } else {
                "Chrome Web Store"
            }
        });
    StoreInstallRequest::Install { url, store }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "cjpalhdlnbpafiamejdnhcphjbkeiagm";

    fn chrome(input: &str) -> String {
        match parse_store_url(input) {
            Ok(StoreTarget::ChromeWebStore { id }) => id,
            other => panic!("{input}: expected chrome target, got {other:?}"),
        }
    }

    fn amo(input: &str) -> String {
        match parse_store_url(input) {
            Ok(StoreTarget::FirefoxAmo { slug }) => slug,
            other => panic!("{input}: expected amo target, got {other:?}"),
        }
    }

    #[test]
    fn parses_chrome_web_store_urls() {
        assert_eq!(chrome(&format!("https://chromewebstore.google.com/detail/{ID}")), ID);
        assert_eq!(
            chrome(&format!("https://chromewebstore.google.com/detail/ublock-origin/{ID}")),
            ID
        );
        assert_eq!(
            chrome(&format!(
                "https://chromewebstore.google.com/detail/ublock-origin/{ID}/?hl=en"
            )),
            ID
        );
        assert_eq!(
            chrome(&format!(
                "  https://chromewebstore.google.com/detail/ublock-origin/{ID}?pli=1#reviews "
            )),
            ID
        );
        assert_eq!(
            chrome(&format!("https://chrome.google.com/webstore/detail/{ID}")),
            ID
        );
        assert_eq!(
            chrome(&format!(
                "https://chrome.google.com/webstore/detail/ublock-origin/{ID}/related?hl=en-US"
            )),
            ID
        );
        assert_eq!(chrome(ID), ID);
        assert_eq!(chrome(&format!("HTTPS://CHROMEWEBSTORE.GOOGLE.COM/detail/x/{ID}")), ID);
    }

    #[test]
    fn parses_firefox_amo_urls() {
        assert_eq!(amo("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/"), "ublock-origin");
        assert_eq!(amo("https://addons.mozilla.org/firefox/addon/ublock-origin"), "ublock-origin");
        assert_eq!(amo("https://addons.mozilla.org/de/firefox/addon/ublock-origin/?utm_source=x"), "ublock-origin");
        assert_eq!(amo("https://addons.mozilla.org/addon/ublock-origin"), "ublock-origin");
        assert_eq!(
            amo("https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/versions/"),
            "ublock-origin"
        );
        assert_eq!(amo("https://addons.mozilla.org/fr/android/addon/Adblock_Plus.v2/"), "Adblock_Plus.v2");
    }

    #[test]
    fn rejects_invalid_or_malicious_inputs() {
        let bad = [
            format!("http://chromewebstore.google.com/detail/{ID}"),
            "http://addons.mozilla.org/en-US/firefox/addon/ublock-origin/".to_string(),
            "https://evil.com/addon/foo".to_string(),
            format!("https://evil.com/detail/{ID}"),
            format!("https://chromewebstore.google.com.evil.com/detail/{ID}"),
            "https://addons.mozilla.org.evil.com/en-US/firefox/addon/foo".to_string(),
            format!("https://user@chromewebstore.google.com/detail/{ID}"),
            format!("https://chromewebstore.google.com:8443/detail/{ID}"),
            // bad id chars (q-z)
            "https://chromewebstore.google.com/detail/qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq".to_string(),
            "qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq".to_string(),
            // wrong length
            "cjpalhdlnbpafiamejdnhcphjbkeiag".to_string(),
            format!("{ID}a"),
            "https://chromewebstore.google.com/detail/short".to_string(),
            // legacy host without /webstore/detail
            format!("https://chrome.google.com/detail/{ID}"),
            // AMO slug path traversal / injection
            "https://addons.mozilla.org/en-US/firefox/addon/../admin".to_string(),
            "https://addons.mozilla.org/en-US/firefox/addon/..%2fadmin".to_string(),
            "https://addons.mozilla.org/en-US/firefox/addon/foo%2Fbar".to_string(),
            "https://addons.mozilla.org/en-US/firefox/addon/".to_string(),
            "https://addons.mozilla.org/en-US/firefox/addon/a..b".to_string(),
            format!("https://addons.mozilla.org/en-US/firefox/addon/{}", "a".repeat(129)),
            "https://addons.mozilla.org/en-US/firefox/addon/foo bar".to_string(),
            "javascript:alert(1)".to_string(),
            "file:///etc/passwd".to_string(),
            String::new(),
        ];
        for b in &bad {
            assert!(parse_store_url(b).is_err(), "should reject {b:?}");
        }
    }

    #[test]
    fn amo_file_host_allowlist() {
        assert!(amo_download_host_allowed("https://addons.mozilla.org/firefox/downloads/file/1/x.xpi"));
        assert!(amo_download_host_allowed("https://addons.cdn.mozilla.net/user-media/addons/1/x.xpi"));
        assert!(!amo_download_host_allowed("https://evil.com/x.xpi"));
        assert!(!amo_download_host_allowed("https://addons.mozilla.org.evil.com/x.xpi"));
        assert!(!amo_download_host_allowed("https://addons.cdn.mozilla.net.evil.com/x.xpi"));
        assert!(!amo_download_host_allowed("https://sub.addons.cdn.mozilla.net/x.xpi"));
        assert!(!amo_download_host_allowed("http://addons.mozilla.org/x.xpi"));
        assert!(!amo_download_host_allowed("https://127.0.0.1/x.xpi"));
        assert!(!amo_download_host_allowed("file:///etc/passwd"));
    }

    #[test]
    fn chrome_redirect_host_allowlist() {
        assert!(chrome_download_host_allowed(&chrome_download_url(ID)));
        assert!(chrome_download_host_allowed("https://clients2.googleusercontent.com/crx/blobs/x"));
        assert!(chrome_download_host_allowed("https://r3---sn-abc.gvt1.com/x"));
        assert!(!chrome_download_host_allowed("https://evil.com/x"));
        assert!(!chrome_download_host_allowed("https://google.com.evil.com/x"));
        assert!(!chrome_download_host_allowed("https://notgoogle.com/x"));
        assert!(!chrome_download_host_allowed("http://clients2.google.com/x"));
    }

    #[test]
    fn amo_json_file_url() {
        let ok = br#"{"current_version":{"file":{"url":"https://addons.mozilla.org/firefox/downloads/file/1/u.xpi"}}}"#;
        assert_eq!(
            amo_file_url_from_json(ok).unwrap(),
            "https://addons.mozilla.org/firefox/downloads/file/1/u.xpi"
        );
        let bad = br#"{"current_version":{"file":{"url":"https://evil.com/u.xpi"}}}"#;
        assert!(amo_file_url_from_json(bad).is_err());
        assert!(amo_file_url_from_json(br#"{}"#).is_err());
        assert!(amo_file_url_from_json(b"not json").is_err());
    }

    #[test]
    fn magic_checks_and_temp_file() {
        assert!(is_crx(b"Cr24\x03\x00"));
        assert!(is_zip(b"PK\x03\x04rest"));
        assert!(!is_zip(b"<html>"));
        let p = save_temp(b"PK\x03\x04", "xpi").unwrap();
        assert_eq!(p.extension().and_then(|e| e.to_str()), Some("xpi"));
        assert_eq!(fs::read(&p).unwrap(), b"PK\x03\x04");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
        remove_download(&p);
        assert!(!p.exists());
        let dir = p.parent().unwrap();
        assert_eq!(dir, download_dir());
        assert_ne!(dir, std::env::temp_dir(), "not saved directly in shared temp");
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap();
        assert_eq!(stem.len(), 32, "random file name: {stem}");
        assert!(stem.bytes().all(|b| b.is_ascii_hexdigit()));
        let p2 = save_temp(b"PK\x03\x04", "xpi").unwrap();
        assert_ne!(p, p2);
        remove_download(&p2);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
        }
    }

    #[test]
    fn stale_downloads_are_swept_but_fresh_ones_kept() {
        let dir = download_dir();
        ensure_private_dir(&dir).unwrap();
        let fresh = save_temp(b"PK\x03\x04", "xpi").unwrap();
        let old = dir.join("0123456789abcdef0123456789abcdef.crx");
        fs::write(&old, b"Cr24").unwrap();
        let past = std::time::SystemTime::now() - STALE_DOWNLOAD_AGE - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(past)
            .unwrap();
        sweep_stale_downloads(&dir);
        assert!(!old.exists());
        assert!(fresh.exists());
        remove_download(&fresh);
    }

    #[test]
    fn wall_clock_deadline_times_out_when_passed() {
        let future = Instant::now() + DOWNLOAD_DEADLINE;
        assert!(check_deadline(future).is_ok());
        let passed = Instant::now() - Duration::from_millis(1);
        assert_eq!(check_deadline(passed).unwrap_err(), TIMEOUT_MSG);
    }
}

#[cfg(test)]
mod size_limit_tests {
    use super::*;

    #[test]
    fn package_limits_match_and_size_errors_explain_the_limit() {
        assert_eq!(
            MAX_PACKAGE_BYTES,
            crate::extensions::package::MAX_ARCHIVE_BYTES
        );
        assert_eq!(MAX_PACKAGE_BYTES, 100 * 1024 * 1024);
        assert_eq!(
            too_large_message(Some(MAX_PACKAGE_BYTES + 1), MAX_PACKAGE_BYTES),
            "The store download is too large (100.00 MB); the limit is 100 MB"
        );
        assert_eq!(
            too_large_message(None, MAX_AMO_JSON_BYTES),
            "The store download is too large; the limit is 2 MB"
        );
    }
}

#[cfg(test)]
mod sentinel_tests {
    use super::*;

    const CWS: &str = "https://chromewebstore.google.com/detail/volume-master/jghecgabfgfdldnmbfkhmffcabddioke";
    const AMO: &str = "https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/";
    const CWS_OTHER: &str =
        "https://chromewebstore.google.com/detail/dark-reader/eimadpbcbfnmbkopoojfekhnkhdbieeh";

    fn on_page(url: &str) -> SentinelTabState<'_> {
        SentinelTabState {
            committed_url: Some(url),
            private: false,
            review_pending: false,
            cooling_down: false,
        }
    }

    fn sentinel_for(param: &str) -> String {
        format!(
            "oxide://install-from-store?url={}",
            url::form_urlencoded::byte_serialize(param.as_bytes()).collect::<String>()
        )
    }

    fn install(url: &str, store: &'static str) -> StoreInstallRequest {
        StoreInstallRequest::Install {
            url: url.to_string(),
            store,
        }
    }

    #[test]
    fn recognizes_sentinel_forms() {
        assert!(is_store_install_sentinel("oxide://install-from-store?url=https%3A%2F%2Fchromewebstore.google.com%2F"));
        assert!(is_store_install_sentinel("oxide://install-from-store/?url=x"));
        assert!(is_store_install_sentinel("OXIDE://Install-From-Store?url=x"));
        assert!(is_store_install_sentinel("oxide://localhost/install-from-store?url=x"));
        assert!(is_store_install_sentinel("http://oxide.localhost/install-from-store?url=x"));
        assert!(is_store_install_sentinel("https://oxide.localhost/install-from-store/?url=x"));
        assert!(is_store_install_sentinel("oxide://install-from-store"));
    }

    #[test]
    fn rejects_non_sentinel_urls() {
        for u in [
            "https://chromewebstore.google.com/detail/x",
            "oxide://settings",
            "oxide://install-from-store.evil?url=x",
            "oxide://install-from-store/extra?url=x",
            "http://oxide.localhost/ui/index.html",
            "http://oxide.localhost.evil.test/install-from-store?url=x",
            "http://oxide.localhost:8080/install-from-store?url=x",
            "http://user@oxide.localhost/install-from-store?url=x",
            "https://evil.test/install-from-store?url=x",
            "oxide-ext://install-from-store?url=x",
            "not a url",
        ] {
            assert!(!is_store_install_sentinel(u), "{u}");
            assert_eq!(
                store_install_request(u, &on_page(CWS)),
                StoreInstallRequest::NotSentinel,
                "{u}"
            );
        }
    }

    #[test]
    fn extracts_target_url() {
        let s = format!("oxide://install-from-store?url={}", url::form_urlencoded::byte_serialize(CWS.as_bytes()).collect::<String>());
        assert_eq!(store_install_sentinel_target(&s).as_deref(), Some(CWS));
        assert_eq!(store_install_sentinel_target("oxide://install-from-store"), None);
    }

    #[test]
    fn store_page_host_check_is_exact() {
        assert!(is_store_page_url(CWS));
        assert!(is_store_page_url(AMO));
        assert!(is_store_page_url("https://ChromeWebStore.Google.com/detail/a/b"));
        assert!(is_store_page_url("https://addons.mozilla.org:443/en-US/firefox/addon/x/"));
        for u in [
            "http://chromewebstore.google.com/detail/x",
            "https://www.chromewebstore.google.com/detail/x",
            "https://chromewebstore.google.com.evil.test/detail/x",
            "https://evilchromewebstore.google.com/",
            "https://addons.mozilla.org.evil.test/addon/x",
            "https://sub.addons.mozilla.org/addon/x",
            "https://chrome.google.com/webstore/detail/x",
            "https://addons.mozilla.org:8443/addon/x",
            "https://user@addons.mozilla.org/addon/x",
            "about:blank",
            "oxide://settings",
        ] {
            assert!(!is_store_page_url(u), "{u}");
        }
    }

    #[test]
    fn sentinel_installs_only_from_store_pages() {
        let s = format!("oxide://install-from-store?url={}", url::form_urlencoded::byte_serialize(CWS.as_bytes()).collect::<String>());
        assert_eq!(store_install_request(&s, &on_page(CWS)), install(CWS, "Chrome Web Store"));
        let mapped = format!("http://oxide.localhost/install-from-store?url={}", url::form_urlencoded::byte_serialize(AMO.as_bytes()).collect::<String>());
        assert_eq!(store_install_request(&mapped, &on_page(AMO)), install(AMO, "Firefox Add-ons"));
        // Private windows never install, but only a store page reports it.
        assert_eq!(
            store_install_request(&s, &SentinelTabState { private: true, ..on_page(CWS) }),
            StoreInstallRequest::RejectedPrivate
        );
        assert_eq!(
            store_install_request(&s, &SentinelTabState { private: true, ..on_page("https://evil.test/") }),
            StoreInstallRequest::Rejected
        );
        // Other sites cannot trigger it by navigating to the sentinel.
        assert_eq!(store_install_request(&s, &on_page("https://evil.test/")), StoreInstallRequest::Rejected);
        assert_eq!(store_install_request(&s, &on_page("https://chromewebstore.google.com.evil.test/")), StoreInstallRequest::Rejected);
        assert_eq!(store_install_request(&s, &on_page("http://chromewebstore.google.com/detail/x")), StoreInstallRequest::Rejected);
        assert_eq!(store_install_request(&s, &on_page("")), StoreInstallRequest::Rejected);
    }

    #[test]
    fn sentinel_param_must_match_committed_store() {
        // Param on a different store, or not a store URL, falls back to the committed URL.
        let bad = format!("oxide://install-from-store?url={}", url::form_urlencoded::byte_serialize(AMO.as_bytes()).collect::<String>());
        assert_eq!(store_install_request(&bad, &on_page(CWS)), install(CWS, "Chrome Web Store"));
        let evil = "oxide://install-from-store?url=https%3A%2F%2Fevil.test%2Fdetail%2Fx";
        assert_eq!(store_install_request(evil, &on_page(CWS)), install(CWS, "Chrome Web Store"));
        // Store page that is not a detail page: falls back to committed URL, which
        // the normal install flow then rejects with a toast.
        let home = "https://chromewebstore.google.com/";
        assert_eq!(
            store_install_request("oxide://install-from-store", &on_page(home)),
            install(home, "Chrome Web Store")
        );
        // SPA navigation: the browser's live detail URL decides, never the param alone.
        let s = format!("oxide://install-from-store?url={}", url::form_urlencoded::byte_serialize(CWS.as_bytes()).collect::<String>());
        let home = "https://chromewebstore.google.com/";
        assert_eq!(store_install_request(&s, &on_page(home)), install(home, "Chrome Web Store"));
        let page = sentinel_detail_page_url(home, Some(CWS));
        assert_eq!(store_install_request(&s, &on_page(&page)), install(CWS, "Chrome Web Store"));
    }

    #[test]
    fn sentinel_push_state_to_non_detail_page_cannot_choose_another_extension() {
        let search = "https://chromewebstore.google.com/search/x";
        let request_b = sentinel_for(CWS_OTHER);
        let resolved = |committed: &str, live: Option<&str>, req: &str| {
            let page = sentinel_detail_page_url(committed, live);
            match store_install_request(req, &on_page(&page)) {
                StoreInstallRequest::Install { url, .. } => url,
                other => panic!("unexpected {other:?}"),
            }
        };
        assert_eq!(resolved(CWS, Some(search), &request_b), CWS);
        let home = "https://chromewebstore.google.com/";
        assert_eq!(resolved(home, Some(search), &request_b), home);
        assert_eq!(resolved(home, None, &request_b), home);
        // Live detail page B: B is accepted, and a param naming A is ignored.
        assert_eq!(resolved(CWS, Some(CWS_OTHER), &request_b), CWS_OTHER);
        assert_eq!(resolved(CWS, Some(CWS_OTHER), &sentinel_for(CWS)), CWS_OTHER);
        // A live URL on another host is ignored.
        assert_eq!(resolved(CWS, Some("https://evil.test/detail/x"), &request_b), CWS);
    }

    #[test]
    fn hook_script_is_host_gated_and_has_no_ipc() {
        let js = STORE_INSTALL_HOOK_SCRIPT;
        assert!(js.contains("chromewebstore.google.com"));
        assert!(js.contains("addons.mozilla.org"));
        assert!(js.contains("https://oxide.localhost/install-from-store?url="));
        assert!(js.contains("window.top !== window"));
        assert!(!js.contains("ipc"));
        assert!(!js.contains("postMessage"));
    }

    #[test]
    fn recognizes_percent_encoded_sentinel_paths() {
        for u in [
            "https://oxide.localhost/install%2Dfrom%2Dstore?url=x",
            "http://oxide.localhost/install%2dfrom%2dstore/?url=x",
            "https://oxide.localhost/%69nstall-from-store?url=x",
            "https://oxide.localhost/install-from-stor%65",
            "oxide://localhost/install%2Dfrom%2Dstore?url=x",
            "oxide://install%2Dfrom%2Dstore?url=x",
            "oxide://INSTALL%2DFROM%2DSTORE",
        ] {
            assert!(is_store_install_sentinel(u), "{u}");
            // Recognised, so the navigation handler cancels it; off-store it is ignored.
            assert_eq!(
                store_install_request(u, &on_page("https://evil.test/")),
                StoreInstallRequest::Rejected,
                "{u}"
            );
        }
        let encoded = format!(
            "https://oxide.localhost/install%2Dfrom%2Dstore?url={}",
            url::form_urlencoded::byte_serialize(CWS.as_bytes()).collect::<String>()
        );
        assert_eq!(store_install_sentinel_target(&encoded).as_deref(), Some(CWS));
        assert_eq!(store_install_request(&encoded, &on_page(CWS)), install(CWS, "Chrome Web Store"));
        for u in [
            // Double encoding is decoded only once.
            "https://oxide.localhost/install%252Dfrom%252Dstore?url=x",
            // Encoded slash must not turn into the sentinel path.
            "https://oxide.localhost/install%2Ffrom-store?url=x",
            "https://oxide.localhost/install%2Dfrom%2Dstore/extra",
            "https://oxide.localhost/install%2Dfrom%2Dstore%2Fextra",
            "https://evil.test/install%2Dfrom%2Dstore?url=x",
            "https://oxide.localhost/%FF?url=x",
            "https://oxide.localhost/install%2-from-store",
        ] {
            assert!(!is_store_install_sentinel(u), "{u}");
        }
    }

    #[test]
    fn sentinel_rejected_while_browser_navigation_pending() {
        let s = sentinel_for(CWS);
        let pending = SentinelTabState {
            committed_url: None,
            ..on_page(CWS)
        };
        assert_eq!(store_install_request(&s, &pending), StoreInstallRequest::Rejected);
        let pending_private = SentinelTabState {
            committed_url: None,
            private: true,
            ..on_page(CWS)
        };
        assert_eq!(store_install_request(&s, &pending_private), StoreInstallRequest::Rejected);
    }

    #[test]
    fn sentinel_does_not_replace_open_review_or_bypass_cooldown() {
        let s = sentinel_for(CWS);
        assert_eq!(
            store_install_request(&s, &SentinelTabState { review_pending: true, ..on_page(CWS) }),
            StoreInstallRequest::Duplicate
        );
        assert_eq!(
            store_install_request(&s, &SentinelTabState { cooling_down: true, ..on_page(CWS) }),
            StoreInstallRequest::Duplicate
        );
        let duplicate = format!("{s}&duplicate=1");
        assert_eq!(store_install_request(&duplicate, &on_page(CWS)), StoreInstallRequest::Duplicate);
        assert_eq!(
            store_install_request(&duplicate, &on_page("https://evil.test/")),
            StoreInstallRequest::Rejected
        );
        assert_eq!(SENTINEL_INSTALL_COOLDOWN, Duration::from_secs(3));
    }

    #[test]
    fn sentinel_param_cannot_name_a_different_extension() {
        // Committed detail page A, param names B on the same store: A wins.
        let s = sentinel_for(CWS_OTHER);
        assert_eq!(store_install_request(&s, &on_page(CWS)), install(CWS, "Chrome Web Store"));
        // Same extension, different slug text / query: the param is fine.
        let same = sentinel_for(
            "https://chromewebstore.google.com/detail/anderer-name/jghecgabfgfdldnmbfkhmffcabddioke?hl=de",
        );
        assert_eq!(
            store_install_request(&same, &on_page(CWS)),
            install(
                "https://chromewebstore.google.com/detail/anderer-name/jghecgabfgfdldnmbfkhmffcabddioke?hl=de",
                "Chrome Web Store"
            )
        );
        // AMO: committed ublock-origin, param names another add-on.
        let amo_other = sentinel_for("https://addons.mozilla.org/en-US/firefox/addon/darkreader/");
        assert_eq!(store_install_request(&amo_other, &on_page(AMO)), install(AMO, "Firefox Add-ons"));
        // AMO stale SPA: the live detail page decides; the param alone does not.
        let amo_home = "https://addons.mozilla.org/en-US/firefox/";
        assert_eq!(
            store_install_request(&sentinel_for(AMO), &on_page(amo_home)),
            install(amo_home, "Firefox Add-ons")
        );
        assert_eq!(
            store_install_request(&sentinel_for(AMO), &on_page(&sentinel_detail_page_url(amo_home, Some(AMO)))),
            install(AMO, "Firefox Add-ons")
        );
        // Committed detail page with sub-path still counts as that extension.
        let amo_versions = "https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/versions/";
        assert_eq!(store_install_request(&amo_other, &on_page(amo_versions)), install(amo_versions, "Firefox Add-ons"));
    }
}

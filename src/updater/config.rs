//! Update feed, channel, and signing key configuration.
//!
//! Switching the update feed to a different public repository is a one-line
//! change to [`UPDATE_FEED_URL`] (and [`UPDATE_RELEASES_PAGE_URL`]).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

/// GitHub Releases API endpoint for Oxide's public release channel.
///
/// Switching to another public repository is a one-line change here.
pub const UPDATE_FEED_URL: &str =
    "https://api.github.com/repos/the-homemade/oxide/releases";

/// Public GitHub Releases page used for release notes links and package-manager
/// update notifications.
pub const UPDATE_RELEASES_PAGE_URL: &str =
    "https://github.com/the-homemade/oxide/releases";

/// Base64-encoded 32-byte Ed25519 public key used to verify `update-manifest.json`
/// and every downloaded release artifact.
pub const UPDATE_SIGNING_PUBLIC_KEY: &str = "HIPZ4b407PuFPTXd2TyyGobC3MyKnc32xU4YsBoDzro=";

/// Identifier of the current update signing key, written into every signed
/// manifest as `key_id` so signing keys can be rotated later.
pub const UPDATE_SIGNING_KEY_ID: &str = "oxide-2026-1";

/// Known update signing keys as `(key_id, base64 public key)`.
///
/// To rotate, add the new key here in a release signed by the old key, then
/// remove the old key in a later release.
pub const UPDATE_SIGNING_KEYS: &[(&str, &str)] =
    &[(UPDATE_SIGNING_KEY_ID, UPDATE_SIGNING_PUBLIC_KEY)];

/// Returns the public key for `key_id`, or `None` if the id is unknown.
pub fn public_key_for_id(key_id: &str) -> Option<&'static str> {
    UPDATE_SIGNING_KEYS
        .iter()
        .find(|(id, _)| *id == key_id)
        .map(|(_, key)| *key)
}

/// Delay after startup before running the first automatic update check.
pub const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(15);

/// Interval between automatic background update checks while Oxide is running.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

/// Maximum size of the GitHub Releases API response (2 MiB).
pub const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;

/// Maximum size of `update-manifest.json` (256 KiB).
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// Maximum size of a detached `.sig` file (4 KiB).
pub const MAX_SIGNATURE_BYTES: usize = 4 * 1024;

/// Maximum size of a downloaded update artifact (256 MiB).
pub const MAX_ARTIFACT_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum total uncompressed size when extracting a portable archive (512 MiB).
pub const MAX_EXTRACTED_BYTES: u64 = 512 * 1024 * 1024;

/// Plain `User-Agent` sent to the releases endpoint. Carries no device, OS, or
/// user identifiers.
pub fn user_agent() -> String {
    format!("Oxide/{}", env!("CARGO_PKG_VERSION"))
}

/// Update release channel.
///
/// Defaults to `Beta` while all Oxide releases are beta builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    /// Stable releases only (skips prereleases).
    Stable,
    /// Includes beta / prerelease builds.
    #[default]
    Beta,
}

#[allow(dead_code)]
impl UpdateChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Beta => "beta",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => Some(UpdateChannel::Stable),
            "beta" => Some(UpdateChannel::Beta),
            _ => None,
        }
    }
}

/// Effective feed URL.
///
/// In release builds this always returns [`UPDATE_FEED_URL`]. In debug and test
/// builds, `OXIDE_UPDATE_FEED_URL` may override it (including `http://127.0.0.1`
/// or `http://localhost` for local end-to-end testing).
pub fn effective_feed_url() -> String {
    #[cfg(any(debug_assertions, test))]
    {
        if let Ok(override_url) = std::env::var("OXIDE_UPDATE_FEED_URL") {
            let trimmed = override_url.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    UPDATE_FEED_URL.to_string()
}

/// Effective base64 public key.
///
/// In release builds this always returns [`UPDATE_SIGNING_PUBLIC_KEY`]. In debug
/// and test builds, `OXIDE_UPDATE_PUBLIC_KEY` may override it for local testing.
pub fn effective_public_key() -> String {
    #[cfg(any(debug_assertions, test))]
    {
        if let Ok(override_key) = std::env::var("OXIDE_UPDATE_PUBLIC_KEY") {
            let trimmed = override_key.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    UPDATE_SIGNING_PUBLIC_KEY.to_string()
}

/// Returns `true` if `url` is a localhost HTTP URL (only permitted in debug/test).
#[cfg(any(debug_assertions, test))]
fn is_debug_localhost_http(parsed: &Url) -> bool {
    if parsed.scheme() != "http" {
        return false;
    }
    matches!(
        parsed.host_str(),
        Some("127.0.0.1") | Some("localhost") | Some("[::1]")
    )
}

/// Validates that an update feed or asset download URL uses HTTPS.
///
/// In debug/test builds, `http://127.0.0.1`, `http://localhost`, and `http://[::1]`
/// are also accepted when `allow_localhost_http` is true.
pub fn validate_update_url(raw: &str, allow_localhost_http: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("invalid update URL: {e}"))?;
    if parsed.scheme() == "https" && parsed.host_str().is_some() {
        return Ok(parsed);
    }
    #[cfg(any(debug_assertions, test))]
    if allow_localhost_http && is_debug_localhost_http(&parsed) {
        return Ok(parsed);
    }
    #[cfg(not(any(debug_assertions, test)))]
    let _ = allow_localhost_http;
    Err(format!("update URL must use HTTPS: {raw}"))
}

/// Validates a release notes URL before opening it in a browser tab.
///
/// Only HTTPS links to the configured releases host (`github.com/the-homemade/oxide`)
/// are accepted.
pub fn validate_release_notes_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|e| format!("invalid release notes URL: {e}"))?;
    if parsed.scheme() == "https"
        && parsed.host_str() == Some("github.com")
        && parsed.path().starts_with("/the-homemade/oxide/")
    {
        return Ok(parsed);
    }
    #[cfg(any(debug_assertions, test))]
    if is_debug_localhost_http(&parsed) {
        return Ok(parsed);
    }
    Err(format!("disallowed release notes URL: {raw}"))
}

/// Formats the current version label shown in Settings (e.g. `v0.1.5-beta` on
/// the beta channel when the package version has no prerelease suffix).
pub fn display_current_version(channel: UpdateChannel) -> String {
    let pkg = env!("CARGO_PKG_VERSION");
    if pkg.contains('-') {
        format!("v{pkg}")
    } else if channel == UpdateChannel::Beta {
        format!("v{pkg}-beta")
    } else {
        format!("v{pkg}")
    }
}

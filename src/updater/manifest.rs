//! Release feed parsing, semver comparison, channel filtering, and signed
//! `update-manifest.json` handling.

use std::collections::BTreeMap;

use semver::Version;
use serde::{Deserialize, Serialize};

use super::config::{validate_update_url, UpdateChannel};

/// Name of the signed manifest file attached to each release.
pub const MANIFEST_ASSET_NAME: &str = "update-manifest.json";
/// Name of the detached Ed25519 signature for `update-manifest.json`.
pub const MANIFEST_SIG_ASSET_NAME: &str = "update-manifest.json.sig";

/// Subset of a GitHub Release API object needed by the updater.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GitHubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub html_url: Option<String>,
    #[serde(default)]
    pub assets: Vec<GitHubAsset>,
}

/// Subset of a GitHub Release Asset API object.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GitHubAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// Signed `update-manifest.json` published alongside every release.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: String,
    /// Identifier of the signing key (see `config::UPDATE_SIGNING_KEYS`).
    pub key_id: String,
    /// Signed release channel: `stable` or `beta`.
    pub channel: String,
    /// Signed expiry timestamp (RFC 3339). Manifests past this time are rejected.
    pub expires: String,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    pub assets: BTreeMap<String, ManifestAsset>,
}

/// One platform asset entry inside [`UpdateManifest`].
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct ManifestAsset {
    pub name: String,
    pub sha256: String,
}

/// Target platform + packaging combination used to pick an asset key from
/// `update-manifest.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformTarget {
    WindowsMsi,
    WindowsPortable,
    LinuxAppImage,
    LinuxPortable,
    LinuxSystemPackage,
}

impl PlatformTarget {
    /// Primary asset key in `update-manifest.json` for this target.
    #[allow(dead_code)]
    pub fn asset_key(self) -> &'static str {
        match self {
            PlatformTarget::WindowsMsi => "windows-x86_64-msi",
            PlatformTarget::WindowsPortable => "windows-x86_64-zip",
            PlatformTarget::LinuxAppImage => "linux-x86_64-appimage",
            PlatformTarget::LinuxPortable => "linux-x86_64-tarball",
            PlatformTarget::LinuxSystemPackage => "linux-x86_64-deb",
        }
    }

    /// Fallback asset keys if the primary key is absent (for example, while the
    /// installer pipeline is still rolling out).
    pub fn fallback_asset_keys(self) -> &'static [&'static str] {
        match self {
            PlatformTarget::WindowsMsi => &["windows-x86_64-msi"],
            PlatformTarget::WindowsPortable => &["windows-x86_64-zip"],
            PlatformTarget::LinuxAppImage => &["linux-x86_64-appimage"],
            PlatformTarget::LinuxPortable => &["linux-x86_64-tarball"],
            PlatformTarget::LinuxSystemPackage => &["linux-x86_64-deb", "linux-x86_64-rpm"],
        }
    }
}

/// Resolved download URLs and metadata for a verified update asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAsset {
    pub key: String,
    pub name: String,
    pub sha256: String,
    pub download_url: String,
    pub sig_url: String,
    pub size: Option<u64>,
}

/// Parses the running binary's Cargo package version.
pub fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION"))
        .unwrap_or_else(|_| Version::new(0, 1, 0))
}

/// Parses a release tag like `v0.1.6` or `v0.1.6-beta.1` into a semver [`Version`].
pub fn parse_version_tag(tag: &str) -> Option<Version> {
    let trimmed = tag.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(stripped).ok()
}

/// Returns a copy of `v` with semver build metadata removed, so `1.2.3+build`
/// compares equal to `1.2.3`.
pub fn without_build_metadata(v: &Version) -> Version {
    let mut v = v.clone();
    v.build = semver::BuildMetadata::EMPTY;
    v
}

/// Returns `true` iff `candidate` is strictly newer than `current`.
///
/// Build metadata is ignored. Rejects equal versions and downgrades.
pub fn is_newer_version(current: &Version, candidate: &Version) -> bool {
    without_build_metadata(candidate) > without_build_metadata(current)
}

/// Selects the highest eligible release newer than `current` for `channel`.
///
/// - Skips drafts.
/// - On `Stable`, skips releases marked `prerelease` or carrying a semver prerelease tag.
/// - Rejects any version `<= current` (anti-downgrade).
pub fn select_release<'a>(
    releases: &'a [GitHubRelease],
    current: &Version,
    channel: UpdateChannel,
) -> Option<(&'a GitHubRelease, Version)> {
    let mut best: Option<(&'a GitHubRelease, Version)> = None;
    for rel in releases {
        if rel.draft {
            continue;
        }
        let Some(ver) = parse_version_tag(&rel.tag_name) else {
            continue;
        };
        if channel == UpdateChannel::Stable && (rel.prerelease || !ver.pre.is_empty()) {
            continue;
        }
        if !is_newer_version(current, &ver) {
            continue;
        }
        match &best {
            Some((_, best_ver))
                if without_build_metadata(&ver) <= without_build_metadata(best_ver) => {}
            _ => best = Some((rel, ver)),
        }
    }
    best
}

/// Finds `update-manifest.json` and `update-manifest.json.sig` URLs in a release.
pub fn find_manifest_urls(
    release: &GitHubRelease,
    allow_localhost_http: bool,
) -> Result<(String, String), String> {
    let manifest = release
        .assets
        .iter()
        .find(|a| a.name == MANIFEST_ASSET_NAME)
        .ok_or_else(|| format!("release {} is missing {MANIFEST_ASSET_NAME}", release.tag_name))?;
    let sig = release
        .assets
        .iter()
        .find(|a| a.name == MANIFEST_SIG_ASSET_NAME)
        .ok_or_else(|| {
            format!(
                "release {} is missing {MANIFEST_SIG_ASSET_NAME}",
                release.tag_name
            )
        })?;
    let manifest_url = validate_update_url(&manifest.browser_download_url, allow_localhost_http)?;
    let sig_url = validate_update_url(&sig.browser_download_url, allow_localhost_http)?;
    Ok((manifest_url.to_string(), sig_url.to_string()))
}

/// Parses `update-manifest.json` and enforces that its version matches `expected_version`
/// and is strictly newer than `current` (anti-downgrade).
pub fn parse_and_validate_manifest(
    bytes: &[u8],
    current: &Version,
    expected_version: &Version,
    client_channel: UpdateChannel,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<UpdateManifest, String> {
    let manifest: UpdateManifest = serde_json::from_slice(bytes)
        .map_err(|e| format!("invalid update-manifest.json: {e}"))?;
    let manifest_ver = parse_version_tag(&manifest.version)
        .ok_or_else(|| format!("invalid version in manifest: {}", manifest.version))?;
    if !is_newer_version(current, &manifest_ver) {
        return Err(format!(
            "manifest version {manifest_ver} is not newer than current {current}"
        ));
    }
    if without_build_metadata(&manifest_ver) != without_build_metadata(expected_version) {
        return Err(format!(
            "manifest version {manifest_ver} does not match release version {expected_version}"
        ));
    }

    // Signed channel.
    let manifest_channel = match manifest.channel.trim().to_ascii_lowercase().as_str() {
        "stable" => UpdateChannel::Stable,
        "beta" => UpdateChannel::Beta,
        other => return Err(format!("unknown update channel in manifest: {other}")),
    };
    // The signed channel is authoritative: betas may be plain vX.Y.Z tags whose
    // annotated tag message says "(Beta)", so no prerelease-id rule is applied.
    if client_channel == UpdateChannel::Stable && manifest_channel != UpdateChannel::Stable {
        return Err("manifest is for the beta channel, but this install uses stable".to_string());
    }

    // Signed expiry (freeze protection).
    let expires = chrono::DateTime::parse_from_rfc3339(manifest.expires.trim())
        .map_err(|e| format!("invalid expires timestamp in manifest: {e}"))?;
    if expires.with_timezone(&chrono::Utc) <= now {
        return Err(format!("update manifest expired at {}", manifest.expires));
    }

    Ok(manifest)
}

/// Reads the `key_id` from manifest bytes that have NOT yet been verified.
///
/// The id is only used to pick a known public key; the signature check that
/// follows is what authenticates the manifest.
pub fn unverified_key_id(bytes: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct KeyIdOnly {
        key_id: String,
    }
    let parsed: KeyIdOnly = serde_json::from_slice(bytes)
        .map_err(|e| format!("update manifest is missing key_id: {e}"))?;
    Ok(parsed.key_id)
}

/// Selects the right asset for `target` from a verified manifest and resolves its
/// download and `.sig` URLs from the GitHub release asset list.
pub fn resolve_asset_for_target(
    manifest: &UpdateManifest,
    release: &GitHubRelease,
    target: PlatformTarget,
    allow_localhost_http: bool,
) -> Result<Option<ResolvedAsset>, String> {
    let mut chosen: Option<(&str, &ManifestAsset)> = None;
    for &key in target.fallback_asset_keys() {
        if let Some(entry) = manifest.assets.get(key) {
            chosen = Some((key, entry));
            break;
        }
    }
    let Some((key, entry)) = chosen else {
        return Ok(None);
    };

    // Guard against path traversal in manifest asset names.
    if entry.name.is_empty()
        || entry.name.contains('/')
        || entry.name.contains('\\')
        || entry.name.contains("..")
    {
        return Err(format!("unsafe asset name in manifest: {}", entry.name));
    }

    let sig_name = format!("{}.sig", entry.name);
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == entry.name)
        .ok_or_else(|| format!("release is missing asset {}", entry.name))?;
    let sig_asset = release
        .assets
        .iter()
        .find(|a| a.name == sig_name)
        .ok_or_else(|| format!("release is missing signature {sig_name}"))?;

    let download_url = validate_update_url(&asset.browser_download_url, allow_localhost_http)?;
    let sig_url = validate_update_url(&sig_asset.browser_download_url, allow_localhost_http)?;

    Ok(Some(ResolvedAsset {
        key: key.to_string(),
        name: entry.name.clone(),
        sha256: entry.sha256.clone(),
        download_url: download_url.to_string(),
        sig_url: sig_url.to_string(),
        size: if asset.size > 0 { Some(asset.size) } else { None },
    }))
}

/// Decides the release channel for a tag.
///
/// Beta if the version has a prerelease id (contains `-`), or the annotated tag
/// message contains "beta" (case-insensitive); otherwise stable. This is the
/// same rule as the release workflow's prerelease decision (installer PR #20)
/// and `scripts/release-channel.sh`, which the signed `channel` field uses.
#[cfg_attr(not(test), allow(dead_code))]
pub fn release_channel_for_tag(tag: &str, annotated_tag_message: Option<&str>) -> UpdateChannel {
    let trimmed = tag.trim();
    let version = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    if version.contains('-') {
        return UpdateChannel::Beta;
    }
    if annotated_tag_message
        .map(|m| m.to_ascii_lowercase().contains("beta"))
        .unwrap_or(false)
    {
        return UpdateChannel::Beta;
    }
    UpdateChannel::Stable
}

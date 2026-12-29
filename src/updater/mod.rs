//! Built-in Oxide auto-updater.
//!
//! Checks the public GitHub Releases endpoint configured in [`config::UPDATE_FEED_URL`],
//! verifies Ed25519 signatures and SHA-256 digests on both `update-manifest.json`
//! and the platform update artifact, rejects downgrades, and installs in-place
//! without requiring a manual reinstall.

pub mod config;
pub mod install;
pub mod manifest;
pub mod verify;

use std::fs;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Serialize;

pub use config::{
    display_current_version, validate_release_notes_url, UpdateChannel, UPDATE_RELEASES_PAGE_URL,
};
pub use install::{cleanup_old_binaries, detect_install_kind, InstallKind};
use manifest::{
    current_version, find_manifest_urls, parse_and_validate_manifest, resolve_asset_for_target,
    select_release, GitHubRelease, ResolvedAsset,
};

/// Current lifecycle state of the updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Verifying,
    Ready,
    Error,
}

/// Snapshot of updater state sent to the chrome UI via `ChromeEvent::UpdateState`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateSnapshot {
    pub status: UpdateStatus,
    pub current_version: String,
    pub channel: UpdateChannel,
    pub auto_check: bool,
    pub install_kind: String,
    pub can_self_update: bool,
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_url: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
    pub dismissed: bool,
    pub last_checked: Option<String>,
}

#[derive(Debug, Clone)]
struct PendingRelease {
    version: String,
    release_url: String,
    notes: Option<String>,
    asset: Option<ResolvedAsset>,
    allow_localhost_http: bool,
    pubkey_b64: String,
}

struct UpdaterCore {
    status: UpdateStatus,
    channel: UpdateChannel,
    auto_check: bool,
    install_kind: InstallKind,
    available_version: Option<String>,
    release_notes: Option<String>,
    release_url: Option<String>,
    downloaded_bytes: u64,
    total_bytes: Option<u64>,
    error: Option<String>,
    dismissed: bool,
    last_checked: Option<String>,
    pending: Option<PendingRelease>,
    staged_artifact: Option<install::StagedUpdate>,
    busy: bool,
}

impl UpdaterCore {
    fn snapshot(&self) -> UpdateSnapshot {
        let can_self_update = self.install_kind.supports_in_place_update()
            && self
                .pending
                .as_ref()
                .map(|p| p.asset.is_some())
                .unwrap_or(self.install_kind.supports_in_place_update());
        UpdateSnapshot {
            status: self.status,
            current_version: display_current_version(self.channel),
            channel: self.channel,
            auto_check: self.auto_check,
            install_kind: self.install_kind.as_str().to_string(),
            can_self_update,
            available_version: self.available_version.clone(),
            release_notes: self.release_notes.clone(),
            release_url: self.release_url.clone(),
            downloaded_bytes: self.downloaded_bytes,
            total_bytes: self.total_bytes,
            error: self.error.clone(),
            dismissed: self.dismissed,
            last_checked: self.last_checked.clone(),
        }
    }
}

type NotifyFn = Arc<dyn Fn(UpdateSnapshot) + Send + Sync>;

/// Thread-safe handle to the background updater.
#[derive(Clone)]
pub struct UpdaterHandle {
    core: Arc<Mutex<UpdaterCore>>,
    notify: NotifyFn,
    stop: Arc<AtomicBool>,
}

impl UpdaterHandle {
    /// Creates a new updater handle with initial settings and a UI notification callback.
    pub fn new(
        auto_check: bool,
        channel: UpdateChannel,
        notify: impl Fn(UpdateSnapshot) + Send + Sync + 'static,
    ) -> Self {
        let install_kind = detect_install_kind();
        let core = UpdaterCore {
            status: UpdateStatus::Idle,
            channel,
            auto_check,
            install_kind,
            available_version: None,
            release_notes: None,
            release_url: None,
            downloaded_bytes: 0,
            total_bytes: None,
            error: None,
            dismissed: false,
            last_checked: None,
            pending: None,
            staged_artifact: None,
            busy: false,
        };
        Self {
            core: Arc::new(Mutex::new(core)),
            notify: Arc::new(notify),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns the current UI snapshot.
    pub fn snapshot(&self) -> UpdateSnapshot {
        self.core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshot()
    }

    /// Updates the configured auto-check toggle and release channel.
    pub fn apply_settings(&self, auto_check: bool, channel: UpdateChannel) {
        let snap = {
            let mut g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            g.auto_check = auto_check;
            g.channel = channel;
            g.snapshot()
        };
        (self.notify)(snap);
    }

    /// Dismisses the toolbar update pill for the current session.
    pub fn dismiss(&self) {
        let snap = {
            let mut g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            g.dismissed = true;
            g.snapshot()
        };
        (self.notify)(snap);
    }

    /// Returns the validated release notes URL for the currently available update
    /// (falling back to the public releases page).
    pub fn release_notes_url(&self) -> String {
        let candidate = {
            let g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            g.release_url.clone()
        };
        if let Some(raw) = candidate {
            if let Ok(valid) = validate_release_notes_url(&raw) {
                return valid.to_string();
            }
        }
        UPDATE_RELEASES_PAGE_URL.to_string()
    }

    /// Signals the periodic background checker thread to exit on shutdown.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Starts the background check loop (delayed at startup, then every ~6h).
    pub fn start_background_loop(&self) {
        let handle = self.clone();
        let stop = Arc::clone(&self.stop);
        let _ = std::thread::Builder::new()
            .name("oxide-updater-loop".into())
            .spawn(move || {
                // Sleep in 1s slices so shutdown exits promptly.
                if !sleep_interruptible(config::STARTUP_CHECK_DELAY, &stop) {
                    return;
                }
                loop {
                    let should_check = {
                        let g = handle.core.lock().unwrap_or_else(|e| e.into_inner());
                        g.auto_check && !g.busy && g.status != UpdateStatus::Ready
                    };
                    if should_check {
                        handle.check_now(false);
                    }
                    if !sleep_interruptible(config::CHECK_INTERVAL, &stop) {
                        return;
                    }
                }
            });
    }

    /// Runs an update check asynchronously on a worker thread.
    ///
    /// When `manual` is true, errors and "Up to date" are surfaced prominently in
    /// the UI and any previous session dismissal is cleared.
    pub fn check_now(&self, manual: bool) {
        let (channel, install_kind) = {
            let mut g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if g.busy {
                return;
            }
            g.busy = true;
            g.status = UpdateStatus::Checking;
            g.error = None;
            if manual {
                g.dismissed = false;
            }
            let snap = g.snapshot();
            let ch = g.channel;
            let ik = g.install_kind.clone();
            drop(g);
            (self.notify)(snap);
            (ch, ik)
        };

        let handle = self.clone();
        let _ = std::thread::Builder::new()
            .name("oxide-updater-check".into())
            .spawn(move || {
                let feed_url = config::effective_feed_url();
                let pubkey = config::effective_public_key();
                let allow_localhost = is_override_localhost(&feed_url);
                let result = run_check_sync(
                    &feed_url,
                    &pubkey,
                    channel,
                    &install_kind,
                    allow_localhost,
                );
                let now = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
                let snap = {
                    let mut g = handle.core.lock().unwrap_or_else(|e| e.into_inner());
                    g.busy = false;
                    g.last_checked = Some(now);
                    match result {
                        Ok(Some(pending)) => {
                            g.status = UpdateStatus::Available;
                            g.available_version = Some(pending.version.clone());
                            g.release_notes = pending.notes.clone();
                            g.release_url = Some(pending.release_url.clone());
                            g.downloaded_bytes = 0;
                            g.total_bytes = pending.asset.as_ref().and_then(|a| a.size);
                            g.error = None;
                            g.pending = Some(pending);
                            g.staged_artifact = None;
                        }
                        Ok(None) => {
                            g.status = UpdateStatus::UpToDate;
                            g.available_version = None;
                            g.release_notes = None;
                            g.release_url = None;
                            g.downloaded_bytes = 0;
                            g.total_bytes = None;
                            g.error = None;
                            g.pending = None;
                            g.staged_artifact = None;
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "update check failed");
                            if manual {
                                g.status = UpdateStatus::Error;
                                g.error = Some(e);
                            } else {
                                // Stay quiet on background network failures.
                                g.status = UpdateStatus::Idle;
                            }
                        }
                    }
                    g.snapshot()
                };
                (handle.notify)(snap);
            });
    }

    /// Downloads and verifies the currently available update on a worker thread.
    pub fn download_now(&self) {
        let pending = {
            let mut g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if g.busy || !g.install_kind.supports_in_place_update() {
                return;
            }
            let Some(p) = g.pending.clone() else {
                return;
            };
            if p.asset.is_none() {
                g.status = UpdateStatus::Error;
                g.error = Some(
                    "No compatible update package is available for this platform in this release."
                        .to_string(),
                );
                let snap = g.snapshot();
                drop(g);
                (self.notify)(snap);
                return;
            }
            g.busy = true;
            g.status = UpdateStatus::Downloading;
            g.downloaded_bytes = 0;
            g.total_bytes = p.asset.as_ref().and_then(|a| a.size);
            g.error = None;
            g.dismissed = false;
            let snap = g.snapshot();
            drop(g);
            (self.notify)(snap);
            p
        };

        let handle = self.clone();
        let _ = std::thread::Builder::new()
            .name("oxide-updater-download".into())
            .spawn(move || {
                let asset = match pending.asset.as_ref() {
                    Some(a) => a,
                    None => return,
                };
                let res = run_download_and_verify(
                    asset,
                    &pending.version,
                    &pending.pubkey_b64,
                    pending.allow_localhost_http,
                    |downloaded, total| {
                        let snap = {
                            let mut g = handle.core.lock().unwrap_or_else(|e| e.into_inner());
                            g.downloaded_bytes = downloaded;
                            if total.is_some() {
                                g.total_bytes = total;
                            }
                            g.snapshot()
                        };
                        (handle.notify)(snap);
                    },
                    || {
                        let snap = {
                            let mut g = handle.core.lock().unwrap_or_else(|e| e.into_inner());
                            g.status = UpdateStatus::Verifying;
                            g.snapshot()
                        };
                        (handle.notify)(snap);
                    },
                );
                let snap = {
                    let mut g = handle.core.lock().unwrap_or_else(|e| e.into_inner());
                    g.busy = false;
                    match res {
                        Ok(staged_path) => {
                            g.status = UpdateStatus::Ready;
                            g.staged_artifact = Some(staged_path);
                            g.error = None;
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "update download/verification failed");
                            g.status = UpdateStatus::Error;
                            g.error = Some(e);
                            g.staged_artifact = None;
                        }
                    }
                    g.snapshot()
                };
                (handle.notify)(snap);
            });
    }

    /// Applies the verified staged update and relaunches Oxide.
    ///
    /// Returns `Ok(())` when the update has been handed off and the caller should
    /// shut down and exit cleanly.
    pub fn apply_ready_update(&self) -> Result<(), String> {
        let (kind, staged) = {
            let g = self.core.lock().unwrap_or_else(|e| e.into_inner());
            if g.status != UpdateStatus::Ready {
                return Err("no verified update is ready to install".to_string());
            }
            let Some(staged) = g.staged_artifact.clone() else {
                return Err("staged update file is missing".to_string());
            };
            (g.install_kind.clone(), staged)
        };
        // apply_staged_update re-verifies the staged file against the digest and
        // signature kept in memory before installing from the verified bytes.
        install::apply_staged_update(&kind, &staged)
    }
}

fn sleep_interruptible(dur: Duration, stop: &AtomicBool) -> bool {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(Duration::from_secs(1)));
    }
    !stop.load(Ordering::Relaxed)
}

fn is_override_localhost(url: &str) -> bool {
    #[cfg(any(debug_assertions, test))]
    {
        url.starts_with("http://127.0.0.1")
            || url.starts_with("http://localhost")
            || url.starts_with("http://[::1]")
    }
    #[cfg(not(any(debug_assertions, test)))]
    {
        let _ = url;
        false
    }
}

fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(config::user_agent())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| format!("could not initialize HTTP client: {e}"))
}

async fn fetch_bounded_bytes(
    client: &reqwest::Client,
    raw_url: &str,
    max_bytes: usize,
    allow_localhost_http: bool,
) -> Result<Vec<u8>, String> {
    let validated = config::validate_update_url(raw_url, allow_localhost_http)?;
    let mut resp = client
        .get(validated)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("network request failed: {e}"))?;

    // Verify final URL after any redirects is still HTTPS (or debug localhost).
    config::validate_update_url(resp.url().as_str(), allow_localhost_http)?;

    if !resp.status().is_success() {
        return Err(format!("update server returned HTTP {}", resp.status().as_u16()));
    }

    let mut out = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("error reading response body: {e}"))?
    {
        if out.len().saturating_add(chunk.len()) > max_bytes {
            return Err("update response exceeded size limit".to_string());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn run_check_sync(
    feed_url: &str,
    pubkey_b64: &str,
    channel: UpdateChannel,
    install_kind: &InstallKind,
    allow_localhost_http: bool,
) -> Result<Option<PendingRelease>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("could not start updater runtime: {e}"))?;
    rt.block_on(check_once_async(
        feed_url,
        pubkey_b64,
        &current_version(),
        channel,
        install_kind,
        allow_localhost_http,
    ))
}

async fn check_once_async(
    feed_url: &str,
    pubkey_b64: &str,
    current: &semver::Version,
    channel: UpdateChannel,
    install_kind: &InstallKind,
    allow_localhost_http: bool,
) -> Result<Option<PendingRelease>, String> {
    let client = build_http_client()?;
    let feed_bytes = fetch_bounded_bytes(
        &client,
        feed_url,
        config::MAX_FEED_BYTES,
        allow_localhost_http,
    )
    .await?;
    let releases: Vec<GitHubRelease> = serde_json::from_slice(&feed_bytes)
        .map_err(|e| format!("could not parse releases feed: {e}"))?;

    let Some((release, ver)) = select_release(&releases, current, channel) else {
        return Ok(None);
    };

    let (manifest_url, manifest_sig_url) = find_manifest_urls(release, allow_localhost_http)?;
    let manifest_bytes = fetch_bounded_bytes(
        &client,
        &manifest_url,
        config::MAX_MANIFEST_BYTES,
        allow_localhost_http,
    )
    .await?;
    let manifest_sig = fetch_bounded_bytes(
        &client,
        &manifest_sig_url,
        config::MAX_SIGNATURE_BYTES,
        allow_localhost_http,
    )
    .await?;

    // Pick the verification key by the manifest's key_id (rotation support), then
    // verify the Ed25519 signature over update-manifest.json before trusting it.
    let key_id = manifest::unverified_key_id(&manifest_bytes)?;
    let manifest_key = manifest_verification_key(&key_id, pubkey_b64)?;
    verify::verify_signature(&manifest_bytes, &manifest_sig, &manifest_key)?;

    let manifest =
        parse_and_validate_manifest(&manifest_bytes, current, &ver, channel, Utc::now())?;
    let asset = resolve_asset_for_target(
        &manifest,
        release,
        install_kind.platform_target(),
        allow_localhost_http,
    )?;

    let release_url = release
        .html_url
        .as_deref()
        .and_then(|u| validate_release_notes_url(u).ok())
        .map(|u| u.to_string())
        .unwrap_or_else(|| UPDATE_RELEASES_PAGE_URL.to_string());

    // Only signed notes from the manifest are shown. The GitHub release body is
    // not signed, so it is never used as a fallback.
    let notes = manifest
        .notes
        .clone()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    Ok(Some(PendingRelease {
        version: ver.to_string(),
        release_url,
        notes,
        asset,
        allow_localhost_http,
        // Artifacts are signed by the same key as the manifest.
        pubkey_b64: manifest_key,
    }))
}

fn run_download_and_verify(
    asset: &ResolvedAsset,
    version: &str,
    pubkey_b64: &str,
    allow_localhost_http: bool,
    on_progress: impl Fn(u64, Option<u64>),
    on_verifying: impl Fn(),
) -> Result<install::StagedUpdate, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("could not start updater download runtime: {e}"))?;
    rt.block_on(download_and_verify_async(
        asset,
        version,
        pubkey_b64,
        allow_localhost_http,
        on_progress,
        on_verifying,
    ))
}

async fn download_and_verify_async(
    asset: &ResolvedAsset,
    version: &str,
    pubkey_b64: &str,
    allow_localhost_http: bool,
    on_progress: impl Fn(u64, Option<u64>),
    on_verifying: impl Fn(),
) -> Result<install::StagedUpdate, String> {
    use tokio::io::AsyncWriteExt;

    let client = build_http_client()?;

    // Download the detached .sig file first.
    let sig_bytes = fetch_bounded_bytes(
        &client,
        &asset.sig_url,
        config::MAX_SIGNATURE_BYTES,
        allow_localhost_http,
    )
    .await?;

    let validated = config::validate_update_url(&asset.download_url, allow_localhost_http)?;
    let mut resp = client
        .get(validated)
        .send()
        .await
        .map_err(|e| format!("update download failed: {e}"))?;
    config::validate_update_url(resp.url().as_str(), allow_localhost_http)?;
    if !resp.status().is_success() {
        return Err(format!(
            "update download returned HTTP {}",
            resp.status().as_u16()
        ));
    }

    let total = resp.content_length().or(asset.size);
    if let Some(len) = total {
        if len > config::MAX_ARTIFACT_BYTES {
            return Err("update package exceeds maximum allowed size".to_string());
        }
    }

    let staging_dir = install::updates_staging_dir().join(format!("v{version}"));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("could not create update staging dir: {e}"))?;
    let part_path = staging_dir.join(format!("{}.part", asset.name));
    let final_path = staging_dir.join(&asset.name);

    let mut file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| format!("could not create staging file: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut last_report = Instant::now();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("error downloading update: {e}"))?
    {
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > config::MAX_ARTIFACT_BYTES {
            drop(file);
            let _ = fs::remove_file(&part_path);
            return Err("update package exceeded maximum allowed size".to_string());
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("could not write update chunk: {e}"))?;
        if last_report.elapsed() >= Duration::from_millis(120) {
            on_progress(downloaded, total);
            last_report = Instant::now();
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("could not flush update file: {e}"))?;
    drop(file);
    on_progress(downloaded, total.or(Some(downloaded)));

    on_verifying();

    if let Err(e) = verify::verify_artifact_file(&part_path, &sig_bytes, &asset.sha256, pubkey_b64)
    {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("could not finalize verified update: {e}"))?;
    // Keep the expected digest and signature in memory for re-verification at install.
    Ok(install::StagedUpdate {
        path: final_path,
        sha256: asset.sha256.clone(),
        signature: sig_bytes,
        pubkey_b64: pubkey_b64.to_string(),
    })
}

/// Resolves the public key used to verify a manifest with the given `key_id`.
///
/// In debug/test builds, an `OXIDE_UPDATE_PUBLIC_KEY` override replaces the key
/// material, but the key id must still be a known one.
fn manifest_verification_key(key_id: &str, effective_key: &str) -> Result<String, String> {
    let key = config::public_key_for_id(key_id)
        .ok_or_else(|| format!("unknown update signing key id: {key_id}"))?;
    // In debug/test builds a public-key override replaces the key material for
    // every known key id, so local test feeds can be signed with a test key.
    #[cfg(any(debug_assertions, test))]
    if effective_key != config::UPDATE_SIGNING_PUBLIC_KEY {
        return Ok(effective_key.to_string());
    }
    #[cfg(not(any(debug_assertions, test)))]
    let _ = effective_key;
    Ok(key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use ed25519_dalek::{Signer, SigningKey};
    use manifest::{GitHubAsset, ManifestAsset, PlatformTarget, UpdateManifest};
    use semver::Version;
    use std::collections::BTreeMap;

    fn test_keypair() -> (SigningKey, String) {
        let signing = SigningKey::from_bytes(&[42u8; 32]);
        let pub_b64 = base64::engine::general_purpose::STANDARD
            .encode(signing.verifying_key().to_bytes());
        (signing, pub_b64)
    }

    fn sign_b64(key: &SigningKey, data: &[u8]) -> Vec<u8> {
        let sig = key.sign(data);
        base64::engine::general_purpose::STANDARD
            .encode(sig.to_bytes())
            .into_bytes()
    }

    fn make_release(tag: &str, prerelease: bool, draft: bool) -> GitHubRelease {
        GitHubRelease {
            tag_name: tag.to_string(),
            name: Some(tag.to_string()),
            body: Some(format!("Notes for {tag}")),
            draft,
            prerelease,
            html_url: Some(format!(
                "https://github.com/the-homemade/oxide/releases/tag/{tag}"
            )),
            assets: vec![
                GitHubAsset {
                    name: "update-manifest.json".to_string(),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/update-manifest.json"
                    ),
                    size: 512,
                },
                GitHubAsset {
                    name: "update-manifest.json.sig".to_string(),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/update-manifest.json.sig"
                    ),
                    size: 88,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-windows-x86_64.msi", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-windows-x86_64.msi",
                        tag.trim_start_matches('v')
                    ),
                    size: 1000,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-windows-x86_64.msi.sig", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-windows-x86_64.msi.sig",
                        tag.trim_start_matches('v')
                    ),
                    size: 88,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-windows-x86_64.zip", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-windows-x86_64.zip",
                        tag.trim_start_matches('v')
                    ),
                    size: 1000,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-windows-x86_64.zip.sig", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-windows-x86_64.zip.sig",
                        tag.trim_start_matches('v')
                    ),
                    size: 88,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-linux-x86_64.tar.gz", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-linux-x86_64.tar.gz",
                        tag.trim_start_matches('v')
                    ),
                    size: 1000,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-linux-x86_64.tar.gz.sig", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-linux-x86_64.tar.gz.sig",
                        tag.trim_start_matches('v')
                    ),
                    size: 88,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-linux-x86_64.AppImage", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-linux-x86_64.AppImage",
                        tag.trim_start_matches('v')
                    ),
                    size: 1000,
                },
                GitHubAsset {
                    name: format!("oxide-browser-{}-linux-x86_64.AppImage.sig", tag.trim_start_matches('v')),
                    browser_download_url: format!(
                        "https://github.com/the-homemade/oxide/releases/download/{tag}/oxide-browser-{}-linux-x86_64.AppImage.sig",
                        tag.trim_start_matches('v')
                    ),
                    size: 88,
                },
            ],
        }
    }

    #[test]
    fn embedded_public_key_decodes_cleanly() {
        verify::decode_public_key(config::UPDATE_SIGNING_PUBLIC_KEY)
            .expect("embedded public key must be valid 32-byte Ed25519 key");
    }

    #[test]
    fn version_comparison_and_channel_filtering() {
        let cur = Version::parse("0.1.5").unwrap();
        let releases = vec![
            make_release("v0.1.4", false, false),       // downgrade
            make_release("v0.1.5", false, false),       // same version
            make_release("v0.1.6-beta.1", true, false), // newer prerelease
            make_release("v0.2.0", false, true),        // draft (must skip)
            make_release("v0.1.6", false, false),       // newer stable
            make_release("v0.1.7-beta.1", true, false), // highest prerelease
        ];

        // Stable channel skips drafts and prereleases -> picks v0.1.6.
        let (rel, ver) = select_release(&releases, &cur, UpdateChannel::Stable).unwrap();
        assert_eq!(rel.tag_name, "v0.1.6");
        assert_eq!(ver, Version::parse("0.1.6").unwrap());

        // Beta channel includes prereleases -> picks v0.1.7-beta.1.
        let (rel, ver) = select_release(&releases, &cur, UpdateChannel::Beta).unwrap();
        assert_eq!(rel.tag_name, "v0.1.7-beta.1");
        assert_eq!(ver, Version::parse("0.1.7-beta.1").unwrap());
    }

    #[test]
    fn rejects_downgrades_and_same_version() {
        let cur = Version::parse("0.2.0").unwrap();
        let releases = vec![
            make_release("v0.1.5", false, false),
            make_release("v0.2.0-beta.1", true, false),
            make_release("v0.2.0", false, false),
        ];
        assert!(select_release(&releases, &cur, UpdateChannel::Beta).is_none());
        assert!(select_release(&releases, &cur, UpdateChannel::Stable).is_none());
    }

    #[test]
    fn manifest_parsing_and_downgrade_rejection() {
        let mut assets = BTreeMap::new();
        assets.insert(
            "linux-x86_64-tarball".to_string(),
            ManifestAsset {
                name: "oxide-browser-0.1.6-linux-x86_64.tar.gz".to_string(),
                sha256: "a".repeat(64),
            },
        );
        let manifest = UpdateManifest {
            version: "0.1.6".to_string(),
            key_id: config::UPDATE_SIGNING_KEY_ID.to_string(),
            channel: "stable".to_string(),
            expires: "2099-01-01T00:00:00Z".to_string(),
            pub_date: Some("2026-12-28T00:00:00Z".to_string()),
            notes: Some("Bug fixes".to_string()),
            assets,
        };
        let json = serde_json::to_vec(&manifest).unwrap();
        let cur = Version::parse("0.1.5").unwrap();
        let expected = Version::parse("0.1.6").unwrap();

        let parsed = parse_and_validate_manifest(&json, &cur, &expected, UpdateChannel::Beta, Utc::now()).unwrap();
        assert_eq!(parsed.version, "0.1.6");

        // Reject downgrade when current is already 0.1.6 or higher.
        assert!(parse_and_validate_manifest(&json, &expected, &expected, UpdateChannel::Beta, Utc::now()).is_err());
        assert!(
            parse_and_validate_manifest(&json, &Version::parse("0.2.0").unwrap(), &expected, UpdateChannel::Beta, Utc::now())
                .is_err()
        );
        // Reject mismatch between release version and manifest version.
        assert!(
            parse_and_validate_manifest(&json, &cur, &Version::parse("0.1.7").unwrap(), UpdateChannel::Beta, Utc::now()).is_err()
        );
    }

    #[test]
    fn signature_verification_good_bad_tampered() {
        let (signing, pub_b64) = test_keypair();
        let payload = b"oxide update payload v0.1.6";
        let sig_b64 = sign_b64(&signing, payload);
        let sig_raw = signing.sign(payload).to_bytes();

        // Both base64 and raw 64-byte signatures pass.
        verify::verify_signature(payload, &sig_b64, &pub_b64).unwrap();
        verify::verify_signature(payload, &sig_raw, &pub_b64).unwrap();

        // Tampered payload fails.
        let mut tampered = payload.to_vec();
        tampered[0] ^= 0xff;
        assert!(verify::verify_signature(&tampered, &sig_b64, &pub_b64).is_err());

        // Wrong public key fails.
        let other = SigningKey::from_bytes(&[99u8; 32]);
        let other_pub = base64::engine::general_purpose::STANDARD
            .encode(other.verifying_key().to_bytes());
        assert!(verify::verify_signature(payload, &sig_b64, &other_pub).is_err());

        // Corrupt signature fails.
        assert!(verify::verify_signature(payload, b"not-a-valid-sig", &pub_b64).is_err());
    }

    #[test]
    fn sha256_verification_checks_exact_match() {
        let hash = verify::sha256_hex(b"hello oxide");
        verify::verify_sha256(&hash, &hash).unwrap();
        verify::verify_sha256(&hash, &hash.to_uppercase()).unwrap();
        assert!(verify::verify_sha256(&hash, &"0".repeat(64)).is_err());
        assert!(verify::verify_sha256(&hash, "short").is_err());
    }

    #[test]
    fn https_only_and_release_notes_url_validation() {
        assert!(config::validate_update_url("https://api.github.com/repos/the-homemade/oxide/releases", false).is_ok());
        assert!(config::validate_update_url("http://example.com/releases", false).is_err());
        assert!(config::validate_update_url("file:///etc/passwd", false).is_err());
        assert!(config::validate_update_url("http://127.0.0.1:8080/releases", false).is_err());
        assert!(config::validate_update_url("http://127.0.0.1:8080/releases", true).is_ok());

        assert!(config::validate_release_notes_url(
            "https://github.com/the-homemade/oxide/releases/tag/v0.1.6"
        )
        .is_ok());
        assert!(config::validate_release_notes_url("https://evil.example/tag/v0.1.6").is_err());
        assert!(config::validate_release_notes_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn asset_selection_per_platform_and_path_traversal_guard() {
        let rel = make_release("v0.1.6", false, false);
        let mut assets = BTreeMap::new();
        for (key, name) in [
            ("windows-x86_64-msi", "oxide-browser-0.1.6-windows-x86_64.msi"),
            ("windows-x86_64-zip", "oxide-browser-0.1.6-windows-x86_64.zip"),
            ("linux-x86_64-tarball", "oxide-browser-0.1.6-linux-x86_64.tar.gz"),
            ("linux-x86_64-appimage", "oxide-browser-0.1.6-linux-x86_64.AppImage"),
        ] {
            assets.insert(
                key.to_string(),
                ManifestAsset {
                    name: name.to_string(),
                    sha256: "b".repeat(64),
                },
            );
        }
        let manifest = UpdateManifest {
            version: "0.1.6".to_string(),
            key_id: config::UPDATE_SIGNING_KEY_ID.to_string(),
            channel: "stable".to_string(),
            expires: "2099-01-01T00:00:00Z".to_string(),
            pub_date: None,
            notes: None,
            assets,
        };

        assert_eq!(
            resolve_asset_for_target(&manifest, &rel, PlatformTarget::WindowsMsi, false)
                .unwrap()
                .unwrap()
                .name,
            "oxide-browser-0.1.6-windows-x86_64.msi"
        );
        assert_eq!(
            resolve_asset_for_target(&manifest, &rel, PlatformTarget::WindowsPortable, false)
                .unwrap()
                .unwrap()
                .name,
            "oxide-browser-0.1.6-windows-x86_64.zip"
        );
        assert_eq!(
            resolve_asset_for_target(&manifest, &rel, PlatformTarget::LinuxPortable, false)
                .unwrap()
                .unwrap()
                .name,
            "oxide-browser-0.1.6-linux-x86_64.tar.gz"
        );
        assert_eq!(
            resolve_asset_for_target(&manifest, &rel, PlatformTarget::LinuxAppImage, false)
                .unwrap()
                .unwrap()
                .name,
            "oxide-browser-0.1.6-linux-x86_64.AppImage"
        );

        // Path traversal in manifest asset name must be rejected.
        let mut bad_assets = BTreeMap::new();
        bad_assets.insert(
            "linux-x86_64-tarball".to_string(),
            ManifestAsset {
                name: "../evil.tar.gz".to_string(),
                sha256: "b".repeat(64),
            },
        );
        let bad_manifest = UpdateManifest {
            version: "0.1.6".to_string(),
            key_id: config::UPDATE_SIGNING_KEY_ID.to_string(),
            channel: "stable".to_string(),
            expires: "2099-01-01T00:00:00Z".to_string(),
            pub_date: None,
            notes: None,
            assets: bad_assets,
        };
        assert!(
            resolve_asset_for_target(&bad_manifest, &rel, PlatformTarget::LinuxPortable, false)
                .is_err()
        );
    }

    #[test]
    fn linux_system_package_detection() {
        assert!(install::is_linux_system_install_path(std::path::Path::new(
            "/opt/oxide-browser/oxide-browser"
        )));
        assert!(install::is_linux_system_install_path(std::path::Path::new(
            "/usr/bin/oxide-browser"
        )));
        assert!(!install::is_linux_system_install_path(std::path::Path::new(
            "/home/user/oxide/oxide-browser"
        )));
    }

    #[cfg(unix)]
    #[test]
    fn local_http_end_to_end_check_download_verify_and_extract() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let (signing, pub_b64) = test_keypair();
        let tmp_dir = std::env::temp_dir().join(format!(
            "oxide-updater-e2e-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp_dir).unwrap();

        // Build a valid signed .tar.gz containing a mock oxide-browser binary + ui/index.html.
        let mut tar_gz_bytes = Vec::new();
        {
            let gz = GzEncoder::new(&mut tar_gz_bytes, Compression::default());
            let mut tar = tar::Builder::new(gz);

            let bin_data = b"#!/bin/sh\necho oxide-updated-0.9.0\n";
            let mut header = tar::Header::new_gnu();
            header.set_size(bin_data.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tar.append_data(
                &mut header,
                "oxide-browser-0.9.0-linux-x86_64/oxide-browser",
                &bin_data[..],
            )
            .unwrap();

            let ui_data = b"<html>v0.9.0</html>";
            let mut ui_hdr = tar::Header::new_gnu();
            ui_hdr.set_size(ui_data.len() as u64);
            ui_hdr.set_mode(0o644);
            ui_hdr.set_cksum();
            tar.append_data(
                &mut ui_hdr,
                "oxide-browser-0.9.0-linux-x86_64/ui/index.html",
                &ui_data[..],
            )
            .unwrap();

            tar.into_inner().unwrap().finish().unwrap();
        }
        let tarball_sha = verify::sha256_hex(&tar_gz_bytes);
        let tarball_sig = sign_b64(&signing, &tar_gz_bytes);

        let mut manifest_assets = BTreeMap::new();
        manifest_assets.insert(
            "linux-x86_64-tarball".to_string(),
            ManifestAsset {
                name: "oxide-browser-0.9.0-linux-x86_64.tar.gz".to_string(),
                sha256: tarball_sha.clone(),
            },
        );
        let manifest = UpdateManifest {
            version: "0.9.0".to_string(),
            key_id: config::UPDATE_SIGNING_KEY_ID.to_string(),
            channel: "stable".to_string(),
            expires: "2099-01-01T00:00:00Z".to_string(),
            pub_date: Some("2026-12-28T00:00:00Z".to_string()),
            notes: Some("Local E2E test release".to_string()),
            assets: manifest_assets,
        };
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let manifest_sig = sign_b64(&signing, &manifest_bytes);

        // Bind a local TCP server serving the feed, manifest, tarball, and .sig files.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        let feed_json = serde_json::to_vec(&vec![GitHubRelease {
            tag_name: "v0.9.0".to_string(),
            name: Some("v0.9.0".to_string()),
            body: Some("Local E2E test release".to_string()),
            draft: false,
            prerelease: false,
            html_url: Some(format!("{base}/releases/tag/v0.9.0")),
            assets: vec![
                GitHubAsset {
                    name: "update-manifest.json".to_string(),
                    browser_download_url: format!("{base}/update-manifest.json"),
                    size: manifest_bytes.len() as u64,
                },
                GitHubAsset {
                    name: "update-manifest.json.sig".to_string(),
                    browser_download_url: format!("{base}/update-manifest.json.sig"),
                    size: manifest_sig.len() as u64,
                },
                GitHubAsset {
                    name: "oxide-browser-0.9.0-linux-x86_64.tar.gz".to_string(),
                    browser_download_url: format!("{base}/oxide-browser-0.9.0-linux-x86_64.tar.gz"),
                    size: tar_gz_bytes.len() as u64,
                },
                GitHubAsset {
                    name: "oxide-browser-0.9.0-linux-x86_64.tar.gz.sig".to_string(),
                    browser_download_url: format!("{base}/oxide-browser-0.9.0-linux-x86_64.tar.gz.sig"),
                    size: tarball_sig.len() as u64,
                },
            ],
        }])
        .unwrap();

        let server_handle = std::thread::spawn(move || {
            // Serve 5 requests: /releases, /update-manifest.json, /update-manifest.json.sig,
            // /oxide-browser-...tar.gz.sig, /oxide-browser-...tar.gz
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap();
                let req = String::from_utf8_lossy(&req_buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body: &[u8] = match path {
                    "/releases" => &feed_json,
                    "/update-manifest.json" => &manifest_bytes,
                    "/update-manifest.json.sig" => &manifest_sig,
                    "/oxide-browser-0.9.0-linux-x86_64.tar.gz" => &tar_gz_bytes,
                    "/oxide-browser-0.9.0-linux-x86_64.tar.gz.sig" => &tarball_sig,
                    _ => b"not found",
                };
                let status = if path == "/" { "404 Not Found" } else { "200 OK" };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(header.as_bytes()).unwrap();
                stream.write_all(body).unwrap();
                stream.flush().unwrap();
            }
        });

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let pending = rt
            .block_on(check_once_async(
                &format!("{base}/releases"),
                &pub_b64,
                &Version::parse("0.1.5").unwrap(),
                UpdateChannel::Beta,
                &InstallKind::LinuxPortable,
                true,
            ))
            .unwrap()
            .expect("should find v0.9.0 update");
        assert_eq!(pending.version, "0.9.0");
        let asset = pending.asset.expect("should resolve linux tarball asset");

        let staged = rt
            .block_on(download_and_verify_async(
                &asset,
                &pending.version,
                &pub_b64,
                true,
                |_, _| {},
                || {},
            ))
            .expect("download + signature + sha256 verification should succeed");
        assert!(staged.path.is_file());
        let staged = staged.path;

        // Extract the verified tarball and check the new binary + ui files.
        let extract_dir = tmp_dir.join("extracted");
        install::extract_tar_gz_safe(&staged, &extract_dir).unwrap();
        let root = install::find_extracted_root(&extract_dir, "oxide-browser").unwrap();
        assert!(root.join("oxide-browser").is_file());
        assert_eq!(
            fs::read_to_string(root.join("ui/index.html")).unwrap(),
            "<html>v0.9.0</html>"
        );

        server_handle.join().unwrap();
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    fn manifest_with(version: &str, channel: &str, expires: &str, key_id: &str) -> UpdateManifest {
        let mut assets = BTreeMap::new();
        assets.insert(
            "linux-x86_64-tarball".to_string(),
            ManifestAsset {
                name: format!("oxide-browser-{version}-linux-x86_64.tar.gz"),
                sha256: "c".repeat(64),
            },
        );
        UpdateManifest {
            version: version.to_string(),
            key_id: key_id.to_string(),
            channel: channel.to_string(),
            expires: expires.to_string(),
            pub_date: None,
            notes: Some("signed notes".to_string()),
            assets,
        }
    }

    #[test]
    fn signed_channel_is_enforced() {
        let cur = Version::parse("0.1.0").unwrap();
        let now = Utc::now();
        let kid = config::UPDATE_SIGNING_KEY_ID;

        // Beta manifest with a prerelease id is fine on the beta channel...
        let beta = serde_json::to_vec(&manifest_with("0.9.0-beta.1", "beta", "2099-01-01T00:00:00Z", kid)).unwrap();
        let exp = Version::parse("0.9.0-beta.1").unwrap();
        parse_and_validate_manifest(&beta, &cur, &exp, UpdateChannel::Beta, now).unwrap();
        // ...but rejected on the stable channel even if GitHub did not flag it prerelease.
        assert!(parse_and_validate_manifest(&beta, &cur, &exp, UpdateChannel::Stable, now).is_err());

        // A plain vX.Y.Z beta (e.g. v0.1.6 with "(Beta)" in the tag message) is
        // accepted on the beta channel, and rejected on the stable channel.
        let plain_beta = serde_json::to_vec(&manifest_with("0.9.0", "beta", "2099-01-01T00:00:00Z", kid)).unwrap();
        let exp = Version::parse("0.9.0").unwrap();
        parse_and_validate_manifest(&plain_beta, &cur, &exp, UpdateChannel::Beta, now).unwrap();
        assert!(parse_and_validate_manifest(&plain_beta, &cur, &exp, UpdateChannel::Stable, now).is_err());

        // Unknown or missing channel is rejected.
        let unknown = serde_json::to_vec(&manifest_with("0.9.0", "nightly", "2099-01-01T00:00:00Z", kid)).unwrap();
        let exp = Version::parse("0.9.0").unwrap();
        assert!(parse_and_validate_manifest(&unknown, &cur, &exp, UpdateChannel::Beta, now).is_err());
        let mut v: serde_json::Value = serde_json::from_slice(&unknown).unwrap();
        v.as_object_mut().unwrap().remove("channel");
        assert!(parse_and_validate_manifest(&serde_json::to_vec(&v).unwrap(), &cur, &exp, UpdateChannel::Beta, now).is_err());
    }

    #[test]
    fn expired_or_invalid_manifest_expiry_is_rejected() {
        let cur = Version::parse("0.1.0").unwrap();
        let exp = Version::parse("0.9.0").unwrap();
        let kid = config::UPDATE_SIGNING_KEY_ID;
        let now = Utc::now();

        let expired = serde_json::to_vec(&manifest_with("0.9.0", "stable", "2020-01-01T00:00:00Z", kid)).unwrap();
        let err = parse_and_validate_manifest(&expired, &cur, &exp, UpdateChannel::Stable, now).unwrap_err();
        assert!(err.contains("expired"), "{err}");

        let bad = serde_json::to_vec(&manifest_with("0.9.0", "stable", "soon", kid)).unwrap();
        assert!(parse_and_validate_manifest(&bad, &cur, &exp, UpdateChannel::Stable, now).is_err());

        let mut v: serde_json::Value = serde_json::from_slice(&expired).unwrap();
        v.as_object_mut().unwrap().remove("expires");
        assert!(parse_and_validate_manifest(&serde_json::to_vec(&v).unwrap(), &cur, &exp, UpdateChannel::Stable, now).is_err());

        let ok = serde_json::to_vec(&manifest_with("0.9.0", "stable", "2099-01-01T00:00:00Z", kid)).unwrap();
        parse_and_validate_manifest(&ok, &cur, &exp, UpdateChannel::Stable, now).unwrap();
    }

    #[test]
    fn key_id_selects_known_signing_key() {
        let kid = config::UPDATE_SIGNING_KEY_ID;
        assert_eq!(config::public_key_for_id(kid), Some(config::UPDATE_SIGNING_PUBLIC_KEY));
        assert!(config::public_key_for_id("unknown-key").is_none());
        assert!(manifest_verification_key("unknown-key", "whatever").is_err());
        assert_eq!(manifest_verification_key(kid, "effective").unwrap(), "effective");

        let m = serde_json::to_vec(&manifest_with("0.9.0", "stable", "2099-01-01T00:00:00Z", kid)).unwrap();
        assert_eq!(manifest::unverified_key_id(&m).unwrap(), kid);
        let mut v: serde_json::Value = serde_json::from_slice(&m).unwrap();
        v.as_object_mut().unwrap().remove("key_id");
        assert!(manifest::unverified_key_id(&serde_json::to_vec(&v).unwrap()).is_err());
    }

    #[test]
    fn build_metadata_is_ignored_in_version_ordering() {
        use manifest::is_newer_version;
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(!is_newer_version(&v("0.2.0"), &v("0.2.0+build")));
        assert!(!is_newer_version(&v("0.2.0+1"), &v("0.2.0+2")));
        assert!(!is_newer_version(&v("0.2.0+build"), &v("0.2.0")));
        assert!(is_newer_version(&v("0.2.0+9"), &v("0.2.1+1")));

        let cur = v("0.2.0");
        let releases = vec![make_release("v0.2.0+build", false, false)];
        assert!(select_release(&releases, &cur, UpdateChannel::Beta).is_none());

        // Manifest version comparison ignores build metadata too.
        let m = serde_json::to_vec(&manifest_with("0.9.0+abc", "stable", "2099-01-01T00:00:00Z", config::UPDATE_SIGNING_KEY_ID)).unwrap();
        parse_and_validate_manifest(&m, &v("0.1.0"), &v("0.9.0"), UpdateChannel::Beta, Utc::now()).unwrap();
    }

    #[test]
    fn release_channel_rule_matches_workflow_script() {
        use manifest::release_channel_for_tag;
        let cases: &[(&str, Option<&str>, UpdateChannel)] = &[
            ("v0.1.3", Some("Oxide Browser v0.1.3 (Beta)"), UpdateChannel::Beta),
            ("v0.1.4", Some("Oxide Browser v0.1.4 (Beta)"), UpdateChannel::Beta),
            ("v0.1.5", Some("Oxide Browser v0.1.5 (Beta)\n\nnotes"), UpdateChannel::Beta),
            ("v0.1.6", Some("Oxide Browser v0.1.6 (beta)"), UpdateChannel::Beta),
            ("v0.2.0-beta.1", None, UpdateChannel::Beta),
            ("v0.2.0-beta.1", Some("Oxide Browser v0.2.0-beta.1"), UpdateChannel::Beta),
            ("v0.1.0", None, UpdateChannel::Stable),
            ("v0.1.2", Some("Oxide Browser v0.1.2"), UpdateChannel::Stable),
            ("v1.0.0", Some("Stable release"), UpdateChannel::Stable),
        ];
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/release-channel.sh");
        for (tag, message, expected) in cases {
            assert_eq!(release_channel_for_tag(tag, *message), *expected, "{tag}");
            #[cfg(unix)]
            {
                let out = std::process::Command::new("bash")
                    .arg(&script)
                    .arg(tag)
                    .arg(message.unwrap_or(""))
                    .output()
                    .expect("run scripts/release-channel.sh");
                assert!(out.status.success(), "script failed for {tag}");
                let got = String::from_utf8_lossy(&out.stdout).trim().to_string();
                assert_eq!(got, expected.as_str(), "script disagrees for {tag}");
            }
            #[cfg(not(unix))]
            let _ = &script;
        }
    }

}

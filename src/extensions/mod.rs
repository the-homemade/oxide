//! Chrome (`.crx` / unpacked MV2 & MV3) and Firefox (`.xpi` / unpacked) WebExtensions.
//!
//! Content scripts run only on `http:` / `https:` pages and never receive an IPC
//! bridge. Action popups load in an isolated `oxide-ext://<id>/` webview.

pub mod i18n;
pub mod inject;
pub mod manifest;
pub mod match_pattern;
pub mod package;
pub mod scanner;
pub mod storage;
pub mod store;

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::extensions::i18n::MessageCatalog;
use crate::extensions::manifest::{ExtensionManifest, IncognitoMode};
use crate::extensions::package::{
    copy_unpacked_hardened, extract_zip_hardened, id_from_bytes, load_and_validate_manifest,
    mkdir_private, parse_crx, unique_staging_dir, MAX_ARCHIVE_BYTES,
};
use crate::extensions::storage::{ExtensionStore, PrivateAccess, StoredExtension};

/// Deterministic safe lowercase slug used as a filesystem name and URL host.
pub type ExtensionId = String;

/// Where an extension was installed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtensionSource {
    Crx,
    Xpi,
    Unpacked,
}

impl ExtensionSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ExtensionSource::Crx => "crx",
            ExtensionSource::Xpi => "xpi",
            ExtensionSource::Unpacked => "unpacked",
        }
    }

    pub fn chip_label(self) -> &'static str {
        match self {
            ExtensionSource::Crx => "Chrome (CRX)",
            ExtensionSource::Xpi => "Firefox (XPI)",
            ExtensionSource::Unpacked => "Unpacked",
        }
    }
}

/// One installed extension, hydrated for UI and injection.
#[derive(Debug, Clone)]
pub struct ExtensionRecord {
    pub id: ExtensionId,
    pub source: ExtensionSource,
    pub enabled: bool,
    pub pinned: bool,
    pub allow_private: bool,
    pub install_path: PathBuf,
    pub manifest: ExtensionManifest,
    pub messages: Map<String, Value>,
    pub storage_local: Map<String, Value>,
    pub storage_sync: Map<String, Value>,
    pub ui_language: String,
    pub badge_text: String,
    pub badge_color: Option<String>,
    pub icon_data_url: Option<String>,
    pub icon_sources: std::collections::BTreeMap<String, String>,
}

impl ExtensionRecord {
    pub fn active_in(&self, private: bool) -> bool {
        if !self.enabled {
            return false;
        }
        if private {
            self.allow_private && self.manifest.incognito != IncognitoMode::NotAllowed
        } else {
            true
        }
    }

    pub fn private_access(&self) -> PrivateAccess {
        PrivateAccess::from_flags(self.allow_private, self.manifest.incognito)
    }

    pub fn ui_value(&self) -> Value {
        serde_json::json!({
            "id": self.id,
            "name": self.manifest.name,
            "version": self.manifest.version,
            "description": self.manifest.description,
            "source": self.source.as_str(),
            "source_label": self.source.chip_label(),
            "manifest_version": self.manifest.manifest_version,
            "enabled": self.enabled,
            "pinned": self.pinned,
            "allow_private": self.allow_private,
            "permissions": self.manifest.permissions,
            "host_permissions": self.manifest.host_permissions,
            "unsupported_permissions": self.manifest.unsupported_permissions,
            "has_popup": self.manifest.action_popup.is_some(),
            "icon": self.icon_data_url,
            "icon_sources": self.icon_sources,
            "badge_text": self.badge_text,
            "badge_color": self.badge_color,
            "broad_hosts": self.manifest.has_broad_hosts(),
        })
    }
}

/// Pending install waiting for the user's review (security-scan warnings
/// and/or broad host access). Holds the staged copy that was scanned, so the
/// files installed on confirmation are exactly the files that were reviewed.
#[derive(Debug, Clone)]
pub struct PendingInstall {
    pub token: String,
    pub source: ExtensionSource,
    /// Staged, scanned copy of the extension.
    pub staged: PathBuf,
    /// Extension id computed while staging.
    pub id: String,
    #[allow(dead_code)]
    pub name: String,
    #[allow(dead_code)]
    pub hosts: Vec<String>,
}

/// Owns installed extensions, storage, and install/uninstall.
pub struct ExtensionManager {
    #[allow(dead_code)]
    data_dir: PathBuf,
    installed_dir: PathBuf,
    store: ExtensionStore,
    records: Vec<ExtensionRecord>,
    persist: bool,
    pending: Option<PendingInstall>,
}

impl ExtensionManager {
    pub fn open(data_dir: Option<PathBuf>, persist: bool) -> Self {
        let data_dir = data_dir.unwrap_or_else(|| {
            std::env::temp_dir().join(format!("oxide-ext-{}", std::process::id()))
        });
        let installed_dir = data_dir.join("extensions").join("installed");
        if persist {
            let _ = mkdir_private(&data_dir.join("extensions"));
            let _ = mkdir_private(&installed_dir);
            sweep_stale_staging(&installed_dir);
        }
        let store = if persist {
            ExtensionStore::open(&data_dir, true).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "could not open extensions.db; using memory");
                ExtensionStore::open_in_memory().expect("in-memory extension store")
            })
        } else {
            ExtensionStore::open_in_memory().expect("in-memory extension store")
        };
        let mut mgr = Self {
            data_dir,
            installed_dir,
            store,
            records: Vec::new(),
            persist,
            pending: None,
        };
        if persist {
            if let Err(e) = mgr.reload_from_disk() {
                tracing::warn!(error = %e, "could not load installed extensions");
            }
        }
        mgr
    }

    /// Private-window startup: never create profile files. If `extensions.db`
    /// already exists, load `allow_private` extensions from a read-only snapshot.
    pub fn open_private(data_dir: Option<PathBuf>) -> Self {
        let Some(data_dir) = data_dir else {
            return Self::open(None, false);
        };
        let db = data_dir.join("extensions").join(crate::extensions::storage::DB_FILE_NAME);
        if !db.is_file() {
            return Self {
                installed_dir: data_dir.join("extensions").join("installed"),
                data_dir,
                store: ExtensionStore::open_in_memory().expect("in-memory extension store"),
                records: Vec::new(),
                persist: false,
                pending: None,
            };
        }
        let store = match ExtensionStore::open_readonly(&db) {
            Ok(store) => store,
            Err(e) => {
                tracing::warn!(error = %e, "could not open extensions.db read-only");
                return Self {
                    installed_dir: data_dir.join("extensions").join("installed"),
                    data_dir,
                    store: ExtensionStore::open_in_memory().expect("in-memory extension store"),
                    records: Vec::new(),
                    persist: false,
                    pending: None,
                };
            }
        };
        let mut mgr = Self {
            installed_dir: data_dir.join("extensions").join("installed"),
            data_dir,
            store,
            records: Vec::new(),
            persist: false,
            pending: None,
        };
        if let Err(e) = mgr.reload_from_disk() {
            tracing::warn!(error = %e, "could not load private-window extensions");
        }
        mgr.records.retain(|r| r.allow_private);
        mgr
    }

    pub fn records(&self) -> &[ExtensionRecord] {
        &self.records
    }

    pub fn get(&self, id: &str) -> Option<&ExtensionRecord> {
        self.records.iter().find(|r| r.id == id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ExtensionRecord> {
        self.records.iter_mut().find(|r| r.id == id)
    }

    pub fn ui_list(&self) -> Vec<Value> {
        self.records.iter().map(|r| r.ui_value()).collect()
    }

    fn reload_from_disk(&mut self) -> Result<(), String> {
        let rows = self.store.list_extensions()?;
        let mut records = Vec::new();
        for row in rows {
            match self.hydrate_row(&row) {
                Ok(rec) => records.push(rec),
                Err(e) => tracing::warn!(id = %row.id, error = %e, "skipping broken extension"),
            }
        }
        self.records = records;
        Ok(())
    }

    fn hydrate_row(&self, row: &StoredExtension) -> Result<ExtensionRecord, String> {
        let install_path = PathBuf::from(&row.install_path);
        let manifest = load_and_validate_manifest(&install_path)?;
        self.hydrate(row.id.clone(), parse_source(&row.source), row.enabled, row.pinned, row.allow_private, install_path, manifest)
    }

    #[allow(clippy::too_many_arguments)]
    fn hydrate(
        &self,
        id: String,
        source: ExtensionSource,
        enabled: bool,
        pinned: bool,
        allow_private: bool,
        install_path: PathBuf,
        manifest: ExtensionManifest,
    ) -> Result<ExtensionRecord, String> {
        let catalog = MessageCatalog::load(&install_path, manifest.default_locale.as_deref());
        let mut messages = Map::new();
        for (k, v) in catalog.messages_for_ui("en") {
            messages.insert(k, Value::String(v));
        }
        let access = PrivateAccess::from_flags(allow_private, manifest.incognito);
        let storage_local = self
            .store
            .storage_get(&id, "local", None, access, false)
            .unwrap_or_default();
        let storage_sync = self
            .store
            .storage_get(&id, "sync", None, access, false)
            .unwrap_or_default();
        let mut icon_sources = std::collections::BTreeMap::new();
        let mut loaded: std::collections::HashMap<String, Option<String>> =
            std::collections::HashMap::new();
        // Keep in sync with the extension icon sizes in ui/chrome.js.
        for size in [18, 20, 32] {
            let selected = manifest.icon_candidates(size).into_iter().find_map(|rel| {
                loaded
                    .entry(rel.clone())
                    .or_insert_with(|| icon_data_url(&install_path, &rel))
                    .clone()
            });
            if let Some(icon) = selected {
                icon_sources.insert(size.to_string(), icon);
            }
        }
        let icon_data_url = icon_sources.get("32").cloned();
        Ok(ExtensionRecord {
            id,
            source,
            enabled,
            pinned,
            allow_private,
            install_path,
            manifest,
            messages,
            storage_local,
            storage_sync,
            ui_language: "en".into(),
            badge_text: String::new(),
            badge_color: None,
            icon_data_url,
            icon_sources,
        })
    }

    /// True while an install review is waiting for the user to confirm or cancel.
    pub fn has_pending_install(&self) -> bool {
        self.pending.is_some()
    }

    /// Drops any pending review and deletes its staged files.
    pub fn discard_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            let _ = fs::remove_dir_all(&pending.staged);
        }
    }

    /// Extracts / copies `path` into a fresh staging directory under
    /// `extensions/installed/.staging-*` and returns the staging dir, source,
    /// computed extension id, and validated manifest.
    fn stage_package(
        &self,
        path: &Path,
        unpacked: bool,
    ) -> Result<(PathBuf, ExtensionSource, String, ExtensionManifest), String> {
        let source = if unpacked {
            ExtensionSource::Unpacked
        } else {
            source_from_path(path)?
        };
        mkdir_private(&self.installed_dir)?;
        let staging = unique_staging_dir(&self.installed_dir);
        let _ = fs::remove_dir_all(&staging);
        mkdir_private(&staging)?;
        let result = (|| {
            let id = match source {
                ExtensionSource::Crx => {
                    let bytes = read_archive(path)?;
                    let info = parse_crx(&bytes)?;
                    extract_zip_hardened(&bytes[info.zip_offset..], &staging)?;
                    id_from_bytes(&info.public_key)
                }
                ExtensionSource::Xpi => {
                    let bytes = read_archive(path)?;
                    extract_zip_hardened(&bytes, &staging)?;
                    let manifest = load_and_validate_manifest(&staging)?;
                    if let Some(gecko) = manifest.gecko_id.as_deref() {
                        id_from_bytes(gecko.as_bytes())
                    } else {
                        id_from_bytes(&bytes)
                    }
                }
                ExtensionSource::Unpacked => {
                    copy_unpacked_hardened(path, &staging)?;
                    let canon = path
                        .canonicalize()
                        .map_err(|e| format!("unpacked folder: {e}"))?;
                    let manifest = load_and_validate_manifest(&staging)?;
                    if let Some(gecko) = manifest.gecko_id.as_deref() {
                        id_from_bytes(format!("gecko:{gecko}").as_bytes())
                    } else {
                        id_from_bytes(canon.to_string_lossy().as_bytes())
                    }
                }
            };
            let manifest = load_and_validate_manifest(&staging)?;
            Ok((id, manifest))
        })();
        match result {
            Ok((id, manifest)) => Ok((staging, source, id, manifest)),
            Err(e) => {
                let _ = fs::remove_dir_all(&staging);
                Err(e)
            }
        }
    }

    /// Stages, validates, and security-scans a package, then either installs it
    /// (clean scan, no broad hosts), asks for review (warnings), or blocks it.
    /// Nothing is written to `extensions.db` or `installed/<id>` until a clean
    /// scan or an explicit confirmation of a warning.
    pub fn prepare_install(
        &mut self,
        path: &Path,
        unpacked: bool,
        private_window: bool,
    ) -> Result<InstallOutcome, String> {
        self.prepare_install_inner(path, unpacked, private_window, false)
    }

    /// Like [`Self::prepare_install`], but a Clean scan is also held for
    /// review: it returns `NeedsConfirm` and installs only after
    /// [`Self::confirm_install`]. Used for installs started by the store-page
    /// sentinel, which a page can trigger without a real user click.
    pub fn prepare_install_requiring_confirm(
        &mut self,
        path: &Path,
        unpacked: bool,
        private_window: bool,
    ) -> Result<InstallOutcome, String> {
        self.prepare_install_inner(path, unpacked, private_window, true)
    }

    fn prepare_install_inner(
        &mut self,
        path: &Path,
        unpacked: bool,
        private_window: bool,
        always_confirm: bool,
    ) -> Result<InstallOutcome, String> {
        if private_window {
            return Err("extensions cannot be installed from a private window".into());
        }
        if !self.persist {
            return Err("extensions cannot be installed in this session".into());
        }
        self.discard_pending();
        let (staging, source, id, manifest) = match self.stage_package(path, unpacked) {
            Ok(staged) => staged,
            Err(e) => {
                if scanner::is_unsafe_staging_error(&e) {
                    return Ok(InstallOutcome::Blocked {
                        name: path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "extension".into()),
                        report: scanner::blocked_staging_report(&e),
                    });
                }
                return Err(e);
            }
        };
        let report = scanner::scan_extension_dir(&staging, source == ExtensionSource::Unpacked, &manifest);
        match report.verdict {
            scanner::ScanVerdict::Blocked => {
                let _ = fs::remove_dir_all(&staging);
                Ok(InstallOutcome::Blocked {
                    name: manifest.name.clone(),
                    report,
                })
            }
            scanner::ScanVerdict::Warning => {
                let token = review_token(path, &manifest.name);
                let hosts = manifest.broad_host_patterns();
                self.pending = Some(PendingInstall {
                    token: token.clone(),
                    source,
                    staged: staging,
                    id,
                    name: manifest.name.clone(),
                    hosts: hosts.clone(),
                });
                Ok(InstallOutcome::NeedsConfirm {
                    token,
                    name: manifest.name,
                    report,
                })
            }
            scanner::ScanVerdict::Clean if manifest.has_broad_hosts() => {
                // Kept for completeness: broad hosts are scan warnings today.
                let token = review_token(path, &manifest.name);
                let hosts = manifest.broad_host_patterns();
                self.pending = Some(PendingInstall {
                    token: token.clone(),
                    source,
                    staged: staging,
                    id,
                    name: manifest.name.clone(),
                    hosts: hosts.clone(),
                });
                Ok(InstallOutcome::NeedsConfirm {
                    token,
                    name: manifest.name,
                    report,
                })
            }
            scanner::ScanVerdict::Clean if always_confirm => {
                let token = review_token(path, &manifest.name);
                let hosts = manifest.broad_host_patterns();
                self.pending = Some(PendingInstall {
                    token: token.clone(),
                    source,
                    staged: staging,
                    id,
                    name: manifest.name.clone(),
                    hosts,
                });
                Ok(InstallOutcome::NeedsConfirm {
                    token,
                    name: manifest.name,
                    report,
                })
            }
            scanner::ScanVerdict::Clean => {
                let id = self.commit_staged(&staging, &id, source);
                if id.is_err() {
                    let _ = fs::remove_dir_all(&staging);
                }
                Ok(InstallOutcome::Installed { id: id? })
            }
        }
    }

    /// Confirms or cancels a pending review. A staged copy that now scans as
    /// `Blocked` is never installed, even if the caller passes `accept = true`.
    pub fn confirm_install(&mut self, token: &str, accept: bool) -> Result<Option<String>, String> {
        let pending = self
            .pending
            .take()
            .ok_or_else(|| "no pending extension install".to_string())?;
        if pending.token != token {
            self.pending = Some(pending);
            return Err("install confirmation token mismatch".into());
        }
        if !accept {
            let _ = fs::remove_dir_all(&pending.staged);
            return Ok(None);
        }
        let result = (|| {
            let manifest = load_and_validate_manifest(&pending.staged)?;
            let report = scanner::scan_extension_dir(
                &pending.staged,
                pending.source == ExtensionSource::Unpacked,
                &manifest,
            );
            if report.verdict == scanner::ScanVerdict::Blocked {
                return Err("extension was blocked by the security scan".to_string());
            }
            self.commit_staged(&pending.staged, &pending.id, pending.source)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&pending.staged);
        }
        result.map(Some)
    }

    /// Moves a staged copy into `installed/<id>` and records it in the DB.
    /// Re-scans first and refuses anything `Blocked`.
    fn commit_staged(
        &mut self,
        staging: &Path,
        id: &str,
        source: ExtensionSource,
    ) -> Result<String, String> {
        let id = id.to_string();
        let manifest = load_and_validate_manifest(staging)?;
        let report = scanner::scan_extension_dir(
            staging,
            source == ExtensionSource::Unpacked,
            &manifest,
        );
        if report.verdict == scanner::ScanVerdict::Blocked {
            return Err("extension was blocked by the security scan".to_string());
        }
        let dest = self.installed_dir.join(&id);
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        fs::rename(staging, &dest).map_err(|e| e.to_string())?;
        mkdir_private(&dest)?;
        let row = StoredExtension {
            id: id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            source: source.as_str().into(),
            enabled: true,
            pinned: false,
            allow_private: false,
            manifest_json: manifest.raw.to_string(),
            install_path: dest.to_string_lossy().into_owned(),
        };
        let mut perms = manifest.permissions.clone();
        perms.extend(manifest.host_permissions.clone());
        self.store.upsert_extension(&row, &perms)?;
        let rec = self.hydrate(id.clone(), source, true, false, false, dest, manifest)?;
        self.records.retain(|r| r.id != id);
        self.records.push(rec);
        Ok(id)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        self.store.set_enabled(id, enabled)?;
        if let Some(rec) = self.get_mut(id) {
            rec.enabled = enabled;
        }
        Ok(())
    }

    pub fn set_pinned(&mut self, id: &str, pinned: bool) -> Result<(), String> {
        if pinned {
            let count = self.records.iter().filter(|r| r.pinned && r.id != id).count();
            if count >= 6 {
                return Err("at most 6 extensions can be pinned".into());
            }
        }
        self.store.set_pinned(id, pinned)?;
        if let Some(rec) = self.get_mut(id) {
            rec.pinned = pinned;
        }
        Ok(())
    }

    pub fn set_allow_private(&mut self, id: &str, allow: bool) -> Result<(), String> {
        self.store.set_allow_private(id, allow)?;
        if let Some(rec) = self.get_mut(id) {
            rec.allow_private = allow;
        }
        Ok(())
    }

    pub fn reload_unpacked(&mut self, id: &str) -> Result<(), String> {
        let rec = self
            .get(id)
            .ok_or_else(|| "unknown extension".to_string())?
            .clone();
        if rec.source != ExtensionSource::Unpacked {
            return Err("only unpacked extensions can be reloaded".into());
        }
        let manifest = load_and_validate_manifest(&rec.install_path)?;
        // Files in an installed unpacked folder can change on disk; refuse to
        // reload if they now trip a hard-block rule.
        let report = scanner::scan_extension_dir(&rec.install_path, true, &manifest);
        if report.verdict == scanner::ScanVerdict::Blocked {
            let first = report
                .display_findings()
                .first()
                .map(|f| format!("{} - {}", f.file, f.rule))
                .unwrap_or_default();
            return Err(format!("reload blocked by security scan: {first}"));
        }
        let hydrated = self.hydrate(
            rec.id.clone(),
            rec.source,
            rec.enabled,
            rec.pinned,
            rec.allow_private,
            rec.install_path.clone(),
            manifest.clone(),
        )?;
        let row = StoredExtension {
            id: rec.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            source: rec.source.as_str().into(),
            enabled: rec.enabled,
            pinned: rec.pinned,
            allow_private: rec.allow_private,
            manifest_json: manifest.raw.to_string(),
            install_path: rec.install_path.to_string_lossy().into_owned(),
        };
        let mut perms = manifest.permissions.clone();
        perms.extend(manifest.host_permissions.clone());
        self.store.upsert_extension(&row, &perms)?;
        if let Some(slot) = self.get_mut(id) {
            *slot = hydrated;
        }
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        if let Some(rec) = self.get(id) {
            let path = rec.install_path.clone();
            let _ = fs::remove_dir_all(path);
        }
        self.store.remove_extension(id)?;
        self.records.retain(|r| r.id != id);
        Ok(())
    }

    /// Clones installed records and hydrates storage for this window context.
    /// Never writes private-window storage back onto the shared records.
    pub fn records_for_context(&self, private: bool) -> Vec<ExtensionRecord> {
        self.records
            .iter()
            .map(|rec| {
                let mut rec = rec.clone();
                let access = rec.private_access();
                rec.storage_local = self
                    .store
                    .storage_get(&rec.id, "local", None, access, private)
                    .unwrap_or_default();
                rec.storage_sync = self
                    .store
                    .storage_get(&rec.id, "sync", None, access, private)
                    .unwrap_or_default();
                rec
            })
            .collect()
    }

    pub fn store_mut(&mut self) -> &mut ExtensionStore {
        &mut self.store
    }

    pub fn store(&self) -> &ExtensionStore {
        &self.store
    }

}

/// Result of starting an install.
#[derive(Debug, Clone)]
pub enum InstallOutcome {
    Installed { id: String },
    NeedsConfirm {
        token: String,
        name: String,
        report: scanner::ScanReport,
    },
    /// The security scan hard-blocked this package. Nothing was installed.
    Blocked {
        name: String,
        report: scanner::ScanReport,
    },
}

fn review_token(path: &Path, name: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    id_from_bytes(format!("{}:{name}:{nanos}", path.display()).as_bytes())
}

impl Drop for ExtensionManager {
    fn drop(&mut self) {
        self.discard_pending();
    }
}

/// Removes stale staging directories left under installed/ by a crash or
/// forced shutdown while an install review was pending.
fn sweep_stale_staging(installed_dir: &Path) {
    let Ok(entries) = fs::read_dir(installed_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(".staging-") {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

fn parse_source(s: &str) -> ExtensionSource {
    match s {
        "crx" => ExtensionSource::Crx,
        "xpi" => ExtensionSource::Xpi,
        _ => ExtensionSource::Unpacked,
    }
}

fn source_from_path(path: &Path) -> Result<ExtensionSource, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "crx" => Ok(ExtensionSource::Crx),
        "xpi" => Ok(ExtensionSource::Xpi),
        _ => Err("expected a .crx or .xpi file".into()),
    }
}

fn read_archive(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_ARCHIVE_BYTES {
        return Err("archive is larger than 100 MB".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}


fn icon_data_url(root: &Path, rel: &str) -> Option<String> {
    let bytes = package::read_inside(root, rel).ok()?;
    if bytes.len() > 256 * 1024 {
        return None;
    }
    let mime = match Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        _ => return None,
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

/// Native file picker for `.crx` / `.xpi`.
///
/// Blocks the calling thread until the dialog closes. On Linux the `gtk3`
/// backend of `rfd` queues the dialog on GLib's default main context and waits
/// on a channel, so calling this from the `tao` GTK main thread (inside an
/// event callback) deadlocks: the main loop can never run the queued dialog.
/// Call it from a background thread and deliver the result through the event
/// loop proxy instead.
pub fn pick_extension_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Browser extensions", &["crx", "xpi"])
        .set_title("Install extension")
        .pick_file()
}

/// Native folder picker for unpacked extensions.
///
/// Same threading rule as [`pick_extension_file`]: never call it synchronously
/// from the `tao` main thread on Linux.
pub fn pick_unpacked_folder() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Load unpacked extension")
        .pick_folder()
}

/// True when `id` is a 32-char lowercase hex slug.
pub fn is_safe_extension_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::package::{build_crx3, zip_directory};

    fn fixture_dir(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/extensions")
            .join(name)
    }

    #[test]
    fn install_unpacked_chrome_and_firefox_samples() {
        let data = std::env::temp_dir().join(format!("oxide-ext-mgr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let chrome = fixture_dir("chrome-mv3-sample");
        if chrome.is_dir() {
            let outcome = mgr.prepare_install(&chrome, true, false).unwrap();
            match outcome {
                InstallOutcome::Installed { id } => assert!(is_safe_extension_id(&id)),
                InstallOutcome::NeedsConfirm { token, .. } => {
                    let id = mgr.confirm_install(&token, true).unwrap().unwrap();
                    assert!(is_safe_extension_id(&id));
                }
                InstallOutcome::Blocked { name, .. } => panic!("unexpected block: {name}"),
            }
            assert!(!mgr.records().is_empty());
        }
        let ff = fixture_dir("firefox-sample");
        if ff.is_dir() {
            let _ = mgr.prepare_install(&ff, true, false);
        }
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn crx_and_xpi_round_trip_from_zip() {
        let data = std::env::temp_dir().join(format!("oxide-ext-pkg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        let unpacked = data.join("src");
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Zip","version":"1","permissions":["storage"]}"#,
        )
        .unwrap();
        let zip = zip_directory(&unpacked).unwrap();
        let xpi = data.join("sample.xpi");
        fs::write(&xpi, &zip).unwrap();
        let crx = data.join("sample.crx");
        fs::write(&crx, build_crx3(b"unit-test-public-key", &zip)).unwrap();

        let mut mgr = ExtensionManager::open(Some(data.join("profile")), true);
        let id_xpi = match mgr.prepare_install(&xpi, false, false).unwrap() {
            InstallOutcome::Installed { id } => id,
            InstallOutcome::NeedsConfirm { token, .. } => {
                mgr.confirm_install(&token, true).unwrap().unwrap()
            }
            InstallOutcome::Blocked { name, .. } => panic!("unexpected block: {name}"),
        };
        let id_crx = match mgr.prepare_install(&crx, false, false).unwrap() {
            InstallOutcome::Installed { id } => id,
            InstallOutcome::NeedsConfirm { token, .. } => {
                mgr.confirm_install(&token, true).unwrap().unwrap()
            }
            InstallOutcome::Blocked { name, .. } => panic!("unexpected block: {name}"),
        };
        assert!(is_safe_extension_id(&id_xpi));
        assert!(is_safe_extension_id(&id_crx));
        assert_ne!(id_xpi, id_crx);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn records_for_context_does_not_mutate_shared_storage() {
        let data = std::env::temp_dir().join(format!("oxide-ext-ctx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let unpacked = data.join("src");
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Split","version":"1","permissions":["storage"],"incognito":"split"}"#,
        )
        .unwrap();
        let id = match mgr.prepare_install(&unpacked, true, false).unwrap() {
            InstallOutcome::Installed { id } => id,
            InstallOutcome::NeedsConfirm { token, .. } => {
                mgr.confirm_install(&token, true).unwrap().unwrap()
            }
            InstallOutcome::Blocked { name, .. } => panic!("unexpected block: {name}"),
        };
        mgr.set_allow_private(&id, true).unwrap();
        let mut items = serde_json::Map::new();
        items.insert("k".into(), serde_json::json!("disk"));
        mgr.store_mut()
            .storage_set(&id, "local", &items, crate::extensions::storage::PrivateAccess::Split, false)
            .unwrap();
        let mut overlay = serde_json::Map::new();
        overlay.insert("k".into(), serde_json::json!("private"));
        mgr.store_mut()
            .storage_set(&id, "local", &overlay, crate::extensions::storage::PrivateAccess::Split, true)
            .unwrap();
        let private_recs = mgr.records_for_context(true);
        let normal_recs = mgr.records_for_context(false);
        assert_eq!(private_recs[0].storage_local.get("k"), Some(&serde_json::json!("private")));
        assert_eq!(normal_recs[0].storage_local.get("k"), Some(&serde_json::json!("disk")));
        assert!(mgr.get(&id).unwrap().storage_local.get("k").is_none() || mgr.get(&id).unwrap().storage_local.get("k") != Some(&serde_json::json!("private")));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn content_script_all_urls_requires_confirm() {
        let data = std::env::temp_dir().join(format!("oxide-ext-broad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let unpacked = data.join("src");
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Broad","version":"1","content_scripts":[{"matches":["<all_urls>"],"js":["cs.js"]}]}"#,
        )
        .unwrap();
        fs::write(unpacked.join("cs.js"), "").unwrap();
        match mgr.prepare_install(&unpacked, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { report, .. } => {
                assert!(report.findings.iter().any(|f| f.rule == "broad host access <all_urls>"));
            }
            other => panic!("expected confirm, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn private_window_cannot_install() {
        let mut mgr = ExtensionManager::open(None, false);
        let err = mgr
            .prepare_install(Path::new("/tmp/nope.crx"), false, true)
            .unwrap_err();
        assert!(err.contains("private"));
    }

    #[test]
    fn private_open_fresh_profile_creates_nothing() {
        let data = std::env::temp_dir().join(format!("oxide-ext-priv-fresh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        let mgr = ExtensionManager::open_private(Some(data.clone()));
        assert!(mgr.records().is_empty());
        assert!(!data.join("extensions").exists());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn private_open_loads_allow_private_readonly() {
        let data = std::env::temp_dir().join(format!("oxide-ext-priv-load-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let unpacked = data.join("src");
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Priv","version":"1","permissions":["storage"]}"#,
        )
        .unwrap();
        let id = match mgr.prepare_install(&unpacked, true, false).unwrap() {
            InstallOutcome::Installed { id } => id,
            InstallOutcome::NeedsConfirm { token, .. } => {
                mgr.confirm_install(&token, true).unwrap().unwrap()
            }
            InstallOutcome::Blocked { name, .. } => panic!("unexpected block: {name}"),
        };
        mgr.set_allow_private(&id, true).unwrap();
        drop(mgr);
        let db = data.join("extensions").join("extensions.db");
        let wal = data.join("extensions").join("extensions.db-wal");
        let shm = data.join("extensions").join("extensions.db-shm");
        let before_wal = wal.exists();
        let before_shm = shm.exists();
        let private = ExtensionManager::open_private(Some(data.clone()));
        assert_eq!(private.records().len(), 1);
        assert!(private.records()[0].allow_private);
        assert_eq!(wal.exists(), before_wal);
        assert_eq!(shm.exists(), before_shm);
        assert!(db.is_file());
        let _ = fs::remove_dir_all(&data);
    }

    fn scan_temp(tag: &str) -> PathBuf {
        let data = std::env::temp_dir().join(format!("oxide-ext-scanmgr-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        fs::create_dir_all(&data).unwrap();
        data
    }

    fn write_basic_manifest(dir: &Path, extra: &str) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("manifest.json"),
            format!(r#"{{"manifest_version":3,"name":"ScanMgr","version":"1"{extra}}}"#),
        )
        .unwrap();
    }

    fn installed_entries(data: &Path) -> Vec<String> {
        let dir = data.join("extensions").join("installed");
        fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn blocked_extension_is_never_installed() {
        let data = scan_temp("blocked");
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let src = data.join("evil");
        write_basic_manifest(&src, "");
        fs::write(src.join("icon.png"), b"\x7fELF\x02\x01\x01\x00").unwrap();
        match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::Blocked { report, .. } => {
                assert_eq!(report.verdict, scanner::ScanVerdict::Blocked);
            }
            other => panic!("expected blocked, got {other:?}"),
        }
        assert!(mgr.records().is_empty());
        assert!(installed_entries(&data).is_empty(), "{:?}", installed_entries(&data));
        // Nothing pending, so a crafted confirm cannot install it.
        assert!(mgr.confirm_install("deadbeef", true).is_err());
        assert!(mgr.records().is_empty());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn warning_requires_explicit_install_anyway_and_cancel_cleans_staging() {
        let data = scan_temp("warn");
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let src = data.join("warn");
        write_basic_manifest(&src, "");
        fs::write(src.join("bg.js"), "eval('1');").unwrap();
        let token = match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { token, report, .. } => {
                assert_eq!(report.verdict, scanner::ScanVerdict::Warning);
                assert!(report.findings.iter().any(|f| f.file == "bg.js" && f.rule == "eval()"));
                token
            }
            other => panic!("expected review, got {other:?}"),
        };
        assert!(mgr.records().is_empty());
        assert!(installed_entries(&data).iter().any(|n| n.starts_with(".staging-")));
        // Wrong token cannot install.
        assert!(mgr.confirm_install("0000", true).is_err());
        assert!(mgr.records().is_empty());
        // Cancel removes the staged copy.
        assert!(mgr.confirm_install(&token, false).unwrap().is_none());
        assert!(installed_entries(&data).is_empty(), "{:?}", installed_entries(&data));
        assert!(mgr.records().is_empty());

        // Accept installs exactly the reviewed staging copy.
        let token = match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { token, .. } => token,
            other => panic!("expected review, got {other:?}"),
        };
        let id = mgr.confirm_install(&token, true).unwrap().unwrap();
        assert!(is_safe_extension_id(&id));
        assert_eq!(mgr.records().len(), 1);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn packaged_shell_script_is_blocked_via_crx() {
        let data = scan_temp("crxsh");
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let src = data.join("pkg");
        write_basic_manifest(&src, "");
        fs::write(src.join("install.sh"), "echo hi\n").unwrap();
        let zip = zip_directory(&src).unwrap();
        let crx = build_crx3(b"scanner-test-key", &zip);
        let crx_path = data.join("pkg.crx");
        fs::write(&crx_path, crx).unwrap();
        match mgr.prepare_install(&crx_path, false, false).unwrap() {
            InstallOutcome::Blocked { report, .. } => {
                assert!(report.findings.iter().any(|f| f.file == "install.sh"));
            }
            other => panic!("expected blocked, got {other:?}"),
        }
        // Same folder loaded unpacked only warns.
        match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { report, .. } => {
                assert_eq!(report.verdict, scanner::ScanVerdict::Warning);
            }
            other => panic!("expected warning, got {other:?}"),
        }
        assert!(mgr.records().is_empty());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn private_window_cannot_install_even_clean_extension() {
        let data = scan_temp("priv");
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let src = data.join("clean");
        write_basic_manifest(&src, "");
        assert!(mgr.prepare_install(&src, true, true).is_err());
        assert!(mgr.records().is_empty());
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn many_empty_dirs_with_elf_payload_never_installs() {
        let data = scan_temp("dircap");
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        let src = data.join("evil");
        write_basic_manifest(&src, "");
        for i in 0..5200 {
            fs::create_dir(src.join(format!("a{i:05}"))).unwrap();
        }
        fs::write(src.join("zz_payload.png"), b"\x7fELF\x02\x01\x01\x00").unwrap();
        match mgr.prepare_install(&src, true, false) {
            Ok(InstallOutcome::Blocked { .. }) | Err(_) => {}
            other => panic!("expected block or staging failure, got {other:?}"),
        }
        assert!(mgr.records().is_empty());
        assert!(installed_entries(&data).is_empty(), "{:?}", installed_entries(&data));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn stale_staging_dirs_are_swept_on_open_and_drop_cleans_pending() {
        let data = scan_temp("sweep");
        let installed = data.join("extensions").join("installed");
        fs::create_dir_all(installed.join(".staging-123-456")).unwrap();
        fs::write(installed.join(".staging-123-456").join("x.js"), "").unwrap();
        fs::create_dir_all(installed.join("keepme")).unwrap();
        let mut mgr = ExtensionManager::open(Some(data.clone()), true);
        assert!(!installed.join(".staging-123-456").exists());
        assert!(installed.join("keepme").exists());

        let src = data.join("warn");
        write_basic_manifest(&src, "");
        fs::write(src.join("bg.js"), "eval('1');").unwrap();
        match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { .. } => {}
            other => panic!("expected review, got {other:?}"),
        }
        assert!(installed_entries(&data).iter().any(|n| n.starts_with(".staging-")));
        mgr.discard_pending();
        assert!(!installed_entries(&data).iter().any(|n| n.starts_with(".staging-")));

        match mgr.prepare_install(&src, true, false).unwrap() {
            InstallOutcome::NeedsConfirm { .. } => {}
            other => panic!("expected review, got {other:?}"),
        }
        assert!(installed_entries(&data).iter().any(|n| n.starts_with(".staging-")));
        drop(mgr);
        assert!(
            !installed_entries(&data).iter().any(|n| n.starts_with(".staging-")),
            "{:?}",
            installed_entries(&data)
        );
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn sentinel_installs_hold_clean_packages_for_confirmation() {
        let data = std::env::temp_dir().join(format!("oxide-ext-sentinel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let unpacked = data.join("src");
        fs::create_dir_all(&unpacked).unwrap();
        fs::write(
            unpacked.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Clean Sentinel","version":"1","permissions":["storage"]}"#,
        )
        .unwrap();
        let zip = zip_directory(&unpacked).unwrap();
        let xpi = data.join("clean.xpi");
        fs::write(&xpi, &zip).unwrap();

        let mut mgr = ExtensionManager::open(Some(data.join("profile")), true);
        assert!(!mgr.has_pending_install());
        let token = match mgr.prepare_install_requiring_confirm(&xpi, false, false).unwrap() {
            InstallOutcome::NeedsConfirm { token, name, report } => {
                assert_eq!(name, "Clean Sentinel");
                assert_eq!(report.verdict, scanner::ScanVerdict::Clean);
                token
            }
            other => panic!("clean sentinel install must wait for confirmation, got {other:?}"),
        };
        assert!(mgr.has_pending_install());
        assert!(mgr.records().is_empty(), "nothing installed before confirmation");
        // Cancelling installs nothing.
        assert_eq!(mgr.confirm_install(&token, false).unwrap(), None);
        assert!(!mgr.has_pending_install());
        assert!(mgr.records().is_empty());

        // Confirming installs exactly the reviewed package.
        let token = match mgr.prepare_install_requiring_confirm(&xpi, false, false).unwrap() {
            InstallOutcome::NeedsConfirm { token, .. } => token,
            other => panic!("expected review, got {other:?}"),
        };
        assert!(mgr.confirm_install(&token, true).unwrap().is_some());
        assert_eq!(mgr.records().len(), 1);

        // Normal installs keep installing Clean packages immediately.
        let mut mgr2 = ExtensionManager::open(Some(data.join("profile2")), true);
        assert!(matches!(
            mgr2.prepare_install(&xpi, false, false).unwrap(),
            InstallOutcome::Installed { .. }
        ));
        let _ = fs::remove_dir_all(&data);
    }
}

#[cfg(test)]
mod live_store_tests {
    use super::*;

    /// Run manually: uses the real Chrome Web Store and isolated HOME directories.
    #[test]
    #[ignore]
    fn live_cat_gatekeeper_downloads_parses_and_scans() {
        let id = "elbikiflgfhjdjmficnigpeegjbhdidh";
        let started = std::time::Instant::now();
        let target = crate::extensions::store::parse_store_url(&format!(
            "https://chromewebstore.google.com/detail/cat-gatekeeper/{id}"
        ))
        .unwrap();
        let downloaded = crate::extensions::store::download_store_package(&target).unwrap();
        eprintln!("downloaded in {:?}", started.elapsed());
        let bytes = fs::read(&downloaded.path).unwrap();
        let info = parse_crx(&bytes).unwrap();
        assert_eq!(info.version, 3);
        let dir = std::env::temp_dir().join(format!("oxide-live-cat-{}", std::process::id()));
        {
            let mut mgr = ExtensionManager::open(Some(dir.clone()), true);
            let outcome = mgr
                .prepare_install_requiring_confirm(&downloaded.path, false, false)
                .unwrap();
            eprintln!("prepared in {:?}: {:?}", started.elapsed(), outcome);
            match outcome {
                InstallOutcome::NeedsConfirm { .. } => {}
                other => panic!("expected a review, got {other:?}"),
            }
            mgr.discard_pending();
        }
        crate::extensions::store::remove_download(&downloaded.path);
        let _ = fs::remove_dir_all(dir);
    }
}

//! Chrome (`.crx` / unpacked MV2 & MV3) and Firefox (`.xpi` / unpacked) WebExtensions.
//!
//! Content scripts run only on `http:` / `https:` pages and never receive an IPC
//! bridge. Action popups load in an isolated `oxide-ext://<id>/` webview.

pub mod i18n;
pub mod inject;
pub mod manifest;
pub mod match_pattern;
pub mod package;
pub mod storage;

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
            "badge_text": self.badge_text,
            "badge_color": self.badge_color,
            "broad_hosts": self.manifest.has_broad_hosts(),
        })
    }
}

/// Pending install waiting for broad-host confirmation.
#[derive(Debug, Clone)]
pub struct PendingInstall {
    pub token: String,
    pub source: ExtensionSource,
    pub path: PathBuf,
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
        let icon_data_url = manifest
            .icon_path()
            .and_then(|rel| icon_data_url(&install_path, rel));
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
        })
    }

    /// Inspects a package and either installs it or returns a confirmation prompt.
    pub fn prepare_install(
        &mut self,
        path: &Path,
        unpacked: bool,
        private_window: bool,
    ) -> Result<InstallOutcome, String> {
        if private_window {
            return Err("extensions cannot be installed from a private window".into());
        }
        if !self.persist {
            return Err("extensions cannot be installed in this session".into());
        }
        let source = if unpacked {
            ExtensionSource::Unpacked
        } else {
            source_from_path(path)?
        };
        let preview = preview_manifest(path, source)?;
        if preview.has_broad_hosts() {
            let token = id_from_bytes(
                format!("{}:{}", path.display(), preview.name).as_bytes(),
            );
            let hosts = preview.broad_host_patterns();
            self.pending = Some(PendingInstall {
                token: token.clone(),
                source,
                path: path.to_path_buf(),
                name: preview.name.clone(),
                hosts: hosts.clone(),
            });
            return Ok(InstallOutcome::NeedsConfirm {
                token,
                name: preview.name,
                hosts,
            });
        }
        let id = self.install_now(path, source)?;
        Ok(InstallOutcome::Installed { id })
    }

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
            return Ok(None);
        }
        let id = self.install_now(&pending.path, pending.source)?;
        Ok(Some(id))
    }

    fn install_now(&mut self, path: &Path, source: ExtensionSource) -> Result<String, String> {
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
            let dest = self.installed_dir.join(&id);
            if dest.exists() {
                fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
            }
            fs::rename(&staging, &dest).map_err(|e| e.to_string())?;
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
            let rec = self.hydrate(
                id.clone(),
                source,
                true,
                false,
                false,
                dest,
                manifest,
            )?;
            self.records.retain(|r| r.id != id);
            self.records.push(rec);
            Ok(id)
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(&staging);
        }
        result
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
        hosts: Vec<String>,
    },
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
        return Err("archive is larger than 50 MB".into());
    }
    fs::read(path).map_err(|e| e.to_string())
}

fn preview_manifest(path: &Path, source: ExtensionSource) -> Result<ExtensionManifest, String> {
    let tmp = std::env::temp_dir().join(format!(
        "oxide-ext-preview-{}-{}",
        std::process::id(),
        id_from_bytes(path.to_string_lossy().as_bytes())
    ));
    let _ = fs::remove_dir_all(&tmp);
    mkdir_private(&tmp)?;
    let result = (|| {
        match source {
            ExtensionSource::Unpacked => copy_unpacked_hardened(path, &tmp)?,
            ExtensionSource::Xpi => {
                let bytes = read_archive(path)?;
                extract_zip_hardened(&bytes, &tmp)?;
            }
            ExtensionSource::Crx => {
                let bytes = read_archive(path)?;
                let info = parse_crx(&bytes)?;
                extract_zip_hardened(&bytes[info.zip_offset..], &tmp)?;
            }
        }
        load_and_validate_manifest(&tmp)
    })();
    let _ = fs::remove_dir_all(&tmp);
    result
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
        };
        let id_crx = match mgr.prepare_install(&crx, false, false).unwrap() {
            InstallOutcome::Installed { id } => id,
            InstallOutcome::NeedsConfirm { token, .. } => {
                mgr.confirm_install(&token, true).unwrap().unwrap()
            }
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
            InstallOutcome::NeedsConfirm { hosts, .. } => {
                assert!(hosts.iter().any(|h| h == "<all_urls>"));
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
}

//! SQLite persistence for installed extensions and `storage.local` / `storage.sync`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OpenFlags};
use serde_json::{Map, Value};

use super::manifest::IncognitoMode;
use super::package::mkdir_private;

pub const DB_FILE_NAME: &str = "extensions.db";
pub const LOCAL_QUOTA_BYTES: usize = 5 * 1024 * 1024;
pub const SYNC_QUOTA_BYTES: usize = 100 * 1024;
pub const SYNC_ITEM_QUOTA_BYTES: usize = 8 * 1024;
pub const SYNC_MAX_ITEMS: usize = 512;

/// Private-window storage policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateAccess {
    Blocked,
    Spanning,
    Split,
}

impl PrivateAccess {
    pub fn from_flags(allow_private: bool, incognito: IncognitoMode) -> Self {
        if !allow_private || incognito == IncognitoMode::NotAllowed {
            PrivateAccess::Blocked
        } else if incognito == IncognitoMode::Split {
            PrivateAccess::Split
        } else {
            PrivateAccess::Spanning
        }
    }
}

/// Installed extension row.
#[derive(Debug, Clone)]
pub struct StoredExtension {
    pub id: String,
    pub name: String,
    pub version: String,
    pub source: String,
    pub enabled: bool,
    pub pinned: bool,
    pub allow_private: bool,
    pub manifest_json: String,
    pub install_path: String,
}

pub struct ExtensionStore {
    conn: Connection,
    path: Option<PathBuf>,
    persist: bool,
    /// In-memory overlay used by private windows with `split` access.
    split_overlay: HashMap<(String, String, String), Option<String>>,
}

impl ExtensionStore {
    pub fn open(data_dir: &Path, persist: bool) -> Result<Self, String> {
        if !persist {
            return Self::open_in_memory();
        }
        let dir = data_dir.join("extensions");
        mkdir_private(&dir)?;
        let path = dir.join(DB_FILE_NAME);
        let conn = Connection::open(&path).map_err(|e| e.to_string())?;
        harden(&path);
        let mut store = Self {
            conn,
            path: Some(path.clone()),
            persist: true,
            split_overlay: HashMap::new(),
        };
        store.init_schema()?;
        harden(&path);
        Ok(store)
    }

    /// Opens an existing database read-only without creating WAL/SHM files.
    pub fn open_readonly(db_path: &Path) -> Result<Self, String> {
        let path_str = db_path.to_string_lossy().replace('\\', "/");
        let uri = if path_str.starts_with('/') {
            format!("file://{path_str}?mode=ro&immutable=1")
        } else {
            format!("file:///{path_str}?mode=ro&immutable=1")
        };
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&uri, flags).map_err(|e| e.to_string())?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            path: Some(db_path.to_path_buf()),
            persist: false,
            split_overlay: HashMap::new(),
        })
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let mut store = Self {
            conn,
            path: None,
            persist: false,
            split_overlay: HashMap::new(),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&mut self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 PRAGMA journal_mode = WAL;
                 CREATE TABLE IF NOT EXISTS extensions (
                    id TEXT PRIMARY KEY,
                    name TEXT NOT NULL,
                    version TEXT NOT NULL,
                    source TEXT NOT NULL,
                    enabled INTEGER NOT NULL DEFAULT 1,
                    pinned INTEGER NOT NULL DEFAULT 0,
                    allow_private INTEGER NOT NULL DEFAULT 0,
                    manifest_json TEXT NOT NULL,
                    install_path TEXT NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS extension_permissions (
                    ext_id TEXT NOT NULL,
                    permission TEXT NOT NULL,
                    PRIMARY KEY (ext_id, permission),
                    FOREIGN KEY (ext_id) REFERENCES extensions(id) ON DELETE CASCADE
                 );
                 CREATE TABLE IF NOT EXISTS extension_storage (
                    ext_id TEXT NOT NULL,
                    area TEXT NOT NULL,
                    key TEXT NOT NULL,
                    value TEXT NOT NULL,
                    PRIMARY KEY (ext_id, area, key),
                    FOREIGN KEY (ext_id) REFERENCES extensions(id) ON DELETE CASCADE
                 );",
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn upsert_extension(&self, row: &StoredExtension, permissions: &[String]) -> Result<(), String> {
        if !self.persist {
            // Still keep rows in the in-memory DB so private sessions can list extensions.
        }
        self.conn
            .execute(
                "INSERT INTO extensions (id, name, version, source, enabled, pinned, allow_private, manifest_json, install_path)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name=excluded.name,
                    version=excluded.version,
                    source=excluded.source,
                    enabled=excluded.enabled,
                    pinned=excluded.pinned,
                    allow_private=excluded.allow_private,
                    manifest_json=excluded.manifest_json,
                    install_path=excluded.install_path",
                params![
                    row.id,
                    row.name,
                    row.version,
                    row.source,
                    row.enabled as i64,
                    row.pinned as i64,
                    row.allow_private as i64,
                    row.manifest_json,
                    row.install_path
                ],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "DELETE FROM extension_permissions WHERE ext_id = ?1",
                params![row.id],
            )
            .map_err(|e| e.to_string())?;
        for p in permissions {
            self.conn
                .execute(
                    "INSERT INTO extension_permissions (ext_id, permission) VALUES (?1, ?2)",
                    params![row.id, p],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn list_extensions(&self) -> Result<Vec<StoredExtension>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, version, source, enabled, pinned, allow_private, manifest_json, install_path
                 FROM extensions ORDER BY name COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(StoredExtension {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    version: r.get(2)?,
                    source: r.get(3)?,
                    enabled: r.get::<_, i64>(4)? != 0,
                    pinned: r.get::<_, i64>(5)? != 0,
                    allow_private: r.get::<_, i64>(6)? != 0,
                    manifest_json: r.get(7)?,
                    install_path: r.get(8)?,
                })
            })
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE extensions SET enabled = ?1 WHERE id = ?2",
                params![enabled as i64, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE extensions SET pinned = ?1 WHERE id = ?2",
                params![pinned as i64, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_allow_private(&self, id: &str, allow: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE extensions SET allow_private = ?1 WHERE id = ?2",
                params![allow as i64, id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_extension(&mut self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM extensions WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        self.split_overlay.retain(|(ext, _, _), _| ext != id);
        Ok(())
    }

    pub fn storage_get(
        &self,
        ext_id: &str,
        area: &str,
        keys: Option<&Value>,
        access: PrivateAccess,
        private: bool,
    ) -> Result<Map<String, Value>, String> {
        self.guard_private(access, private)?;
        let mut all = self.load_area(ext_id, area)?;
        if private && access == PrivateAccess::Split {
            self.apply_overlay(ext_id, area, &mut all);
        }
        Ok(filter_keys(all, keys))
    }

    pub fn storage_set(
        &mut self,
        ext_id: &str,
        area: &str,
        items: &Map<String, Value>,
        access: PrivateAccess,
        private: bool,
    ) -> Result<Map<String, Value>, String> {
        self.guard_private(access, private)?;
        let mut current = self.storage_get(ext_id, area, None, access, private)?;
        let mut changes = Map::new();
        for (k, v) in items {
            let old = current.get(k).cloned();
            current.insert(k.clone(), v.clone());
            let mut change = Map::new();
            if let Some(old) = old {
                change.insert("oldValue".into(), old);
            }
            change.insert("newValue".into(), v.clone());
            changes.insert(k.clone(), Value::Object(change));
        }
        self.check_quota(area, &current)?;
        if private && access == PrivateAccess::Split {
            for (k, v) in items {
                self.split_overlay.insert(
                    (ext_id.to_string(), area.to_string(), k.clone()),
                    Some(v.to_string()),
                );
            }
            return Ok(changes);
        }
        if private || (self.path.is_some() && !self.persist) {
            return Err("private windows cannot write extension storage".into());
        }
        for (k, v) in items {
            self.conn
                .execute(
                    "INSERT INTO extension_storage (ext_id, area, key, value) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(ext_id, area, key) DO UPDATE SET value = excluded.value",
                    params![ext_id, area, k, v.to_string()],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(changes)
    }

    pub fn storage_remove(
        &mut self,
        ext_id: &str,
        area: &str,
        keys: &[String],
        access: PrivateAccess,
        private: bool,
    ) -> Result<Map<String, Value>, String> {
        self.guard_private(access, private)?;
        let current = self.storage_get(ext_id, area, None, access, private)?;
        let mut changes = Map::new();
        for k in keys {
            if let Some(old) = current.get(k) {
                let mut change = Map::new();
                change.insert("oldValue".into(), old.clone());
                changes.insert(k.clone(), Value::Object(change));
            }
        }
        if private && access == PrivateAccess::Split {
            for k in keys {
                self.split_overlay
                    .insert((ext_id.to_string(), area.to_string(), k.clone()), None);
            }
            return Ok(changes);
        }
        if private || (self.path.is_some() && !self.persist) {
            return Err("private windows cannot write extension storage".into());
        }
        for k in keys {
            self.conn
                .execute(
                    "DELETE FROM extension_storage WHERE ext_id = ?1 AND area = ?2 AND key = ?3",
                    params![ext_id, area, k],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(changes)
    }

    pub fn storage_clear(
        &mut self,
        ext_id: &str,
        area: &str,
        access: PrivateAccess,
        private: bool,
    ) -> Result<Map<String, Value>, String> {
        let current = self.storage_get(ext_id, area, None, access, private)?;
        let keys: Vec<String> = current.keys().cloned().collect();
        self.storage_remove(ext_id, area, &keys, access, private)
    }

    pub fn bytes_in_use(
        &self,
        ext_id: &str,
        area: &str,
        keys: Option<&Value>,
        access: PrivateAccess,
        private: bool,
    ) -> Result<usize, String> {
        let map = self.storage_get(ext_id, area, keys, access, private)?;
        Ok(area_bytes(&map))
    }

    fn guard_private(&self, access: PrivateAccess, private: bool) -> Result<(), String> {
        if private && access == PrivateAccess::Blocked {
            Err("extension storage is blocked in private windows".into())
        } else {
            Ok(())
        }
    }

    fn load_area(&self, ext_id: &str, area: &str) -> Result<Map<String, Value>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, value FROM extension_storage WHERE ext_id = ?1 AND area = ?2")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![ext_id, area], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let mut map = Map::new();
        for row in rows {
            let (k, v) = row.map_err(|e| e.to_string())?;
            let parsed = serde_json::from_str(&v).unwrap_or(Value::String(v));
            map.insert(k, parsed);
        }
        Ok(map)
    }

    fn apply_overlay(&self, ext_id: &str, area: &str, map: &mut Map<String, Value>) {
        for ((id, a, k), val) in &self.split_overlay {
            if id == ext_id && a == area {
                match val {
                    Some(v) => {
                        let parsed = serde_json::from_str(v).unwrap_or(Value::String(v.clone()));
                        map.insert(k.clone(), parsed);
                    }
                    None => {
                        map.remove(k);
                    }
                }
            }
        }
    }

    fn check_quota(&self, area: &str, data: &Map<String, Value>) -> Result<(), String> {
        let bytes = area_bytes(data);
        if area == "sync" {
            if data.len() > SYNC_MAX_ITEMS {
                return Err("storage.sync item quota exceeded".into());
            }
            if bytes > SYNC_QUOTA_BYTES {
                return Err("storage.sync quota exceeded".into());
            }
            for (k, v) in data {
                let item = k.len() + v.to_string().len();
                if item > SYNC_ITEM_QUOTA_BYTES {
                    return Err("storage.sync per-item quota exceeded".into());
                }
            }
        } else if bytes > LOCAL_QUOTA_BYTES {
            return Err("storage.local quota exceeded".into());
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}

fn filter_keys(all: Map<String, Value>, keys: Option<&Value>) -> Map<String, Value> {
    match keys {
        None | Some(Value::Null) => all,
        Some(Value::String(k)) => {
            let mut out = Map::new();
            if let Some(v) = all.get(k) {
                out.insert(k.clone(), v.clone());
            }
            out
        }
        Some(Value::Array(arr)) => {
            let mut out = Map::new();
            for item in arr {
                if let Some(k) = item.as_str() {
                    if let Some(v) = all.get(k) {
                        out.insert(k.to_string(), v.clone());
                    }
                }
            }
            out
        }
        Some(Value::Object(defaults)) => {
            let mut out = defaults.clone();
            for (k, v) in all {
                if defaults.contains_key(&k) {
                    out.insert(k, v);
                }
            }
            out
        }
        _ => all,
    }
}

fn area_bytes(data: &Map<String, Value>) -> usize {
    data.iter()
        .map(|(k, v)| k.len() + v.to_string().len())
        .sum()
}

fn harden(db_path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(dir) = db_path.parent() {
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
        let _ = std::fs::set_permissions(db_path, std::fs::Permissions::from_mode(0o600));
        for suffix in ["-wal", "-shm"] {
            let extra = PathBuf::from(format!("{}{suffix}", db_path.display()));
            if extra.exists() {
                let _ = std::fs::set_permissions(&extra, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    let _ = db_path;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(id: &str) -> StoredExtension {
        StoredExtension {
            id: id.into(),
            name: "T".into(),
            version: "1".into(),
            source: "unpacked".into(),
            enabled: true,
            pinned: false,
            allow_private: false,
            manifest_json: "{}".into(),
            install_path: "/tmp".into(),
        }
    }

    #[test]
    fn storage_round_trip_quota_and_cascade() {
        let mut store = ExtensionStore::open_in_memory().unwrap();
        store.upsert_extension(&row("abcd"), &["storage".into()]).unwrap();
        let mut items = Map::new();
        items.insert("hello".into(), json!("world"));
        store
            .storage_set("abcd", "local", &items, PrivateAccess::Spanning, false)
            .unwrap();
        let got = store
            .storage_get("abcd", "local", Some(&json!("hello")), PrivateAccess::Spanning, false)
            .unwrap();
        assert_eq!(got.get("hello"), Some(&json!("world")));

        let mut huge = Map::new();
        huge.insert("x".into(), json!("a".repeat(SYNC_ITEM_QUOTA_BYTES + 10)));
        assert!(store
            .storage_set("abcd", "sync", &huge, PrivateAccess::Spanning, false)
            .is_err());

        store.remove_extension("abcd").unwrap();
        let got = store
            .storage_get("abcd", "local", None, PrivateAccess::Spanning, false)
            .unwrap();
        assert!(got.is_empty());
    }

    #[test]
    fn private_isolation() {
        let mut store = ExtensionStore::open_in_memory().unwrap();
        store.upsert_extension(&row("abcd"), &["storage".into()]).unwrap();
        let mut items = Map::new();
        items.insert("k".into(), json!(1));
        store
            .storage_set("abcd", "local", &items, PrivateAccess::Spanning, false)
            .unwrap();

        assert!(store
            .storage_get("abcd", "local", None, PrivateAccess::Blocked, true)
            .is_err());

        let mut overlay = Map::new();
        overlay.insert("k".into(), json!(2));
        store
            .storage_set("abcd", "local", &overlay, PrivateAccess::Split, true)
            .unwrap();
        let private_got = store
            .storage_get("abcd", "local", None, PrivateAccess::Split, true)
            .unwrap();
        assert_eq!(private_got.get("k"), Some(&json!(2)));
        let disk_got = store
            .storage_get("abcd", "local", None, PrivateAccess::Spanning, false)
            .unwrap();
        assert_eq!(disk_got.get("k"), Some(&json!(1)));

        assert!(store
            .storage_set("abcd", "local", &overlay, PrivateAccess::Spanning, true)
            .is_err());

        store.remove_extension("abcd").unwrap();
        store.upsert_extension(&row("abcd"), &["storage".into()]).unwrap();
        let after = store
            .storage_get("abcd", "local", None, PrivateAccess::Split, true)
            .unwrap();
        assert!(after.get("k").is_none());
    }

    #[test]
    fn readonly_open_does_not_create_sidecar_files() {
        let dir = std::env::temp_dir().join(format!("oxide-ext-ro-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("extensions").join("extensions.db");
        {
            let store = ExtensionStore::open(&dir, true).unwrap();
            store.upsert_extension(&row("abcd"), &["storage".into()]).unwrap();
        }
        let wal = dir.join("extensions").join("extensions.db-wal");
        let shm = dir.join("extensions").join("extensions.db-shm");
        let before_wal = wal.exists();
        let before_shm = shm.exists();
        let ro = ExtensionStore::open_readonly(&path).unwrap();
        assert_eq!(ro.list_extensions().unwrap().len(), 1);
        assert_eq!(wal.exists(), before_wal);
        assert_eq!(shm.exists(), before_shm);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

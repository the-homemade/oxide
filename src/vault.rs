//! Local encrypted password vault.
//!
//! Credentials live in `oxide.db`. The master password is stretched with Argon2id
//! (random per-vault salt and stored KDF parameters). Each secret is sealed with
//! AES-256-GCM and a unique random nonce. Key material is zeroized on lock and drop.
//! Plaintext passwords are never written to disk, logs, or tracing output.

use std::fmt;
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use url::Url;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

/// Default Argon2id memory cost in KiB (19 MiB).
pub const DEFAULT_M_COST: u32 = 19_456;
/// Default Argon2id time cost.
pub const DEFAULT_T_COST: u32 = 2;
/// Default Argon2id parallelism.
pub const DEFAULT_P_COST: u32 = 1;
/// Salt length in bytes.
pub const SALT_LEN: usize = 16;
/// AES-256-GCM nonce length.
pub const NONCE_LEN: usize = 12;
/// Derived key length.
pub const KEY_LEN: usize = 32;
/// Minimum master-password length.
pub const MIN_MASTER_LEN: usize = 8;
/// Default auto-lock timeout in minutes.
pub const DEFAULT_AUTO_LOCK_MINUTES: u32 = 15;
/// Verification plaintext sealed at setup.
const VERIFIER_PLAINTEXT: &[u8] = b"oxide-vault-check-v1";

/// Vault lock state reported to the chrome UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VaultStatus {
    Uninitialized,
    Locked,
    Unlocked,
}

/// Stored Argon2id parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            m_cost: DEFAULT_M_COST,
            t_cost: DEFAULT_T_COST,
            p_cost: DEFAULT_P_COST,
        }
    }
}

/// Public metadata for one login (no password).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntrySummary {
    pub id: i64,
    pub name: String,
    pub origin: String,
    pub url: String,
    pub username: String,
    pub updated_at: i64,
}

/// A revealed login, including the decrypted password and notes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct RevealedEntry {
    pub id: i64,
    pub name: String,
    pub origin: String,
    pub url: String,
    pub username: String,
    pub password: String,
    pub notes: String,
    pub updated_at: i64,
}

impl fmt::Debug for RevealedEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RevealedEntry")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("origin", &self.origin)
            .field("url", &self.url)
            .field("username", &self.username)
            .field("password", &"[redacted]")
            .field("notes", &"[redacted]")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Options for the CSPRNG password generator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneratorOptions {
    pub length: u8,
    pub uppercase: bool,
    pub lowercase: bool,
    pub digits: bool,
    pub symbols: bool,
    pub avoid_ambiguous: bool,
}

impl Default for GeneratorOptions {
    fn default() -> Self {
        Self {
            length: 20,
            uppercase: true,
            lowercase: true,
            digits: true,
            symbols: true,
            avoid_ambiguous: true,
        }
    }
}

/// Generated password plus entropy estimate.
#[derive(Clone, PartialEq, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct GeneratedPassword {
    pub password: String,
    pub entropy_bits: f64,
    pub strength: String,
}

impl fmt::Debug for GeneratedPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeneratedPassword")
            .field("password", &"[redacted]")
            .field("entropy_bits", &self.entropy_bits)
            .field("strength", &self.strength)
            .finish()
    }
}

/// Errors from vault operations. Messages never include secret material.
#[derive(Debug)]
pub enum VaultError {
    Uninitialized,
    AlreadyInitialized,
    Locked,
    WrongPassword,
    WeakMaster,
    InvalidOrigin,
    NotFound,
    InvalidInput(String),
    Crypto,
    Sqlite(rusqlite::Error),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VaultError::Uninitialized => write!(f, "password vault is not set up"),
            VaultError::AlreadyInitialized => write!(f, "password vault is already set up"),
            VaultError::Locked => write!(f, "password vault is locked"),
            VaultError::WrongPassword => write!(f, "incorrect master password"),
            VaultError::WeakMaster => {
                write!(f, "master password must be at least {MIN_MASTER_LEN} characters")
            }
            VaultError::InvalidOrigin => write!(f, "login origin must be an http(s) URL"),
            VaultError::NotFound => write!(f, "login not found"),
            VaultError::InvalidInput(e) => write!(f, "{e}"),
            VaultError::Crypto => write!(f, "vault cryptography failed"),
            VaultError::Sqlite(e) => write!(f, "vault database error: {e}"),
        }
    }
}

impl std::error::Error for VaultError {}

impl From<rusqlite::Error> for VaultError {
    fn from(e: rusqlite::Error) -> Self {
        VaultError::Sqlite(e)
    }
}

pub type Result<T> = std::result::Result<T, VaultError>;

const VAULT_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS vault_meta (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    salt            BLOB NOT NULL,
    kdf_m_cost      INTEGER NOT NULL,
    kdf_t_cost      INTEGER NOT NULL,
    kdf_p_cost      INTEGER NOT NULL,
    verifier_nonce  BLOB NOT NULL,
    verifier_ct     BLOB NOT NULL,
    created_at      INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS vault_entries (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name            TEXT NOT NULL DEFAULT '',
    origin          TEXT NOT NULL,
    url             TEXT NOT NULL,
    username        TEXT NOT NULL DEFAULT '',
    password_nonce  BLOB NOT NULL,
    password_ct     BLOB NOT NULL,
    notes_nonce     BLOB,
    notes_ct        BLOB,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_vault_entries_origin ON vault_entries(origin);
";

/// Creates vault tables on `conn` if they do not exist.
pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(VAULT_SCHEMA)?;
    Ok(())
}

/// In-memory vault session. Persistent rows live in SQLite.
pub struct Vault {
    status: VaultStatus,
    key: Option<Zeroizing<[u8; KEY_LEN]>>,
    last_activity: Option<Instant>,
    auto_lock: Duration,
}

impl Default for Vault {
    fn default() -> Self {
        Self::new(DEFAULT_AUTO_LOCK_MINUTES)
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.lock();
    }
}

impl Vault {
    /// Creates a locked/uninitialized session. Call [`Vault::refresh_status`] after opening the DB.
    pub fn new(auto_lock_minutes: u32) -> Self {
        Self {
            status: VaultStatus::Uninitialized,
            key: None,
            last_activity: None,
            auto_lock: minutes_to_duration(auto_lock_minutes),
        }
    }

    pub fn status(&self) -> VaultStatus {
        self.status
    }

    pub fn set_auto_lock_minutes(&mut self, minutes: u32) {
        self.auto_lock = minutes_to_duration(minutes);
    }

    /// Reloads uninitialized/locked state from disk without unlocking.
    pub fn refresh_status(&mut self, conn: &Connection) -> Result<VaultStatus> {
        ensure_schema(conn)?;
        if self.key.is_some() {
            self.status = VaultStatus::Unlocked;
            return Ok(self.status);
        }
        self.status = if meta_exists(conn)? {
            VaultStatus::Locked
        } else {
            VaultStatus::Uninitialized
        };
        Ok(self.status)
    }

    /// Records user activity so the idle timer restarts.
    pub fn touch(&mut self) {
        if self.status == VaultStatus::Unlocked {
            self.last_activity = Some(Instant::now());
        }
    }

    /// Instant after which an unlocked vault should lock, if auto-lock is enabled.
    pub fn auto_lock_deadline(&self) -> Option<Instant> {
        if self.status != VaultStatus::Unlocked || self.auto_lock.is_zero() {
            return None;
        }
        self.last_activity.map(|t| t + self.auto_lock)
    }

    /// Locks the vault if the idle timeout has elapsed. Returns true when a lock occurred.
    pub fn maybe_auto_lock(&mut self) -> bool {
        self.maybe_auto_lock_at(Instant::now())
    }

    /// Same as [`Vault::maybe_auto_lock`], with a caller-supplied clock (for tests).
    pub fn maybe_auto_lock_at(&mut self, now: Instant) -> bool {
        let Some(deadline) = self.auto_lock_deadline() else {
            return false;
        };
        if now >= deadline {
            self.lock();
            true
        } else {
            false
        }
    }

    /// Creates the vault with `master_password`.
    pub fn setup(&mut self, conn: &Connection, master_password: &str) -> Result<()> {
        self.setup_with_params(conn, master_password, KdfParams::default())
    }

    /// Creates the vault with explicit KDF parameters (tests may use cheaper costs).
    pub fn setup_with_params(
        &mut self,
        conn: &Connection,
        master_password: &str,
        params: KdfParams,
    ) -> Result<()> {
        ensure_schema(conn)?;
        if meta_exists(conn)? {
            return Err(VaultError::AlreadyInitialized);
        }
        check_master(master_password)?;
        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let key = derive_key(master_password, &salt, params)?;
        let (nonce, ct) = seal(&key, VERIFIER_PLAINTEXT)?;
        conn.execute(
            "INSERT INTO vault_meta (id, salt, kdf_m_cost, kdf_t_cost, kdf_p_cost, verifier_nonce, verifier_ct, created_at)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                salt.as_slice(),
                params.m_cost as i64,
                params.t_cost as i64,
                params.p_cost as i64,
                nonce.as_slice(),
                ct,
                crate::storage::now_unix()
            ],
        )?;
        self.key = Some(key);
        self.status = VaultStatus::Unlocked;
        self.touch();
        Ok(())
    }

    /// Unlocks the vault. An incorrect master password is rejected without changing state.
    pub fn unlock(&mut self, conn: &Connection, master_password: &str) -> Result<()> {
        ensure_schema(conn)?;
        let meta = load_meta(conn)?.ok_or(VaultError::Uninitialized)?;
        let key = derive_key(master_password, &meta.salt, meta.kdf)?;
        let opened = open(&key, &meta.verifier_nonce, &meta.verifier_ct);
        match opened {
            Ok(plain) if plain.as_slice() == VERIFIER_PLAINTEXT => {
                self.key = Some(key);
                self.status = VaultStatus::Unlocked;
                self.touch();
                Ok(())
            }
            _ => Err(VaultError::WrongPassword),
        }
    }

    /// Locks the vault and zeroizes the in-memory key.
    pub fn lock(&mut self) {
        self.key = None;
        self.last_activity = None;
        if self.status == VaultStatus::Unlocked {
            self.status = VaultStatus::Locked;
        }
    }

    /// Re-encrypts every entry under a new master password inside one transaction.
    pub fn change_master_password(
        &mut self,
        conn: &Connection,
        current: &str,
        new_password: &str,
    ) -> Result<()> {
        self.require_unlocked()?;
        check_master(new_password)?;
        // Re-check the current password against the stored verifier.
        let meta = load_meta(conn)?.ok_or(VaultError::Uninitialized)?;
        let current_key = derive_key(current, &meta.salt, meta.kdf)?;
        match open(&current_key, &meta.verifier_nonce, &meta.verifier_ct) {
            Ok(plain) if plain.as_slice() == VERIFIER_PLAINTEXT => {}
            _ => return Err(VaultError::WrongPassword),
        }

        let old_key = self.key.as_ref().ok_or(VaultError::Locked)?;
        let rows = load_raw_entries(conn)?;
        let mut decrypted = Vec::with_capacity(rows.len());
        for row in &rows {
            let password = open_string(old_key, &row.password_nonce, &row.password_ct)?;
            let notes = match (&row.notes_nonce, &row.notes_ct) {
                (Some(n), Some(c)) => open_string(old_key, n, c)?,
                _ => Zeroizing::new(String::new()),
            };
            decrypted.push((row.id, password, notes));
        }

        let mut salt = [0u8; SALT_LEN];
        OsRng.fill_bytes(&mut salt);
        let new_params = meta.kdf;
        let new_key = derive_key(new_password, &salt, new_params)?;
        let (verifier_nonce, verifier_ct) = seal(&new_key, VERIFIER_PLAINTEXT)?;

        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE vault_meta SET salt = ?1, kdf_m_cost = ?2, kdf_t_cost = ?3, kdf_p_cost = ?4,
             verifier_nonce = ?5, verifier_ct = ?6 WHERE id = 1",
            params![
                salt.as_slice(),
                new_params.m_cost as i64,
                new_params.t_cost as i64,
                new_params.p_cost as i64,
                verifier_nonce.as_slice(),
                verifier_ct
            ],
        )?;
        for (id, password, notes) in &decrypted {
            let (pn, pc) = seal(&new_key, password.as_bytes())?;
            let notes_pair = if notes.is_empty() {
                None
            } else {
                Some(seal(&new_key, notes.as_bytes())?)
            };
            tx.execute(
                "UPDATE vault_entries SET password_nonce = ?1, password_ct = ?2, notes_nonce = ?3, notes_ct = ?4 WHERE id = ?5",
                params![
                    pn.as_slice(),
                    pc,
                    notes_pair.as_ref().map(|(n, _)| n.as_slice()),
                    notes_pair.as_ref().map(|(_, c)| c.as_slice()),
                    id
                ],
            )?;
        }
        tx.commit()?;
        self.key = Some(new_key);
        self.touch();
        Ok(())
    }

    /// Lists logins without decrypting passwords. Optional `query` filters name/origin/url/username.
    pub fn list_entries(&mut self, conn: &Connection, query: Option<&str>) -> Result<Vec<VaultEntrySummary>> {
        self.require_unlocked()?;
        self.touch();
        let mut stmt = conn.prepare(
            "SELECT id, name, origin, url, username, updated_at FROM vault_entries ORDER BY origin ASC, username ASC, id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(VaultEntrySummary {
                id: r.get(0)?,
                name: r.get(1)?,
                origin: r.get(2)?,
                url: r.get(3)?,
                username: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        let q = query.map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase());
        for row in rows {
            let e = row?;
            if let Some(q) = &q {
                let hay = format!("{} {} {} {}", e.name, e.origin, e.url, e.username).to_ascii_lowercase();
                if !hay.contains(q) {
                    continue;
                }
            }
            out.push(e);
        }
        Ok(out)
    }

    /// Decrypts one login on demand.
    pub fn reveal_entry(&mut self, conn: &Connection, id: i64) -> Result<RevealedEntry> {
        self.require_unlocked()?;
        self.touch();
        let key = self.key.as_ref().ok_or(VaultError::Locked)?;
        let row = load_raw_entry(conn, id)?.ok_or(VaultError::NotFound)?;
        let password = open_string(key, &row.password_nonce, &row.password_ct)?;
        let notes = match (&row.notes_nonce, &row.notes_ct) {
            (Some(n), Some(c)) => open_string(key, n, c)?,
            _ => Zeroizing::new(String::new()),
        };
        Ok(RevealedEntry {
            id: row.id,
            name: row.name,
            origin: row.origin,
            url: row.url,
            username: row.username,
            password: password.to_string(),
            notes: notes.to_string(),
            updated_at: row.updated_at,
        })
    }

    /// Inserts a login. `url` must resolve to an http(s) origin.
    pub fn add_entry(
        &mut self,
        conn: &Connection,
        name: &str,
        url: &str,
        username: &str,
        password: &str,
        notes: &str,
    ) -> Result<i64> {
        self.require_unlocked()?;
        self.touch();
        let origin = origin_of_url(url).ok_or(VaultError::InvalidOrigin)?;
        if password.is_empty() {
            return Err(VaultError::InvalidInput("password is empty".into()));
        }
        let key = self.key.as_ref().ok_or(VaultError::Locked)?;
        let (pn, pc) = seal(key, password.as_bytes())?;
        let notes_pair = if notes.is_empty() {
            None
        } else {
            Some(seal(key, notes.as_bytes())?)
        };
        let now = crate::storage::now_unix();
        let display_name = if name.trim().is_empty() {
            origin_host(&origin).unwrap_or_else(|| origin.clone())
        } else {
            name.trim().to_string()
        };
        conn.execute(
            "INSERT INTO vault_entries (name, origin, url, username, password_nonce, password_ct, notes_nonce, notes_ct, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                display_name,
                origin,
                url.trim(),
                username,
                pn.as_slice(),
                pc,
                notes_pair.as_ref().map(|(n, _)| n.as_slice()),
                notes_pair.as_ref().map(|(_, c)| c.as_slice()),
                now,
                now
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Updates a login. An empty `password` keeps the existing secret.
    #[allow(clippy::too_many_arguments)]
    pub fn update_entry(
        &mut self,
        conn: &Connection,
        id: i64,
        name: &str,
        url: &str,
        username: &str,
        password: Option<&str>,
        notes: Option<&str>,
    ) -> Result<()> {
        self.require_unlocked()?;
        self.touch();
        let origin = origin_of_url(url).ok_or(VaultError::InvalidOrigin)?;
        let existing = self.reveal_entry(conn, id)?;
        let new_password = match password {
            Some(p) if !p.is_empty() => p.to_string(),
            _ => existing.password.clone(),
        };
        let new_notes = match notes {
            Some(n) => n.to_string(),
            None => existing.notes.clone(),
        };
        let key = self.key.as_ref().ok_or(VaultError::Locked)?;
        let (pn, pc) = seal(key, new_password.as_bytes())?;
        let notes_pair = if new_notes.is_empty() {
            None
        } else {
            Some(seal(key, new_notes.as_bytes())?)
        };
        let display_name = if name.trim().is_empty() {
            origin_host(&origin).unwrap_or_else(|| origin.clone())
        } else {
            name.trim().to_string()
        };
        let n = conn.execute(
            "UPDATE vault_entries SET name = ?1, origin = ?2, url = ?3, username = ?4,
             password_nonce = ?5, password_ct = ?6, notes_nonce = ?7, notes_ct = ?8, updated_at = ?9
             WHERE id = ?10",
            params![
                display_name,
                origin,
                url.trim(),
                username,
                pn.as_slice(),
                pc,
                notes_pair.as_ref().map(|(n, _)| n.as_slice()),
                notes_pair.as_ref().map(|(_, c)| c.as_slice()),
                crate::storage::now_unix(),
                id
            ],
        )?;
        if n == 0 {
            return Err(VaultError::NotFound);
        }
        Ok(())
    }

    pub fn delete_entry(&mut self, conn: &Connection, id: i64) -> Result<bool> {
        self.require_unlocked()?;
        self.touch();
        Ok(conn.execute("DELETE FROM vault_entries WHERE id = ?1", params![id])? > 0)
    }

    /// Logins whose stored origin exactly matches `page_url` (scheme + host + port).
    pub fn lookup_origin(&mut self, conn: &Connection, page_url: &str) -> Result<Vec<VaultEntrySummary>> {
        self.require_unlocked()?;
        self.touch();
        let Some(origin) = origin_of_url(page_url) else {
            return Ok(Vec::new());
        };
        let mut stmt = conn.prepare(
            "SELECT id, name, origin, url, username, updated_at FROM vault_entries WHERE origin = ?1 ORDER BY username ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![origin], |r| {
            Ok(VaultEntrySummary {
                id: r.get(0)?,
                name: r.get(1)?,
                origin: r.get(2)?,
                url: r.get(3)?,
                username: r.get(4)?,
                updated_at: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Exports every login as CSV (`name,url,username,password,note`).
    pub fn export_csv(&mut self, conn: &Connection) -> Result<String> {
        self.require_unlocked()?;
        self.touch();
        let list = self.list_entries(conn, None)?;
        let mut out = String::from("name,url,username,password,note\n");
        for summary in list {
            let revealed = self.reveal_entry(conn, summary.id)?;
            out.push_str(&csv_escape(&revealed.name));
            out.push(',');
            out.push_str(&csv_escape(&revealed.url));
            out.push(',');
            out.push_str(&csv_escape(&revealed.username));
            out.push(',');
            out.push_str(&csv_escape(&revealed.password));
            out.push(',');
            out.push_str(&csv_escape(&revealed.notes));
            out.push('\n');
        }
        Ok(out)
    }

    /// Imports CSV rows. Returns the number of logins added.
    pub fn import_csv(&mut self, conn: &Connection, csv: &str) -> Result<usize> {
        self.require_unlocked()?;
        self.touch();
        let rows = parse_csv(csv)?;
        let mut added = 0usize;
        for row in rows {
            if row.url.trim().is_empty() || row.password.is_empty() {
                continue;
            }
            if origin_of_url(&row.url).is_none() {
                continue;
            }
            self.add_entry(conn, &row.name, &row.url, &row.username, &row.password, &row.note)?;
            added += 1;
        }
        Ok(added)
    }

    fn require_unlocked(&self) -> Result<()> {
        match self.status {
            VaultStatus::Unlocked if self.key.is_some() => Ok(()),
            VaultStatus::Uninitialized => Err(VaultError::Uninitialized),
            _ => Err(VaultError::Locked),
        }
    }
}

/// True when a private window must be refused vault access.
pub fn private_window_blocks_vault(private: bool) -> bool {
    private
}

/// Canonical origin `scheme://host:port` for http(s) URLs. Other schemes return `None`.
pub fn origin_of_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = if trimmed.contains("://") {
        Url::parse(trimmed).ok()?
    } else {
        Url::parse(&format!("https://{trimmed}")).ok()?
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let port = parsed.port_or_known_default()?;
    Some(format!("{}://{}:{}", parsed.scheme(), host, port))
}

/// True when `page_url` and `entry_origin` share the exact same origin.
pub fn origins_match(page_url: &str, entry_origin: &str) -> bool {
    match origin_of_url(page_url) {
        Some(page) => origin_of_url(entry_origin).as_deref() == Some(page.as_str()) || page == entry_origin,
        None => false,
    }
}

fn origin_host(origin: &str) -> Option<String> {
    Url::parse(origin).ok()?.host_str().map(|h| h.to_string())
}

/// Builds a JSON-escaped script that fills visible username/email and password fields.
pub fn autofill_script(username: &str, password: &str) -> String {
    let user = serde_json::to_string(username).unwrap_or_else(|_| "\"\"".into());
    let pass = serde_json::to_string(password).unwrap_or_else(|_| "\"\"".into());
    format!(
        "(function(u,p){{\
            function vis(el){{\
                if(!el||el.disabled||el.readOnly)return false;\
                var s=window.getComputedStyle(el);\
                if(s.display==='none'||s.visibility==='hidden'||Number(s.opacity)===0)return false;\
                var r=el.getBoundingClientRect();\
                return r.width>0&&r.height>0;\
            }}\
            function setv(el,v){{\
                try{{el.focus();}}catch(e){{}}\
                el.value=v;\
                el.dispatchEvent(new Event('input',{{bubbles:true}}));\
                el.dispatchEvent(new Event('change',{{bubbles:true}}));\
            }}\
            var inputs=Array.prototype.slice.call(document.querySelectorAll('input'));\
            var pw=null,user=null;\
            for(var i=0;i<inputs.length;i++){{\
                var el=inputs[i];\
                if(!vis(el))continue;\
                var t=(el.type||'text').toLowerCase();\
                if(!pw&&t==='password')pw=el;\
            }}\
            for(var j=0;j<inputs.length;j++){{\
                var el2=inputs[j];\
                if(!vis(el2)||el2===pw)continue;\
                var t2=(el2.type||'text').toLowerCase();\
                if(t2==='hidden'||t2==='password'||t2==='checkbox'||t2==='radio'||t2==='submit'||t2==='button')continue;\
                var hint=((el2.name||'')+' '+(el2.id||'')+' '+(el2.autocomplete||'')+' '+(el2.placeholder||'')).toLowerCase();\
                if(t2==='email'||t2==='text'||t2==='tel'||/user|email|login|account/.test(hint)){{user=el2;break;}}\
            }}\
            if(user&&u)setv(user,u);\
            if(pw&&p)setv(pw,p);\
        }})({user},{pass});"
    )
}

/// Generates a password with the OS CSPRNG.
pub fn generate_password(opts: &GeneratorOptions) -> Result<GeneratedPassword> {
    let length = opts.length.clamp(8, 64) as usize;
    let charset = generator_charset(opts)?;
    let mut password = String::with_capacity(length);
    // Guarantee at least one character from each enabled class.
    let mut required: Vec<Vec<char>> = Vec::new();
    if opts.lowercase {
        required.push(filter_ambiguous(LOWER, opts.avoid_ambiguous));
    }
    if opts.uppercase {
        required.push(filter_ambiguous(UPPER, opts.avoid_ambiguous));
    }
    if opts.digits {
        required.push(filter_ambiguous(DIGITS, opts.avoid_ambiguous));
    }
    if opts.symbols {
        required.push(filter_ambiguous(SYMBOLS, opts.avoid_ambiguous));
    }
    if required.len() > length {
        return Err(VaultError::InvalidInput(
            "password length is too short for the selected character sets".into(),
        ));
    }
    for set in &required {
        password.push(random_char(set));
    }
    while password.len() < length {
        password.push(random_char(&charset));
    }
    shuffle_chars(&mut password);
    let entropy_bits = (length as f64) * (charset.len() as f64).log2();
    let strength = strength_label(entropy_bits).to_string();
    Ok(GeneratedPassword {
        password,
        entropy_bits,
        strength,
    })
}

const LOWER: &str = "abcdefghijklmnopqrstuvwxyz";
const UPPER: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";
const SYMBOLS: &str = "!@#$%^&*()-_=+[]{};:,.<>?";
const AMBIGUOUS: &str = "0OIl1|`'\".,;:";

fn generator_charset(opts: &GeneratorOptions) -> Result<Vec<char>> {
    let mut s = String::new();
    if opts.lowercase {
        s.push_str(LOWER);
    }
    if opts.uppercase {
        s.push_str(UPPER);
    }
    if opts.digits {
        s.push_str(DIGITS);
    }
    if opts.symbols {
        s.push_str(SYMBOLS);
    }
    if s.is_empty() {
        return Err(VaultError::InvalidInput(
            "enable at least one character set".into(),
        ));
    }
    let chars = filter_ambiguous(&s, opts.avoid_ambiguous);
    if chars.is_empty() {
        return Err(VaultError::InvalidInput(
            "character set is empty after removing ambiguous characters".into(),
        ));
    }
    Ok(chars)
}

fn filter_ambiguous(src: &str, avoid: bool) -> Vec<char> {
    src.chars()
        .filter(|c| !avoid || !AMBIGUOUS.contains(*c))
        .collect()
}

fn random_char(set: &[char]) -> char {
    let mut buf = [0u8; 8];
    loop {
        OsRng.fill_bytes(&mut buf);
        let n = u64::from_le_bytes(buf);
        let idx = (n as usize) % set.len();
        // Rejection sampling to avoid modulo bias when set.len() does not divide 2^64.
        let limit = u64::MAX - (u64::MAX % set.len() as u64);
        if n < limit {
            return set[idx];
        }
    }
}

fn shuffle_chars(s: &mut String) {
    let mut chars: Vec<char> = s.chars().collect();
    for i in (1..chars.len()).rev() {
        let mut buf = [0u8; 8];
        OsRng.fill_bytes(&mut buf);
        let j = (u64::from_le_bytes(buf) as usize) % (i + 1);
        chars.swap(i, j);
    }
    *s = chars.into_iter().collect();
}

fn strength_label(bits: f64) -> &'static str {
    if bits < 40.0 {
        "weak"
    } else if bits < 60.0 {
        "fair"
    } else if bits < 80.0 {
        "strong"
    } else {
        "excellent"
    }
}

/// RFC 4180 field escaping.
pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvLogin {
    pub name: String,
    pub url: String,
    pub username: String,
    pub password: String,
    pub note: String,
}

/// Parses a password CSV. The header row is optional.
pub fn parse_csv(input: &str) -> Result<Vec<CsvLogin>> {
    let rows = parse_csv_rows(input)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let mut start = 0;
    if rows[0]
        .first()
        .map(|h| h.eq_ignore_ascii_case("name") || h.eq_ignore_ascii_case("url"))
        .unwrap_or(false)
        || rows[0]
            .get(1)
            .map(|h| h.eq_ignore_ascii_case("url"))
            .unwrap_or(false)
    {
        start = 1;
    }
    let mut out = Vec::new();
    for row in rows.into_iter().skip(start) {
        if row.iter().all(|c| c.trim().is_empty()) {
            continue;
        }
        out.push(CsvLogin {
            name: row.first().cloned().unwrap_or_default(),
            url: row.get(1).cloned().unwrap_or_default(),
            username: row.get(2).cloned().unwrap_or_default(),
            password: row.get(3).cloned().unwrap_or_default(),
            note: row.get(4).cloned().unwrap_or_default(),
        });
    }
    Ok(out)
}

fn parse_csv_rows(input: &str) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if c == '\r' {
            if chars.peek() == Some(&'\n') {
                continue;
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
    }
    if in_quotes {
        return Err(VaultError::InvalidInput("unterminated quoted CSV field".into()));
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn minutes_to_duration(minutes: u32) -> Duration {
    Duration::from_secs(u64::from(minutes) * 60)
}

fn check_master(password: &str) -> Result<()> {
    if password.chars().count() < MIN_MASTER_LEN {
        Err(VaultError::WeakMaster)
    } else {
        Ok(())
    }
}

fn derive_key(password: &str, salt: &[u8], kdf: KdfParams) -> Result<Zeroizing<[u8; KEY_LEN]>> {
    let params = Params::new(kdf.m_cost, kdf.t_cost, kdf.p_cost, Some(KEY_LEN))
        .map_err(|_| VaultError::Crypto)?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| VaultError::Crypto)?;
    Ok(key)
}

fn seal(key: &[u8; KEY_LEN], plaintext: &[u8]) -> Result<([u8; NONCE_LEN], Vec<u8>)> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| VaultError::Crypto)?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| VaultError::Crypto)?;
    Ok((nonce_bytes, ct))
}

fn open(key: &[u8; KEY_LEN], nonce: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if nonce.len() != NONCE_LEN {
        return Err(VaultError::Crypto);
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| VaultError::Crypto)?;
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| VaultError::Crypto)?;
    Ok(Zeroizing::new(plain))
}

fn open_string(key: &[u8; KEY_LEN], nonce: &[u8], ciphertext: &[u8]) -> Result<Zeroizing<String>> {
    let bytes = open(key, nonce, ciphertext)?;
    let s = String::from_utf8(bytes.to_vec()).map_err(|_| VaultError::Crypto)?;
    Ok(Zeroizing::new(s))
}

struct MetaRow {
    salt: Vec<u8>,
    kdf: KdfParams,
    verifier_nonce: Vec<u8>,
    verifier_ct: Vec<u8>,
}

struct RawEntry {
    id: i64,
    name: String,
    origin: String,
    url: String,
    username: String,
    password_nonce: Vec<u8>,
    password_ct: Vec<u8>,
    notes_nonce: Option<Vec<u8>>,
    notes_ct: Option<Vec<u8>>,
    updated_at: i64,
}

fn meta_exists(conn: &Connection) -> Result<bool> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM vault_meta WHERE id = 1", [], |r| r.get(0))?;
    Ok(n > 0)
}

fn load_meta(conn: &Connection) -> Result<Option<MetaRow>> {
    Ok(conn
        .query_row(
            "SELECT salt, kdf_m_cost, kdf_t_cost, kdf_p_cost, verifier_nonce, verifier_ct FROM vault_meta WHERE id = 1",
            [],
            |r| {
                Ok(MetaRow {
                    salt: r.get(0)?,
                    kdf: KdfParams {
                        m_cost: r.get::<_, i64>(1)? as u32,
                        t_cost: r.get::<_, i64>(2)? as u32,
                        p_cost: r.get::<_, i64>(3)? as u32,
                    },
                    verifier_nonce: r.get(4)?,
                    verifier_ct: r.get(5)?,
                })
            },
        )
        .optional()?)
}

fn load_raw_entries(conn: &Connection) -> Result<Vec<RawEntry>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, origin, url, username, password_nonce, password_ct, notes_nonce, notes_ct, updated_at FROM vault_entries",
    )?;
    let rows = stmt.query_map([], raw_from_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn load_raw_entry(conn: &Connection, id: i64) -> Result<Option<RawEntry>> {
    Ok(conn
        .query_row(
            "SELECT id, name, origin, url, username, password_nonce, password_ct, notes_nonce, notes_ct, updated_at FROM vault_entries WHERE id = ?1",
            params![id],
            raw_from_row,
        )
        .optional()?)
}

fn raw_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawEntry> {
    Ok(RawEntry {
        id: r.get(0)?,
        name: r.get(1)?,
        origin: r.get(2)?,
        url: r.get(3)?,
        username: r.get(4)?,
        password_nonce: r.get(5)?,
        password_ct: r.get(6)?,
        notes_nonce: r.get(7)?,
        notes_ct: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

/// Cheap KDF parameters for unit tests.
#[cfg(test)]
pub fn test_kdf() -> KdfParams {
    KdfParams {
        m_cost: 8,
        t_cost: 1,
        p_cost: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;

    fn setup_vault() -> (Storage, Vault) {
        let storage = Storage::open_in_memory().unwrap();
        ensure_schema(storage.connection()).unwrap();
        let mut vault = Vault::new(15);
        vault
            .setup_with_params(storage.connection(), "correct horse", test_kdf())
            .unwrap();
        (storage, vault)
    }

    #[test]
    fn argon2id_aead_round_trip_and_unique_nonces() {
        let (storage, mut vault) = setup_vault();
        let conn = storage.connection();
        let id = vault
            .add_entry(conn, "Example", "https://example.com/login", "ada", "s3cret-value", "note, with comma")
            .unwrap();
        let revealed = vault.reveal_entry(conn, id).unwrap();
        assert_eq!(revealed.password, "s3cret-value");
        assert_eq!(revealed.notes, "note, with comma");
        assert_eq!(revealed.username, "ada");

        let id2 = vault
            .add_entry(conn, "Example", "https://example.com/", "bob", "s3cret-value", "")
            .unwrap();
        let n1: Vec<u8> = conn
            .query_row("SELECT password_nonce FROM vault_entries WHERE id = ?1", params![id], |r| r.get(0))
            .unwrap();
        let n2: Vec<u8> = conn
            .query_row("SELECT password_nonce FROM vault_entries WHERE id = ?1", params![id2], |r| r.get(0))
            .unwrap();
        assert_eq!(n1.len(), NONCE_LEN);
        assert_ne!(n1, n2, "each credential must use a unique nonce");

        let listed = vault.list_entries(conn, None).unwrap();
        assert_eq!(listed.len(), 2);
        let json = serde_json::to_string(&listed).unwrap();
        assert!(!json.contains("s3cret-value"));
    }

    #[test]
    fn wrong_master_password_is_rejected() {
        let (storage, mut vault) = setup_vault();
        vault.lock();
        assert_eq!(vault.status(), VaultStatus::Locked);
        let err = vault.unlock(storage.connection(), "wrong password").unwrap_err();
        assert!(matches!(err, VaultError::WrongPassword));
        assert_eq!(vault.status(), VaultStatus::Locked);
        vault.unlock(storage.connection(), "correct horse").unwrap();
        assert_eq!(vault.status(), VaultStatus::Unlocked);
    }

    #[test]
    fn change_master_password_reencrypts_entries() {
        let (storage, mut vault) = setup_vault();
        let conn = storage.connection();
        let id = vault
            .add_entry(conn, "Mail", "https://mail.example/", "ada", "old-secret", "keep")
            .unwrap();
        let old_ct: Vec<u8> = conn
            .query_row("SELECT password_ct FROM vault_entries WHERE id = ?1", params![id], |r| r.get(0))
            .unwrap();
        vault
            .change_master_password(conn, "correct horse", "new master pw")
            .unwrap();
        let new_ct: Vec<u8> = conn
            .query_row("SELECT password_ct FROM vault_entries WHERE id = ?1", params![id], |r| r.get(0))
            .unwrap();
        assert_ne!(old_ct, new_ct);
        vault.lock();
        assert!(vault.unlock(conn, "correct horse").is_err());
        vault.unlock(conn, "new master pw").unwrap();
        let revealed = vault.reveal_entry(conn, id).unwrap();
        assert_eq!(revealed.password, "old-secret");
        assert_eq!(revealed.notes, "keep");
    }

    #[test]
    fn lock_and_auto_lock_timeout() {
        let (storage, mut vault) = setup_vault();
        vault.set_auto_lock_minutes(15);
        vault.touch();
        let start = vault.last_activity.unwrap();
        assert!(!vault.maybe_auto_lock_at(start + Duration::from_secs(14 * 60)));
        assert_eq!(vault.status(), VaultStatus::Unlocked);
        assert!(vault.maybe_auto_lock_at(start + Duration::from_secs(15 * 60)));
        assert_eq!(vault.status(), VaultStatus::Locked);
        assert!(vault.list_entries(storage.connection(), None).is_err());

        vault.unlock(storage.connection(), "correct horse").unwrap();
        vault.lock();
        assert_eq!(vault.status(), VaultStatus::Locked);
        vault.set_auto_lock_minutes(0);
        vault.unlock(storage.connection(), "correct horse").unwrap();
        let start = vault.last_activity.unwrap();
        assert!(!vault.maybe_auto_lock_at(start + Duration::from_secs(24 * 3600)));
        assert_eq!(vault.status(), VaultStatus::Unlocked);
    }

    #[test]
    fn exact_origin_matching_rejects_invalid_schemes() {
        assert_eq!(
            origin_of_url("https://Example.COM/login").as_deref(),
            Some("https://example.com:443")
        );
        assert_eq!(
            origin_of_url("https://example.com:443/x").as_deref(),
            Some("https://example.com:443")
        );
        assert_eq!(
            origin_of_url("http://example.com").as_deref(),
            Some("http://example.com:80")
        );
        assert_eq!(
            origin_of_url("https://example.com:8443/").as_deref(),
            Some("https://example.com:8443")
        );
        assert!(origin_of_url("oxide://passwords").is_none());
        assert!(origin_of_url("oxide://settings").is_none());
        assert!(origin_of_url("about:blank").is_none());
        assert!(origin_of_url("file:///tmp/a.html").is_none());
        assert!(origin_of_url("javascript:alert(1)").is_none());
        assert!(origin_of_url("data:text/html,hi").is_none());
        assert!(origins_match("https://example.com/a", "https://example.com:443"));
        assert!(!origins_match("https://example.com/", "http://example.com:80"));
        assert!(!origins_match("https://www.example.com/", "https://example.com:443"));
        assert!(!origins_match("https://example.com:8443/", "https://example.com:443"));

        let (storage, mut vault) = setup_vault();
        vault
            .add_entry(storage.connection(), "Ex", "https://example.com/login", "ada", "pw", "")
            .unwrap();
        let hits = vault.lookup_origin(storage.connection(), "https://example.com/other").unwrap();
        assert_eq!(hits.len(), 1);
        let miss = vault.lookup_origin(storage.connection(), "https://other.example/").unwrap();
        assert!(miss.is_empty());
        let internal = vault.lookup_origin(storage.connection(), "oxide://passwords").unwrap();
        assert!(internal.is_empty());
        assert!(vault
            .add_entry(storage.connection(), "Bad", "oxide://settings", "a", "b", "")
            .is_err());
    }

    #[test]
    fn sqlite_crud_persists() {
        let dir = std::env::temp_dir().join(format!("oxide-vault-{}", uuid::Uuid::new_v4()));
        let path = dir.join("oxide.db");
        let id;
        {
            let storage = Storage::open_at(&path).unwrap();
            ensure_schema(storage.connection()).unwrap();
            let mut vault = Vault::new(15);
            vault
                .setup_with_params(storage.connection(), "correct horse", test_kdf())
                .unwrap();
            id = vault
                .add_entry(storage.connection(), "Site", "https://persist.example/", "u", "p@ss", "n")
                .unwrap();
            vault
                .update_entry(
                    storage.connection(),
                    id,
                    "Site",
                    "https://persist.example/app",
                    "u2",
                    Some("p@ss2"),
                    Some("n2"),
                )
                .unwrap();
        }
        {
            let storage = Storage::open_at(&path).unwrap();
            let mut vault = Vault::new(15);
            vault.refresh_status(storage.connection()).unwrap();
            assert_eq!(vault.status(), VaultStatus::Locked);
            vault.unlock(storage.connection(), "correct horse").unwrap();
            let revealed = vault.reveal_entry(storage.connection(), id).unwrap();
            assert_eq!(revealed.username, "u2");
            assert_eq!(revealed.password, "p@ss2");
            assert_eq!(revealed.notes, "n2");
            assert!(vault.delete_entry(storage.connection(), id).unwrap());
            assert!(vault.list_entries(storage.connection(), None).unwrap().is_empty());
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn password_generator_honors_constraints() {
        let opts = GeneratorOptions {
            length: 24,
            uppercase: true,
            lowercase: true,
            digits: true,
            symbols: true,
            avoid_ambiguous: true,
        };
        let generated = generate_password(&opts).unwrap();
        assert_eq!(generated.password.chars().count(), 24);
        assert!(generated.password.chars().any(|c| c.is_ascii_lowercase()));
        assert!(generated.password.chars().any(|c| c.is_ascii_uppercase()));
        assert!(generated.password.chars().any(|c| c.is_ascii_digit()));
        assert!(generated.password.chars().any(|c| SYMBOLS.contains(c)));
        assert!(!generated.password.chars().any(|c| AMBIGUOUS.contains(c)));
        assert!(generated.entropy_bits > 80.0);
        assert_eq!(generated.strength, "excellent");

        let short = generate_password(&GeneratorOptions { length: 8, symbols: false, ..opts.clone() }).unwrap();
        assert_eq!(short.password.len(), 8);

        let only_digits = generate_password(&GeneratorOptions {
            length: 12,
            uppercase: false,
            lowercase: false,
            digits: true,
            symbols: false,
            avoid_ambiguous: false,
        })
        .unwrap();
        assert!(only_digits.password.chars().all(|c| c.is_ascii_digit()));

        assert!(generate_password(&GeneratorOptions {
            length: 16,
            uppercase: false,
            lowercase: false,
            digits: false,
            symbols: false,
            avoid_ambiguous: false,
        })
        .is_err());
    }

    #[test]
    fn csv_round_trip_quoted_fields() {
        let csv = "name,url,username,password,note\n\
                   \"Acme, Inc\",https://acme.example/,ada,\"p,ass\",\"line1\nline2\"\n\
                   Beta,https://beta.example/,bob,plain,\"He said \"\"hi\"\"\"\n";
        let parsed = parse_csv(csv).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].name, "Acme, Inc");
        assert_eq!(parsed[0].password, "p,ass");
        assert_eq!(parsed[0].note, "line1\nline2");
        assert_eq!(parsed[1].note, "He said \"hi\"");

        let (storage, mut vault) = setup_vault();
        let n = vault.import_csv(storage.connection(), csv).unwrap();
        assert_eq!(n, 2);
        let exported = vault.export_csv(storage.connection()).unwrap();
        let again = parse_csv(&exported).unwrap();
        assert_eq!(again.len(), 2);
        assert!(again.iter().any(|r| r.username == "ada" && r.password == "p,ass" && r.note == "line1\nline2"));
        assert!(again.iter().any(|r| r.note == "He said \"hi\""));
    }

    #[test]
    fn private_windows_are_blocked() {
        assert!(private_window_blocks_vault(true));
        assert!(!private_window_blocks_vault(false));
    }

    #[test]
    fn autofill_script_json_escapes_secrets() {
        let script = autofill_script("a\"b\\c", "p</script>\u{2028}");
        assert!(script.contains(&serde_json::to_string("a\"b\\c").unwrap()));
        assert!(script.contains(&serde_json::to_string("p</script>\u{2028}").unwrap()));
        assert!(!script.contains("a\"b\\c"));
    }

    #[test]
    fn stored_rows_are_not_plaintext() {
        let (storage, mut vault) = setup_vault();
        vault
            .add_entry(
                storage.connection(),
                "X",
                "https://secret.example/",
                "user",
                "UNIQUE_PLAINTEXT_PASSWORD_XYZ",
                "",
            )
            .unwrap();
        let blob: Vec<u8> = storage
            .connection()
            .query_row("SELECT password_ct FROM vault_entries LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let as_text = String::from_utf8_lossy(&blob);
        assert!(!as_text.contains("UNIQUE_PLAINTEXT_PASSWORD_XYZ"));
    }
}

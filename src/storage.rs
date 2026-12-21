//! SQLite storage (bookmarks, history, session restore) via `rusqlite` (bundled SQLite).
//!
//! The database lives at `<data dir>/oxide.db` (see [`crate::config::data_dir`]).
//! Use [`Storage::open_in_memory`] or [`Storage::open_at`] in tests.

use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Database file name inside the OS data directory.
pub const DB_FILE_NAME: &str = "oxide.db";

/// Errors from the storage layer.
#[derive(Debug)]
pub enum StorageError {
    NoDataDir,
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::NoDataDir => write!(f, "could not determine the OS data directory"),
            StorageError::Io(e) => write!(f, "storage I/O error: {e}"),
            StorageError::Sqlite(e) => write!(f, "database error: {e}"),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        StorageError::Sqlite(e)
    }
}

impl From<std::io::Error> for StorageError {
    fn from(e: std::io::Error) -> Self {
        StorageError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// Restricts the data directory and database files to the current user on Unix.
pub fn harden_unix_permissions(db_path: &Path) {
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

/// Current Unix time in seconds.
pub fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

/// A saved bookmark.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    /// Whether the bookmark is shown on the bookmarks bar.
    pub in_bar: bool,
    /// Sort order (ascending) within its list.
    pub position: i64,
    /// Unix seconds.
    pub created_at: i64,
}

/// A history entry (one row per URL).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    /// Unix seconds of the most recent visit.
    pub last_visited: i64,
}

/// A frequently visited site, used for New Tab tiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopSite {
    /// Host of the site (e.g. `example.com`).
    pub host: String,
    /// Most-visited URL on that host.
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    pub last_visited: i64,
}

/// A tab in a saved session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionTab {
    pub url: String,
    pub title: String,
    /// Whether this tab was the active tab.
    pub active: bool,
    pub pinned: bool,
}

impl SessionTab {
    pub fn new(url: impl Into<String>, title: impl Into<String>) -> Self {
        SessionTab {
            url: url.into(),
            title: title.into(),
            active: false,
            pinned: false,
        }
    }
}

/// Handle to the Oxide SQLite database.
pub struct Storage {
    conn: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS bookmarks (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    url        TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL DEFAULT '',
    in_bar     INTEGER NOT NULL DEFAULT 1,
    position   INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_bookmarks_bar ON bookmarks(in_bar, position);

CREATE TABLE IF NOT EXISTS history (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    url          TEXT NOT NULL UNIQUE,
    title        TEXT NOT NULL DEFAULT '',
    visit_count  INTEGER NOT NULL DEFAULT 1,
    last_visited INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_history_last_visited ON history(last_visited DESC);
CREATE INDEX IF NOT EXISTS idx_history_visit_count ON history(visit_count DESC);

CREATE TABLE IF NOT EXISTS session_tabs (
    position INTEGER PRIMARY KEY,
    url      TEXT NOT NULL,
    title    TEXT NOT NULL DEFAULT '',
    active   INTEGER NOT NULL DEFAULT 0,
    pinned   INTEGER NOT NULL DEFAULT 0
);
";

const BOOKMARK_COLS: &str = "id, url, title, in_bar, position, created_at";
const HISTORY_COLS: &str = "id, url, title, visit_count, last_visited";

fn row_to_bookmark(row: &rusqlite::Row<'_>) -> rusqlite::Result<Bookmark> {
    Ok(Bookmark {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        in_bar: row.get::<_, i64>(3)? != 0,
        position: row.get(4)?,
        created_at: row.get(5)?,
    })
}

fn row_to_history(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        visit_count: row.get(3)?,
        last_visited: row.get(4)?,
    })
}

/// Escapes `%`, `_` and `\\` for use in a LIKE pattern with `ESCAPE '\\'`.
fn like_pattern(query: &str) -> String {
    let mut out = String::with_capacity(query.len() + 2);
    out.push('%');
    for c in query.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl Storage {
    /// Path of the database in the OS data directory.
    pub fn default_path() -> Result<PathBuf> {
        crate::config::data_dir()
            .map(|d| d.join(DB_FILE_NAME))
            .ok_or(StorageError::NoDataDir)
    }

    /// Opens (creating if needed) the database in the OS data directory.
    pub fn open() -> Result<Storage> {
        Self::open_at(&Self::default_path()?)
    }

    /// Opens (creating if needed) a database at `path`.
    pub fn open_at(path: &Path) -> Result<Storage> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        harden_unix_permissions(path);
        Self::from_connection(conn)
    }

    /// Opens a temporary in-memory database (for tests).
    pub fn open_in_memory() -> Result<Storage> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(conn: Connection) -> Result<Storage> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA)?;
        crate::vault::ensure_schema(&conn).map_err(|e| match e {
            crate::vault::VaultError::Sqlite(s) => StorageError::Sqlite(s),
            other => StorageError::Io(std::io::Error::other(other.to_string())),
        })?;
        Ok(Storage { conn })
    }

    #[allow(dead_code)]
    /// Raw connection access for advanced callers.
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    // ---------------------------------------------------------------- bookmarks

    /// Adds a bookmark (or updates title/bar flag if the URL is already bookmarked)
    /// and returns its id. New bookmarks are appended at the end.
    pub fn add_bookmark(&self, url: &str, title: &str, in_bar: bool) -> Result<i64> {
        if let Some(existing) = self.find_bookmark_by_url(url)? {
            self.conn.execute(
                "UPDATE bookmarks SET title = ?1, in_bar = ?2 WHERE id = ?3",
                params![title, in_bar as i64, existing.id],
            )?;
            return Ok(existing.id);
        }
        let next_pos: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM bookmarks",
            [],
            |r| r.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO bookmarks (url, title, in_bar, position, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![url, title, in_bar as i64, next_pos, now_unix()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn get_bookmark(&self, id: i64) -> Result<Option<Bookmark>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {BOOKMARK_COLS} FROM bookmarks WHERE id = ?1"),
                params![id],
                row_to_bookmark,
            )
            .optional()?)
    }

    pub fn find_bookmark_by_url(&self, url: &str) -> Result<Option<Bookmark>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {BOOKMARK_COLS} FROM bookmarks WHERE url = ?1"),
                params![url],
                row_to_bookmark,
            )
            .optional()?)
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        Ok(self.find_bookmark_by_url(url)?.is_some())
    }

    /// All bookmarks ordered by position.
    pub fn list_bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BOOKMARK_COLS} FROM bookmarks ORDER BY position ASC, id ASC"
        ))?;
        let rows = stmt.query_map([], row_to_bookmark)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Bookmarks flagged for the bookmarks bar, ordered by position.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn list_bookmarks_bar(&self) -> Result<Vec<Bookmark>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BOOKMARK_COLS} FROM bookmarks WHERE in_bar = 1 ORDER BY position ASC, id ASC"
        ))?;
        let rows = stmt.query_map([], row_to_bookmark)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Case-insensitive search over bookmark titles and URLs.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn search_bookmarks(&self, query: &str) -> Result<Vec<Bookmark>> {
        let pat = like_pattern(query.trim());
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {BOOKMARK_COLS} FROM bookmarks \
             WHERE title LIKE ?1 ESCAPE '\\' OR url LIKE ?1 ESCAPE '\\' \
             ORDER BY position ASC, id ASC"
        ))?;
        let rows = stmt.query_map(params![pat], row_to_bookmark)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Updates a bookmark. Returns true if a row was changed.
    pub fn update_bookmark(&self, id: i64, url: &str, title: &str, in_bar: bool) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE bookmarks SET url = ?1, title = ?2, in_bar = ?3 WHERE id = ?4",
            params![url, title, in_bar as i64, id],
        )?;
        Ok(n > 0)
    }

    /// Changes only the bookmarks-bar flag. Returns true if a row was changed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_bookmark_in_bar(&self, id: i64, in_bar: bool) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE bookmarks SET in_bar = ?1 WHERE id = ?2",
            params![in_bar as i64, id],
        )?;
        Ok(n > 0)
    }

    #[allow(dead_code)]
    /// Sets a bookmark's sort position.
    pub fn set_bookmark_position(&self, id: i64, position: i64) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE bookmarks SET position = ?1 WHERE id = ?2",
            params![position, id],
        )?;
        Ok(n > 0)
    }

    /// Deletes a bookmark by id. Returns true if it existed.
    pub fn delete_bookmark(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM bookmarks WHERE id = ?1", params![id])?
            > 0)
    }

    /// Deletes the bookmark for `url`, if any. Returns true if it existed.
    pub fn delete_bookmark_by_url(&self, url: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM bookmarks WHERE url = ?1", params![url])?
            > 0)
    }

    // ------------------------------------------------------------------ history

    /// Records a visit at the current time.
    pub fn add_history_entry(&self, url: &str, title: &str) -> Result<i64> {
        self.add_history_entry_at(url, title, now_unix())
    }

    /// Records a visit at `visited_at` (Unix seconds). Revisiting a URL increments
    /// its visit count and updates `last_visited`; an empty title keeps the old one.
    pub fn add_history_entry_at(&self, url: &str, title: &str, visited_at: i64) -> Result<i64> {
        if !crate::url::is_storable_user_url(url) {
            return Ok(0);
        }
        self.conn.execute(
            "INSERT INTO history (url, title, visit_count, last_visited) VALUES (?1, ?2, 1, ?3) \
             ON CONFLICT(url) DO UPDATE SET \
               visit_count = visit_count + 1, \
               last_visited = MAX(last_visited, excluded.last_visited), \
               title = CASE WHEN excluded.title = '' THEN history.title ELSE excluded.title END",
            params![url, title, visited_at],
        )?;
        Ok(self
            .conn
            .query_row("SELECT id FROM history WHERE url = ?1", params![url], |r| {
                r.get(0)
            })?)
    }

    /// Updates the title of an existing history entry (e.g. when the page title loads late).
    pub fn update_history_title(&self, url: &str, title: &str) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE history SET title = ?1 WHERE url = ?2",
            params![title, url],
        )? > 0)
    }

    /// Number of stored history entries.
    pub fn history_count(&self) -> Result<u64> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM history", [], |r| r.get(0))?;
        Ok(n.max(0) as u64)
    }

    /// Most recently visited entries first.
    pub fn list_recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {HISTORY_COLS} FROM history ORDER BY last_visited DESC, id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![limit as i64], row_to_history)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Case-insensitive substring search over URL and title, most recent first.
    /// An empty query returns recent history.
    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>> {
        let q = query.trim();
        if q.is_empty() {
            return self.list_recent_history(limit);
        }
        let pat = like_pattern(q);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {HISTORY_COLS} FROM history \
             WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\' \
             ORDER BY last_visited DESC, id DESC LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![pat, limit as i64], row_to_history)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn delete_history_entry(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM history WHERE id = ?1", params![id])?
            > 0)
    }

    #[allow(dead_code)]
    pub fn delete_history_url(&self, url: &str) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM history WHERE url = ?1", params![url])?
            > 0)
    }

    /// Deletes all history.
    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    /// Most visited sites, grouped by host, for New Tab tiles. Internal
    /// (`oxide://`), `about:`, `data:` and `file:` URLs are excluded.
    pub fn top_visited_sites(&self, limit: usize) -> Result<Vec<TopSite>> {
        // Grouping by host is done in Rust so we can use proper URL parsing.
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {HISTORY_COLS} FROM history ORDER BY visit_count DESC, last_visited DESC"
        ))?;
        let rows = stmt.query_map([], row_to_history)?;
        let mut sites: Vec<TopSite> = Vec::new();
        for entry in rows {
            let e = entry?;
            let Ok(parsed) = url::Url::parse(&e.url) else {
                continue;
            };
            if !matches!(parsed.scheme(), "http" | "https") {
                continue;
            }
            let Some(host) = parsed.host_str() else {
                continue;
            };
            let host = host.strip_prefix("www.").unwrap_or(host).to_string();
            if let Some(site) = sites.iter_mut().find(|s| s.host == host) {
                site.visit_count += e.visit_count;
                if e.last_visited > site.last_visited {
                    site.last_visited = e.last_visited;
                }
            } else {
                sites.push(TopSite {
                    host,
                    url: e.url,
                    title: e.title,
                    visit_count: e.visit_count,
                    last_visited: e.last_visited,
                });
            }
        }
        sites.sort_by(|a, b| {
            b.visit_count
                .cmp(&a.visit_count)
                .then(b.last_visited.cmp(&a.last_visited))
        });
        sites.truncate(limit);
        Ok(sites)
    }

    // ------------------------------------------------------------------ session

    /// Saves the current tab list for session restore. Does nothing (and returns
    /// `Ok(false)`) when `is_private` is true, so private windows never persist or
    /// overwrite the saved session. Returns `Ok(true)` when the session was saved.
    pub fn save_session(&self, tabs: &[SessionTab], is_private: bool) -> Result<bool> {
        if is_private {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM session_tabs", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO session_tabs (position, url, title, active, pinned) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for (i, t) in tabs.iter().enumerate() {
                stmt.execute(params![
                    i as i64,
                    t.url,
                    t.title,
                    t.active as i64,
                    t.pinned as i64
                ])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// Loads the saved session tabs in order (empty if none).
    pub fn load_session(&self) -> Result<Vec<SessionTab>> {
        let mut stmt = self
            .conn
            .prepare("SELECT url, title, active, pinned FROM session_tabs ORDER BY position ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok(SessionTab {
                url: row.get(0)?,
                title: row.get(1)?,
                active: row.get::<_, i64>(2)? != 0,
                pinned: row.get::<_, i64>(3)? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Removes the saved session.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn clear_session(&self) -> Result<()> {
        self.conn.execute("DELETE FROM session_tabs", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_crud_and_bar_flag() {
        let s = Storage::open_in_memory().unwrap();
        let a = s.add_bookmark("https://a.example/", "A", true).unwrap();
        let b = s.add_bookmark("https://b.example/", "B", false).unwrap();
        assert_ne!(a, b);

        // Duplicate URL updates instead of inserting.
        let a2 = s.add_bookmark("https://a.example/", "A2", true).unwrap();
        assert_eq!(a, a2);
        assert_eq!(s.list_bookmarks().unwrap().len(), 2);

        let got = s.get_bookmark(a).unwrap().unwrap();
        assert_eq!(got.title, "A2");
        assert!(got.in_bar);
        assert!(s.is_bookmarked("https://b.example/").unwrap());
        assert!(!s.is_bookmarked("https://c.example/").unwrap());

        let bar = s.list_bookmarks_bar().unwrap();
        assert_eq!(bar.len(), 1);
        assert_eq!(bar[0].id, a);

        assert!(s.update_bookmark(b, "https://b.example/", "Bee", true).unwrap());
        assert_eq!(s.list_bookmarks_bar().unwrap().len(), 2);
        assert!(s.set_bookmark_in_bar(b, false).unwrap());
        assert_eq!(s.list_bookmarks_bar().unwrap().len(), 1);
        assert!(!s.update_bookmark(9999, "x", "x", false).unwrap());

        assert_eq!(s.search_bookmarks("bee").unwrap().len(), 1);
        assert_eq!(s.search_bookmarks("100%").unwrap().len(), 0);

        assert!(s.delete_bookmark(a).unwrap());
        assert!(!s.delete_bookmark(a).unwrap());
        assert!(s.delete_bookmark_by_url("https://b.example/").unwrap());
        assert!(s.list_bookmarks().unwrap().is_empty());
    }

    #[test]
    fn history_add_search_clear() {
        let s = Storage::open_in_memory().unwrap();
        s.add_history_entry_at("https://rust-lang.org/", "Rust", 100).unwrap();
        s.add_history_entry_at("https://rust-lang.org/", "", 200).unwrap();
        s.add_history_entry_at("https://example.com/", "Example Domain", 150).unwrap();

        let recent = s.list_recent_history(10).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].url, "https://rust-lang.org/");
        assert_eq!(recent[0].visit_count, 2);
        assert_eq!(recent[0].title, "Rust");

        let found = s.search_history("example", 10).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Example Domain");
        assert_eq!(s.search_history("RUST-LANG", 10).unwrap().len(), 1);
        assert_eq!(s.search_history("", 10).unwrap().len(), 2);
        assert_eq!(s.history_count().unwrap(), 2);
        assert_eq!(s.search_history("%", 10).unwrap().len(), 0);

        assert!(s.delete_history_entry(found[0].id).unwrap());
        assert_eq!(s.list_recent_history(10).unwrap().len(), 1);
        s.clear_history().unwrap();
        assert!(s.list_recent_history(10).unwrap().is_empty());
    }

    #[test]
    fn history_rejects_javascript_and_data_urls() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.add_history_entry("javascript:alert(1)", "xss").unwrap(), 0);
        assert_eq!(s.add_history_entry("data:text/html,hi", "data").unwrap(), 0);
        assert!(s.list_recent_history(10).unwrap().is_empty());
        s.add_history_entry("https://safe.example/", "Safe").unwrap();
        assert_eq!(s.list_recent_history(10).unwrap().len(), 1);
    }

    #[test]
    fn top_visited_groups_by_host_and_skips_internal() {
        let s = Storage::open_in_memory().unwrap();
        for _ in 0..5 {
            s.add_history_entry("oxide://newtab", "New Tab").unwrap();
        }
        s.add_history_entry("https://a.example/one", "A one").unwrap();
        s.add_history_entry("https://a.example/one", "A one").unwrap();
        s.add_history_entry("https://www.a.example/two", "A two").unwrap();
        s.add_history_entry("https://b.example/", "B").unwrap();
        s.add_history_entry("about:blank", "").unwrap();

        let top = s.top_visited_sites(8).unwrap();
        assert_eq!(top.len(), 2);
        assert_eq!(top[0].host, "a.example");
        assert_eq!(top[0].visit_count, 3);
        assert_eq!(top[0].url, "https://a.example/one");
        assert_eq!(top[1].host, "b.example");
        assert_eq!(s.top_visited_sites(1).unwrap().len(), 1);
    }

    #[test]
    fn session_save_load_and_private_skip() {
        let s = Storage::open_in_memory().unwrap();
        assert!(s.load_session().unwrap().is_empty());

        let tabs = vec![
            SessionTab {
                url: "https://a.example/".into(),
                title: "A".into(),
                active: false,
                pinned: true,
            },
            SessionTab {
                url: "oxide://settings".into(),
                title: "Settings".into(),
                active: true,
                pinned: false,
            },
        ];
        assert!(s.save_session(&tabs, false).unwrap());
        assert_eq!(s.load_session().unwrap(), tabs);

        // Private windows never overwrite the saved session.
        let private = vec![SessionTab::new("https://secret.example/", "Secret")];
        assert!(!s.save_session(&private, true).unwrap());
        assert_eq!(s.load_session().unwrap(), tabs);

        // Saving replaces the previous session.
        assert!(s.save_session(&private, false).unwrap());
        assert_eq!(s.load_session().unwrap(), private);

        s.clear_session().unwrap();
        assert!(s.load_session().unwrap().is_empty());
    }

    #[test]
    fn open_at_persists_to_disk() {
        let dir = std::env::temp_dir().join(format!("oxide-storage-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("sub").join(DB_FILE_NAME);
        {
            let s = Storage::open_at(&path).unwrap();
            s.add_bookmark("https://persist.example/", "P", true).unwrap();
        }
        let s = Storage::open_at(&path).unwrap();
        assert!(s.is_bookmarked("https://persist.example/").unwrap());
        drop(s);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn unix_db_and_dir_permissions_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxide-storage-perm-{}", uuid::Uuid::new_v4()));
        let path = dir.join(DB_FILE_NAME);
        let s = Storage::open_at(&path).unwrap();
        drop(s);
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let db_mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(db_mode, 0o600);
        std::fs::remove_dir_all(&dir).ok();
    }
}

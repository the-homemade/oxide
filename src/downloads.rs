//! Download tracking: state for each download, destination paths in the system
//! Downloads folder, filename sanitizing and collision avoidance.
//!
//! `wry` reports downloads through `with_download_started_handler` (URL + proposed
//! path) and `with_download_completed_handler` (URL, path, success). The typical flow:
//!
//! 1. `let id = manager.start(url, suggested_name, None);`
//! 2. Point the webview at `manager.get(id).destination` by writing it into the
//!    handler's `&mut PathBuf`.
//! 3. On completion call `manager.complete(id)` or `manager.fail(id, reason)`.
//!
//! Progress bytes are only available if the platform integration exposes them;
//! otherwise items stay at `total_bytes = None` (indeterminate) until completion.
//! [`DownloadManager::download_to_disk`] is an optional helper that fetches a URL
//! itself with `reqwest` and reports byte progress.
//!
//! wry's download callbacks do not expose a cancel handle. Cancelling a native
//! webview download therefore marks the item cancelled and deletes any partial
//! file; the engine may still finish writing, and a late completion is ignored
//! and the file removed. Retry uses an in-process `reqwest` download so it can
//! be aborted between chunks and does not navigate the current tab.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Status of a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadStatus {
    InProgress,
    Completed,
    Failed(String),
    Cancelled,
}

impl DownloadStatus {
    pub fn is_finished(&self) -> bool {
        !matches!(self, DownloadStatus::InProgress)
    }
}

/// One tracked download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DownloadItem {
    pub id: u64,
    pub url: String,
    pub filename: String,
    pub destination: PathBuf,
    pub total_bytes: Option<u64>,
    pub received_bytes: u64,
    pub status: DownloadStatus,
    /// Unix seconds.
    pub started_at: i64,
    /// Unix seconds, set when the download finishes.
    pub finished_at: Option<i64>,
}

impl DownloadItem {
    /// Progress in percent (0–100). `None` if the total size is unknown.
    /// Completed downloads report 100.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn progress_percent(&self) -> Option<f64> {
        if self.status == DownloadStatus::Completed {
            return Some(100.0);
        }
        match self.total_bytes {
            Some(total) if total > 0 => {
                Some((self.received_bytes as f64 / total as f64 * 100.0).clamp(0.0, 100.0))
            }
            Some(_) => Some(0.0),
            None => None,
        }
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The system Downloads folder (falls back to `<home>/Downloads`, then temp).
pub fn downloads_dir() -> PathBuf {
    crate::config::downloads_dir()
}

const MAX_FILENAME_LEN: usize = 200;

/// Makes `name` safe to use as a file name: strips directories, replaces characters
/// that are invalid on Windows (`< > : " / \\ | ? *`) and control characters with
/// `_`, trims trailing dots/spaces, avoids reserved Windows device names, and falls
/// back to `"download"` if nothing is left.
pub fn sanitize_filename(name: &str) -> String {
    // Keep only the last path component, treating both separators as such.
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let mut cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    cleaned = cleaned.trim_matches(|c: char| c == ' ' || c == '.').to_string();

    if cleaned.chars().count() > MAX_FILENAME_LEN {
        // Preserve the extension when truncating.
        let (stem, ext) = split_extension(&cleaned);
        let ext_len = ext.chars().count();
        let keep = MAX_FILENAME_LEN.saturating_sub(ext_len);
        let stem: String = stem.chars().take(keep).collect();
        cleaned = format!("{stem}{ext}");
    }

    let stem_upper = split_extension(&cleaned).0.to_ascii_uppercase();
    let reserved = matches!(
        stem_upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
    ) || (stem_upper.len() == 4
        && (stem_upper.starts_with("COM") || stem_upper.starts_with("LPT"))
        && stem_upper[3..].chars().all(|c| c.is_ascii_digit()));
    if reserved {
        cleaned.insert(0, '_');
    }

    if cleaned.is_empty() {
        "download".to_string()
    } else {
        cleaned
    }
}

/// Splits `name` into (stem, ".ext"). Dotfiles and trailing dots have no extension.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Suggests a filename from a URL's last path segment (percent-decoded), or `"download"`.
pub fn filename_from_url(url: &str) -> String {
    let candidate = url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.rfind(|seg| !seg.is_empty()).map(str::to_string))
        })
        .unwrap_or_default();
    let decoded = percent_decode(&candidate);
    sanitize_filename(&decoded)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Process-wide destinations reserved by in-flight webview downloads.
static RESERVED_PATHS: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
/// Download ids whose retry/background transfer should abort.
static CANCEL_FLAGS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<u64, std::sync::Arc<std::sync::atomic::AtomicBool>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Registers a cancel flag for a background download.
pub fn register_cancel_flag(id: u64) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Ok(mut map) = CANCEL_FLAGS.lock() {
        map.insert(id, flag.clone());
    }
    flag
}

/// Signals a background download to stop.
pub fn request_cancel(id: u64) {
    if let Ok(map) = CANCEL_FLAGS.lock() {
        if let Some(flag) = map.get(&id) {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

pub fn clear_cancel_flag(id: u64) {
    if let Ok(mut map) = CANCEL_FLAGS.lock() {
        map.remove(&id);
    }
}

pub fn is_cancel_requested(id: u64) -> bool {
    CANCEL_FLAGS
        .lock()
        .ok()
        .and_then(|map| map.get(&id).map(|f| f.load(std::sync::atomic::Ordering::Relaxed)))
        .unwrap_or(false)
}

/// Ensures `dir` exists and returns a unique destination, also avoiding paths already
/// reserved by parallel downloads that have not yet created a file on disk.
pub fn allocate_download_path(dir: &Path, filename: &str) -> PathBuf {
    let _ = std::fs::create_dir_all(dir);
    let mut reserved = RESERVED_PATHS.lock().unwrap_or_else(|e| e.into_inner());
    let dest = unique_path(dir, filename, &reserved);
    reserved.push(dest.clone());
    dest
}

/// Drops a previously reserved destination (completed, failed, or cancelled).
pub fn release_download_path(path: &Path) {
    if let Ok(mut reserved) = RESERVED_PATHS.lock() {
        reserved.retain(|p| p != path);
    }
}

/// Snapshot of currently reserved download destinations.
pub fn reserved_download_paths() -> Vec<PathBuf> {
    RESERVED_PATHS
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// Returns a path in `dir` for `filename` that doesn't exist and isn't in `reserved`,
/// adding ` (1)`, ` (2)`, ... before the extension on collision.
pub fn unique_path(dir: &Path, filename: &str, reserved: &[PathBuf]) -> PathBuf {
    let filename = sanitize_filename(filename);
    let taken = |p: &Path| p.exists() || reserved.iter().any(|r| r == p);
    let first = dir.join(&filename);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = split_extension(&filename);
    for n in 1.. {
        let candidate = dir.join(format!("{stem} ({n}){ext}"));
        if !taken(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

#[cfg_attr(not(test), allow(dead_code))]
/// Errors from the download helper.
#[derive(Debug)]
pub enum DownloadError {
    UnknownId(u64),
    Cancelled,
    Http(reqwest::Error),
    BadStatus(reqwest::StatusCode),
    Io(std::io::Error),
}

impl fmt::Display for DownloadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DownloadError::UnknownId(id) => write!(f, "unknown download id {id}"),
            DownloadError::Cancelled => write!(f, "download cancelled"),
            DownloadError::Http(e) => write!(f, "download request failed: {e}"),
            DownloadError::BadStatus(s) => write!(f, "download failed: HTTP {s}"),
            DownloadError::Io(e) => write!(f, "download I/O error: {e}"),
        }
    }
}

impl std::error::Error for DownloadError {}

impl From<reqwest::Error> for DownloadError {
    fn from(e: reqwest::Error) -> Self {
        DownloadError::Http(e)
    }
}

impl From<std::io::Error> for DownloadError {
    fn from(e: std::io::Error) -> Self {
        DownloadError::Io(e)
    }
}

/// Tracks downloads. Not thread-safe by itself; wrap in `Arc<Mutex<DownloadManager>>`
/// if shared (all fields are `Send`).
#[derive(Debug)]
pub struct DownloadManager {
    dir: PathBuf,
    items: Vec<DownloadItem>,
    next_id: AtomicU64,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new(downloads_dir())
    }
}

impl DownloadManager {
    /// Manager saving into `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        DownloadManager {
            dir: dir.into(),
            items: Vec::new(),
            next_id: AtomicU64::new(1),
        }
    }

    pub fn downloads_dir(&self) -> &Path {
        &self.dir
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_downloads_dir(&mut self, dir: impl Into<PathBuf>) {
        self.dir = dir.into();
    }

    /// Registers a new download and reserves a unique destination path.
    /// If `suggested_name` is empty, a name is derived from the URL.
    pub fn start(&mut self, url: &str, suggested_name: &str, total_bytes: Option<u64>) -> u64 {
        let name = if suggested_name.trim().is_empty() {
            filename_from_url(url)
        } else {
            sanitize_filename(suggested_name)
        };
        let _ = std::fs::create_dir_all(&self.dir);
        let mut reserved: Vec<PathBuf> = self
            .items
            .iter()
            .filter(|i| i.status == DownloadStatus::InProgress)
            .map(|i| i.destination.clone())
            .collect();
        reserved.extend(reserved_download_paths());
        let destination = unique_path(&self.dir, &name, &reserved);
        let filename = destination
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or(name);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.items.push(DownloadItem {
            id,
            url: url.to_string(),
            filename,
            destination,
            total_bytes,
            received_bytes: 0,
            status: DownloadStatus::InProgress,
            started_at: now_unix(),
            finished_at: None,
        });
        id
    }

    pub fn get(&self, id: u64) -> Option<&DownloadItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut DownloadItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Finds the most recent download from `url` (useful for wry completion callbacks,
    /// which identify downloads by URL).
    pub fn find_by_url(&self, url: &str) -> Option<&DownloadItem> {
        self.items.iter().rev().find(|i| i.url == url)
    }

    /// Finds a download by its destination path.
    pub fn find_by_destination(&self, path: &Path) -> Option<&DownloadItem> {
        self.items.iter().rev().find(|i| i.destination == path)
    }

    /// Finds the in-progress download whose destination matches `path`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn find_in_progress_by_destination(&self, path: &Path) -> Option<&DownloadItem> {
        self.items.iter().rev().find(|i| {
            i.destination == path && i.status == DownloadStatus::InProgress
        })
    }

    /// Registers a download at an already chosen destination (from the webview handler).
    pub fn start_with_destination(&mut self, url: &str, destination: PathBuf) -> u64 {
        let filename = destination
            .file_name()
            .map(|f| sanitize_filename(&f.to_string_lossy()))
            .unwrap_or_else(|| filename_from_url(url));
        let destination = destination
            .parent()
            .map(|dir| dir.join(&filename))
            .unwrap_or_else(|| PathBuf::from(&filename));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.items.push(DownloadItem {
            id,
            url: url.to_string(),
            filename,
            destination,
            total_bytes: None,
            received_bytes: 0,
            status: DownloadStatus::InProgress,
            started_at: now_unix(),
            finished_at: None,
        });
        id
    }

    /// Updates byte progress. Ignored for finished downloads.
    pub fn update_progress(&mut self, id: u64, received_bytes: u64, total_bytes: Option<u64>) -> bool {
        match self.get_mut(id) {
            Some(item) if item.status == DownloadStatus::InProgress => {
                item.received_bytes = received_bytes;
                if total_bytes.is_some() {
                    item.total_bytes = total_bytes;
                }
                true
            }
            _ => false,
        }
    }

    fn finish(&mut self, id: u64, status: DownloadStatus) -> bool {
        match self.get_mut(id) {
            Some(item) if item.status == DownloadStatus::InProgress => {
                item.status = status;
                item.finished_at = Some(now_unix());
                true
            }
            _ => false,
        }
    }

    /// Marks a download completed. If `path` is given (e.g. from wry), it replaces the
    /// recorded destination.
    pub fn complete(&mut self, id: u64, path: Option<PathBuf>) -> bool {
        if let Some(item) = self.get_mut(id) {
            if item.status == DownloadStatus::InProgress {
                if let Some(p) = path {
                    if let Some(name) = p.file_name() {
                        item.filename = name.to_string_lossy().into_owned();
                    }
                    item.destination = p;
                }
                if let Some(total) = item.total_bytes {
                    item.received_bytes = total;
                } else if let Ok(meta) = std::fs::metadata(&item.destination) {
                    item.received_bytes = meta.len();
                    item.total_bytes = Some(meta.len());
                }
            }
        }
        self.finish(id, DownloadStatus::Completed)
    }

    pub fn fail(&mut self, id: u64, reason: impl Into<String>) -> bool {
        self.finish(id, DownloadStatus::Failed(reason.into()))
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        self.finish(id, DownloadStatus::Cancelled)
    }

    /// All downloads, oldest first.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn list(&self) -> &[DownloadItem] {
        &self.items
    }

    /// All downloads, newest first (for the downloads page).
    pub fn list_newest_first(&self) -> Vec<DownloadItem> {
        self.items.iter().rev().cloned().collect()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn active(&self) -> Vec<&DownloadItem> {
        self.items
            .iter()
            .filter(|i| i.status == DownloadStatus::InProgress)
            .collect()
    }

    /// Removes finished downloads from the list (files on disk are untouched).
    pub fn clear_completed(&mut self) {
        self.items.retain(|i| !i.status.is_finished());
    }

    /// Removes one finished download from the list. Returns true if removed.
    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items
            .retain(|i| !(i.id == id && i.status.is_finished()));
        before != self.items.len()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    /// Downloads `url` with `reqwest` into the downloads folder, updating progress as
    /// bytes arrive. Checks for cancellation between chunks. Returns the item id.
    pub async fn download_to_disk(
        manager: &std::sync::Arc<std::sync::Mutex<DownloadManager>>,
        url: &str,
    ) -> Result<u64, DownloadError> {
        use tokio::io::AsyncWriteExt;

        let id = {
            let mut m = manager.lock().map_err(|_| DownloadError::UnknownId(0))?;
            m.start(url, "", None)
        };
        let dest = {
            let m = manager.lock().map_err(|_| DownloadError::UnknownId(id))?;
            m.get(id).map(|i| i.destination.clone())
        };
        let Some(dest) = dest else {
            return Err(DownloadError::UnknownId(id));
        };

        let result: Result<(), DownloadError> = async {
            if let Some(parent) = dest.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let mut resp = reqwest::Client::new().get(url).send().await?;
            if !resp.status().is_success() {
                return Err(DownloadError::BadStatus(resp.status()));
            }
            let total = resp.content_length();
            {
                let mut m = manager.lock().map_err(|_| DownloadError::UnknownId(id))?;
                m.update_progress(id, 0, total);
            }
            let mut file = tokio::fs::File::create(&dest).await?;
            let mut received = 0u64;
            while let Some(chunk) = resp.chunk().await? {
                let cancelled = {
                    let m = manager.lock().map_err(|_| DownloadError::UnknownId(id))?;
                    m.get(id).map(|i| i.status != DownloadStatus::InProgress).unwrap_or(true)
                };
                if cancelled {
                    drop(file);
                    let _ = tokio::fs::remove_file(&dest).await;
                    return Err(DownloadError::Cancelled);
                }
                file.write_all(&chunk).await?;
                received += chunk.len() as u64;
                let mut m = manager.lock().map_err(|_| DownloadError::UnknownId(id))?;
                m.update_progress(id, received, None);
            }
            file.flush().await?;
            Ok(())
        }
        .await;

        let mut m = manager.lock().map_err(|_| DownloadError::UnknownId(id))?;
        match result {
            Ok(()) => {
                m.complete(id, None);
                Ok(id)
            }
            Err(DownloadError::Cancelled) => Err(DownloadError::Cancelled),
            Err(e) => {
                m.fail(id, e.to_string());
                Err(e)
            }
        }
    }
}

/// Opens a downloaded file with the platform handler.
pub fn open_download_file(path: &Path) -> std::io::Result<()> {
    open_with_system(path)
}

/// Reveals a downloaded file in the system file manager.
pub fn show_download_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg("/select,")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let dir = path.parent().unwrap_or(path);
        open_with_system(dir)
    }
}

fn open_with_system(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", &path.to_string_lossy()])
            .spawn()
            .map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn().map(|_| ())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn().map(|_| ())
    }
}

/// Convenience: map of id -> item.
#[cfg_attr(not(test), allow(dead_code))]
pub fn items_by_id(items: &[DownloadItem]) -> HashMap<u64, DownloadItem> {
    items.iter().map(|i| (i.id, i.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("oxide-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn sanitizes_filenames() {
        assert_eq!(sanitize_filename("report.pdf"), "report.pdf");
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("C:\\Users\\bob\\a<b>.txt"), "a_b_.txt");
        assert_eq!(sanitize_filename("a:b|c?d*.zip"), "a_b_c_d_.zip");
        assert_eq!(sanitize_filename("  ...  "), "download");
        assert_eq!(sanitize_filename(""), "download");
        assert_eq!(sanitize_filename("trailing. "), "trailing");
        assert_eq!(sanitize_filename("con.txt"), "_con.txt");
        assert_eq!(sanitize_filename("bad\u{0}name.txt"), "bad_name.txt");
        let long = format!("{}.tar.gz", "x".repeat(400));
        assert!(sanitize_filename(&long).chars().count() <= MAX_FILENAME_LEN);
        assert!(sanitize_filename(&long).ends_with(".gz"));
    }

    #[test]
    fn filename_from_url_decodes() {
        assert_eq!(filename_from_url("https://e.com/files/my%20file.pdf?x=1"), "my file.pdf");
        assert_eq!(filename_from_url("https://e.com/"), "download");
        assert_eq!(filename_from_url("not a url"), "download");
    }

    #[test]
    fn collision_renaming() {
        let dir = temp_dir();
        assert_eq!(unique_path(&dir, "file.pdf", &[]), dir.join("file.pdf"));
        std::fs::write(dir.join("file.pdf"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "file.pdf", &[]), dir.join("file (1).pdf"));
        std::fs::write(dir.join("file (1).pdf"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "file.pdf", &[]), dir.join("file (2).pdf"));
        std::fs::write(dir.join("README"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "README", &[]), dir.join("README (1)"));
        // Reserved (in-progress) paths count as taken.
        let reserved = vec![dir.join("other.bin")];
        assert_eq!(unique_path(&dir, "other.bin", &reserved), dir.join("other (1).bin"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cancel_flag_round_trip() {
        let flag = register_cancel_flag(42);
        assert!(!is_cancel_requested(42));
        request_cancel(42);
        assert!(is_cancel_requested(42));
        assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
        clear_cancel_flag(42);
        assert!(!is_cancel_requested(42));
    }

    #[test]
    fn allocate_creates_missing_dir_and_avoids_parallel_names() {
        let dir = std::env::temp_dir().join(format!("oxide-dl-alloc-{}", uuid::Uuid::new_v4()));
        assert!(!dir.exists());
        let a = allocate_download_path(&dir, "same.bin");
        let b = allocate_download_path(&dir, "same.bin");
        assert!(dir.is_dir());
        assert_eq!(a, dir.join("same.bin"));
        assert_eq!(b, dir.join("same (1).bin"));
        release_download_path(&a);
        release_download_path(&b);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn manager_tracks_parallel_downloads_uniquely() {
        let dir = temp_dir();
        let mut m = DownloadManager::new(&dir);
        let a = m.start("https://e.com/a.zip", "a.zip", None);
        let b = m.start("https://e.com/a.zip", "", None);
        assert_ne!(a, b);
        assert_eq!(m.get(a).unwrap().destination, dir.join("a.zip"));
        assert_eq!(m.get(b).unwrap().destination, dir.join("a (1).zip"));
        assert_eq!(m.active().len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn state_and_progress_transitions() {
        let dir = temp_dir();
        let mut m = DownloadManager::new(&dir);
        let a = m.start("https://e.com/a.bin", "a.bin", Some(200));
        assert_eq!(m.get(a).unwrap().progress_percent(), Some(0.0));
        assert!(m.update_progress(a, 50, None));
        assert_eq!(m.get(a).unwrap().progress_percent(), Some(25.0));
        assert!(m.complete(a, None));
        assert_eq!(m.get(a).unwrap().status, DownloadStatus::Completed);
        assert_eq!(m.get(a).unwrap().progress_percent(), Some(100.0));
        assert!(m.get(a).unwrap().finished_at.is_some());
        // Finished downloads ignore further updates.
        assert!(!m.update_progress(a, 10, None));
        assert!(!m.cancel(a));

        let b = m.start("https://e.com/b.bin", "b.bin", None);
        assert_eq!(m.get(b).unwrap().progress_percent(), None);
        assert!(m.fail(b, "network"));
        assert_eq!(m.get(b).unwrap().status, DownloadStatus::Failed("network".into()));

        let c = m.start("https://e.com/c.bin", "c.bin", None);
        assert!(m.cancel(c));
        assert_eq!(m.get(c).unwrap().status, DownloadStatus::Cancelled);
        assert!(m.active().is_empty());

        assert_eq!(m.list().len(), 3);
        assert_eq!(m.list_newest_first()[0].id, c);
        assert_eq!(m.find_by_url("https://e.com/b.bin").unwrap().id, b);
        assert_eq!(
            m.find_by_destination(&dir.join("b.bin")).unwrap().id,
            b
        );
        assert!(m.remove(b));
        m.clear_completed();
        assert!(m.list().is_empty());
        assert!(!m.complete(999, None));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn downloads_dir_is_available() {
        assert!(!downloads_dir().as_os_str().is_empty());
    }

    #[test]
    fn duplicate_urls_complete_by_destination() {
        let dir = temp_dir();
        let mut m = DownloadManager::new(&dir);
        let first = m.start_with_destination("https://e.com/file.bin", dir.join("file.bin"));
        let second = m.start_with_destination("https://e.com/file.bin", dir.join("file (1).bin"));
        assert_ne!(first, second);
        assert_eq!(
            m.find_in_progress_by_destination(&dir.join("file (1).bin"))
                .unwrap()
                .id,
            second
        );
        assert!(m.complete(second, Some(dir.join("file (1).bin"))));
        assert_eq!(m.get(first).unwrap().status, DownloadStatus::InProgress);
        assert_eq!(m.get(second).unwrap().status, DownloadStatus::Completed);
        assert!(m.complete(first, Some(dir.join("file.bin"))));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn status_serde() {
        let json = serde_json::to_string(&DownloadStatus::Failed("x".into())).unwrap();
        let back: DownloadStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(back, DownloadStatus::Failed("x".into()));
    }
}

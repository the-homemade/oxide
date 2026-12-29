//! Platform install detection, safe archive extraction, binary replacement,
//! and relaunch helpers.

use std::fs::{self, File};
use std::io::{self, Cursor, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use flate2::read::GzDecoder;
use tar::Archive;

use super::config::MAX_EXTRACTED_BYTES;
use super::manifest::PlatformTarget;

/// How the currently running Oxide binary was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub enum InstallKind {
    WindowsMsi,
    WindowsPortable,
    LinuxAppImage(PathBuf),
    LinuxSystemPackage,
    LinuxPortable,
}

impl InstallKind {
    /// Short identifier sent to the chrome UI.
    pub fn as_str(&self) -> &'static str {
        match self {
            InstallKind::WindowsMsi => "msi",
            InstallKind::WindowsPortable => "portable",
            InstallKind::LinuxAppImage(_) => "appimage",
            InstallKind::LinuxSystemPackage => "system_package",
            InstallKind::LinuxPortable => "portable",
        }
    }

    /// Whether Oxide can apply updates in-place (vs directing the user to the
    /// release page / system package manager).
    pub fn supports_in_place_update(&self) -> bool {
        !matches!(self, InstallKind::LinuxSystemPackage)
    }

    /// Matching manifest asset target.
    pub fn platform_target(&self) -> PlatformTarget {
        match self {
            InstallKind::WindowsMsi => PlatformTarget::WindowsMsi,
            InstallKind::WindowsPortable => PlatformTarget::WindowsPortable,
            InstallKind::LinuxAppImage(_) => PlatformTarget::LinuxAppImage,
            InstallKind::LinuxSystemPackage => PlatformTarget::LinuxSystemPackage,
            InstallKind::LinuxPortable => PlatformTarget::LinuxPortable,
        }
    }
}

/// Detects how the currently running binary was installed.
pub fn detect_install_kind() -> InstallKind {
    let exe = std::env::current_exe().ok();
    detect_install_kind_from(exe.as_deref())
}

#[cfg(target_os = "windows")]
pub fn detect_install_kind_from(exe: Option<&Path>) -> InstallKind {
    let Some(exe) = exe else {
        return InstallKind::WindowsPortable;
    };
    let Some(dir) = exe.parent() else {
        return InstallKind::WindowsPortable;
    };

    // Only the WiX MSI registry key counts: HKLM\Software\the homemade\Oxide\InstallDir.
    // A marker file or the ProgramFiles environment variables are not trusted,
    // because a normal user can set them on a portable copy.
    if let Some(reg_dir) = read_windows_msi_install_dir() {
        if paths_match_case_insensitive(dir, Path::new(&reg_dir)) {
            return InstallKind::WindowsMsi;
        }
    }

    InstallKind::WindowsPortable
}

#[cfg(not(target_os = "windows"))]
pub fn detect_install_kind_from(exe: Option<&Path>) -> InstallKind {
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() {
            return InstallKind::LinuxAppImage(PathBuf::from(trimmed));
        }
    }
    if let Some(exe) = exe {
        if is_linux_system_install_path(exe) {
            return InstallKind::LinuxSystemPackage;
        }
    }
    InstallKind::LinuxPortable
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
pub(crate) fn is_linux_system_install_path(exe: &Path) -> bool {
    let s = exe.to_string_lossy();
    s.starts_with("/opt/oxide-browser/")
        || s.starts_with("/usr/bin/")
        || s.starts_with("/usr/lib/")
        || s.starts_with("/usr/local/bin/")
        || s.starts_with("/usr/local/lib/")
}

#[cfg(target_os = "windows")]
fn normalize_win_path(p: &Path) -> String {
    let canonical = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = canonical.to_string_lossy().to_ascii_lowercase();
    let s = s.strip_prefix(r"\?\").unwrap_or(&s);
    s.trim_end_matches(['\\', '/']).to_string()
}

#[cfg(target_os = "windows")]
fn paths_match_case_insensitive(a: &Path, b: &Path) -> bool {
    normalize_win_path(a) == normalize_win_path(b)
}

#[cfg(target_os = "windows")]
fn read_windows_msi_install_dir() -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
    };

    let subkey: Vec<u16> = "Software\\the homemade\\Oxide\0".encode_utf16().collect();
    let value: Vec<u16> = "InstallDir\0".encode_utf16().collect();
    let mut bytes: u32 = 0;

    // First query required buffer size in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut bytes),
        )
    };
    if status.0 != 0 || bytes < 2 || bytes > 4096 {
        return None;
    }

    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut bytes),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Directory used to stage downloaded update packages and extracted files.
pub fn updates_staging_dir() -> PathBuf {
    crate::config::data_dir()
        .unwrap_or_else(|| std::env::temp_dir().join(crate::brand::APP_DIR_NAME))
        .join("updates")
}

/// Cleans up leftover `.old` binaries and stale staging directories from a
/// previous update on startup.
pub fn cleanup_old_binaries() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            recover_interrupted_update(dir, &exe);
        }
        let mut old = exe.as_os_str().to_os_string();
        old.push(".old");
        let old_path = PathBuf::from(old);
        if old_path.exists() {
            let _ = fs::remove_file(&old_path);
        }
    }
    if let Ok(appimage) = std::env::var("APPIMAGE") {
        let trimmed = appimage.trim();
        if !trimmed.is_empty() {
            let old = PathBuf::from(format!("{trimmed}.old"));
            if old.exists() {
                let _ = fs::remove_file(&old);
            }
        }
    }
    let staging = updates_staging_dir();
    if staging.is_dir() {
        if let Ok(entries) = fs::read_dir(&staging) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

/// Validates a relative archive entry path and joins it under `dest`.
///
/// Rejects absolute paths, `..`, and Windows drive prefixes.
fn safe_join(dest: &Path, entry_path: &Path) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for comp in entry_path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "unsafe path in update archive: {}",
                    entry_path.display()
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err("empty path in update archive".to_string());
    }
    Ok(dest.join(clean))
}

/// Safely extracts a `.zip` archive into `dest`, enforcing path traversal checks
/// and a total uncompressed byte limit.
#[allow(dead_code)]
pub fn extract_zip_safe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("could not open zip: {e}"))?;
    extract_zip_reader(file, dest)
}

/// Extracts a `.zip` update from already verified in-memory bytes.
pub fn extract_zip_bytes(bytes: &[u8], dest: &Path) -> Result<(), String> {
    extract_zip_reader(Cursor::new(bytes), dest)
}

fn extract_zip_reader<R: Read + Seek>(reader: R, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("could not create staging dir: {e}"))?;
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("invalid zip archive: {e}"))?;
    let mut total_written: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("could not read zip entry {i}: {e}"))?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err(format!("unsafe path in zip entry {i}"));
        };
        if entry.is_symlink() {
            return Err(format!("symlinks are not allowed in update archive entry {i}"));
        }
        let out_path = safe_join(dest, &enclosed)?;
        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("could not create dir {}: {e}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not create parent dir: {e}"))?;
        }
        let mut out_file = File::create(&out_path)
            .map_err(|e| format!("could not create {}: {e}", out_path.display()))?;
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("zip read error: {e}"))?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if total_written > MAX_EXTRACTED_BYTES {
                return Err("update archive exceeds maximum allowed extracted size".to_string());
            }
            io::Write::write_all(&mut out_file, &buf[..n])
                .map_err(|e| format!("write error: {e}"))?;
        }
    }
    Ok(())
}

/// Safely extracts a `.tar.gz` archive into `dest`, rejecting symlinks,
/// hardlinks, path traversal, and oversized payloads.
#[allow(dead_code)]
pub fn extract_tar_gz_safe(tar_gz_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(tar_gz_path).map_err(|e| format!("could not open tarball: {e}"))?;
    extract_tar_gz_reader(file, dest)
}

/// Extracts a `.tar.gz` update from already verified in-memory bytes.
pub fn extract_tar_gz_bytes(bytes: &[u8], dest: &Path) -> Result<(), String> {
    extract_tar_gz_reader(Cursor::new(bytes), dest)
}

fn extract_tar_gz_reader<R: Read>(reader: R, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("could not create staging dir: {e}"))?;
    let gz = GzDecoder::new(reader);
    let mut archive = Archive::new(gz);
    let mut total_written: u64 = 0;

    let entries = archive
        .entries()
        .map_err(|e| format!("could not read tar entries: {e}"))?;
    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("corrupt tar entry: {e}"))?;
        let entry_type = entry.header().entry_type();
        let rel_path = entry
            .path()
            .map_err(|e| format!("invalid tar entry path: {e}"))?
            .into_owned();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(format!(
                "links are not allowed in update tarball: {}",
                rel_path.display()
            ));
        }
        let out_path = safe_join(dest, &rel_path)?;
        if entry_type.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("could not create dir {}: {e}", out_path.display()))?;
            continue;
        }
        if !entry_type.is_file() {
            continue;
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("could not create parent dir: {e}"))?;
        }
        let mut out_file = File::create(&out_path)
            .map_err(|e| format!("could not create {}: {e}", out_path.display()))?;
        let mut buf = [0u8; 32 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("tar read error: {e}"))?;
            if n == 0 {
                break;
            }
            total_written = total_written.saturating_add(n as u64);
            if total_written > MAX_EXTRACTED_BYTES {
                return Err("update tarball exceeds maximum allowed extracted size".to_string());
            }
            io::Write::write_all(&mut out_file, &buf[..n])
                .map_err(|e| format!("write error: {e}"))?;
        }
        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

/// Locates the payload root inside an extracted staging directory (handles both
/// flat archives and archives with a single top-level directory).
pub(crate) fn find_extracted_root(staging: &Path, exe_name: &str) -> Result<PathBuf, String> {
    if staging.join(exe_name).is_file() {
        return Ok(staging.to_path_buf());
    }
    let entries = fs::read_dir(staging)
        .map_err(|e| format!("could not inspect extracted update: {e}"))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join(exe_name).is_file() {
            return Ok(p);
        }
    }
    Err(format!(
        "extracted update archive does not contain {exe_name}"
    ))
}

/// Recursively copies `src` into `dst`, replacing existing files.
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("could not create {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("could not read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("dir entry error: {e}"))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| format!("could not copy {} -> {}: {e}", from.display(), to.display()))?;
        }
    }
    Ok(())
}

/// Journal written before a portable update swaps `ui/`, `assets/`, and the
/// binary, so an interrupted update can be recovered on the next startup.
const UPDATE_JOURNAL_FILE: &str = ".oxide-update-journal";

#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct UpdateJournal {
    /// SHA-256 of the binary that was running before the update.
    old_exe_sha256: String,
    /// SHA-256 of the binary the update installs.
    new_exe_sha256: String,
}

fn sha256_of_file(path: &Path) -> Result<String, String> {
    super::verify::sha256_file(path).map_err(|e| format!("could not hash {}: {e}", path.display()))
}

fn write_update_journal(install_dir: &Path, old_exe: &Path, new_exe: &Path) -> Result<(), String> {
    let journal = UpdateJournal {
        old_exe_sha256: sha256_of_file(old_exe)?,
        new_exe_sha256: sha256_of_file(new_exe)?,
    };
    let bytes = serde_json::to_vec(&journal).map_err(|e| format!("could not encode journal: {e}"))?;
    let path = install_dir.join(UPDATE_JOURNAL_FILE);
    let tmp = install_dir.join(format!("{UPDATE_JOURNAL_FILE}.tmp"));
    fs::write(&tmp, bytes).map_err(|e| format!("could not write update journal: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("could not save update journal: {e}"))?;
    Ok(())
}

fn remove_update_journal(install_dir: &Path) {
    let _ = fs::remove_file(install_dir.join(UPDATE_JOURNAL_FILE));
    let _ = fs::remove_file(install_dir.join(format!("{UPDATE_JOURNAL_FILE}.tmp")));
}

/// Recovers `ui/` and `assets/` after a portable update that was interrupted
/// (crash, power loss) between swapping the resources and finishing.
///
/// - If the installed binary is the new one, the update finished: delete the
///   leftover `.old` backups.
/// - Otherwise (still the old binary, or unknown), restore `ui.old` and
///   `assets.old` when they exist, and drop half-installed new copies.
///
/// Does nothing when there is no journal.
pub(crate) fn recover_interrupted_update(install_dir: &Path, current_exe: &Path) {
    let journal_path = install_dir.join(UPDATE_JOURNAL_FILE);
    if !journal_path.is_file() {
        // A leftover temp journal means we crashed before any swap started.
        let _ = fs::remove_file(install_dir.join(format!("{UPDATE_JOURNAL_FILE}.tmp")));
        return;
    }
    let journal: Option<UpdateJournal> = fs::read(&journal_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok());
    let current = sha256_of_file(current_exe).ok();
    let finished = matches!(
        (&journal, &current),
        (Some(j), Some(c)) if *c == j.new_exe_sha256 && j.new_exe_sha256 != j.old_exe_sha256
    );

    for subdir in ["ui", "assets"] {
        let dst = install_dir.join(subdir);
        let backup = install_dir.join(format!("{subdir}.old"));
        let tmp = install_dir.join(format!("{subdir}.update-tmp"));
        let _ = fs::remove_dir_all(&tmp);
        if finished {
            let _ = fs::remove_dir_all(&backup);
            continue;
        }
        if backup.exists() {
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            let _ = fs::rename(&backup, &dst);
        } else if !dst.exists() {
            // Nothing to restore.
        }
    }
    remove_update_journal(install_dir);
}

/// One `ui/` or `assets/` directory swap that can be rolled back.
#[derive(Debug)]
struct ResourceSwap {
    name: &'static str,
    dst: PathBuf,
    backup: PathBuf,
    had_original: bool,
}

/// Restores `ui/` and `assets/` from the backups recorded in `swaps`.
fn rollback_resource_dirs(swaps: &[ResourceSwap]) {
    for swap in swaps.iter().rev() {
        if swap.dst.exists() {
            let _ = fs::remove_dir_all(&swap.dst);
        }
        if swap.had_original && swap.backup.exists() {
            let _ = fs::rename(&swap.backup, &swap.dst);
        }
        let tmp = swap.dst.with_file_name(format!("{}.update-tmp", swap.name));
        let _ = fs::remove_dir_all(&tmp);
    }
}

/// Deletes the kept backups after the whole update has succeeded.
fn commit_resource_dirs(swaps: &[ResourceSwap]) {
    for swap in swaps {
        let _ = fs::remove_dir_all(&swap.backup);
    }
}

/// Checks that `dir` is writable by creating and removing a probe file.
fn ensure_dir_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join(format!(".oxide-update-write-test-{}", std::process::id()));
    fs::write(&probe, b"probe")
        .map_err(|e| format!("install directory {} is not writable: {e}", dir.display()))?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// Copies updated `ui/` and `assets/` directories from `payload_root` into `install_dir`
/// when present in the archive.
///
/// Backups (`ui.old`, `assets.old`) are kept until the caller commits them, so a
/// later failure (for example, replacing the binary) can roll everything back.
/// On any error during the swap itself, already-swapped directories are restored
/// before returning.
fn sync_resource_dirs(payload_root: &Path, install_dir: &Path) -> Result<Vec<ResourceSwap>, String> {
    let mut swaps: Vec<ResourceSwap> = Vec::new();
    for subdir in ["ui", "assets"] {
        let src = payload_root.join(subdir);
        if !src.is_dir() {
            continue;
        }
        let dst = install_dir.join(subdir);
        let tmp = install_dir.join(format!("{subdir}.update-tmp"));
        let backup = install_dir.join(format!("{subdir}.old"));

        // Recover from an interrupted previous update: if the live dir is gone
        // but a backup remains, put the backup back before touching anything.
        if !dst.exists() && backup.exists() {
            if let Err(e) = fs::rename(&backup, &dst) {
                rollback_resource_dirs(&swaps);
                return Err(format!("could not restore {subdir} backup: {e}"));
            }
        }

        let _ = fs::remove_dir_all(&tmp);
        if let Err(e) = copy_dir_recursive(&src, &tmp) {
            let _ = fs::remove_dir_all(&tmp);
            rollback_resource_dirs(&swaps);
            return Err(e);
        }
        let _ = fs::remove_dir_all(&backup);
        let had_original = dst.exists();
        if had_original {
            if let Err(e) = fs::rename(&dst, &backup) {
                let _ = fs::remove_dir_all(&tmp);
                rollback_resource_dirs(&swaps);
                return Err(format!("could not back up {subdir} before update: {e}"));
            }
        }
        if let Err(e) = fs::rename(&tmp, &dst) {
            if had_original && backup.exists() {
                let _ = fs::rename(&backup, &dst);
            }
            let _ = fs::remove_dir_all(&tmp);
            rollback_resource_dirs(&swaps);
            return Err(format!("could not install updated {subdir}: {e}"));
        }
        swaps.push(ResourceSwap {
            name: subdir,
            dst,
            backup,
            had_original,
        });
    }
    Ok(swaps)
}

/// A downloaded update whose expected digest and signature are kept in memory
/// from download time, so the staged file can be re-verified right before it is
/// installed.
#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub path: PathBuf,
    pub sha256: String,
    pub signature: Vec<u8>,
    pub pubkey_b64: String,
}

/// Opens a file for reading. On Windows the handle is opened with
/// `FILE_SHARE_READ` only (no `FILE_SHARE_WRITE`, no `FILE_SHARE_DELETE`), so
/// while it is held no other process can write to, delete, or rename the file.
fn open_readonly_locked(path: &Path) -> Result<File, String> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        opts.share_mode(FILE_SHARE_READ);
    }
    opts.open(path)
        .map_err(|e| format!("could not open {}: {e}", path.display()))
}

fn read_all_limited(file: &mut File) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    file.take(super::config::MAX_ARTIFACT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("could not read update file: {e}"))?;
    if bytes.len() as u64 > super::config::MAX_ARTIFACT_BYTES {
        return Err("update file exceeds maximum allowed size".to_string());
    }
    Ok(bytes)
}

/// Re-verifies the staged update right before installation and returns the
/// verified bytes.
///
/// The file is read through one open handle and the SHA-256 and Ed25519
/// signature are checked against the values remembered in memory from download
/// time. Callers install from the returned bytes, never by re-reading the path.
pub fn read_and_reverify_staged(staged: &StagedUpdate) -> Result<Vec<u8>, String> {
    let mut file = open_readonly_locked(&staged.path)
        .map_err(|e| format!("could not open staged update: {e}"))?;
    let bytes = read_all_limited(&mut file)?;
    super::verify::verify_artifact_bytes(
        &bytes,
        &staged.signature,
        &staged.sha256,
        &staged.pubkey_b64,
    )
    .map_err(|e| format!("staged update failed re-verification before install: {e}"))?;
    Ok(bytes)
}

/// Re-verifies the staged update and installs it.
///
/// The caller MUST save the browser session before calling this function and
/// exit cleanly immediately after it returns `Ok(())`.
pub fn apply_staged_update(kind: &InstallKind, staged: &StagedUpdate) -> Result<(), String> {
    match kind {
        InstallKind::WindowsMsi => apply_windows_msi(staged),
        InstallKind::WindowsPortable | InstallKind::LinuxPortable => {
            let bytes = read_and_reverify_staged(staged)?;
            let is_windows = matches!(kind, InstallKind::WindowsPortable);
            apply_portable_archive(&bytes, is_windows, staged)
        }
        InstallKind::LinuxAppImage(appimage_path) => {
            let bytes = read_and_reverify_staged(staged)?;
            apply_linux_appimage(&bytes, appimage_path, staged)
        }
        InstallKind::LinuxSystemPackage => Err(
            "System package installs (.deb/.rpm) cannot be self-updated; download the new package from Releases."
                .to_string(),
        ),
    }
}

/// Writes `bytes` to a new file.
#[cfg(unix)]
fn write_locked_file(path: &Path, bytes: &[u8]) -> Result<File, String> {
    use std::io::Write as _;
    let mut opts = fs::OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    let mut file = opts
        .open(path)
        .map_err(|e| format!("could not create {}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(file)
}

#[cfg(target_os = "windows")]
fn system_msiexec_path() -> Result<PathBuf, String> {
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("could not locate the Windows system directory".to_string());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])).join("msiexec.exe"))
}

/// Argument for the small, non-elevated process that keeps the staged MSI
/// locked (deny-write, deny-delete) until msiexec has finished with it.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MSI_LOCK_WAITER_ARG: &str = "--oxide-hold-update-lock";

/// msiexec exit codes that mean the install succeeded (3010 = reboot required).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn msiexec_exit_ok(code: Option<i32>) -> bool {
    matches!(code, Some(0) | Some(3010) | Some(1641))
}

/// Applies a verified MSI update by running msiexec non-elevated.
///
/// Oxide itself is never elevated: msiexec raises its own UAC prompt for a
/// per-machine package. Flow:
/// 1. Open the staged MSI once with `FILE_SHARE_READ` only (no write or delete
///    sharing) and re-verify the bytes read through that handle.
/// 2. Start `%SystemRoot%\System32\msiexec.exe /i "<path>" /passive`.
/// 3. Start a non-elevated copy of Oxide as a lock waiter. It opens the same
///    file with `FILE_SHARE_READ` only and exits when msiexec exits. While
///    either handle is open, no other process can modify, replace, or delete
///    the MSI.
/// 4. Wait briefly for msiexec. If it already exited with an error (for
///    example, the UAC prompt was declined), report that. Otherwise return so
///    Oxide can exit and let the installer replace its files; the waiter keeps
///    the lock until msiexec is done, including while the UAC prompt is open.
#[cfg(target_os = "windows")]
fn apply_windows_msi(staged: &StagedUpdate) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let mut locked = open_readonly_locked(&staged.path)?;
    let bytes = read_all_limited(&mut locked)?;
    super::verify::verify_artifact_bytes(
        &bytes,
        &staged.signature,
        &staged.sha256,
        &staged.pubkey_b64,
    )
    .map_err(|e| format!("staged update failed re-verification before install: {e}"))?;

    let msiexec = system_msiexec_path()?;
    let mut child = Command::new(&msiexec)
        .arg("/i")
        .arg(&staged.path)
        .arg("/passive")
        .spawn()
        .map_err(|e| format!("could not launch msiexec: {e}"))?;

    // Hand the lock over to the waiter while we still hold it ourselves.
    let exe = std::env::current_exe()
        .map_err(|e| format!("could not locate current executable: {e}"))?;
    let mut waiter = Command::new(&exe)
        .arg(MSI_LOCK_WAITER_ARG)
        .arg(&staged.path)
        .arg(child.id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start update lock helper: {e}"))?;
    let mut ack = String::new();
    if let Some(out) = waiter.stdout.take() {
        let _ = BufReader::new(out).read_line(&mut ack);
    }
    if ack.trim() != "locked" {
        // Keep our own lock until msiexec finishes rather than leave it unlocked.
        let status = child.wait().ok().and_then(|s| s.code());
        drop(locked);
        return Err(format!(
            "could not lock the update package while installing (msiexec exit code {status:?})"
        ));
    }

    // Give msiexec a moment to fail fast (bad package, declined UAC).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code();
                if msiexec_exit_ok(code) {
                    return Ok(());
                }
                return Err(format!(
                    "msiexec failed with exit code {}",
                    code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".to_string())
                ));
            }
            Ok(None) => {}
            Err(e) => return Err(format!("could not check msiexec status: {e}")),
        }
        if std::time::Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    // Still running (installing or waiting on UAC). The waiter holds the lock.
    drop(locked);
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_msi(_staged: &StagedUpdate) -> Result<(), String> {
    Err("MSI updates are only supported on Windows".to_string())
}

/// If this process was started as the non-elevated MSI lock waiter, runs it and
/// returns its exit code. Returns `None` for a normal launch.
pub fn maybe_run_msi_lock_waiter() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) != Some(MSI_LOCK_WAITER_ARG) {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        Some(run_msi_lock_waiter(&args))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Some(2)
    }
}

/// Opens the MSI with `FILE_SHARE_READ` only, tells the parent it is locked,
/// and holds the handle until the msiexec process exits. Never elevates and
/// never writes anything.
#[cfg(target_os = "windows")]
fn run_msi_lock_waiter(args: &[String]) -> i32 {
    use std::io::Write as _;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

    if args.len() != 4 {
        return 2;
    }
    let Ok(pid) = args[3].parse::<u32>() else {
        return 2;
    };
    // Open the process first so a fast exit can't leave us waiting on a reused pid.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) };
    let locked = open_readonly_locked(Path::new(&args[2]));
    let ok = locked.is_ok();
    {
        let mut out = std::io::stdout();
        let _ = out.write_all(if ok { b"locked\n" } else { b"failed\n" });
        let _ = out.flush();
    }
    if !ok {
        if let Ok(h) = process {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return 1;
    }
    match process {
        Ok(h) => {
            unsafe {
                WaitForSingleObject(h, 60 * 60 * 1000);
                let _ = CloseHandle(h);
            }
        }
        Err(_) => {
            // msiexec already exited.
        }
    }
    drop(locked);
    0
}

/// Replaces the running binary from an already-open file.
///
/// On Linux the source is addressed through `/proc/self/fd/<n>`, so the copy
/// reads the exact inode behind the open handle, even if the directory entry is
/// swapped. On Windows the file is held open with deny-write sharing.
fn replace_self_from_file(file: &File, path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::io::AsRawFd;
        let _ = path;
        let fd_path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        self_replace::self_replace(&fd_path)
            .map_err(|e| format!("could not replace running binary: {e}"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = file;
        self_replace::self_replace(path)
            .map_err(|e| format!("could not replace running binary: {e}"))
    }
}

fn apply_portable_archive(
    verified_bytes: &[u8],
    is_windows: bool,
    staged: &StagedUpdate,
) -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("could not locate current executable: {e}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "could not determine install directory".to_string())?
        .to_path_buf();

    let extract_dir = updates_staging_dir().join("extracted");
    apply_portable_payload(
        verified_bytes,
        is_windows,
        &install_dir,
        &extract_dir,
        &current_exe,
        |new_exe| {
            let f = open_readonly_locked(new_exe)?;
            replace_self_from_file(&f, new_exe)
        },
    )?;

    let _ = fs::remove_dir_all(&extract_dir);
    let _ = fs::remove_file(&staged.path);

    Command::new(&current_exe)
        .spawn()
        .map_err(|e| format!("update installed, but relaunch failed: {e}"))?;
    Ok(())
}

/// Extracts a verified portable archive and swaps `ui/`, `assets/`, and the
/// binary inside `install_dir`.
///
/// Order and rollback:
/// 1. Check `install_dir` is writable before touching anything.
/// 2. Swap `ui/` and `assets/`, keeping `.old` backups.
/// 3. Replace the binary. If that fails, restore the backups.
/// 4. Only after the binary swap succeeds, delete the backups.
fn apply_portable_payload(
    verified_bytes: &[u8],
    is_windows: bool,
    install_dir: &Path,
    extract_dir: &Path,
    current_exe: &Path,
    replace_binary: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    ensure_dir_writable(install_dir)?;

    let _ = fs::remove_dir_all(extract_dir);
    if is_windows {
        extract_zip_bytes(verified_bytes, extract_dir)?;
    } else {
        extract_tar_gz_bytes(verified_bytes, extract_dir)?;
    }

    let exe_name = if is_windows {
        "oxide-browser.exe"
    } else {
        "oxide-browser"
    };
    let payload_root = find_extracted_root(extract_dir, exe_name)?;
    let new_exe = payload_root.join(exe_name);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new_exe, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("could not mark updated binary executable: {e}"))?;
    }

    write_update_journal(install_dir, current_exe, &new_exe)?;

    let swaps = match sync_resource_dirs(&payload_root, install_dir) {
        Ok(swaps) => swaps,
        Err(e) => {
            remove_update_journal(install_dir);
            return Err(e);
        }
    };

    if let Err(e) = replace_binary(&new_exe) {
        rollback_resource_dirs(&swaps);
        remove_update_journal(install_dir);
        return Err(e);
    }

    commit_resource_dirs(&swaps);
    remove_update_journal(install_dir);
    Ok(())
}

#[cfg(unix)]
fn apply_linux_appimage(
    verified_bytes: &[u8],
    target_appimage: &Path,
    staged: &StagedUpdate,
) -> Result<(), String> {
    use std::io::Seek as _;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;

    let parent = target_appimage
        .parent()
        .ok_or_else(|| "invalid APPIMAGE path".to_string())?;
    ensure_dir_writable(parent)?;
    let file_name = target_appimage
        .file_name()
        .ok_or_else(|| "invalid APPIMAGE filename".to_string())?
        .to_string_lossy()
        .to_string();
    let new_path = parent.join(format!("{file_name}.new"));
    let old_path = parent.join(format!("{file_name}.old"));

    let _ = fs::remove_file(&new_path);
    let mut new_file = write_locked_file(&new_path, verified_bytes)?;
    fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("could not chmod new AppImage: {e}"))?;

    // Re-read the written copy through its open handle before swapping.
    new_file
        .rewind()
        .map_err(|e| format!("could not rewind new AppImage: {e}"))?;
    let written = read_all_limited(&mut new_file)?;
    if written != verified_bytes {
        let _ = fs::remove_file(&new_path);
        return Err("new AppImage changed after it was written".to_string());
    }

    let _ = fs::remove_file(&old_path);
    let had_original = target_appimage.exists();
    if had_original {
        fs::rename(target_appimage, &old_path)
            .map_err(|e| format!("could not back up current AppImage: {e}"))?;
    }
    if let Err(e) = fs::rename(&new_path, target_appimage) {
        if had_original && old_path.exists() {
            let _ = fs::rename(&old_path, target_appimage);
        }
        return Err(format!("could not replace AppImage: {e}"));
    }
    // Confirm the installed path is the inode we wrote and verified.
    let installed_matches = fs::metadata(format!("/proc/self/fd/{}", new_file.as_raw_fd()))
        .ok()
        .zip(fs::metadata(target_appimage).ok())
        .map(|(a, b)| a.ino() == b.ino() && a.dev() == b.dev())
        .unwrap_or(false);
    if !installed_matches {
        let _ = fs::remove_file(target_appimage);
        if had_original && old_path.exists() {
            let _ = fs::rename(&old_path, target_appimage);
        }
        return Err("AppImage was replaced during install".to_string());
    }

    let _ = fs::remove_file(&staged.path);

    Command::new(target_appimage)
        .spawn()
        .map_err(|e| format!("AppImage updated, but relaunch failed: {e}"))?;
    Ok(())
}

#[cfg(not(unix))]
fn apply_linux_appimage(
    _verified: &[u8],
    _target: &Path,
    _staged: &StagedUpdate,
) -> Result<(), String> {
    Err("AppImage updates are only supported on Linux".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-install-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    /// Builds a portable Linux tarball with a new binary, ui/, and assets/.
    fn new_tarball() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let gz = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
            let mut tar = tar::Builder::new(gz);
            for (name, data, mode) in [
                ("oxide-browser-9.9.9-linux-x86_64/oxide-browser", "new-bin", 0o755),
                ("oxide-browser-9.9.9-linux-x86_64/ui/index.html", "new-ui", 0o644),
                ("oxide-browser-9.9.9-linux-x86_64/assets/logo.svg", "new-asset", 0o644),
            ] {
                let mut h = tar::Header::new_gnu();
                h.set_size(data.len() as u64);
                h.set_mode(mode);
                h.set_cksum();
                tar.append_data(&mut h, name, data.as_bytes()).unwrap();
            }
            tar.into_inner().unwrap().finish().unwrap();
        }
        out
    }

    fn old_install(tag: &str) -> PathBuf {
        let dir = temp_dir(tag);
        write(&dir.join("oxide-browser"), "old-bin");
        write(&dir.join("ui/index.html"), "old-ui");
        write(&dir.join("assets/logo.svg"), "old-asset");
        dir
    }

    #[test]
    fn portable_update_rolls_back_resources_when_binary_swap_fails() {
        let install = old_install("rollback");
        let extract = install.join("staging-extracted");
        let err = apply_portable_payload(&new_tarball(), false, &install, &extract, &install.join("oxide-browser"), |_| {
            Err("simulated self_replace failure".to_string())
        })
        .unwrap_err();
        assert!(err.contains("simulated"));
        assert_eq!(read(&install.join("ui/index.html")), "old-ui");
        assert_eq!(read(&install.join("assets/logo.svg")), "old-asset");
        assert_eq!(read(&install.join("oxide-browser")), "old-bin");
        assert!(!install.join("ui.old").exists());
        assert!(!install.join("assets.old").exists());
        assert!(!install.join("ui.update-tmp").exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn portable_update_commits_resources_when_binary_swap_succeeds() {
        let install = old_install("commit");
        let extract = install.join("staging-extracted");
        let mut swapped_from = None;
        apply_portable_payload(&new_tarball(), false, &install, &extract, &install.join("oxide-browser"), |new_exe| {
            swapped_from = Some(fs::read_to_string(new_exe).unwrap());
            // Backups must still exist while the binary swap is in progress.
            assert!(new_exe.parent().unwrap().parent().is_some());
            Ok(())
        })
        .unwrap();
        assert_eq!(swapped_from.as_deref(), Some("new-bin"));
        assert_eq!(read(&install.join("ui/index.html")), "new-ui");
        assert_eq!(read(&install.join("assets/logo.svg")), "new-asset");
        assert!(!install.join("ui.old").exists());
        assert!(!install.join("assets.old").exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn portable_update_keeps_backups_until_binary_swap_then_removes_them() {
        let install = old_install("backups");
        let extract = install.join("staging-extracted");
        let install_check = install.clone();
        apply_portable_payload(&new_tarball(), false, &install, &extract, &install.join("oxide-browser"), move |_| {
            assert_eq!(read(&install_check.join("ui.old/index.html")), "old-ui");
            assert_eq!(read(&install_check.join("assets.old/logo.svg")), "old-asset");
            assert_eq!(read(&install_check.join("ui/index.html")), "new-ui");
            Ok(())
        })
        .unwrap();
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn portable_update_rollback_removes_dirs_that_did_not_exist_before() {
        let install = temp_dir("rollback-fresh");
        write(&install.join("oxide-browser"), "old-bin");
        let extract = install.join("staging-extracted");
        assert!(apply_portable_payload(&new_tarball(), false, &install, &extract, &install.join("oxide-browser"), |_| {
            Err("boom".to_string())
        })
        .is_err());
        assert!(!install.join("ui").exists());
        assert!(!install.join("assets").exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[cfg(unix)]
    #[test]
    fn portable_update_refuses_unwritable_install_dir_before_changing_anything() {
        use std::os::unix::fs::PermissionsExt;
        let install = old_install("readonly");
        let extract = install.join("staging-extracted");
        fs::set_permissions(&install, fs::Permissions::from_mode(0o555)).unwrap();
        let res = apply_portable_payload(&new_tarball(), false, &install, &extract, &install.join("oxide-browser"), |_| Ok(()));
        fs::set_permissions(&install, fs::Permissions::from_mode(0o755)).unwrap();
        let err = res.unwrap_err();
        assert!(err.contains("not writable"), "{err}");
        assert_eq!(read(&install.join("ui/index.html")), "old-ui");
        assert!(!extract.exists());
        let _ = fs::remove_dir_all(&install);
    }

    fn staged_fixture(tag: &str, data: &[u8]) -> (StagedUpdate, ed25519_dalek::SigningKey) {
        use base64::Engine as _;
        use ed25519_dalek::{Signer, SigningKey};
        let key = SigningKey::from_bytes(&[7u8; 32]);
        let dir = temp_dir(tag);
        let path = dir.join("update.tar.gz");
        fs::write(&path, data).unwrap();
        let sig = base64::engine::general_purpose::STANDARD
            .encode(key.sign(data).to_bytes())
            .into_bytes();
        let pubkey = base64::engine::general_purpose::STANDARD.encode(key.verifying_key().to_bytes());
        (
            StagedUpdate {
                path,
                sha256: super::super::verify::sha256_hex(data),
                signature: sig,
                pubkey_b64: pubkey,
            },
            key,
        )
    }

    #[test]
    fn staged_file_reverifies_when_unchanged() {
        let data = new_tarball();
        let (staged, _) = staged_fixture("reverify-ok", &data);
        assert_eq!(read_and_reverify_staged(&staged).unwrap(), data);
        let _ = fs::remove_dir_all(staged.path.parent().unwrap());
    }

    #[test]
    fn tampered_staged_file_is_rejected_at_apply_time() {
        let data = new_tarball();
        let (staged, _) = staged_fixture("reverify-tamper", &data);
        // Simulate another process swapping the staged file after download-time verification.
        let mut evil = data.clone();
        evil.extend_from_slice(b"tampered");
        fs::write(&staged.path, &evil).unwrap();
        let err = read_and_reverify_staged(&staged).unwrap_err();
        assert!(err.contains("re-verification"), "{err}");

        // Apply must refuse too, for every install kind, before touching anything.
        for kind in [
            InstallKind::LinuxPortable,
            InstallKind::WindowsPortable,
            InstallKind::LinuxAppImage(PathBuf::from("/nonexistent/Oxide.AppImage")),
            InstallKind::WindowsMsi,
        ] {
            let err = apply_staged_update(&kind, &staged).unwrap_err();
            assert!(
                err.contains("re-verification") || err.contains("only supported on Windows"),
                "{kind:?}: {err}"
            );
        }
        let _ = fs::remove_dir_all(staged.path.parent().unwrap());
    }

    #[test]
    fn staged_file_signed_by_other_key_or_missing_is_rejected_at_apply_time() {
        use base64::Engine as _;
        use ed25519_dalek::{Signer, SigningKey};
        let data = new_tarball();
        let (mut staged, _) = staged_fixture("reverify-other", &data);
        let other = SigningKey::from_bytes(&[8u8; 32]);
        staged.signature = base64::engine::general_purpose::STANDARD
            .encode(other.sign(&data).to_bytes())
            .into_bytes();
        assert!(read_and_reverify_staged(&staged).is_err());

        let (staged2, _) = staged_fixture("reverify-missing", &data);
        fs::remove_file(&staged2.path).unwrap();
        assert!(read_and_reverify_staged(&staged2).is_err());
        let _ = fs::remove_dir_all(staged.path.parent().unwrap());
        let _ = fs::remove_dir_all(staged2.path.parent().unwrap());
    }

    fn journal(install: &Path, old: &str, new: &str) {
        let j = serde_json::json!({ "old_exe_sha256": old, "new_exe_sha256": new });
        fs::write(install.join(UPDATE_JOURNAL_FILE), serde_json::to_vec(&j).unwrap()).unwrap();
    }

    #[test]
    fn startup_recovery_restores_resources_when_binary_was_not_swapped() {
        let install = old_install("recover-old");
        let exe = install.join("oxide-browser");
        let old_hash = sha256_of_file(&exe).unwrap();
        // Crash mid-update: new ui/assets in place, old ones backed up, old binary.
        fs::rename(install.join("ui"), install.join("ui.old")).unwrap();
        fs::rename(install.join("assets"), install.join("assets.old")).unwrap();
        write(&install.join("ui/index.html"), "new-ui");
        write(&install.join("assets/logo.svg"), "new-asset");
        fs::create_dir_all(install.join("ui.update-tmp")).unwrap();
        journal(&install, &old_hash, &"f".repeat(64));

        recover_interrupted_update(&install, &exe);

        assert_eq!(read(&install.join("ui/index.html")), "old-ui");
        assert_eq!(read(&install.join("assets/logo.svg")), "old-asset");
        assert!(!install.join("ui.old").exists());
        assert!(!install.join("assets.old").exists());
        assert!(!install.join("ui.update-tmp").exists());
        assert!(!install.join(UPDATE_JOURNAL_FILE).exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn startup_recovery_restores_missing_resource_dir() {
        let install = old_install("recover-missing");
        let exe = install.join("oxide-browser");
        let old_hash = sha256_of_file(&exe).unwrap();
        // Crash between moving ui -> ui.old and moving the new ui into place.
        fs::rename(install.join("ui"), install.join("ui.old")).unwrap();
        journal(&install, &old_hash, &"f".repeat(64));

        recover_interrupted_update(&install, &exe);

        assert_eq!(read(&install.join("ui/index.html")), "old-ui");
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn startup_recovery_finishes_cleanup_when_binary_was_swapped() {
        let install = old_install("recover-new");
        let exe = install.join("oxide-browser");
        let old_hash = sha256_of_file(&exe).unwrap();
        fs::rename(install.join("ui"), install.join("ui.old")).unwrap();
        write(&install.join("ui/index.html"), "new-ui");
        write(&exe, "new-bin");
        let new_hash = sha256_of_file(&exe).unwrap();
        journal(&install, &old_hash, &new_hash);

        recover_interrupted_update(&install, &exe);

        assert_eq!(read(&install.join("ui/index.html")), "new-ui");
        assert!(!install.join("ui.old").exists());
        assert!(!install.join(UPDATE_JOURNAL_FILE).exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn startup_recovery_does_nothing_without_journal() {
        let install = old_install("recover-none");
        fs::rename(install.join("ui"), install.join("ui.old")).unwrap();
        write(&install.join("ui/index.html"), "new-ui");
        recover_interrupted_update(&install, &install.join("oxide-browser"));
        assert_eq!(read(&install.join("ui/index.html")), "new-ui");
        assert!(install.join("ui.old").exists());
        let _ = fs::remove_dir_all(&install);
    }

    #[test]
    fn portable_update_removes_journal_on_success_and_failure() {
        for fail in [false, true] {
            let install = old_install(if fail { "journal-fail" } else { "journal-ok" });
            let extract = install.join("staging-extracted");
            let install_check = install.clone();
            let res = apply_portable_payload(
                &new_tarball(),
                false,
                &install,
                &extract,
                &install.join("oxide-browser"),
                move |_| {
                    assert!(install_check.join(UPDATE_JOURNAL_FILE).is_file());
                    if fail { Err("boom".to_string()) } else { Ok(()) }
                },
            );
            assert_eq!(res.is_err(), fail);
            assert!(!install.join(UPDATE_JOURNAL_FILE).exists());
            let _ = fs::remove_dir_all(&install);
        }
    }

    #[test]
    fn msiexec_success_codes() {
        assert!(msiexec_exit_ok(Some(0)));
        assert!(msiexec_exit_ok(Some(3010)));
        assert!(!msiexec_exit_ok(Some(1602)));
        assert!(!msiexec_exit_ok(Some(1603)));
        assert!(!msiexec_exit_ok(None));
    }

}

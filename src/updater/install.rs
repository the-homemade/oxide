//! Platform install detection, safe archive extraction, binary replacement,
//! and relaunch helpers.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use flate2::read::GzDecoder;
use tar::Archive;

use super::config::MAX_EXTRACTED_BYTES;
use super::manifest::PlatformTarget;

/// Marker file that a Windows MSI installer may optionally place beside the
/// executable to signal an MSI-managed installation.
#[allow(dead_code)]
pub const MSI_MARKER_FILE: &str = "installed-by-msi";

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

    // 1. Check the WiX MSI registry key: HKLM\Software\the homemade\Oxide\InstallDir
    if let Some(reg_dir) = read_windows_msi_install_dir() {
        if paths_match_case_insensitive(dir, Path::new(&reg_dir)) {
            return InstallKind::WindowsMsi;
        }
    }

    // 2. Check for an explicit marker file next to the executable.
    if dir.join(MSI_MARKER_FILE).is_file() {
        return InstallKind::WindowsMsi;
    }

    // 3. Heuristic: running from under %ProgramFiles% or %ProgramFiles(x86)%.
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(pf) = std::env::var(var) {
            if !pf.is_empty() && path_starts_with_case_insensitive(dir, Path::new(&pf)) {
                return InstallKind::WindowsMsi;
            }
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
fn path_starts_with_case_insensitive(path: &Path, prefix: &Path) -> bool {
    let p = normalize_win_path(path);
    let pre = normalize_win_path(prefix);
    p == pre || p.starts_with(&format!("{pre}\\"))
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
pub fn extract_zip_safe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("could not create staging dir: {e}"))?;
    let file = File::open(zip_path).map_err(|e| format!("could not open zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("invalid zip archive: {e}"))?;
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
pub fn extract_tar_gz_safe(tar_gz_path: &Path, dest: &Path) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| format!("could not create staging dir: {e}"))?;
    let file = File::open(tar_gz_path).map_err(|e| format!("could not open tarball: {e}"))?;
    let gz = GzDecoder::new(file);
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

/// Copies updated `ui/` and `assets/` directories from `payload_root` into `install_dir`
/// when present in the archive.
fn sync_resource_dirs(payload_root: &Path, install_dir: &Path) -> Result<(), String> {
    for subdir in ["ui", "assets"] {
        let src = payload_root.join(subdir);
        if src.is_dir() {
            let dst = install_dir.join(subdir);
            let tmp = install_dir.join(format!("{subdir}.update-tmp"));
            let _ = fs::remove_dir_all(&tmp);
            copy_dir_recursive(&src, &tmp)?;
            let backup = install_dir.join(format!("{subdir}.old"));
            let _ = fs::remove_dir_all(&backup);
            if dst.exists() {
                fs::rename(&dst, &backup).map_err(|e| {
                    format!("could not back up {subdir} before update: {e}")
                })?;
            }
            if let Err(e) = fs::rename(&tmp, &dst) {
                if backup.exists() {
                    let _ = fs::rename(&backup, &dst);
                }
                return Err(format!("could not install updated {subdir}: {e}"));
            }
            let _ = fs::remove_dir_all(&backup);
        }
    }
    Ok(())
}

/// Applies a verified staged update and relaunches Oxide.
///
/// The caller MUST save the browser session before calling this function and
/// exit cleanly immediately after it returns `Ok(())`.
pub fn apply_staged_update(kind: &InstallKind, staged_artifact: &Path) -> Result<(), String> {
    match kind {
        InstallKind::WindowsMsi => apply_windows_msi(staged_artifact),
        InstallKind::WindowsPortable => apply_portable_archive(staged_artifact, true),
        InstallKind::LinuxPortable => apply_portable_archive(staged_artifact, false),
        InstallKind::LinuxAppImage(appimage_path) => {
            apply_linux_appimage(staged_artifact, appimage_path)
        }
        InstallKind::LinuxSystemPackage => Err(
            "System package installs (.deb/.rpm) cannot be self-updated; download the new package from Releases."
                .to_string(),
        ),
    }
}

#[cfg(target_os = "windows")]
fn apply_windows_msi(msi_path: &Path) -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let msi_str = msi_path.to_string_lossy();
    let verb: Vec<u16> = "runas\0".encode_utf16().collect();
    let file: Vec<u16> = "msiexec.exe\0".encode_utf16().collect();
    let params_str = format!("/i \"{msi_str}\" /passive\0");
    let params: Vec<u16> = params_str.encode_utf16().collect();

    let hinst = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if (hinst.0 as isize) <= 32 {
        return Err(format!(
            "could not launch elevated MSI installer (ShellExecuteW code {})",
            hinst.0 as isize
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn apply_windows_msi(_msi_path: &Path) -> Result<(), String> {
    Err("MSI updates are only supported on Windows".to_string())
}

fn apply_portable_archive(archive_path: &Path, is_windows: bool) -> Result<(), String> {
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("could not locate current executable: {e}"))?;
    let install_dir = current_exe
        .parent()
        .ok_or_else(|| "could not determine install directory".to_string())?;

    let extract_dir = updates_staging_dir().join("extracted");
    let _ = fs::remove_dir_all(&extract_dir);
    if is_windows {
        extract_zip_safe(archive_path, &extract_dir)?;
    } else {
        extract_tar_gz_safe(archive_path, &extract_dir)?;
    }

    let exe_name = if is_windows {
        "oxide-browser.exe"
    } else {
        "oxide-browser"
    };
    let payload_root = find_extracted_root(&extract_dir, exe_name)?;
    let new_exe = payload_root.join(exe_name);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&new_exe, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("could not mark updated binary executable: {e}"))?;
    }

    sync_resource_dirs(&payload_root, install_dir)?;

    self_replace::self_replace(&new_exe)
        .map_err(|e| format!("could not replace running binary: {e}"))?;

    let _ = fs::remove_dir_all(&extract_dir);
    let _ = fs::remove_file(archive_path);

    Command::new(&current_exe)
        .spawn()
        .map_err(|e| format!("update installed, but relaunch failed: {e}"))?;
    Ok(())
}

#[cfg(unix)]
fn apply_linux_appimage(staged_appimage: &Path, target_appimage: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let parent = target_appimage
        .parent()
        .ok_or_else(|| "invalid APPIMAGE path".to_string())?;
    let file_name = target_appimage
        .file_name()
        .ok_or_else(|| "invalid APPIMAGE filename".to_string())?
        .to_string_lossy();
    let new_path = parent.join(format!("{file_name}.new"));
    let old_path = parent.join(format!("{file_name}.old"));

    fs::copy(staged_appimage, &new_path)
        .map_err(|e| format!("could not stage new AppImage: {e}"))?;
    fs::set_permissions(&new_path, fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("could not chmod new AppImage: {e}"))?;

    let _ = fs::remove_file(&old_path);
    if target_appimage.exists() {
        fs::rename(target_appimage, &old_path)
            .map_err(|e| format!("could not back up current AppImage: {e}"))?;
    }
    if let Err(e) = fs::rename(&new_path, target_appimage) {
        if old_path.exists() {
            let _ = fs::rename(&old_path, target_appimage);
        }
        return Err(format!("could not replace AppImage: {e}"));
    }

    let _ = fs::remove_file(staged_appimage);

    Command::new(target_appimage)
        .spawn()
        .map_err(|e| format!("AppImage updated, but relaunch failed: {e}"))?;
    Ok(())
}

#[cfg(not(unix))]
fn apply_linux_appimage(_staged: &Path, _target: &Path) -> Result<(), String> {
    Err("AppImage updates are only supported on Linux".to_string())
}

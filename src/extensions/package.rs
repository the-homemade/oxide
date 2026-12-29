//! CRX / XPI / unpacked extension package loading with zip-slip hardening.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

use super::manifest::{is_safe_extension_relpath, load_manifest, ExtensionManifest};

/// Maximum archive size on disk. Larger media-heavy extensions need more than 50 MB.
pub const MAX_ARCHIVE_BYTES: u64 = 100 * 1024 * 1024;
/// Maximum total extracted bytes.
pub const MAX_EXTRACTED_BYTES: u64 = 100 * 1024 * 1024;
/// Maximum single extracted file.
pub const MAX_FILE_BYTES: u64 = 15 * 1024 * 1024;
/// Maximum number of files in an archive or unpacked tree.
pub const MAX_FILES: usize = 2_000;
/// Maximum total directory entries (files + folders) copied from an unpacked folder.
pub const MAX_UNPACKED_ENTRIES: usize = 4_000;
/// Maximum path depth.
pub const MAX_PATH_DEPTH: usize = 16;

const CRX_MAGIC: &[u8; 4] = b"Cr24";

/// Result of parsing a CRX header: ZIP payload offset and public key bytes.
#[derive(Debug, Clone)]
pub struct CrxInfo {
    #[allow(dead_code)]
    pub version: u32,
    pub zip_offset: usize,
    pub public_key: Vec<u8>,
}

/// Parses a CRX2 or CRX3 header and returns the ZIP start offset.
pub fn parse_crx(bytes: &[u8]) -> Result<CrxInfo, String> {
    if bytes.len() < 12 {
        return Err("CRX file is too small".into());
    }
    if &bytes[0..4] != CRX_MAGIC {
        return Err("not a CRX file (missing Cr24 magic)".into());
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    match version {
        2 => parse_crx2(bytes),
        3 => parse_crx3(bytes),
        other => Err(format!("unsupported CRX version {other}")),
    }
}

fn parse_crx2(bytes: &[u8]) -> Result<CrxInfo, String> {
    if bytes.len() < 16 {
        return Err("CRX2 header truncated".into());
    }
    let pk_len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let sig_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let zip_offset = 16usize
        .checked_add(pk_len)
        .and_then(|n| n.checked_add(sig_len))
        .ok_or_else(|| "CRX2 header overflow".to_string())?;
    if zip_offset > bytes.len() {
        return Err("CRX2 header lengths exceed file size".into());
    }
    if pk_len == 0 {
        return Err("CRX2 public key is empty".into());
    }
    Ok(CrxInfo {
        version: 2,
        zip_offset,
        public_key: bytes[16..16 + pk_len].to_vec(),
    })
}

fn parse_crx3(bytes: &[u8]) -> Result<CrxInfo, String> {
    let header_size = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let zip_offset = 12usize
        .checked_add(header_size)
        .ok_or_else(|| "CRX3 header overflow".to_string())?;
    if header_size == 0 || zip_offset > bytes.len() {
        return Err("CRX3 header size exceeds file size".into());
    }
    let header = &bytes[12..zip_offset];
    let public_key = crx3_public_key(header)?;
    Ok(CrxInfo {
        version: 3,
        zip_offset,
        public_key,
    })
}

/// Minimal protobuf reader for CRX3 `CrxFileHeader`.
fn crx3_public_key(header: &[u8]) -> Result<Vec<u8>, String> {
    let mut i = 0;
    let mut rsa_key = None;
    let mut ecdsa_key = None;
    let mut crx_id = None;
    while i < header.len() {
        let (tag, n) = read_varint(&header[i..])?;
        i += n;
        let field = tag >> 3;
        let wire = tag & 7;
        match wire {
            0 => {
                let (_, n) = read_varint(&header[i..])?;
                i += n;
            }
            1 => {
                i = i.checked_add(8).ok_or("protobuf overflow")?;
                if i > header.len() {
                    return Err("CRX3 protobuf truncated".into());
                }
            }
            2 => {
                let (len, n) = read_varint(&header[i..])?;
                i += n;
                let len = len as usize;
                let end = i.checked_add(len).ok_or("protobuf overflow")?;
                if end > header.len() {
                    return Err("CRX3 protobuf truncated".into());
                }
                let payload = &header[i..end];
                match field {
                    2 => {
                        if rsa_key.is_none() {
                            rsa_key = proof_public_key(payload);
                        }
                    }
                    3 => {
                        if ecdsa_key.is_none() {
                            ecdsa_key = proof_public_key(payload);
                        }
                    }
                    10000 => {
                        crx_id = signed_header_crx_id(payload);
                    }
                    _ => {}
                }
                i = end;
            }
            5 => {
                i = i.checked_add(4).ok_or("protobuf overflow")?;
                if i > header.len() {
                    return Err("CRX3 protobuf truncated".into());
                }
            }
            _ => return Err("CRX3 protobuf has unsupported wire type".into()),
        }
    }
    if let Some(key) = rsa_key.or(ecdsa_key) {
        return Ok(key);
    }
    if let Some(id) = crx_id {
        if id.len() == 16 {
            return Ok(id);
        }
    }
    Err("CRX3 header is missing a public key".into())
}

fn proof_public_key(proof: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    while i < proof.len() {
        let (tag, n) = read_varint(&proof[i..]).ok()?;
        i += n;
        let field = tag >> 3;
        let wire = tag & 7;
        if wire == 2 {
            let (len, n) = read_varint(&proof[i..]).ok()?;
            i += n;
            let len = len as usize;
            let end = i.checked_add(len)?;
            if end > proof.len() {
                return None;
            }
            if field == 1 {
                return Some(proof[i..end].to_vec());
            }
            i = end;
        } else if wire == 0 {
            let (_, n) = read_varint(&proof[i..]).ok()?;
            i += n;
        } else {
            return None;
        }
    }
    None
}

fn signed_header_crx_id(data: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    while i < data.len() {
        let (tag, n) = read_varint(&data[i..]).ok()?;
        i += n;
        let field = tag >> 3;
        let wire = tag & 7;
        if wire == 2 {
            let (len, n) = read_varint(&data[i..]).ok()?;
            i += n;
            let len = len as usize;
            let end = i.checked_add(len)?;
            if end > data.len() {
                return None;
            }
            if field == 1 {
                return Some(data[i..end].to_vec());
            }
            i = end;
        } else if wire == 0 {
            let (_, n) = read_varint(&data[i..]).ok()?;
            i += n;
        } else {
            return None;
        }
    }
    None
}

fn read_varint(bytes: &[u8]) -> Result<(u64, usize), String> {
    let mut result = 0u64;
    for (i, b) in bytes.iter().copied().enumerate() {
        if i >= 10 {
            return Err("varint too long".into());
        }
        result |= u64::from(b & 0x7f) << (7 * i);
        if b & 0x80 == 0 {
            return Ok((result, i + 1));
        }
    }
    Err("truncated varint".into())
}

/// Deterministic lowercase hex slug from SHA-256.
pub fn id_from_bytes(material: &[u8]) -> String {
    let digest = Sha256::digest(material);
    hex_encode(&digest[..16])
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

/// Builds a CRX3 file for tests: dummy key + zip payload.
#[cfg(test)]
pub fn build_crx3(public_key: &[u8], zip_bytes: &[u8]) -> Vec<u8> {
    let mut proof = Vec::new();
    write_len_delim(&mut proof, 1, public_key);
    write_len_delim(&mut proof, 2, b"sig");
    let mut signed = Vec::new();
    let crx_id = {
        let d = Sha256::digest(public_key);
        d[..16].to_vec()
    };
    write_len_delim(&mut signed, 1, &crx_id);
    let mut header = Vec::new();
    write_len_delim(&mut header, 2, &proof);
    write_len_delim(&mut header, 10000, &signed);

    let mut out = Vec::new();
    out.extend_from_slice(CRX_MAGIC);
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(zip_bytes);
    out
}

/// Builds a CRX2 file for tests.
#[cfg(test)]
pub fn build_crx2(public_key: &[u8], zip_bytes: &[u8]) -> Vec<u8> {
    let sig = b"signature-bytes";
    let mut out = Vec::new();
    out.extend_from_slice(CRX_MAGIC);
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(public_key.len() as u32).to_le_bytes());
    out.extend_from_slice(&(sig.len() as u32).to_le_bytes());
    out.extend_from_slice(public_key);
    out.extend_from_slice(sig);
    out.extend_from_slice(zip_bytes);
    out
}

#[cfg(test)]
fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut b = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            b |= 0x80;
        }
        out.push(b);
        if value == 0 {
            break;
        }
    }
}

#[cfg(test)]
fn write_len_delim(out: &mut Vec<u8>, field: u64, payload: &[u8]) {
    write_varint(out, (field << 3) | 2);
    write_varint(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

/// Zips a directory (used by tests to build `.xpi` fixtures).
#[cfg(test)]
pub fn zip_directory(src: &Path) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        add_dir_to_zip(&mut zip, src, src, opts)?;
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf)
}

#[cfg(test)]
fn add_dir_to_zip<W: Write + std::io::Seek>(
    zip: &mut zip::ZipWriter<W>,
    root: &Path,
    dir: &Path,
    opts: zip::write::SimpleFileOptions,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        if path.is_dir() {
            zip.add_directory(format!("{rel}/"), opts)
                .map_err(|e| e.to_string())?;
            add_dir_to_zip(zip, root, &path, opts)?;
        } else {
            zip.start_file(&rel, opts).map_err(|e| e.to_string())?;
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            zip.write_all(&bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Extracts a ZIP archive into `dest` with streaming caps and zip-slip checks.
pub fn extract_zip_hardened(zip_bytes: &[u8], dest: &Path) -> Result<(), String> {
    if zip_bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err("archive is larger than 100 MB".into());
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("invalid ZIP: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err("archive contains more than 2000 files".into());
    }
    let mut total: u64 = 0;
    let mut files: usize = 0;
    for i in 0..archive.len() {
        let file = archive.by_index(i).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        files += 1;
        if files > MAX_FILES {
            return Err("archive contains more than 2000 files".into());
        }
        reject_special_file(&file)?;
        let raw_name = file.name().map_err(|e| e.to_string())?;
        if raw_name.contains('\\') {
            return Err("archive path contains backslash".into());
        }
        let enclosed = file
            .enclosed_name()
            .ok_or_else(|| "archive entry has an unsafe path".to_string())?;
        let rel = enclosed.to_string_lossy().replace('\\', "/");
        validate_zip_relpath(&rel)?;
        let out_path = dest.join(&enclosed);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            set_unix_mode(parent, 0o700);
        }
        let declared = file.size();
        if declared > MAX_FILE_BYTES {
            return Err("archive entry is larger than 15 MB".into());
        }
        let mut limited = file.take(MAX_FILE_BYTES + 1);
        let mut written = 0u64;
        let mut out = File::create(&out_path).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 8192];
        loop {
            let n = limited.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            written += n as u64;
            if written > MAX_FILE_BYTES {
                return Err("archive entry is larger than 15 MB".into());
            }
            total = total
                .checked_add(n as u64)
                .ok_or_else(|| "extracted size overflow".to_string())?;
            if total > MAX_EXTRACTED_BYTES {
                return Err("extracted files exceed 100 MB".into());
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
        set_unix_mode(&out_path, 0o600);
    }
    set_unix_mode(dest, 0o700);
    Ok(())
}

fn set_unix_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    let _ = (path, mode);
}

fn reject_special_file<R: Read + ?Sized>(file: &zip::read::ZipFile<'_, R>) -> Result<(), String> {
    if file.is_symlink() {
        return Err("archive contains a symlink".into());
    }
    if let Some(mode) = file.unix_mode() {
        let kind = mode & 0o170000;
        if kind == 0o120000 {
            return Err("archive contains a symlink".into());
        }
        if kind == 0o010000 || kind == 0o020000 || kind == 0o060000 || kind == 0o140000 {
            return Err("archive contains a special file".into());
        }
    }
    Ok(())
}

/// Rejects zip-slip and other unsafe relative paths.
pub fn validate_zip_relpath(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("empty archive path".into());
    }
    if rel.contains('\0') {
        return Err("archive path contains NUL".into());
    }
    if rel.contains('\\') {
        return Err("archive path contains backslash".into());
    }
    if rel.starts_with('/') {
        return Err("archive path is absolute".into());
    }
    if rel.len() >= 2 && rel.as_bytes()[1] == b':' {
        return Err("archive path has a drive prefix".into());
    }
    if rel.split('/').any(|p| p == ".." || p == ".") {
        return Err("archive path contains traversal".into());
    }
    let depth = rel.split('/').filter(|p| !p.is_empty()).count();
    if depth > MAX_PATH_DEPTH {
        return Err("archive path is too deep".into());
    }
    let path = Path::new(rel);
    if path.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("archive path is not a normal relative path".into());
    }
    Ok(())
}

/// Copies an unpacked directory into `dest` with the same hardening as ZIP extract.
pub fn copy_unpacked_hardened(src: &Path, dest: &Path) -> Result<(), String> {
    let src = src
        .canonicalize()
        .map_err(|e| format!("unpacked folder: {e}"))?;
    if !src.is_dir() {
        return Err("unpacked path is not a directory".into());
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    let mut files = 0usize;
    let mut entries = 0usize;
    copy_unpacked_walk(&src, &src, dest, &mut total, &mut files, &mut entries)?;
    Ok(())
}

fn copy_unpacked_walk(
    root: &Path,
    dir: &Path,
    dest_root: &Path,
    total: &mut u64,
    files: &mut usize,
    entries: &mut usize,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        *entries += 1;
        if *entries > MAX_UNPACKED_ENTRIES {
            return Err("unpacked folder contains more than 4000 files and folders".into());
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err("unpacked folder contains a symlink".into());
        }
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        validate_zip_relpath(&rel)?;
        if meta.is_dir() {
            fs::create_dir_all(dest_root.join(&rel)).map_err(|e| e.to_string())?;
            copy_unpacked_walk(root, &path, dest_root, total, files, entries)?;
        } else if meta.is_file() {
            *files += 1;
            if *files > MAX_FILES {
                return Err("unpacked folder contains more than 2000 files".into());
            }
            if meta.len() > MAX_FILE_BYTES {
                return Err("unpacked file is larger than 15 MB".into());
            }
            *total = total
                .checked_add(meta.len())
                .ok_or_else(|| "extracted size overflow".to_string())?;
            if *total > MAX_EXTRACTED_BYTES {
                return Err("unpacked files exceed 100 MB".into());
            }
            let dest = dest_root.join(&rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::copy(&path, &dest).map_err(|e| e.to_string())?;
            set_unix_mode(&dest, 0o600);
        } else {
            return Err("unpacked folder contains a special file".into());
        }
    }
    Ok(())
}

/// Ensures every manifest-referenced file stays inside `root`.
pub fn validate_referenced_files(root: &Path, manifest: &ExtensionManifest) -> Result<(), String> {
    let root_canon = root.canonicalize().map_err(|e| e.to_string())?;
    let mut refs: Vec<&str> = Vec::new();
    if let Some(p) = manifest.action_popup.as_deref() {
        refs.push(p);
    }
    if let Some(p) = manifest.action_default_icon.as_deref() {
        refs.push(p);
    }
    for (_, p) in &manifest.icons {
        refs.push(p);
    }
    for cs in &manifest.content_scripts {
        for p in cs.js.iter().chain(cs.css.iter()) {
            refs.push(p);
        }
    }
    for rel in refs {
        if !is_safe_extension_relpath(rel) {
            return Err(format!("manifest path is unsafe: {rel}"));
        }
        let full = root.join(rel);
        let canon = full
            .canonicalize()
            .map_err(|_| format!("manifest references missing file: {rel}"))?;
        if !canon.starts_with(&root_canon) || !canon.is_file() {
            return Err(format!("manifest path escapes the extension root: {rel}"));
        }
    }
    Ok(())
}

/// Creates a 0700 directory.
pub fn mkdir_private(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

/// Reads a file only if it stays inside `root`.
pub fn read_inside(root: &Path, rel: &str) -> Result<Vec<u8>, String> {
    if !is_safe_extension_relpath(rel) {
        return Err("unsafe extension path".into());
    }
    let full = root.join(rel);
    let canon = full.canonicalize().map_err(|e| e.to_string())?;
    let root_canon = root.canonicalize().map_err(|e| e.to_string())?;
    if !canon.starts_with(&root_canon) || !canon.is_file() {
        return Err("path escapes extension root".into());
    }
    let meta = fs::metadata(&canon).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err("file too large".into());
    }
    fs::read(&canon).map_err(|e| e.to_string())
}

pub fn load_and_validate_manifest(dir: &Path) -> Result<ExtensionManifest, String> {
    let manifest = load_manifest(dir)?;
    validate_referenced_files(dir, &manifest)?;
    Ok(manifest)
}

pub fn unique_staging_dir(installed_root: &Path) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    installed_root.join(format!(".staging-{}-{nanos}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn sample_zip() -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(br#"{"manifest_version":3,"name":"T","version":"1"}"#)
                .unwrap();
            zip.finish().unwrap();
        }
        buf
    }

    #[test]
    fn parses_crx2_and_crx3() {
        let zip = sample_zip();
        let crx2 = build_crx2(b"public-key-bytes", &zip);
        let info = parse_crx(&crx2).unwrap();
        assert_eq!(info.version, 2);
        assert_eq!(&crx2[info.zip_offset..], zip.as_slice());
        assert_eq!(info.public_key, b"public-key-bytes");

        let crx3 = build_crx3(b"another-public-key", &zip);
        let info = parse_crx(&crx3).unwrap();
        assert_eq!(info.version, 3);
        assert_eq!(&crx3[info.zip_offset..], zip.as_slice());
        assert_eq!(info.public_key, b"another-public-key");
    }

    #[test]
    fn rejects_bad_crx_magic_and_overflow() {
        assert!(parse_crx(b"XXXX............").is_err());
        let mut bad = build_crx3(b"k", &sample_zip());
        bad[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_crx(&bad).is_err());
    }

    #[test]
    fn extracts_zip_and_rejects_zip_slip() {
        let dest = std::env::temp_dir().join(format!("oxide-zip-ok-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        extract_zip_hardened(&sample_zip(), &dest).unwrap();
        assert!(dest.join("manifest.json").is_file());
        let _ = fs::remove_dir_all(&dest);

        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("../evil.txt", opts).unwrap();
            zip.write_all(b"nope").unwrap();
            zip.finish().unwrap();
        }
        let dest = std::env::temp_dir().join(format!("oxide-zip-slip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        assert!(extract_zip_hardened(&buf, &dest).is_err());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn rejects_symlink_entries() {
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .system(zip::System::Unix)
                .external_attributes(0o120777 << 16);
            zip.start_file("link", opts).unwrap();
            zip.write_all(b"target").unwrap();
            zip.finish().unwrap();
        }
        let dest = std::env::temp_dir().join(format!("oxide-zip-sym-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        let err = extract_zip_hardened(&buf, &dest).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn rejects_zip_bomb_declared_size() {
        // A file whose uncompressed size exceeds the per-file cap.
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("big.bin", opts).unwrap();
            let chunk = vec![0u8; 1024 * 1024];
            for _ in 0..16 {
                zip.write_all(&chunk).unwrap();
            }
            zip.finish().unwrap();
        }
        let dest = std::env::temp_dir().join(format!("oxide-zip-bomb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        assert!(extract_zip_hardened(&buf, &dest).is_err());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn fixture_crx_and_xpi_parse() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/extensions");
        let crx = std::fs::read(root.join("chrome-mv3-sample.crx")).unwrap();
        let info = parse_crx(&crx).unwrap();
        assert_eq!(info.version, 3);
        assert!(info.zip_offset < crx.len());
        let dest = std::env::temp_dir().join(format!("oxide-fix-crx-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        extract_zip_hardened(&crx[info.zip_offset..], &dest).unwrap();
        assert!(dest.join("manifest.json").is_file());
        let _ = fs::remove_dir_all(&dest);

        let xpi = std::fs::read(root.join("firefox-sample.xpi")).unwrap();
        let dest = std::env::temp_dir().join(format!("oxide-fix-xpi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        extract_zip_hardened(&xpi, &dest).unwrap();
        assert!(dest.join("manifest.json").is_file());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn deterministic_ids() {
        assert_eq!(id_from_bytes(b"abc"), id_from_bytes(b"abc"));
        assert_ne!(id_from_bytes(b"abc"), id_from_bytes(b"abd"));
        assert!(id_from_bytes(b"abc").chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(id_from_bytes(b"abc").len(), 32);
    }

    #[test]
    fn rejects_backslash_zip_names() {
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("foo\\bar.txt", opts).unwrap();
            zip.write_all(b"nope").unwrap();
            zip.finish().unwrap();
        }
        let dest = std::env::temp_dir().join(format!("oxide-zip-bslash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        assert!(extract_zip_hardened(&buf, &dest).is_err());
        let _ = fs::remove_dir_all(&dest);
    }

    #[cfg(unix)]
    #[test]
    fn extracted_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dest = std::env::temp_dir().join(format!("oxide-zip-mode-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        extract_zip_hardened(&sample_zip(), &dest).unwrap();
        let mode = fs::metadata(dest.join("manifest.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn validate_paths() {
        assert!(validate_zip_relpath("ok/file.js").is_ok());
        assert!(validate_zip_relpath("../x").is_err());
        assert!(validate_zip_relpath("/abs").is_err());
        assert!(validate_zip_relpath("a\\b").is_err());
        assert!(validate_zip_relpath("C:/windows").is_err());
        assert!(validate_zip_relpath("a\0b").is_err());
    }
}

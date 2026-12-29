//! Cryptographic signature and SHA-256 verification for Oxide updates.
//!
//! Uses Ed25519 via `ed25519-dalek` with strict verification (`verify_strict`),
//! matching detached `.sig` files produced by `openssl pkeyutl -sign -rawin`.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

/// Decodes a base64-encoded 32-byte Ed25519 public key.
pub fn decode_public_key(pubkey_b64: &str) -> Result<VerifyingKey, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("invalid update public key base64: {e}"))?;
    let key_bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| "update public key must be 32 bytes".to_string())?;
    VerifyingKey::from_bytes(&key_bytes)
        .map_err(|e| format!("invalid Ed25519 public key: {e}"))
}

/// Decodes a detached Ed25519 signature.
///
/// Accepts either raw 64-byte signatures or base64-encoded 64-byte signatures
/// (with optional surrounding whitespace/newlines).
pub fn decode_signature(sig_bytes: &[u8]) -> Result<Signature, String> {
    if sig_bytes.len() == 64 {
        let arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| "signature must be 64 bytes".to_string())?;
        return Ok(Signature::from_bytes(&arr));
    }
    let text = std::str::from_utf8(sig_bytes)
        .map_err(|_| "signature is neither 64 raw bytes nor valid UTF-8 base64".to_string())?;
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .map_err(|e| format!("invalid base64 signature: {e}"))?;
    let arr: [u8; 64] = decoded
        .try_into()
        .map_err(|_| "decoded Ed25519 signature must be 64 bytes".to_string())?;
    Ok(Signature::from_bytes(&arr))
}

/// Verifies an Ed25519 signature over `data` using strict verification.
pub fn verify_signature(data: &[u8], sig_bytes: &[u8], pubkey_b64: &str) -> Result<(), String> {
    let key = decode_public_key(pubkey_b64)?;
    let sig = decode_signature(sig_bytes)?;
    key.verify_strict(data, &sig)
        .map_err(|_| "update signature verification failed".to_string())
}

/// Computes lowercase hex SHA-256 of an in-memory buffer.
#[cfg_attr(not(test), allow(dead_code))]
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_lower(&digest)
}

/// Computes lowercase hex SHA-256 of a file by streaming it in chunks.
pub fn sha256_file(path: &Path) -> Result<String, io::Error> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

/// Verifies that `actual_hex` matches `expected_hex` (case-insensitive, 64 hex chars).
pub fn verify_sha256(actual_hex: &str, expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    let actual = actual_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected SHA-256 is not a valid 64-character hex string".to_string());
    }
    if actual.len() != 64 {
        return Err("computed SHA-256 has invalid length".to_string());
    }
    // Constant-time byte equality.
    let mut diff = 0u8;
    for (a, b) in actual.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err(format!(
            "SHA-256 mismatch (expected {expected}, got {actual})"
        ));
    }
    Ok(())
}

/// Verifies both the SHA-256 digest and the Ed25519 signature of a downloaded
/// update artifact file on disk.
pub fn verify_artifact_file(
    artifact_path: &Path,
    sig_bytes: &[u8],
    expected_sha256: &str,
    pubkey_b64: &str,
) -> Result<(), String> {
    let actual_sha = sha256_file(artifact_path)
        .map_err(|e| format!("could not hash downloaded update: {e}"))?;
    verify_sha256(&actual_sha, expected_sha256)?;
    let bytes = std::fs::read(artifact_path)
        .map_err(|e| format!("could not read downloaded update for signature check: {e}"))?;
    verify_signature(&bytes, sig_bytes, pubkey_b64)
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Verifies both the SHA-256 digest and the Ed25519 signature of update
/// artifact bytes already read into memory.
pub fn verify_artifact_bytes(
    bytes: &[u8],
    sig_bytes: &[u8],
    expected_sha256: &str,
    pubkey_b64: &str,
) -> Result<(), String> {
    let actual_sha = sha256_hex(bytes);
    verify_sha256(&actual_sha, expected_sha256)?;
    verify_signature(bytes, sig_bytes, pubkey_b64)
}

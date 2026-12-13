//! Oxide Crypto — Cryptographic primitives for vault, sync, and security

pub mod encryption;
pub mod key_derivation;
pub mod key_exchange;
pub mod mnemonic;
pub mod hash;
pub mod secure_memory;

pub use encryption::{encrypt, decrypt, EncryptedData};
pub use key_derivation::{derive_key, derive_key_argon2, KeyDerivationParams};
pub use key_exchange::{generate_keypair, KeyPair, PublicKey, PrivateKey, shared_secret};
pub use mnemonic::{generate_mnemonic, mnemonic_to_seed, Mnemonic};
pub use hash::{hash_password, verify_password, HashParams};

use oxide_core::{OxideError, OxideResult};
use chacha20poly1305::{ChaCha20Poly1305, KeyInit, aead::{Aead, OsRng, Payload, generic_array::GenericArray}};
use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash::{SaltString, rand_core::OsRng as ArgonRng}};
use x25519_dalek::{StaticSecret, PublicKey as X25519PublicKey};
use zeroize::Zeroize;
use rand::RngCore;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};

/// Encrypt data with XChaCha20-Poly1305
pub fn encrypt(key: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> OxideResult<EncryptedData> {
    let cipher = ChaCha20Poly1305::new(GenericArray::from_slice(key));
    let nonce = GenericArray::from_slice(&rand::rng().gen::<[u8; 24]>());
    
    let ciphertext = cipher.encrypt(nonce, Payload { msg: plaintext, aad })
        .map_err(|e| OxideError::Crypto(format!("Encryption failed: {}", e)))?;
    
    Ok(EncryptedData {
        nonce: nonce.to_vec(),
        ciphertext,
        aad: aad.to_vec(),
    })
}

/// Decrypt data with XChaCha20-Poly1305
pub fn decrypt(key: &[u8; 32], encrypted: &EncryptedData) -> OxideResult<Vec<u8>> {
    let cipher = ChaCha20Poly1305::new(GenericArray::from_slice(key));
    let nonce = GenericArray::from_slice(&encrypted.nonce);
    
    let plaintext = cipher.decrypt(
        GenericArray::from_slice(&encrypted.nonce),
        Payload { msg: &encrypted.ciphertext, aad: &encrypted.aad }
    ).map_err(|e| OxideError::Crypto(format!("Decryption failed: {}", e)))?;
    
    Ok(plaintext)
}

/// Encrypted data container
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EncryptedData {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
    pub aad: Vec<u8>,
}

impl EncryptedData {
    pub fn to_base64(&self) -> String {
        let mut combined = Vec::new();
        combined.extend(&self.nonce);
        combined.extend(&self.ciphertext);
        BASE64.encode(&combined)
    }
    
    pub fn from_base64(s: &str) -> OxideResult<Self> {
        let data = BASE64.decode(s)
            .map_err(|e| OxideError::Crypto(format!("Base64 decode failed: {}", e)))?;
        
        if data.len() < 24 {
            return Err(OxideError::Crypto("Invalid encrypted data".into()));
        }
        
        Ok(Self {
            nonce: data[..24].to_vec(),
            ciphertext: data[24..].to_vec(),
            aad: Vec::new(),
        })
    }
}

/// Derive key using Argon2id
pub fn derive_key_argon2(password: &str, salt: &[u8], params: &KeyDerivationParams) -> OxideResult<[u8; 32]> {
    let mut key = [0u8; 32];
    let argon2 = Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        params.into(),
    );
    
    argon2.hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| OxideError::Crypto(format!("Key derivation failed: {}", e)))?;
    
    Ok(key)
}

/// Key derivation parameters
#[derive(Debug, Clone, Copy)]
pub struct KeyDerivationParams {
    pub memory_cost: u32,      // KB
    pub time_cost: u32,        // iterations
    pub parallelism: u32,      // threads
}

impl Default for KeyDerivationParams {
    fn default() -> Self {
        Self {
            memory_cost: 19456,  // 19 MB
            time_cost: 2,
            parallelism: 1,
        }
    }
}

impl From<&KeyDerivationParams> for argon2::Params {
    fn from(params: &KeyDerivationParams) -> Self {
        argon2::Params::new(params.memory_cost, params.time_cost, params.parallelism, Some(32))
            .expect("Valid Argon2 params")
    }
}

/// Generate X25519 keypair
pub fn generate_keypair() -> OxideResult<KeyPair> {
    let private = StaticSecret::random_from_rng(rand::rng());
    let public = X25519PublicKey::from(&private);
    
    Ok(KeyPair {
        private: PrivateKey(private.to_bytes()),
        public: PublicKey(public.to_bytes()),
    })
}

/// Compute shared secret
pub fn shared_secret(private: &PrivateKey, peer_public: &PublicKey) -> OxideResult<[u8; 32]> {
    let private_key = StaticSecret::from(private.0);
    let peer_public_key = X25519PublicKey::from(peer_public.0);
    let shared = private_key.diffie_hellman(&peer_public_key);
    Ok(shared.to_bytes())
}

/// Key pair container
#[derive(Debug, Clone, Zeroize)]
pub struct KeyPair {
    pub private: PrivateKey,
    pub public: PublicKey,
}

/// Private key wrapper
#[derive(Debug, Clone, Zeroize)]
pub struct PrivateKey(pub [u8; 32]);

/// Public key wrapper
#[derive(Debug, Clone)]
pub struct PublicKey(pub [u8; 32]);

/// Generate BIP39 mnemonic
pub fn generate_mnemonic(word_count: usize) -> OxideResult<Mnemonic> {
    let entropy_bits = match word_count {
        12 => 128,
        15 => 160,
        18 => 192,
        21 => 224,
        24 => 256,
        _ => return Err(OxideError::Crypto("Invalid word count".into())),
    };
    
    let mut entropy = vec![0u8; word_count / 32 * 4];
    rand::rng().fill_bytes(&mut entropy);
    
    let mnemonic = bip39::Mnemonic::from_entropy(&entropy, bip39::Language::English)
        .map_err(|e| OxideError::Crypto(format!("Mnemonic generation failed: {}", e)))?;
    
    Ok(Mnemonic(mnemonic.to_string()))
}

/// Convert mnemonic to seed
pub fn mnemonic_to_seed(mnemonic: &Mnemonic, passphrase: Option<&str>) -> OxideResult<[u8; 64]> {
    let seed = bip39::Mnemonic::parse(&mnemonic.0)
        .map_err(|e| OxideError::Crypto(format!("Mnemonic parse failed: {}", e)))?
        .to_seed(passphrase.unwrap_or(""));
    
    let mut seed_bytes = [0u8; 64];
    seed_bytes.copy_from_slice(&seed[..64]);
    Ok(seed_bytes)
}

/// Mnemonic wrapper
#[derive(Debug, Clone, Zeroize)]
pub struct Mnemonic(pub String);

/// Hash password with Argon2id
pub fn hash_password(password: &str) -> OxideResult<String> {
    let salt = SaltString::generate(&mut ArgonRng);
    let argon2 = Argon2::default();
    let hash = argon2.hash_password(password.as_bytes(), &salt)
        .map_err(|e| OxideError::Crypto(format!("Password hashing failed: {}", e)))?;
    Ok(hash.to_string())
}

/// Verify password against hash
pub fn verify_password(password: &str, hash: &str) -> OxideResult<bool> {
    let hash = argon2::password_hash::PasswordHashString::new(hash)
        .map_err(|e| OxideError::Crypto(format!("Invalid hash: {}", e)))?;
    
    let argon2 = Argon2::default();
    Ok(argon2.verify_password(password.as_bytes(), &hash).is_ok())
}

/// Hash parameters
#[derive(Debug, Clone, Copy)]
pub struct HashParams {
    pub memory_cost: u32,
    pub time_cost: u32,
    pub parallelism: u32,
}

impl Default for HashParams {
    fn default() -> Self {
        Self {
            memory_cost: 19456,
            time_cost: 2,
            parallelism: 1,
        }
    }
}
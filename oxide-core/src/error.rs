//! Error types for Oxide

use thiserror::Error;
use anyhow;

pub type OxideResult<T> = Result<T, OxideError>;

#[derive(Error, Debug)]
pub enum OxideError {
    #[error("Configuration error: {0}")]
    Config(String),

    #[error("Engine error: {0}")]
    Engine(String),

    #[error("IPC error: {0}")]
    Ipc(String),

    #[error("Window error: {0}")]
    Window(String),

    #[error("Tab error: {0}")]
    Tab(String),

    #[error("Navigation error: {0}")]
    Navigation(String),

    #[error("Script error: {0}")]
    Script(String),

    #[error("AI error: {0}")]
    Ai(String),

    #[error("Agent error: {0}")]
    Agent(String),

    #[error("Privacy error: {0}")]
    Privacy(String),

    #[error("Vault error: {0}")]
    Vault(String),

    #[error("Sync error: {0}")]
    Sync(String),

    #[error("Crypto error: {0}")]
    Crypto(String),

    #[error("Extension error: {0}")]
    Extension(String),

    #[error("Theme error: {0}")]
    Theme(String),

    #[error("Resource error: {0}")]
    Resource(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("TOML error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("Toml serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("Keyring error: {0}")]
    Keyring(#[from] keyring::Error),

    #[error("Hotkey error: {0}")]
    Hotkey(#[from] global_hotkey::Error),

    #[error("SQL error: {0}")]
    Sql(#[from] sqlx::Error),

    #[error("Argon2 error: {0}")]
    Argon2(String),

    #[error("X25519 error: {0}")]
    X25519(String),

    #[error("BIP39 error: {0}")]
    Bip39(#[from] bip39::Error),

    #[error("Webauthn error: {0}")]
    Webauthn(String),

    #[error("Adblock error: {0}")]
    Adblock(String),

    #[error("HTTP error: {0}")]
    Http(#[from] http::Error),

    #[error("UUID error: {0}")]
    Uuid(#[from] uuid::Error),

    #[error("ULID error: {0}")]
    Ulid(String),

    #[error("Other: {0}")]
    Other(String),
}

impl From<anyhow::Error> for OxideError {
    fn from(err: anyhow::Error) -> Self {
        OxideError::Other(err.to_string())
    }
}

impl From<argon2::Error> for OxideError {
    fn from(err: argon2::Error) -> Self {
        OxideError::Argon2(err.to_string())
    }
}

// Note: x25519_dalek, webauthn_rs, adblock, ulid don't have public Error types
// Errors from these crates are handled as strings in the calling code
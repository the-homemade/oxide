//! Branding constants.
//!
//! The product name lives here (and in `assets/logo.svg`) only, so the browser can be
//! renamed later without touching the rest of the code. The UI receives these values
//! from Rust in the `ChromeEvent::Init` event.

/// Display name of the browser, used in window titles and the About section.
pub const BRAND_NAME: &str = "Oxide";

/// Lowercase wordmark shown on the New Tab page.
pub const BRAND_WORDMARK: &str = "oxide";

/// Small brand tag rendered next to the wordmark.
pub const BRAND_TAG: &str = "{th}";

/// Font family used to render [`BRAND_TAG`] (bundled in `assets/fonts/VCR_OSD_Mono.ttf`).
pub const BRAND_TAG_FONT: &str = "VCR OSD Mono";

/// Path of the logo asset, relative to the project / install root.
#[allow(dead_code)]
pub const BRAND_LOGO_ASSET: &str = "assets/logo.svg";

/// Custom URL scheme used for the internal UI (`oxide://...`).
pub const SCHEME: &str = "oxide";

/// Application identifier used for config/data directories.
pub const APP_DIR_NAME: &str = "oxide-browser";

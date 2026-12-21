//! Shareable Oxide themes (`.tob` files) and the on-disk custom-theme catalog.
//!
//! A `.tob` file is JSON with a `.tob` extension:
//!
//! ```json
//! {
//!   "format": "oxide-theme",
//!   "version": 1,
//!   "id": "warm-autumn",
//!   "name": "Warm Autumn",
//!   "author": "Oxide",
//!   "description": "Default dark warm autumn palette.",
//!   "colors": {
//!     "bg": "#1E1510",
//!     "surface": "#2A1D14",
//!     "surface_2": "#3A2A1D",
//!     "deep": "#150E0A",
//!     "border": "#54402E",
//!     "text": "#F4E8D8",
//!     "muted": "#BFA98F",
//!     "accent": "#EE8434",
//!     "accent_2": "#D4A24C",
//!     "olive": "#8FA84B"
//!   }
//! }
//! ```
//!
//! Every color is validated as `#RRGGBB` (3-digit `#RGB` is expanded). Names and
//! other metadata are length-capped. Unknown fields are rejected so a theme file
//! cannot smuggle CSS or HTML into the chrome.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::downloads::unique_path;

/// `.tob` format identifier.
pub const TOB_FORMAT: &str = "oxide-theme";
/// Current `.tob` schema version.
pub const TOB_VERSION: u32 = 1;
/// Maximum accepted `.tob` file size.
pub const MAX_TOB_BYTES: usize = 32 * 1024;
/// Longest theme name.
pub const MAX_NAME_LEN: usize = 64;
/// Longest author string.
pub const MAX_AUTHOR_LEN: usize = 64;
/// Longest description.
pub const MAX_DESCRIPTION_LEN: usize = 280;
/// Longest theme id / slug.
pub const MAX_ID_LEN: usize = 48;
/// Default built-in theme id.
pub const DEFAULT_THEME_ID: &str = "warm-autumn";
/// Directory name under the Oxide config directory.
pub const THEMES_DIR_NAME: &str = "themes";
/// Maximum number of custom `.tob` files loaded from disk.
pub const MAX_CUSTOM_THEMES: usize = 200;

/// Errors produced while parsing, validating, or storing themes.
#[derive(Debug)]
pub enum ThemeError {
    Io(io::Error),
    Invalid(String),
    NotFound(String),
    BuiltinImmutable(String),
    PrivateBlocked,
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThemeError::Io(e) => write!(f, "theme I/O error: {e}"),
            ThemeError::Invalid(e) => write!(f, "{e}"),
            ThemeError::NotFound(id) => write!(f, "theme not found: {id}"),
            ThemeError::BuiltinImmutable(id) => {
                write!(f, "built-in theme cannot be modified: {id}")
            }
            ThemeError::PrivateBlocked => {
                write!(f, "custom themes cannot be changed in a private window")
            }
        }
    }
}

impl std::error::Error for ThemeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ThemeError::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for ThemeError {
    fn from(e: io::Error) -> Self {
        ThemeError::Io(e)
    }
}

/// The ten chrome CSS tokens stored in a theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeColors {
    pub bg: String,
    pub surface: String,
    pub surface_2: String,
    pub deep: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub accent_2: String,
    pub olive: String,
}

impl ThemeColors {
    /// CSS custom-property names matching `ui/styles.css`.
    pub const TOKENS: [&'static str; 10] = [
        "bg",
        "surface",
        "surface_2",
        "deep",
        "border",
        "text",
        "muted",
        "accent",
        "accent_2",
        "olive",
    ];

    fn values_mut(&mut self) -> [&mut String; 10] {
        [
            &mut self.bg,
            &mut self.surface,
            &mut self.surface_2,
            &mut self.deep,
            &mut self.border,
            &mut self.text,
            &mut self.muted,
            &mut self.accent,
            &mut self.accent_2,
            &mut self.olive,
        ]
    }

    /// Validates and normalizes every color to `#RRGGBB`.
    pub fn normalize(&mut self) -> Result<(), ThemeError> {
        for (token, value) in Self::TOKENS.iter().zip(self.values_mut()) {
            *value = normalize_hex_color(value).map_err(|e| {
                ThemeError::Invalid(format!("invalid {token} color: {e}"))
            })?;
        }
        Ok(())
    }
}

/// Default native background matching Warm Autumn `--bg` (`#1E1510`).
pub const DEFAULT_BG_RGBA: (u8, u8, u8, u8) = (0x1E, 0x15, 0x10, 0xFF);

/// Parses `#RRGGBB` into an opaque RGBA tuple for native window/webview backgrounds.
pub fn hex_to_rgba(hex: &str) -> Option<(u8, u8, u8, u8)> {
    let normalized = normalize_hex_color(hex).ok()?;
    let n = u32::from_str_radix(normalized.trim_start_matches('#'), 16).ok()?;
    Some((
        ((n >> 16) & 0xff) as u8,
        ((n >> 8) & 0xff) as u8,
        (n & 0xff) as u8,
        0xFF,
    ))
}

/// Native background color for a theme's `--bg`, falling back to Warm Autumn.
pub fn theme_bg_rgba(theme: &Theme) -> (u8, u8, u8, u8) {
    hex_to_rgba(&theme.colors.bg).unwrap_or(DEFAULT_BG_RGBA)
}

/// A complete, validated theme (built-in or custom).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub format: String,
    pub version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub colors: ThemeColors,
    /// True for themes shipped with Oxide; never persisted as a custom `.tob`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub builtin: bool,
}

impl Theme {
    /// Serializes this theme as pretty JSON with a trailing newline.
    pub fn to_tob_string(&self) -> Result<String, ThemeError> {
        let mut file = self.clone();
        file.builtin = false;
        let mut text = serde_json::to_string_pretty(&file)
            .map_err(|e| ThemeError::Invalid(e.to_string()))?;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Ok(text)
    }
}

/// Payload accepted when saving a custom theme from the chrome editor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeDraft {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub colors: ThemeColors,
}

/// Catalog snapshot sent to the chrome UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThemeCatalog {
    pub themes: Vec<Theme>,
    pub active: String,
    pub private: bool,
    pub can_edit: bool,
}

/// Built-in presets. Warm Autumn is first and is the default.
pub fn builtin_themes() -> Vec<Theme> {
    vec![
        builtin(
            "warm-autumn",
            "Warm Autumn",
            "Default dark warm autumn palette.",
            ThemeColors {
                bg: "#1E1510".into(),
                surface: "#2A1D14".into(),
                surface_2: "#3A2A1D".into(),
                deep: "#150E0A".into(),
                border: "#54402E".into(),
                text: "#F4E8D8".into(),
                muted: "#BFA98F".into(),
                accent: "#EE8434".into(),
                accent_2: "#D4A24C".into(),
                olive: "#8FA84B".into(),
            },
        ),
        builtin(
            "midnight-slate",
            "Midnight Slate",
            "Cool blue-gray dark theme with high-contrast text.",
            ThemeColors {
                bg: "#12161C".into(),
                surface: "#1B222C".into(),
                surface_2: "#273140".into(),
                deep: "#0C1015".into(),
                border: "#3A4658".into(),
                text: "#E8EEF6".into(),
                muted: "#9AABBE".into(),
                accent: "#6EA8D8".into(),
                accent_2: "#8BB8C9".into(),
                olive: "#7BA38A".into(),
            },
        ),
        builtin(
            "forest-moss",
            "Forest Moss",
            "Deep woodland greens with a moss accent.",
            ThemeColors {
                bg: "#12180F".into(),
                surface: "#1C2618".into(),
                surface_2: "#2A3822".into(),
                deep: "#0C100A".into(),
                border: "#3E5234".into(),
                text: "#E8F0DC".into(),
                muted: "#A8B894".into(),
                accent: "#8FBF5A".into(),
                accent_2: "#C4B06A".into(),
                olive: "#6F9A4A".into(),
            },
        ),
        builtin(
            "ember-rose",
            "Ember Rose",
            "Warm dusk reds with a rose-gold highlight.",
            ThemeColors {
                bg: "#1A1214".into(),
                surface: "#2A1A1E".into(),
                surface_2: "#3A242A".into(),
                deep: "#120C0E".into(),
                border: "#5A3840".into(),
                text: "#F6E6E4".into(),
                muted: "#C4A09A".into(),
                accent: "#E06A6A".into(),
                accent_2: "#D4A07A".into(),
                olive: "#A3A86A".into(),
            },
        ),
        builtin(
            "nordic-dusk",
            "Nordic Dusk",
            "Muted violet dusk with readable cool text.",
            ThemeColors {
                bg: "#16141C".into(),
                surface: "#221F2C".into(),
                surface_2: "#2E2A3C".into(),
                deep: "#0E0C14".into(),
                border: "#45405A".into(),
                text: "#EDE8F4".into(),
                muted: "#B0A8C0".into(),
                accent: "#9B8AD4".into(),
                accent_2: "#C4A0D4".into(),
                olive: "#7A9E9A".into(),
            },
        ),
        builtin(
            "parchment-light",
            "Parchment Light",
            "Warm paper light theme with dark ink text.",
            ThemeColors {
                bg: "#F4EDE0".into(),
                surface: "#EBE1D0".into(),
                surface_2: "#DFD2BC".into(),
                deep: "#E4D8C4".into(),
                border: "#C4B49A".into(),
                text: "#2A2118".into(),
                muted: "#6E5E4C".into(),
                accent: "#C45C26".into(),
                accent_2: "#8A6A28".into(),
                olive: "#5A7A32".into(),
            },
        ),
    ]
}

fn builtin(id: &str, name: &str, description: &str, colors: ThemeColors) -> Theme {
    Theme {
        format: TOB_FORMAT.into(),
        version: TOB_VERSION,
        id: id.into(),
        name: name.into(),
        author: "Oxide".into(),
        description: description.into(),
        colors,
        builtin: true,
    }
}

/// True if `id` names a built-in preset.
pub fn is_builtin_id(id: &str) -> bool {
    builtin_themes().iter().any(|t| t.id == id)
}

/// Looks up a built-in theme by id.
pub fn builtin_by_id(id: &str) -> Option<Theme> {
    builtin_themes().into_iter().find(|t| t.id == id)
}

/// Default Warm Autumn theme.
pub fn default_theme() -> Theme {
    builtin_by_id(DEFAULT_THEME_ID).expect("warm-autumn builtin")
}

/// Validates `#RGB` / `#RRGGBB` and returns uppercase `#RRGGBB`.
pub fn normalize_hex_color(input: &str) -> Result<String, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("empty color".into());
    }
    if s.chars().any(|c| c.is_control() || c == ';' || c == '{' || c == '}' || c == '<' || c == '>') {
        return Err("color contains illegal characters".into());
    }
    let hex = s.strip_prefix('#').ok_or_else(|| "color must start with #".to_string())?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("color must be hexadecimal".into());
    }
    let expanded = match hex.len() {
        3 => {
            let mut out = String::with_capacity(6);
            for c in hex.chars() {
                out.push(c);
                out.push(c);
            }
            out
        }
        6 => hex.to_string(),
        _ => return Err("color must be #RGB or #RRGGBB".into()),
    };
    Ok(format!("#{}", expanded.to_ascii_uppercase()))
}

/// Derives a filesystem-safe slug from a theme name or id.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in input.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
        if out.len() >= MAX_ID_LEN {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "theme".into()
    } else {
        out
    }
}

/// Windows reserved device stems that must never become theme filenames.
pub fn is_windows_reserved_stem(id: &str) -> bool {
    matches!(
        id,
        "con" | "prn" | "aux" | "nul"
            | "com1" | "com2" | "com3" | "com4" | "com5" | "com6" | "com7" | "com8" | "com9"
            | "lpt1" | "lpt2" | "lpt3" | "lpt4" | "lpt5" | "lpt6" | "lpt7" | "lpt8" | "lpt9"
    )
}

/// True if `id` is a safe slug (`[a-z0-9-]`, no leading/trailing dash).
pub fn is_safe_id(id: &str) -> bool {
    if id.is_empty() || id.len() > MAX_ID_LEN {
        return false;
    }
    if id.starts_with('-') || id.ends_with('-') {
        return false;
    }
    if is_windows_reserved_stem(id) {
        return false;
    }
    id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.contains("--")
}

fn reject_controls(name: &str, s: &str) -> Result<(), ThemeError> {
    if s.contains('\0') || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(ThemeError::Invalid(format!("{name} contains control characters")));
    }
    Ok(())
}

fn normalize_meta(name: &str, value: &str, max: usize, required: bool) -> Result<String, ThemeError> {
    reject_controls(name, value)?;
    let trimmed = value.trim();
    if required && trimmed.is_empty() {
        return Err(ThemeError::Invalid(format!("{name} is empty")));
    }
    if trimmed.chars().count() > max {
        return Err(ThemeError::Invalid(format!("{name} is too long")));
    }
    Ok(trimmed.to_string())
}

/// Parses and validates a `.tob` document. `raw` is the file contents.
pub fn parse_tob(raw: &str) -> Result<Theme, ThemeError> {
    if raw.len() > MAX_TOB_BYTES {
        return Err(ThemeError::Invalid(format!(
            "theme file is too large ({} bytes, max {MAX_TOB_BYTES})",
            raw.len()
        )));
    }
    if raw.contains('\0') {
        return Err(ThemeError::Invalid("theme file contains NUL".into()));
    }
    let mut theme: Theme = serde_json::from_str(raw)
        .map_err(|e| ThemeError::Invalid(format!("invalid .tob JSON: {e}")))?;
    theme.builtin = false;
    validate_theme(&mut theme)?;
    Ok(theme)
}

/// Validates and normalizes a theme in place.
pub fn validate_theme(theme: &mut Theme) -> Result<(), ThemeError> {
    if theme.format != TOB_FORMAT {
        return Err(ThemeError::Invalid(format!(
            "unsupported theme format: {}",
            theme.format
        )));
    }
    if theme.version != TOB_VERSION {
        return Err(ThemeError::Invalid(format!(
            "unsupported theme version: {}",
            theme.version
        )));
    }
    theme.name = normalize_meta("name", &theme.name, MAX_NAME_LEN, true)?;
    theme.author = normalize_meta("author", &theme.author, MAX_AUTHOR_LEN, false)?;
    theme.description = normalize_meta("description", &theme.description, MAX_DESCRIPTION_LEN, false)?;
    if theme.id.trim().is_empty() {
        theme.id = slugify(&theme.name);
    } else {
        let slug = slugify(&theme.id);
        if !is_safe_id(&slug) {
            return Err(ThemeError::Invalid("invalid theme id".into()));
        }
        theme.id = slug;
    }
    if !is_safe_id(&theme.id) {
        return Err(ThemeError::Invalid("invalid theme id".into()));
    }
    theme.colors.normalize()?;
    theme.format = TOB_FORMAT.into();
    theme.version = TOB_VERSION;
    Ok(())
}

/// Builds a validated theme from an editor draft.
pub fn theme_from_draft(draft: ThemeDraft) -> Result<Theme, ThemeError> {
    let mut theme = Theme {
        format: TOB_FORMAT.into(),
        version: TOB_VERSION,
        id: draft.id.unwrap_or_default(),
        name: draft.name,
        author: draft.author,
        description: draft.description,
        colors: draft.colors,
        builtin: false,
    };
    validate_theme(&mut theme)?;
    Ok(theme)
}

/// A custom theme loaded from disk, with the source file it came from.
#[derive(Debug, Clone)]
struct LoadedCustom {
    theme: Theme,
    path: PathBuf,
}

/// In-memory catalog of built-in + custom themes.
#[derive(Debug, Clone)]
pub struct ThemeStore {
    dir: PathBuf,
    custom: Vec<LoadedCustom>,
    writable: bool,
}

impl ThemeStore {
    /// Loads custom themes from `dir`, creating it when missing.
    pub fn load(dir: PathBuf) -> Self {
        Self::open(dir, true)
    }

    /// Loads themes without creating `<config>/themes` (private startup).
    pub fn load_readonly(dir: PathBuf) -> Self {
        Self::open(dir, false)
    }

    fn open(dir: PathBuf, writable: bool) -> Self {
        let mut store = Self { dir, custom: Vec::new(), writable };
        if writable {
            if let Err(e) = store.ensure_dir() {
                tracing::warn!(error = %e, "could not create themes directory");
            }
        }
        store.reload();
        store
    }

    /// Creates the themes directory and allows later writes.
    pub fn enable_persistence(&mut self) {
        self.writable = true;
        if let Err(e) = self.ensure_dir() {
            tracing::warn!(error = %e, "could not create themes directory");
        }
        self.reload();
    }

    fn ensure_dir(&self) -> Result<(), ThemeError> {
        if !self.writable {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        harden_dir(&self.dir)?;
        Ok(())
    }

    /// Reloads custom themes from disk, skipping invalid files.
    pub fn reload(&mut self) {
        self.custom.clear();
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return,
            Err(e) => {
                tracing::warn!(error = %e, "could not read themes directory");
                return;
            }
        };
        for entry in entries.flatten() {
            if self.custom.len() >= MAX_CUSTOM_THEMES {
                tracing::warn!(max = MAX_CUSTOM_THEMES, "custom theme cap reached; skipping remaining files");
                break;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("tob") {
                continue;
            }
            match load_tob_file(&path) {
                Ok(theme) => {
                    if is_builtin_id(&theme.id) {
                        tracing::warn!(id = %theme.id, "ignoring custom theme that collides with a built-in id");
                        continue;
                    }
                    if self.custom.iter().any(|t| t.theme.id == theme.id) {
                        tracing::warn!(id = %theme.id, "ignoring duplicate custom theme id");
                        continue;
                    }
                    self.custom.push(LoadedCustom { theme, path });
                }
                Err(e) => tracing::warn!(file = %path.display(), error = %e, "skipping invalid theme file"),
            }
        }
        self.custom.sort_by_key(|a| a.theme.name.to_lowercase());
    }

    /// Built-in themes followed by custom themes.
    pub fn all_themes(&self) -> Vec<Theme> {
        let mut out = builtin_themes();
        out.extend(self.custom.iter().map(|c| c.theme.clone()));
        out
    }

    /// Looks up a theme by id.
    pub fn get(&self, id: &str) -> Option<Theme> {
        builtin_by_id(id).or_else(|| self.custom.iter().find(|t| t.theme.id == id).map(|t| t.theme.clone()))
    }

    /// Resolves `id`, falling back to Warm Autumn when missing.
    pub fn resolve(&self, id: &str) -> Theme {
        self.get(id).unwrap_or_else(default_theme)
    }

    /// Catalog snapshot for the chrome.
    pub fn catalog(&self, active: &str, private: bool) -> ThemeCatalog {
        let resolved = self.resolve(active);
        ThemeCatalog {
            themes: self.all_themes(),
            active: resolved.id,
            private,
            can_edit: theme_edits_allowed(private),
        }
    }

    fn unique_custom_id(&self, base: &str) -> String {
        let base = slugify(base);
        if is_safe_id(&base) && !is_builtin_id(&base) && self.get(&base).is_none() {
            return base;
        }
        for n in 2..10_000 {
            let candidate = format!("{base}-{n}");
            let candidate = if candidate.len() > MAX_ID_LEN {
                let keep = MAX_ID_LEN.saturating_sub(format!("-{n}").len());
                format!("{}-{n}", base[..keep.min(base.len())].trim_end_matches('-'))
            } else {
                candidate
            };
            if is_safe_id(&candidate) && !is_builtin_id(&candidate) && self.get(&candidate).is_none() {
                return candidate;
            }
        }
        format!("theme-{}", self.custom.len() + 1)
    }

    fn path_for(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.tob"))
    }

    /// Saves a custom theme. Built-in ids are rejected.
    pub fn save_custom(&mut self, mut theme: Theme) -> Result<Theme, ThemeError> {
        theme.builtin = false;
        validate_theme(&mut theme)?;
        if is_builtin_id(&theme.id) {
            return Err(ThemeError::BuiltinImmutable(theme.id));
        }
        if !self.writable {
            return Err(ThemeError::PrivateBlocked);
        }
        self.ensure_dir()?;
        let existing = self.custom.iter().any(|t| t.theme.id == theme.id);
        if !existing && self.custom.len() >= MAX_CUSTOM_THEMES {
            return Err(ThemeError::Invalid("too many custom themes".into()));
        }
        let path = self
            .custom
            .iter()
            .find(|t| t.theme.id == theme.id)
            .map(|t| t.path.clone())
            .unwrap_or_else(|| self.path_for(&theme.id));
        write_tob_atomic(&path, &theme, true)?;
        if let Some(slot) = self.custom.iter_mut().find(|t| t.theme.id == theme.id) {
            slot.theme = theme.clone();
            slot.path = path;
        } else {
            self.custom.push(LoadedCustom { theme: theme.clone(), path });
            self.custom.sort_by_key(|a| a.theme.name.to_lowercase());
        }
        Ok(theme)
    }

    /// Creates or updates a custom theme from an editor draft.
    pub fn save_draft(&mut self, draft: ThemeDraft) -> Result<Theme, ThemeError> {
        let mut theme = theme_from_draft(draft)?;
        if theme.id.is_empty() || is_builtin_id(&theme.id) || !is_safe_id(&theme.id) {
            theme.id = self.unique_custom_id(&theme.name);
        }
        self.save_custom(theme)
    }

    /// Duplicates any theme as a new custom theme.
    pub fn duplicate(&mut self, id: &str) -> Result<Theme, ThemeError> {
        let source = self.get(id).ok_or_else(|| ThemeError::NotFound(id.into()))?;
        let mut copy = source;
        copy.builtin = false;
        copy.name = format!("{} Copy", copy.name);
        if copy.name.chars().count() > MAX_NAME_LEN {
            copy.name = copy.name.chars().take(MAX_NAME_LEN).collect();
        }
        copy.id = self.unique_custom_id(&format!("{}-copy", slugify(&copy.name)));
        if copy.author.is_empty() {
            copy.author = "Oxide".into();
        }
        self.save_custom(copy)
    }

    /// Deletes a custom theme file.
    pub fn delete_custom(&mut self, id: &str) -> Result<(), ThemeError> {
        if is_builtin_id(id) {
            return Err(ThemeError::BuiltinImmutable(id.into()));
        }
        if !is_safe_id(id) {
            return Err(ThemeError::Invalid("invalid theme id".into()));
        }
        let source = self.custom.iter().find(|t| t.theme.id == id).map(|t| t.path.clone());
        let path = source.unwrap_or_else(|| self.path_for(id));
        if path.exists() {
            fs::remove_file(&path)?;
        }
        let before = self.custom.len();
        self.custom.retain(|t| t.theme.id != id);
        if before == self.custom.len() && !path.exists() {
            return Err(ThemeError::NotFound(id.into()));
        }
        Ok(())
    }

    /// Imports a `.tob` document, assigning a free custom id on collision.
    pub fn import_tob(&mut self, raw: &str) -> Result<Theme, ThemeError> {
        let mut theme = parse_tob(raw)?;
        if is_builtin_id(&theme.id) || self.get(&theme.id).is_some() {
            theme.id = self.unique_custom_id(&theme.id);
        }
        self.save_custom(theme)
    }
}

/// Private windows may read themes but must not persist catalog changes.
pub fn theme_edits_allowed(private: bool) -> bool {
    !private
}

/// Private windows may apply a theme for the session without writing `config.toml`.
pub fn theme_persist_allowed(private: bool) -> bool {
    !private
}

/// Private windows must not export `.tob` files.
pub fn theme_export_allowed(private: bool) -> bool {
    !private
}

fn load_tob_file(path: &Path) -> Result<Theme, ThemeError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(ThemeError::Invalid("theme path is not a regular file".into()));
    }
    if meta.len() as usize > MAX_TOB_BYTES {
        return Err(ThemeError::Invalid("theme file is too large".into()));
    }
    let raw = fs::read_to_string(path)?;
    parse_tob(&raw)
}

fn write_tob_atomic(path: &Path, theme: &Theme, harden_parent: bool) -> Result<(), ThemeError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
        if harden_parent {
            harden_dir(parent)?;
        }
    }
    let text = theme.to_tob_string()?;
    if text.len() > MAX_TOB_BYTES {
        return Err(ThemeError::Invalid("serialized theme is too large".into()));
    }
    let tmp = path.with_extension(format!(
        "tob.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
    }
    harden_file(&tmp)?;
    if fs::rename(&tmp, path).is_err() {
        fs::remove_file(path).ok();
        fs::rename(&tmp, path)?;
    }
    harden_file(path)?;
    Ok(())
}

/// Looks up a theme for export. Unknown ids are [`ThemeError::NotFound`].
pub fn theme_for_export(store: &ThemeStore, id: &str) -> Result<Theme, ThemeError> {
    store
        .get(id)
        .ok_or_else(|| ThemeError::NotFound(id.to_string()))
}

/// Writes `theme` to a collision-free `<slug>.tob` path in `downloads_dir`.
/// Does not change permissions on `downloads_dir` itself.
pub fn export_theme_to_dir(theme: &Theme, downloads_dir: &Path) -> Result<PathBuf, ThemeError> {
    fs::create_dir_all(downloads_dir)?;
    let filename = format!("{}.tob", slugify(&theme.id));
    let dest = unique_path(downloads_dir, &filename, &[]);
    write_tob_atomic(&dest, theme, false)?;
    Ok(dest)
}

fn harden_dir(path: &Path) -> Result<(), ThemeError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    let _ = path;
    Ok(())
}

fn harden_file(path: &Path) -> Result<(), ThemeError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-theme-test-{}-{}-{}",
            std::process::id(),
            name,
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_custom() -> Theme {
        let mut theme = default_theme();
        theme.builtin = false;
        theme.id = "copper-night".into();
        theme.name = "Copper Night".into();
        theme.author = "Ada".into();
        theme.description = "A custom copper palette.".into();
        theme.colors.accent = "#C86D51".into();
        theme
    }

    #[test]
    fn tob_round_trip() {
        let theme = sample_custom();
        let text = theme.to_tob_string().unwrap();
        assert!(text.contains("\"format\": \"oxide-theme\""));
        assert!(text.contains("\"surface_2\""));
        let parsed = parse_tob(&text).unwrap();
        assert_eq!(parsed.id, "copper-night");
        assert_eq!(parsed.name, "Copper Night");
        assert_eq!(parsed.colors.accent, "#C86D51");
        assert!(!parsed.builtin);
    }

    #[test]
    fn hex_normalization_and_css_injection_rejection() {
        assert_eq!(normalize_hex_color("#abc").unwrap(), "#AABBCC");
        assert_eq!(normalize_hex_color(" #ee8434 ").unwrap(), "#EE8434");
        for bad in [
            "red",
            "#gg0000",
            "#12345",
            "#1234567",
            "rgb(0,0,0)",
            "#1E1510; background:url(javascript:alert(1))",
            "#1E1510</style>",
            "var(--accent)",
            "#1E1510\n#fff",
            "",
            "1E1510",
        ] {
            assert!(normalize_hex_color(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn rejects_unknown_fields_and_bad_metadata() {
        let mut theme = sample_custom();
        let mut value = serde_json::to_value(&theme).unwrap();
        value.as_object_mut().unwrap().insert("css".into(), serde_json::json!("body{}"));
        assert!(parse_tob(&value.to_string()).is_err());

        theme.name = "   ".into();
        assert!(validate_theme(&mut theme).is_err());

        theme = sample_custom();
        theme.name = "n".repeat(MAX_NAME_LEN + 1);
        assert!(validate_theme(&mut theme).is_err());

        theme = sample_custom();
        theme.format = "not-oxide".into();
        assert!(validate_theme(&mut theme).is_err());

        theme = sample_custom();
        theme.version = 99;
        assert!(validate_theme(&mut theme).is_err());
    }

    #[test]
    fn rejects_oversized_and_malformed_tob() {
        let huge = "x".repeat(MAX_TOB_BYTES + 1);
        assert!(parse_tob(&huge).is_err());
        assert!(parse_tob("not json").is_err());
        assert!(parse_tob("[]").is_err());
        assert!(parse_tob("{\"format\":\"oxide-theme\"}").is_err());
        let injected = r##"{
            "format":"oxide-theme","version":1,"id":"x","name":"X","author":"","description":"",
            "colors":{"bg":"#1E1510","surface":"#2A1D14","surface_2":"#3A2A1D","deep":"#150E0A",
            "border":"#54402E","text":"#F4E8D8","muted":"#BFA98F","accent":"red; } html { background: url(x)",
            "accent_2":"#D4A24C","olive":"#8FA84B"}
        }"##;
        assert!(parse_tob(injected).is_err());
    }

    #[test]
    fn custom_theme_crud_and_persistence() {
        let dir = temp_dir("crud");
        let mut store = ThemeStore::load(dir.clone());
        assert!(store.get("warm-autumn").unwrap().builtin);
        assert_eq!(store.all_themes().len(), builtin_themes().len());

        let saved = store.save_custom(sample_custom()).unwrap();
        assert_eq!(saved.id, "copper-night");
        assert!(dir.join("copper-night.tob").is_file());

        let reloaded = ThemeStore::load(dir.clone());
        let loaded = reloaded.get("copper-night").unwrap();
        assert_eq!(loaded.name, "Copper Night");
        assert!(!loaded.builtin);

        let mut store = reloaded;
        let dup = store.duplicate("warm-autumn").unwrap();
        assert!(!dup.builtin);
        assert_ne!(dup.id, "warm-autumn");
        assert!(dup.name.contains("Copy"));

        store.delete_custom("copper-night").unwrap();
        assert!(store.get("copper-night").is_none());
        assert!(!dir.join("copper-night.tob").exists());
        assert!(store.delete_custom("warm-autumn").is_err());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn import_assigns_free_id_on_collision() {
        let dir = temp_dir("import");
        let mut store = ThemeStore::load(dir.clone());
        let builtin = default_theme().to_tob_string().unwrap();
        let imported = store.import_tob(&builtin).unwrap();
        assert!(!imported.builtin);
        assert_ne!(imported.id, "warm-autumn");
        assert!(store.get(&imported.id).is_some());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn export_is_atomic_and_collision_free() {
        let dir = temp_dir("export");
        let theme = sample_custom();
        let first = export_theme_to_dir(&theme, &dir).unwrap();
        assert_eq!(first.file_name().unwrap(), "copper-night.tob");
        let parsed = parse_tob(&fs::read_to_string(&first).unwrap()).unwrap();
        assert_eq!(parsed.id, "copper-night");
        let second = export_theme_to_dir(&theme, &dir).unwrap();
        assert_eq!(second.file_name().unwrap(), "copper-night (1).tob");
        assert!(first.exists() && second.exists());
        assert!(!dir.join("copper-night.tob.tmp").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[cfg(unix)]
    #[test]
    fn export_does_not_chmod_destination_dir() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("export-perms");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let theme = sample_custom();
        let dest = export_theme_to_dir(&theme, &dir).unwrap();
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o755);
        assert_eq!(file_mode, 0o600);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hex_to_rgba_parses_theme_backgrounds() {
        assert_eq!(hex_to_rgba("#1E1510"), Some((0x1E, 0x15, 0x10, 0xFF)));
        assert_eq!(hex_to_rgba(" #1e1510 "), Some((0x1E, 0x15, 0x10, 0xFF)));
        assert!(hex_to_rgba("1e1510").is_none());
        assert_eq!(theme_bg_rgba(&default_theme()), DEFAULT_BG_RGBA);
        assert!(hex_to_rgba("not-a-color").is_none());
        let parchment = builtin_by_id("parchment-light").expect("parchment");
        let rgba = theme_bg_rgba(&parchment);
        assert_eq!(rgba.3, 0xFF);
        assert_ne!(rgba, DEFAULT_BG_RGBA);
    }

    #[test]
    fn missing_active_theme_falls_back_to_warm_autumn() {
        let dir = temp_dir("fallback");
        let store = ThemeStore::load(dir.clone());
        let resolved = store.resolve("does-not-exist");
        assert_eq!(resolved.id, DEFAULT_THEME_ID);
        let catalog = store.catalog("missing", false);
        assert_eq!(catalog.active, DEFAULT_THEME_ID);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn private_windows_cannot_edit_or_persist_themes() {
        assert!(!theme_edits_allowed(true));
        assert!(theme_edits_allowed(false));
        assert!(!theme_persist_allowed(true));
        assert!(theme_persist_allowed(false));
        let dir = temp_dir("private");
        let store = ThemeStore::load(dir.clone());
        let catalog = store.catalog(DEFAULT_THEME_ID, true);
        assert!(catalog.private);
        assert!(!catalog.can_edit);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn builtin_presets_have_valid_colors() {
        let themes = builtin_themes();
        assert!(themes.len() >= 5);
        assert_eq!(themes[0].id, DEFAULT_THEME_ID);
        for mut theme in themes {
            validate_theme(&mut theme).unwrap();
            assert!(theme.builtin);
        }
    }

    #[cfg(unix)]
    #[test]
    fn themes_dir_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("perms");
        let mut store = ThemeStore::load(dir.clone());
        store.save_custom(sample_custom()).unwrap();
        let dir_mode = fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(dir.join("copper-night.tob")).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_custom_checks_cap_before_writing() {
        let dir = temp_dir("cap-write");
        let mut store = ThemeStore::load(dir.clone());
        for i in 0..MAX_CUSTOM_THEMES {
            let mut theme = sample_custom();
            theme.id = format!("theme-{i}");
            theme.name = format!("Theme {i}");
            store.save_custom(theme).unwrap();
        }
        let mut extra = sample_custom();
        extra.id = "overflow-theme".into();
        extra.name = "Overflow".into();
        assert!(store.save_custom(extra).is_err());
        assert!(!dir.join("overflow-theme.tob").exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn slugify_and_safe_ids() {
        assert_eq!(slugify("Warm Autumn!"), "warm-autumn");
        assert_eq!(slugify("  "), "theme");
        assert!(is_safe_id("warm-autumn"));
        assert!(!is_safe_id("../etc"));
        assert!(!is_safe_id("Warm"));
        assert!(!is_safe_id("-lead"));
        assert!(!is_safe_id("con"));
        assert!(!is_safe_id("prn"));
        assert!(!is_safe_id("aux"));
        assert!(!is_safe_id("nul"));
        assert!(!is_safe_id("com1"));
        assert!(!is_safe_id("lpt9"));
        assert!(is_windows_reserved_stem("com3"));
        assert!(!is_windows_reserved_stem("copper-night"));
    }

    #[test]
    fn reserved_theme_ids_are_rejected() {
        let mut theme = sample_custom();
        theme.id = "con".into();
        assert!(validate_theme(&mut theme).is_err());
        theme = sample_custom();
        theme.id = "LPT1".into();
        assert!(validate_theme(&mut theme).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn reload_skips_symlinks_and_caps_loaded_files() {
        let dir = temp_dir("symlink-cap");
        let mut store = ThemeStore::load(dir.clone());
        store.save_custom(sample_custom()).unwrap();
        let target = dir.join("copper-night.tob");
        let link = dir.join("linked.tob");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        store.reload();
        assert!(store.get("copper-night").is_some());
        assert_eq!(store.all_themes().iter().filter(|t| !t.builtin).count(), 1);

        for i in 0..(MAX_CUSTOM_THEMES + 5) {
            let mut theme = sample_custom();
            theme.id = format!("theme-{i}");
            theme.name = format!("Theme {i}");
            let path = dir.join(format!("theme-{i}.tob"));
            fs::write(&path, theme.to_tob_string().unwrap()).unwrap();
        }
        store.reload();
        let custom = store.all_themes().into_iter().filter(|t| !t.builtin).count();
        assert!(custom <= MAX_CUSTOM_THEMES);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn delete_removes_source_file_when_name_differs_from_id() {
        let dir = temp_dir("source-path");
        let mut store = ThemeStore::load(dir.clone());
        store.save_custom(sample_custom()).unwrap();
        let original = dir.join("copper-night.tob");
        let renamed = dir.join("shared-copper.tob");
        fs::rename(&original, &renamed).unwrap();
        store.reload();
        assert!(store.get("copper-night").is_some());
        store.delete_custom("copper-night").unwrap();
        assert!(!renamed.exists());
        assert!(store.get("copper-night").is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn unknown_export_id_is_not_found() {
        let dir = temp_dir("export-missing");
        let store = ThemeStore::load(dir.clone());
        match theme_for_export(&store, "no-such-theme") {
            Err(ThemeError::NotFound(id)) => assert_eq!(id, "no-such-theme"),
            other => panic!("expected NotFound, got {other:?}"),
        }
        assert!(theme_for_export(&store, "warm-autumn").is_ok());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn readonly_store_does_not_create_missing_dir() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-theme-ro-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        assert!(!dir.exists());
        let store = ThemeStore::load_readonly(dir.clone());
        assert!(!dir.exists());
        assert_eq!(store.all_themes().len(), builtin_themes().len());
        assert!(!theme_export_allowed(true));
        assert!(theme_export_allowed(false));
    }
}

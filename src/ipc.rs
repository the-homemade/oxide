//! Strictly typed IPC protocol between the browser chrome UI and Rust.
//!
//! Chrome -> Rust: the UI calls \`window.ipc.postMessage(JSON.stringify(msg))\`, where \`msg\`
//! is a JSON object with a \`"cmd"\` field (the command name) plus that command's fields, e.g.
//!
//! \`\`\`json
//! { "cmd": "Navigate", "input": "example.com" }
//! { "cmd": "ReorderTab", "id": 3, "to_index": 0 }
//! \`\`\`
//!
//! Rust -> Chrome: Rust calls \`window.__OXIDE_EVENT__(event)\` in the chrome webview, where
//! \`event\` is a JSON object with an \`"event"\` field, e.g. \`{ "event": "TabsChanged", ... }\`.
//! The UI may also listen for the \`oxide\` CustomEvent on \`window\`.
//!
//! Every incoming message is validated. Unknown commands, unknown fields, wrong types and
//! oversized payloads are rejected and logged with \`tracing::warn!\`; nothing panics.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::reader::{ReaderArticle, ReaderPrefs};
use crate::tabs::{CloseTabsDirection, InternalPage, SplitPane, Tab, TabGroup, TabId, ZoomDirection};
use crate::themes::{ThemeCatalog, ThemeDraft, MAX_ID_LEN, MAX_TOB_BYTES};

/// Largest IPC message accepted from the chrome UI (256 KiB).
pub const MAX_IPC_BYTES: usize = 256 * 1024;
/// Longest address-bar / search input accepted.
pub const MAX_INPUT_LEN: usize = 8 * 1024;
/// Maximum length of a store URL accepted by InstallExtensionFromStore.
pub const MAX_STORE_URL_INPUT_LEN: usize = 2048;
/// Longest find-in-page query accepted.
pub const MAX_FIND_LEN: usize = 1024;
/// Longest master password / login password accepted over IPC.
pub const MAX_PASSWORD_LEN: usize = 1024;
/// Longest CSV import payload accepted. Kept well below [`MAX_IPC_BYTES`] so JSON
/// escaping cannot push a valid import over the IPC size cap.
pub const MAX_CSV_LEN: usize = 96 * 1024;

/// A secret string that redacts itself in `Debug` and zeroizes on drop.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
#[serde(transparent)]
pub struct SecretString(pub String);

impl SecretString {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

impl From<String> for SecretString {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl AsRef<str> for SecretString {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
/// Longest vault notes field.
pub const MAX_NOTES_LEN: usize = 8 * 1024;

/// Commands sent by the browser chrome to Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", deny_unknown_fields)]
pub enum IpcCommand {
    /// Open a new tab. With \`url\`, the tab loads it; otherwise it shows the New Tab page.
    NewTab {
        #[serde(default)]
        url: Option<String>,
    },
    /// Close a tab (the active one when \`id\` is omitted).
    CloseTab {
        #[serde(default)]
        id: Option<TabId>,
    },
    /// Close every tab strictly before or after `id`, keeping `id` open.
    CloseTabsDirection {
        id: TabId,
        direction: CloseTabsDirection,
    },
    ReopenClosedTab,
    /// Activate a tab by id.
    SelectTab { id: TabId },
    /// Move a tab to a new position (drag reorder).
    ReorderTab { id: TabId, to_index: usize },
    /// Address-bar / New Tab search: URL or search terms, resolved by Rust.
    Navigate {
        input: String,
        #[serde(default)]
        tab_id: Option<TabId>,
    },
    Back,
    Forward,
    Reload,
    Stop,
    Zoom {
        direction: ZoomDirection,
    },
    FindInPage {
        #[serde(default)]
        query: String,
        /// Search backwards when false.
        #[serde(default = "default_true")]
        forward: bool,
        /// Close the find bar and clear highlights.
        #[serde(default)]
        close: bool,
    },
    /// Bookmark or un-bookmark the active tab's page.
    ToggleBookmark,
    GetBookmarks,
    DeleteBookmark { id: i64 },
    /// Add a bookmark from the Bookmarks page.
    AddBookmark {
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        in_bar: Option<bool>,
    },
    /// Edit an existing bookmark.
    UpdateBookmark {
        id: i64,
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        in_bar: Option<bool>,
    },
    GetHistory {
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        offset: Option<u32>,
    },
    SearchHistory {
        query: String,
    },
    /// Delete a single history entry.
    DeleteHistoryEntry { id: i64 },
    ClearBrowsingData {
        #[serde(default)]
        history: bool,
        #[serde(default)]
        cookies: bool,
        #[serde(default)]
        cache: bool,
    },
    GetSettings,
    /// Partial or full settings object; merged and validated by the settings module.
    UpdateSettings { settings: Value },
    ToggleAdblockMaster {
        #[serde(default)]
        enabled: Option<bool>,
    },
    /// Toggle blocking for a site (the active tab's site when \`host\` is omitted).
    ToggleAdblockSite {
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        enabled: Option<bool>,
    },
    GetAdblockStats,
    GetDownloads,
    OpenDownload { id: u64 },
    ShowDownloadInFolder { id: u64 },
    CancelDownload { id: u64 },
    RemoveDownload { id: u64 },
    ClearDownloads,
    RetryDownload { id: u64 },
    NewPrivateWindow,
    GetNewTabData,
    /// Replace the New Tab shortcut tiles.
    SaveShortcuts { shortcuts: Vec<ShortcutTile> },
    OpenInternalPage { page: InternalPage },

    // ---- shell extensions (not required by the MVP list, but used by the window layer) ----
    /// The chrome tells Rust when a popover/menu/modal is open so native layout can
    /// keep the overlay visible. Toolbar popovers send `full: false` and float in the
    /// popup window; Command Palette, Theme Editor, and modals send `full: true`.
    SetChromeOverlay {
        open: bool,
        /// Unused for layout. Kept so older chrome payloads still parse.
        #[serde(default)]
        height: Option<u32>,
        /// When true, hide tab webviews (palette, theme editor, modal). When false,
        /// keep the live page visible and stationary under a floating popup.
        #[serde(default)]
        full: Option<bool>,
        /// Token of the page context menu that opened this overlay, if any.
        #[serde(default)]
        page_menu_token: Option<u64>,
    },
    /// Show or refresh the floating popup that paints toolbar popovers over the live page.
    ShowChromePopup {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        payload: String,
    },
    /// Hide the floating popup without closing full-window overlays.
    HideChromePopup,
    /// The chrome reports its layout so native tab webviews line up with the content area.
    SetChromeLayout {
        /// Height of tab strip + toolbar (+ bookmarks bar) in CSS pixels.
        top_height: f64,
        /// Left sidebar width when vertical tabs are on (0 in horizontal layout).
        #[serde(default)]
        sidebar_width: Option<f64>,
        /// Chrome `devicePixelRatio` (physical pixels per CSS pixel).
        #[serde(default)]
        dpr: Option<f64>,
    },
    ToggleTabLayout,
    SetTabLayout {
        layout: String,
    },
    ToggleVerticalSidebar,
    ToggleSplitView,
    SwapSplitPanes,
    CloseSplitView,
    SetSplitRatio {
        ratio: f64,
    },
    FocusSplitPane {
        pane: SplitPane,
    },
    ToggleReaderView,
    ExitReaderView,
    SetReaderPrefs {
        #[serde(default)]
        font: Option<String>,
        #[serde(default)]
        font_size: Option<u8>,
        #[serde(default)]
        width: Option<String>,
        #[serde(default)]
        delta: Option<i8>,
    },
    CreateTabGroup {
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        tab_id: Option<TabId>,
    },
    UpdateTabGroup {
        id: crate::tabs::GroupId,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        collapsed: Option<bool>,
    },
    RemoveTabGroup {
        id: crate::tabs::GroupId,
    },
    ToggleTabGroupCollapsed {
        id: crate::tabs::GroupId,
        #[serde(default)]
        collapsed: Option<bool>,
    },
    CloseTabGroup {
        id: crate::tabs::GroupId,
    },
    SetTabGroup {
        id: TabId,
        #[serde(default)]
        group: Option<crate::tabs::GroupId>,
    },
    /// Sent by the chrome once its scripts are ready; Rust replies with \`Init\` and state.
    UiReady,

    // ---- password vault (chrome only; private windows are rejected in app.rs) ----
    GetVaultState,
    VaultSetup {
        password: SecretString,
    },
    VaultUnlock {
        password: SecretString,
    },
    VaultLock,
    VaultChangePassword {
        current: SecretString,
        new_password: SecretString,
    },
    ListVaultEntries {
        #[serde(default)]
        query: Option<String>,
    },
    RevealVaultEntry {
        id: i64,
    },
    AddVaultEntry {
        url: String,
        username: String,
        password: SecretString,
        #[serde(default)]
        name: String,
        #[serde(default)]
        notes: String,
    },
    UpdateVaultEntry {
        id: i64,
        url: String,
        username: String,
        #[serde(default)]
        password: Option<SecretString>,
        #[serde(default)]
        name: String,
        #[serde(default)]
        notes: Option<String>,
    },
    DeleteVaultEntry {
        id: i64,
    },
    LookupVaultOrigin,
    GeneratePassword {
        #[serde(default = "default_gen_length")]
        length: u8,
        #[serde(default = "default_true")]
        uppercase: bool,
        #[serde(default = "default_true")]
        lowercase: bool,
        #[serde(default = "default_true")]
        digits: bool,
        #[serde(default = "default_true")]
        symbols: bool,
        #[serde(default = "default_true")]
        avoid_ambiguous: bool,
    },
    ImportVaultCsv {
        csv: SecretString,
    },
    ExportVaultCsv,
    FillVaultEntry {
        id: i64,
    },
    SaveVaultLogin {
        url: String,
        username: String,
        password: SecretString,
    },

    // ---- themes & command palette ----
    GetThemes,
    ApplyTheme {
        id: String,
    },
    SaveTheme {
        theme: Box<ThemeDraft>,
    },
    DeleteTheme {
        id: String,
    },
    DuplicateTheme {
        id: String,
    },
    ExportTheme {
        id: String,
    },
    ImportTheme {
        contents: String,
    },

    // ---- WebExtensions ----
    GetExtensions,
    /// Install a `.crx` or `.xpi`. When `path` is omitted, a native file picker is shown.
    ExtensionInstallFile {
        #[serde(default)]
        path: Option<String>,
    },
    /// Load an unpacked extension folder. When `path` is omitted, a native folder picker is shown.
    ExtensionInstallUnpacked {
        #[serde(default)]
        path: Option<String>,
    },
    ExtensionInstallConfirm {
        token: String,
        accept: bool,
    },
    /// Cancel the store-page install shown in the "Checking…" modal.
    ExtensionInstallCancel {
        generation: u64,
    },
    ExtensionSetEnabled {
        id: String,
        enabled: bool,
    },
    ExtensionSetPinned {
        id: String,
        pinned: bool,
    },
    ExtensionSetAllowPrivate {
        id: String,
        allow: bool,
    },
    ExtensionReload {
        id: String,
    },
    ExtensionRemove {
        id: String,
    },
    ExtensionOpenPopup {
        id: String,
        #[serde(default)]
        x: f64,
        #[serde(default)]
        y: f64,
    },
    ExtensionClosePopup,
    /// Download an extension from a Chrome Web Store / Firefox Add-ons URL (or
    /// a bare Chrome extension id) and run it through the normal install flow.
    InstallExtensionFromStore {
        url: String,
    },
    /// Run an item of the custom page right-click menu. `token` identifies the
    /// menu instance; `action` is one of the ids Rust put in that menu.
    PageContextMenuAction {
        token: u64,
        action: String,
    },
    /// Trigger a manual check for Oxide updates.
    UpdateCheck,
    /// Download and verify the currently available Oxide update.
    UpdateDownload,
    /// Save session, apply the verified staged update, and restart Oxide.
    UpdateInstall,
    /// Hide the update pill for the rest of this session.
    UpdateDismiss,
    /// Open the validated release notes page for the available update.
    UpdateOpenReleaseNotes,
}

fn default_gen_length() -> u8 {
    20
}

fn default_true() -> bool {
    true
}

/// A New Tab shortcut tile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutTile {
    pub title: String,
    pub url: String,
}

/// Why an IPC message was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcError {
    TooLarge(usize),
    NotJson(String),
    Invalid(String),
    Validation(String),
}

impl std::fmt::Display for IpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IpcError::TooLarge(n) => write!(f, "message too large ({n} bytes)"),
            IpcError::NotJson(e) => write!(f, "not valid JSON: {e}"),
            IpcError::Invalid(e) => write!(f, "unknown or malformed command: {e}"),
            IpcError::Validation(e) => write!(f, "failed validation: {e}"),
        }
    }
}

/// Parses and validates one IPC message from the chrome UI.
pub fn parse_ipc(raw: &str) -> Result<IpcCommand, IpcError> {
    if raw.len() > MAX_IPC_BYTES {
        return Err(IpcError::TooLarge(raw.len()));
    }
    let value: Value = serde_json::from_str(raw).map_err(|e| IpcError::NotJson(e.to_string()))?;
    if !value.is_object() {
        return Err(IpcError::Invalid("message is not a JSON object".into()));
    }
    if !value.get("cmd").map(Value::is_string).unwrap_or(false) {
        return Err(IpcError::Invalid("missing string field \"cmd\"".into()));
    }
    let cmd: IpcCommand =
        serde_json::from_value(value.clone()).map_err(|e| IpcError::Invalid(e.to_string()))?;
    // serde ignores unknown fields on unit variants even with deny_unknown_fields,
    // so compare against the re-serialized command: any key that does not survive is unknown.
    if let (Some(input), Ok(Value::Object(round))) = (value.as_object(), serde_json::to_value(&cmd)) {
        if let Some(extra) = input.keys().find(|k| !round.contains_key(*k)) {
            return Err(IpcError::Invalid(format!("unknown field \"{extra}\"")));
        }
    }
    validate(&cmd)?;
    Ok(cmd)
}

/// Parses a message, logging and dropping it if it is invalid. Never panics.
pub fn parse_ipc_or_warn(raw: &str) -> Option<IpcCommand> {
    match parse_ipc(raw) {
        Ok(cmd) => Some(cmd),
        Err(err) => {
            let preview = redact_ipc_preview(raw);
            tracing::warn!(%err, message = %preview, "ignoring invalid IPC message from chrome");
            None
        }
    }
}

/// Redacts password-bearing fields before an IPC payload is logged.
pub fn redact_ipc_preview(raw: &str) -> String {
    if let Ok(mut value) = serde_json::from_str::<Value>(raw) {
        redact_secrets(&mut value);
        let s = value.to_string();
        return s.chars().take(200).collect();
    }
    let lower = raw.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("vault") {
        return "[redacted]".into();
    }
    raw.chars().take(200).collect()
}

fn redact_secrets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let key = k.to_ascii_lowercase();
                if key.contains("password") || key == "csv" || key == "notes" || key == "note" || key == "current" {
                    *v = Value::String("[redacted]".into());
                } else {
                    redact_secrets(v);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_secrets(item);
            }
        }
        _ => {}
    }
}

fn check_len(name: &str, s: &str, max: usize) -> Result<(), IpcError> {
    if s.len() > max {
        return Err(IpcError::Validation(format!("{name} is too long")));
    }
    if s.contains('\0') {
        return Err(IpcError::Validation(format!("{name} contains NUL")));
    }
    Ok(())
}

fn validate(cmd: &IpcCommand) -> Result<(), IpcError> {
    match cmd {
        IpcCommand::NewTab { url: Some(u) } => check_len("url", u, MAX_INPUT_LEN),
        IpcCommand::Navigate { input, .. } => check_len("input", input, MAX_INPUT_LEN),
        IpcCommand::FindInPage { query, .. } => check_len("query", query, MAX_FIND_LEN),
        IpcCommand::SearchHistory { query } => check_len("query", query, MAX_INPUT_LEN),
        IpcCommand::ReorderTab { to_index, .. } => {
            if *to_index > 10_000 {
                Err(IpcError::Validation("to_index out of range".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::GetHistory { limit, .. } => {
            if limit.map(|l| l > 10_000).unwrap_or(false) {
                Err(IpcError::Validation("limit out of range".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::DeleteBookmark { id } | IpcCommand::DeleteHistoryEntry { id } => {
            if *id < 0 {
                Err(IpcError::Validation("negative id".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::AddBookmark { url, title, .. } | IpcCommand::UpdateBookmark { url, title, .. } => {
            check_len("url", url, MAX_INPUT_LEN)?;
            check_len("title", title, 512)?;
            if url.trim().is_empty() {
                return Err(IpcError::Validation("bookmark url is empty".into()));
            }
            if !crate::url::is_storable_user_url(url) {
                return Err(IpcError::Validation(
                    "bookmark url must be http(s), file, about, or oxide".into(),
                ));
            }
            if let IpcCommand::UpdateBookmark { id, .. } = cmd {
                if *id < 0 {
                    return Err(IpcError::Validation("negative bookmark id".into()));
                }
            }
            Ok(())
        }
        IpcCommand::ToggleAdblockSite { host: Some(h), .. } => {
            check_len("host", h, 255)?;
            if h.contains('/') || h.contains(' ') {
                return Err(IpcError::Validation("invalid host".into()));
            }
            Ok(())
        }
        IpcCommand::UpdateSettings { settings } => {
            if !settings.is_object() {
                Err(IpcError::Validation("settings must be an object".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::SaveShortcuts { shortcuts } => {
            if shortcuts.len() > 64 {
                return Err(IpcError::Validation("too many shortcuts".into()));
            }
            for s in shortcuts {
                check_len("shortcut title", &s.title, 256)?;
                check_len("shortcut url", &s.url, MAX_INPUT_LEN)?;
                if !crate::url::is_storable_user_url(&s.url) {
                    return Err(IpcError::Validation(
                        "shortcut url must be http(s), file, about, or oxide".into(),
                    ));
                }
            }
            Ok(())
        }
        IpcCommand::SetChromeLayout { top_height, sidebar_width, dpr } => {
            if !top_height.is_finite() || *top_height < 0.0 || *top_height > 2000.0 {
                Err(IpcError::Validation("invalid top_height".into()))
            } else if sidebar_width
                .map(|w| !w.is_finite() || w < 0.0 || w > 800.0)
                .unwrap_or(false)
            {
                Err(IpcError::Validation("invalid sidebar_width".into()))
            } else if dpr
                .map(|d| !d.is_finite() || d <= 0.0 || d > 16.0)
                .unwrap_or(false)
            {
                Err(IpcError::Validation("invalid dpr".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::SetTabLayout { layout } => {
            if crate::config::TabLayout::parse(layout).is_none() {
                Err(IpcError::Validation("unknown tab layout".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::SetSplitRatio { ratio } => {
            if !ratio.is_finite() {
                Err(IpcError::Validation("invalid split ratio".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::CreateTabGroup { name, color, .. } => {
            if let Some(n) = name {
                check_len("group name", n, 128)?;
            }
            if let Some(c) = color {
                check_len("group color", c, 32)?;
            }
            Ok(())
        }
        IpcCommand::UpdateTabGroup { name, color, .. } => {
            if let Some(n) = name {
                check_len("group name", n, 128)?;
            }
            if let Some(c) = color {
                check_len("group color", c, 32)?;
            }
            Ok(())
        }
        IpcCommand::SetReaderPrefs { font, width, font_size, .. } => {
            if font.as_deref().map(|f| crate::reader::ReaderFont::parse(f).is_none()).unwrap_or(false) {
                Err(IpcError::Validation("unknown reader font".into()))
            } else if width
                .as_deref()
                .map(|w| crate::reader::ReaderWidth::parse(w).is_none())
                .unwrap_or(false)
            {
                Err(IpcError::Validation("unknown reader width".into()))
            } else if font_size.map(|s| !(14..=28).contains(&s)).unwrap_or(false) {
                Err(IpcError::Validation("reader font size out of range".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::SetChromeOverlay { height: Some(h), .. } => {
            if *h > 10_000 {
                Err(IpcError::Validation("invalid overlay height".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::ShowChromePopup { x, y, width, height, payload } => {
            if ![x, y, width, height].iter().all(|v| v.is_finite()) {
                Err(IpcError::Validation("invalid popup bounds".into()))
            } else if *width <= 0.0 || *height <= 0.0 || *width > 4000.0 || *height > 4000.0 {
                Err(IpcError::Validation("invalid popup size".into()))
            } else {
                check_len("popup payload", payload, crate::popup::MAX_POPUP_PAYLOAD)
            }
        }
        IpcCommand::VaultSetup { password } | IpcCommand::VaultUnlock { password } => {
            check_secret("password", password.as_str())
        }
        IpcCommand::VaultChangePassword { current, new_password } => {
            check_secret("current", current.as_str())?;
            check_secret("new_password", new_password.as_str())
        }
        IpcCommand::ListVaultEntries { query: Some(q) } => check_len("query", q, MAX_INPUT_LEN),
        IpcCommand::RevealVaultEntry { id }
        | IpcCommand::DeleteVaultEntry { id }
        | IpcCommand::FillVaultEntry { id } => {
            if *id < 0 {
                Err(IpcError::Validation("negative id".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::AddVaultEntry { url, username, password, name, notes } => {
            check_len("url", url, MAX_INPUT_LEN)?;
            check_len("username", username, 512)?;
            check_secret("password", password.as_str())?;
            check_len("name", name, 256)?;
            check_len("notes", notes, MAX_NOTES_LEN)?;
            if crate::vault::origin_of_url(url).is_none() {
                Err(IpcError::Validation("login url must be http(s)".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::UpdateVaultEntry { id, url, username, password, name, notes } => {
            if *id < 0 {
                return Err(IpcError::Validation("negative id".into()));
            }
            check_len("url", url, MAX_INPUT_LEN)?;
            check_len("username", username, 512)?;
            if let Some(p) = password {
                if !p.as_str().is_empty() {
                    check_secret("password", p.as_str())?;
                }
            }
            check_len("name", name, 256)?;
            if let Some(n) = notes {
                check_len("notes", n, MAX_NOTES_LEN)?;
            }
            if crate::vault::origin_of_url(url).is_none() {
                Err(IpcError::Validation("login url must be http(s)".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::GeneratePassword { length, uppercase, lowercase, digits, symbols, .. } => {
            if !(8..=64).contains(length) {
                Err(IpcError::Validation("password length must be 8-64".into()))
            } else if !(*uppercase || *lowercase || *digits || *symbols) {
                Err(IpcError::Validation("enable at least one character set".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::ImportVaultCsv { csv } => check_len("csv", csv.as_str(), MAX_CSV_LEN),
        IpcCommand::SaveVaultLogin { url, username, password } => {
            check_len("url", url, MAX_INPUT_LEN)?;
            check_len("username", username, 512)?;
            check_secret("password", password.as_str())?;
            if crate::vault::origin_of_url(url).is_none() {
                Err(IpcError::Validation("login url must be http(s)".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::ApplyTheme { id }
        | IpcCommand::DeleteTheme { id }
        | IpcCommand::DuplicateTheme { id }
        | IpcCommand::ExportTheme { id } => check_theme_id(id),
        IpcCommand::SaveTheme { theme } => {
            if let Some(id) = &theme.id {
                if !id.trim().is_empty() {
                    check_theme_id(id)?;
                }
            }
            check_len("theme name", &theme.name, crate::themes::MAX_NAME_LEN)?;
            check_len("theme author", &theme.author, crate::themes::MAX_AUTHOR_LEN)?;
            check_len(
                "theme description",
                &theme.description,
                crate::themes::MAX_DESCRIPTION_LEN,
            )?;
            Ok(())
        }
        IpcCommand::ImportTheme { contents } => check_len("theme file", contents, MAX_TOB_BYTES),
        IpcCommand::ExtensionInstallFile { path: Some(p) }
        | IpcCommand::ExtensionInstallUnpacked { path: Some(p) } => {
            check_len("path", p, MAX_INPUT_LEN)?;
            if p.contains('\0') {
                Err(IpcError::Validation("path contains NUL".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::ExtensionInstallConfirm { token, .. } => check_extension_token(token),
        IpcCommand::ExtensionInstallCancel { generation } => {
            if *generation == 0 {
                Err(IpcError::Validation("invalid install generation".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::InstallExtensionFromStore { url } => {
            check_len("store url", url, MAX_STORE_URL_INPUT_LEN)?;
            if url.contains('\0') {
                Err(IpcError::Validation("store url contains NUL".into()))
            } else {
                Ok(())
            }
        }
        IpcCommand::ExtensionSetEnabled { id, .. }
        | IpcCommand::ExtensionSetPinned { id, .. }
        | IpcCommand::ExtensionSetAllowPrivate { id, .. }
        | IpcCommand::ExtensionReload { id }
        | IpcCommand::ExtensionRemove { id }
        | IpcCommand::ExtensionOpenPopup { id, .. } => check_extension_id(id),
        _ => Ok(()),
    }
}

fn check_extension_id(id: &str) -> Result<(), IpcError> {
    check_len("extension id", id, 64)?;
    if !crate::extensions::is_safe_extension_id(id) {
        return Err(IpcError::Validation("invalid extension id".into()));
    }
    Ok(())
}

fn check_extension_token(token: &str) -> Result<(), IpcError> {
    check_len("token", token, 64)?;
    if token.is_empty() || token.contains('/') || token.contains('\\') || token.contains("..") {
        return Err(IpcError::Validation("invalid install token".into()));
    }
    Ok(())
}

fn check_theme_id(id: &str) -> Result<(), IpcError> {
    check_len("theme id", id, MAX_ID_LEN)?;
    if id.trim().is_empty() {
        return Err(IpcError::Validation("theme id is empty".into()));
    }
    if id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err(IpcError::Validation("invalid theme id".into()));
    }
    Ok(())
}

fn check_secret(name: &str, s: &str) -> Result<(), IpcError> {
    check_len(name, s, MAX_PASSWORD_LEN)?;
    if s.is_empty() {
        Err(IpcError::Validation(format!("{name} is empty")))
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Rust -> chrome events
// ---------------------------------------------------------------------------------------------

/// Brand values passed to the UI so the name lives in one place.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrandInfo {
    pub name: &'static str,
    pub wordmark: &'static str,
    pub tag: &'static str,
    pub tag_font: &'static str,
    pub logo: &'static str,
    pub version: &'static str,
}

impl BrandInfo {
    pub fn current() -> Self {
        Self {
            name: crate::brand::BRAND_NAME,
            wordmark: crate::brand::BRAND_WORDMARK,
            tag: crate::brand::BRAND_TAG,
            tag_font: crate::brand::BRAND_TAG_FONT,
            logo: "../assets/logo.svg",
            version: env!("CARGO_PKG_VERSION"),
        }
    }
}

/// State of the active tab as shown in the toolbar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActiveTabState {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub secure: bool,
    /// Address-bar lock state computed by [`crate::url::security_state`].
    pub security: crate::url::SecurityState,
    pub zoom: f64,
    pub bookmarked: bool,
    pub internal: Option<InternalPage>,
    pub blocked_count: u32,
    pub reader_available: bool,
    pub reader_active: bool,
}

/// Events sent from Rust to the browser chrome.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event")]
pub enum ChromeEvent {
    Init {
        brand: BrandInfo,
        private: bool,
        platform: &'static str,
    },
    TabsChanged {
        tabs: Vec<Tab>,
        groups: Vec<TabGroup>,
        active: Option<TabId>,
        #[serde(default)]
        split_primary: Option<TabId>,
        #[serde(default)]
        split_secondary: Option<TabId>,
        #[serde(default)]
        split_ratio: f64,
        #[serde(default)]
        active_pane: SplitPane,
        #[serde(default)]
        split: bool,
    },
    ReaderChanged {
        tab: TabId,
        active: bool,
        article: Option<ReaderArticle>,
        prefs: ReaderPrefs,
    },
    ActiveTabChanged {
        state: ActiveTabState,
    },
    Settings {
        settings: Value,
        /// Total history entries so Settings can show a count before History is visited.
        #[serde(default)]
        history_count: u64,
    },
    Bookmarks {
        bookmarks: Value,
    },
    BookmarkState {
        bookmarked: bool,
    },
    History {
        entries: Value,
        query: Option<String>,
    },
    AdblockStats {
        enabled: bool,
        site_enabled: bool,
        host: Option<String>,
        page_blocked: u32,
        blocked_today: u64,
        request_blocking_supported: bool,
    },
    Downloads {
        downloads: Value,
    },
    NewTabData {
        shortcuts: Vec<ShortcutTile>,
        most_visited: Value,
    },
    /// Keyboard shortcut routed from Rust to the chrome (e.g. focus the address bar).
    Shortcut {
        action: String,
    },
    FindResult {
        query: String,
        #[serde(default)]
        active: u32,
        #[serde(default)]
        total: u32,
    },
    Toast {
        message: String,
    },
    Error {
        message: String,
    },
    ChromeToastFallback,
    ChromeToastDismissed,
    ChromeToastRefresh,
    VaultState {
        state: crate::vault::VaultStatus,
        private: bool,
        auto_lock_minutes: u32,
        available: bool,
    },
    VaultEntries {
        entries: Vec<crate::vault::VaultEntrySummary>,
    },
    VaultEntryRevealed {
        id: i64,
        username: String,
        password: SecretString,
        notes: SecretString,
        url: String,
        origin: String,
        name: String,
    },
    VaultOriginMatches {
        origin: Option<String>,
        entries: Vec<crate::vault::VaultEntrySummary>,
        state: crate::vault::VaultStatus,
        available: bool,
        page_url: String,
    },
    GeneratedPassword {
        password: SecretString,
        entropy_bits: f64,
        strength: String,
    },
    VaultExported {
        path: String,
    },
    VaultFilled {
        ok: bool,
    },
    Themes {
        catalog: ThemeCatalog,
    },
    ThemeExported {
        path: String,
    },
    ThemeSaved {
        theme: crate::themes::Theme,
    },
    ThemeDuplicated {
        theme: crate::themes::Theme,
    },
    OverlayClosed,
    /// Forward a popup UI event (click, hover, input, key) to the chrome.
    PopupUi {
        payload: Value,
    },
    Extensions {
        extensions: Vec<Value>,
        private: bool,
        can_install: bool,
    },
    /// Pre-install security review: verdict is "warning" (Cancel + Install
    /// anyway) or "blocked" (Close only). findings are "file - rule" lines.
    /// A "clean" verdict only occurs for store-page sentinel installs, which
    /// always ask for confirmation (Cancel + Install). `store` names the
    /// store the package came from, or is empty.
    ExtensionInstallReview {
        token: String,
        name: String,
        verdict: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        store: String,
        findings: Vec<ScanFindingLine>,
        more: usize,
        files_scanned: usize,
    },
    /// A store-page install button was clicked: show a "Checking…" modal
    /// until the review (or an error / drop) arrives.
    ExtensionInstallChecking {
        store: String,
        /// Identifies this request so a cancel only stops this install.
        generation: u64,
    },
    /// The pending store install ended without a review modal.
    ExtensionInstallCheckingDone,
    /// An extension install failed; show a visible error explaining why.
    ExtensionInstallError {
        message: String,
    },
    /// Another window started an install. Tell this window only if it was checking one.
    ExtensionInstallSuperseded,
    /// Custom Oxide right-click menu for a tab page. `items` come from
    /// `context_menu::build_menu`; labels may contain untrusted page text and
    /// must be rendered with `textContent`.
    PageContextMenu {
        token: u64,
        x: f64,
        y: f64,
        items: Vec<crate::context_menu::MenuEntry>,
    },
    /// Built-in updater status, progress, and available version metadata.
    UpdateState {
        update: crate::updater::UpdateSnapshot,
    },
}

/// One line of the install review modal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScanFindingLine {
    pub file: String,
    pub rule: String,
    pub detail: String,
}

impl ChromeEvent {
    /// JavaScript that delivers this event to the chrome UI.
    pub fn to_script(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_else(|_| "{\"event\":\"Error\"}".into());
        // JSON is valid JS, but U+2028/U+2029 are line terminators in older JS parsers.
        let json = json.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
        format!(
            "(function(e){{try{{if(typeof window.__OXIDE_EVENT__==='function'){{window.__OXIDE_EVENT__(e);}}}}catch(err){{console.error(err);}}try{{window.dispatchEvent(new CustomEvent('oxide',{{detail:e}}));}}catch(err){{}}}})({json});"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_mvp_command() {
        let samples = [
            (r#"{"cmd":"NewTab"}"#, IpcCommand::NewTab { url: None }),
            (r#"{"cmd":"CloseTab"}"#, IpcCommand::CloseTab { id: None }),
            (r#"{"cmd":"CloseTab","id":4}"#, IpcCommand::CloseTab { id: Some(4) }),
            (
                r#"{"cmd":"CloseTabsDirection","id":3,"direction":"before"}"#,
                IpcCommand::CloseTabsDirection {
                    id: 3,
                    direction: CloseTabsDirection::Before,
                },
            ),
            (
                r#"{"cmd":"CloseTabsDirection","id":3,"direction":"after"}"#,
                IpcCommand::CloseTabsDirection {
                    id: 3,
                    direction: CloseTabsDirection::After,
                },
            ),
            (r#"{"cmd":"ReopenClosedTab"}"#, IpcCommand::ReopenClosedTab),
            (r#"{"cmd":"SelectTab","id":2}"#, IpcCommand::SelectTab { id: 2 }),
            (
                r#"{"cmd":"ReorderTab","id":2,"to_index":0}"#,
                IpcCommand::ReorderTab { id: 2, to_index: 0 },
            ),
            (
                r#"{"cmd":"Navigate","input":"rust lang"}"#,
                IpcCommand::Navigate { input: "rust lang".into(), tab_id: None },
            ),
            (r#"{"cmd":"Back"}"#, IpcCommand::Back),
            (r#"{"cmd":"Forward"}"#, IpcCommand::Forward),
            (r#"{"cmd":"Reload"}"#, IpcCommand::Reload),
            (r#"{"cmd":"Stop"}"#, IpcCommand::Stop),
            (
                r#"{"cmd":"Zoom","direction":"in"}"#,
                IpcCommand::Zoom { direction: ZoomDirection::In },
            ),
            (
                r#"{"cmd":"FindInPage","query":"leaf"}"#,
                IpcCommand::FindInPage { query: "leaf".into(), forward: true, close: false },
            ),
            (r#"{"cmd":"ToggleBookmark"}"#, IpcCommand::ToggleBookmark),
            (r#"{"cmd":"GetBookmarks"}"#, IpcCommand::GetBookmarks),
            (r#"{"cmd":"DeleteBookmark","id":7}"#, IpcCommand::DeleteBookmark { id: 7 }),
            (
                r#"{"cmd":"AddBookmark","url":"https://example.com/","title":"Example"}"#,
                IpcCommand::AddBookmark {
                    url: "https://example.com/".into(),
                    title: "Example".into(),
                    in_bar: None,
                },
            ),
            (
                r#"{"cmd":"UpdateBookmark","id":3,"url":"https://example.com/","title":"Ex"}"#,
                IpcCommand::UpdateBookmark {
                    id: 3,
                    url: "https://example.com/".into(),
                    title: "Ex".into(),
                    in_bar: None,
                },
            ),
            (r#"{"cmd":"DeleteHistoryEntry","id":9}"#, IpcCommand::DeleteHistoryEntry { id: 9 }),
            (r#"{"cmd":"OpenDownload","id":1}"#, IpcCommand::OpenDownload { id: 1 }),
            (r#"{"cmd":"ShowDownloadInFolder","id":1}"#, IpcCommand::ShowDownloadInFolder { id: 1 }),
            (r#"{"cmd":"CancelDownload","id":1}"#, IpcCommand::CancelDownload { id: 1 }),
            (r#"{"cmd":"RemoveDownload","id":1}"#, IpcCommand::RemoveDownload { id: 1 }),
            (r#"{"cmd":"ClearDownloads"}"#, IpcCommand::ClearDownloads),
            (r#"{"cmd":"RetryDownload","id":2}"#, IpcCommand::RetryDownload { id: 2 }),
            (
                r#"{"cmd":"GetHistory"}"#,
                IpcCommand::GetHistory { limit: None, offset: None },
            ),
            (
                r#"{"cmd":"SearchHistory","query":"docs"}"#,
                IpcCommand::SearchHistory { query: "docs".into() },
            ),
            (
                r#"{"cmd":"ClearBrowsingData","history":true}"#,
                IpcCommand::ClearBrowsingData { history: true, cookies: false, cache: false },
            ),
            (r#"{"cmd":"GetSettings"}"#, IpcCommand::GetSettings),
            (r#"{"cmd":"ToggleAdblockMaster"}"#, IpcCommand::ToggleAdblockMaster { enabled: None }),
            (
                r#"{"cmd":"ToggleAdblockSite","host":"example.com","enabled":false}"#,
                IpcCommand::ToggleAdblockSite {
                    host: Some("example.com".into()),
                    enabled: Some(false),
                },
            ),
            (r#"{"cmd":"GetAdblockStats"}"#, IpcCommand::GetAdblockStats),
            (r#"{"cmd":"GetDownloads"}"#, IpcCommand::GetDownloads),
            (r#"{"cmd":"NewPrivateWindow"}"#, IpcCommand::NewPrivateWindow),
            (r#"{"cmd":"GetNewTabData"}"#, IpcCommand::GetNewTabData),
            (
                r#"{"cmd":"OpenInternalPage","page":"settings"}"#,
                IpcCommand::OpenInternalPage { page: InternalPage::Settings },
            ),
            (r#"{"cmd":"ToggleTabLayout"}"#, IpcCommand::ToggleTabLayout),
            (
                r#"{"cmd":"SetTabLayout","layout":"vertical"}"#,
                IpcCommand::SetTabLayout { layout: "vertical".into() },
            ),
            (r#"{"cmd":"ToggleVerticalSidebar"}"#, IpcCommand::ToggleVerticalSidebar),
            (r#"{"cmd":"ToggleSplitView"}"#, IpcCommand::ToggleSplitView),
            (r#"{"cmd":"SwapSplitPanes"}"#, IpcCommand::SwapSplitPanes),
            (r#"{"cmd":"CloseSplitView"}"#, IpcCommand::CloseSplitView),
            (
                r#"{"cmd":"SetSplitRatio","ratio":0.4}"#,
                IpcCommand::SetSplitRatio { ratio: 0.4 },
            ),
            (
                r#"{"cmd":"FocusSplitPane","pane":"secondary"}"#,
                IpcCommand::FocusSplitPane { pane: SplitPane::Secondary },
            ),
            (r#"{"cmd":"ToggleReaderView"}"#, IpcCommand::ToggleReaderView),
            (r#"{"cmd":"ExitReaderView"}"#, IpcCommand::ExitReaderView),
            (
                r##"{"cmd":"CreateTabGroup","name":"Work","color":"#D4A24C","tab_id":2}"##,
                IpcCommand::CreateTabGroup {
                    name: Some("Work".into()),
                    color: Some("#D4A24C".into()),
                    tab_id: Some(2),
                },
            ),
            (
                r#"{"cmd":"UpdateTabGroup","id":1,"name":"Home"}"#,
                IpcCommand::UpdateTabGroup {
                    id: 1,
                    name: Some("Home".into()),
                    color: None,
                    collapsed: None,
                },
            ),
            (r#"{"cmd":"RemoveTabGroup","id":1}"#, IpcCommand::RemoveTabGroup { id: 1 }),
            (
                r#"{"cmd":"ToggleTabGroupCollapsed","id":1,"collapsed":true}"#,
                IpcCommand::ToggleTabGroupCollapsed { id: 1, collapsed: Some(true) },
            ),
            (r#"{"cmd":"CloseTabGroup","id":1}"#, IpcCommand::CloseTabGroup { id: 1 }),
            (
                r#"{"cmd":"SetTabGroup","id":2,"group":1}"#,
                IpcCommand::SetTabGroup { id: 2, group: Some(1) },
            ),
        ];
        for (raw, expected) in samples {
            assert_eq!(parse_ipc(raw), Ok(expected), "failed on {raw}");
        }
        assert!(matches!(
            parse_ipc(r#"{"cmd":"UpdateSettings","settings":{"bookmarks_bar":false}}"#),
            Ok(IpcCommand::UpdateSettings { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SaveShortcuts","shortcuts":[{"title":"Docs","url":"https://d.test"}]}"#),
            Ok(IpcCommand::SaveShortcuts { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SaveShortcuts","shortcuts":[{"title":"X","url":"javascript:alert(1)"}]}"#),
            Err(IpcError::Validation(_))
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SaveShortcuts","shortcuts":[{"title":"X","url":"data:text/html,hi"}]}"#),
            Err(IpcError::Validation(_))
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SetChromeLayout","top_height":92,"sidebar_width":232}"#),
            Ok(IpcCommand::SetChromeLayout { top_height: 92.0, sidebar_width: Some(232.0), dpr: None })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SetChromeOverlay","open":true}"#),
            Ok(IpcCommand::SetChromeOverlay { open: true, height: None, full: None, page_menu_token: None })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SetChromeOverlay","open":true,"full":false,"height":248}"#),
            Ok(IpcCommand::SetChromeOverlay { open: true, height: Some(248), full: Some(false), page_menu_token: None })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SetChromeOverlay","open":true,"full":true}"#),
            Ok(IpcCommand::SetChromeOverlay { open: true, height: None, full: Some(true), page_menu_token: None })
        ));
        assert!(parse_ipc(r#"{"cmd":"SetChromeOverlay","open":true,"height":10001}"#).is_err());
        assert!(parse_ipc(r#"{"cmd":"SetChromeOverlay","open":true,"extra":1}"#).is_err());
        assert!(matches!(
            parse_ipc(r#"{"cmd":"HideChromePopup"}"#),
            Ok(IpcCommand::HideChromePopup)
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ShowChromePopup","x":10.0,"y":20.0,"width":280.0,"height":200.0,"payload":"{}"}"#),
            Ok(IpcCommand::ShowChromePopup { .. })
        ));
        assert!(parse_ipc(r#"{"cmd":"ShowChromePopup","x":10.0,"y":20.0,"width":0.0,"height":200.0,"payload":"{}"}"#).is_err());
        assert!(matches!(
            parse_ipc(r#"{"cmd":"SetReaderPrefs","font":"sans","delta":1}"#),
            Ok(IpcCommand::SetReaderPrefs { .. })
        ));
    }

    #[test]
    fn rejects_unknown_commands() {
        assert!(matches!(parse_ipc(r#"{"cmd":"RunShell","x":1}"#), Err(IpcError::Invalid(_))));
        assert!(matches!(parse_ipc(r#"{"cmd":"newtab"}"#), Err(IpcError::Invalid(_))));
        assert!(parse_ipc_or_warn(r#"{"cmd":"Eval","js":"alert(1)"}"#).is_none());
    }

    #[test]
    fn rejects_malformed_messages() {
        for raw in [
            "",
            "not json",
            "[]",
            "42",
            "null",
            r#""Back""#,
            r#"{}"#,
            r#"{"cmd":5}"#,
            r#"{"cmd":"SelectTab"}"#,
            r#"{"cmd":"SelectTab","id":"abc"}"#,
            r#"{"cmd":"SelectTab","id":-1}"#,
            r#"{"cmd":"Back","extra":true}"#,
            r#"{"cmd":"Zoom","direction":"sideways"}"#,
            r#"{"cmd":"OpenInternalPage","page":"nope"}"#,
            r#"{"cmd":"ReorderTab","id":1,"to_index":99999999}"#,
            r#"{"cmd":"UpdateSettings","settings":[1,2]}"#,
            r#"{"cmd":"DeleteBookmark","id":-3}"#,
            r#"{"cmd":"ToggleAdblockSite","host":"http://x/"}"#,
            r#"{"cmd":"SetTabLayout","layout":"diagonal"}"#,
            r#"{"cmd":"SetSplitRatio","ratio":null}"#,
            r#"{"cmd":"FocusSplitPane","pane":"middle"}"#,
            r#"{"cmd":"SetReaderPrefs","font":"comic"}"#,
            r#"{"cmd":"SetReaderPrefs","font_size":9}"#,
            r#"{"cmd":"CloseTabsDirection","id":1}"#,
            r#"{"cmd":"CloseTabsDirection","id":1,"direction":"left"}"#,
            r#"{"cmd":"CloseTabsDirection","direction":"before"}"#,
        ] {
            assert!(parse_ipc(raw).is_err(), "should reject {raw:?}");
            assert!(parse_ipc_or_warn(raw).is_none());
        }
    }

    #[test]
    fn rejects_oversized_messages() {
        let big = format!(r#"{{"cmd":"Navigate","input":"{}"}}"#, "a".repeat(MAX_IPC_BYTES));
        assert!(matches!(parse_ipc(&big), Err(IpcError::TooLarge(_))));
        let long_input = format!(r#"{{"cmd":"Navigate","input":"{}"}}"#, "a".repeat(MAX_INPUT_LEN + 1));
        assert!(matches!(parse_ipc(&long_input), Err(IpcError::Validation(_))));
    }

    #[test]
    fn events_serialize_with_event_tag_and_safe_script() {
        let ev = ChromeEvent::Toast { message: "hi\u{2028}</script>".into() };
        let s = serde_json::to_string(&ev).unwrap();
        assert!(s.starts_with(r#"{"event":"Toast""#));
        let script = ev.to_script();
        assert!(script.contains("__OXIDE_EVENT__"));
        assert!(!script.contains('\u{2028}'));
    }

    #[test]
    fn vault_commands_and_events_serialize() {
        assert!(matches!(parse_ipc(r#"{"cmd":"GetVaultState"}"#), Ok(IpcCommand::GetVaultState)));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"VaultSetup","password":"correct horse"}"#),
            Ok(IpcCommand::VaultSetup { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"VaultUnlock","password":"correct horse"}"#),
            Ok(IpcCommand::VaultUnlock { .. })
        ));
        assert!(matches!(parse_ipc(r#"{"cmd":"VaultLock"}"#), Ok(IpcCommand::VaultLock)));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"VaultChangePassword","current":"old-master","new_password":"new-master"}"#),
            Ok(IpcCommand::VaultChangePassword { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ListVaultEntries","query":"mail"}"#),
            Ok(IpcCommand::ListVaultEntries { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"RevealVaultEntry","id":3}"#),
            Ok(IpcCommand::RevealVaultEntry { id: 3 })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"AddVaultEntry","url":"https://example.com/","username":"ada","password":"secret"}"#),
            Ok(IpcCommand::AddVaultEntry { .. })
        ));
        assert!(parse_ipc(r#"{"cmd":"AddVaultEntry","url":"oxide://passwords","username":"a","password":"b"}"#).is_err());
        assert!(matches!(
            parse_ipc(r#"{"cmd":"LookupVaultOrigin"}"#),
            Ok(IpcCommand::LookupVaultOrigin)
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"GeneratePassword","length":16,"symbols":false}"#),
            Ok(IpcCommand::GeneratePassword { length: 16, symbols: false, .. })
        ));
        assert!(parse_ipc(r#"{"cmd":"GeneratePassword","length":4}"#).is_err());
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ImportVaultCsv","csv":"name,url,username,password,note\n"}"#),
            Ok(IpcCommand::ImportVaultCsv { .. })
        ));
        assert!(matches!(parse_ipc(r#"{"cmd":"ExportVaultCsv"}"#), Ok(IpcCommand::ExportVaultCsv)));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"FillVaultEntry","id":1}"#),
            Ok(IpcCommand::FillVaultEntry { id: 1 })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"OpenInternalPage","page":"passwords"}"#),
            Ok(IpcCommand::OpenInternalPage { page: crate::tabs::InternalPage::Passwords })
        ));

        let ev = ChromeEvent::VaultState {
            state: crate::vault::VaultStatus::Locked,
            private: false,
            auto_lock_minutes: 15,
            available: true,
        };
        let s = serde_json::to_string(&ev).unwrap();
        assert!(s.contains(r#""event":"VaultState""#));
        assert!(s.contains(r#""state":"locked""#));

        let redacted = redact_ipc_preview(r#"{"cmd":"VaultUnlock","password":"super-secret"}"#);
        assert!(!redacted.contains("super-secret"));
        assert!(redacted.contains("[redacted]"));
        let redacted = redact_ipc_preview("not-json vaultunlock password=super-secret");
        assert_eq!(redacted, "[redacted]");
        const { assert!(MAX_CSV_LEN * 2 < MAX_IPC_BYTES) };
        assert!(matches!(
            parse_ipc(r#"{"cmd":"UpdateVaultEntry","id":1,"url":"https://example.com/","username":"ada","password":""}"#),
            Ok(IpcCommand::UpdateVaultEntry { .. })
        ));
    }

    #[test]
    fn theme_commands_and_events_round_trip() {
        assert!(matches!(parse_ipc(r#"{"cmd":"GetThemes"}"#), Ok(IpcCommand::GetThemes)));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ApplyTheme","id":"forest-moss"}"#),
            Ok(IpcCommand::ApplyTheme { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"DeleteTheme","id":"copper-night"}"#),
            Ok(IpcCommand::DeleteTheme { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"DuplicateTheme","id":"warm-autumn"}"#),
            Ok(IpcCommand::DuplicateTheme { .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ExportTheme","id":"warm-autumn"}"#),
            Ok(IpcCommand::ExportTheme { .. })
        ));
        assert!(parse_ipc(r#"{"cmd":"ApplyTheme","id":"../etc"}"#).is_err());
        assert!(parse_ipc(r#"{"cmd":"ApplyTheme","id":""}"#).is_err());
        let save = r##"{"cmd":"SaveTheme","theme":{"name":"Copper Night","author":"Ada","description":"Custom","colors":{"bg":"#1E1510","surface":"#2A1D14","surface_2":"#3A2A1D","deep":"#150E0A","border":"#54402E","text":"#F4E8D8","muted":"#BFA98F","accent":"#C86D51","accent_2":"#D4A24C","olive":"#8FA84B"}}}"##;
        assert!(matches!(parse_ipc(save), Ok(IpcCommand::SaveTheme { .. })));
        assert!(parse_ipc(r##"{"cmd":"SaveTheme","theme":{"name":"X","colors":{"bg":"#1E1510"},"extra":1}}"##).is_err());
        let import = r#"{"cmd":"ImportTheme","contents":"{\"format\":\"oxide-theme\"}"}"#;
        assert!(matches!(parse_ipc(import), Ok(IpcCommand::ImportTheme { .. })));
        let huge = format!(
            r#"{{"cmd":"ImportTheme","contents":"{}"}}"#,
            "a".repeat(MAX_TOB_BYTES + 1)
        );
        assert!(parse_ipc(&huge).is_err());

        let catalog = crate::themes::ThemeStore::load(std::env::temp_dir().join(format!(
            "oxide-ipc-theme-{}",
            std::process::id()
        )))
        .catalog("warm-autumn", false);
        let ev = ChromeEvent::Themes { catalog };
        let s = serde_json::to_string(&ev).unwrap();
        assert!(s.contains(r#""event":"Themes""#));
        assert!(s.contains("warm-autumn"));
        let exported = ChromeEvent::ThemeExported {
            path: "/tmp/warm-autumn.tob".into(),
        };
        let s = serde_json::to_string(&exported).unwrap();
        assert!(s.contains(r#""event":"ThemeExported""#));
        let saved = ChromeEvent::ThemeSaved {
            theme: crate::themes::default_theme(),
        };
        let s = serde_json::to_string(&saved).unwrap();
        assert!(s.contains(r#""event":"ThemeSaved""#));
        let closed = serde_json::to_string(&ChromeEvent::OverlayClosed).unwrap();
        assert!(closed.contains(r#""event":"OverlayClosed""#));
    }

    #[test]
    fn extension_commands_parse_and_reject_bad_ids() {
        assert!(matches!(parse_ipc(r#"{"cmd":"GetExtensions"}"#), Ok(IpcCommand::GetExtensions)));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ExtensionInstallFile"}"#),
            Ok(IpcCommand::ExtensionInstallFile { path: None })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ExtensionInstallUnpacked","path":"/tmp/ext"}"#),
            Ok(IpcCommand::ExtensionInstallUnpacked { .. })
        ));
        assert!(parse_ipc(r#"{"cmd":"ExtensionSetEnabled","id":"../x","enabled":true}"#).is_err());
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ExtensionSetEnabled","id":"0123456789abcdef0123456789abcdef","enabled":false}"#),
            Ok(IpcCommand::ExtensionSetEnabled { enabled: false, .. })
        ));
        assert!(matches!(
            parse_ipc(r#"{"cmd":"ExtensionClosePopup"}"#),
            Ok(IpcCommand::ExtensionClosePopup)
        ));
        let ev = ChromeEvent::Extensions {
            extensions: vec![],
            private: false,
            can_install: true,
        };
        let s = serde_json::to_string(&ev).unwrap();
        assert!(s.contains(r#""event":"Extensions""#));
    }
}

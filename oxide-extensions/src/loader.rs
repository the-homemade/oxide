//! Extension Loader

use oxide_core::{OxideError, OxideResult, types::*};
use std::path::Path;
use std::fs;
use zip::ZipArchive;
use std::io::Read;
use ulid::Ulid;

/// Loaded extension
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct LoadedExtension {
    pub id: String,
    pub manifest: ExtensionManifest,
    pub path: String,
    pub enabled: bool,
    pub loaded_at: DateTime<Utc>,
}

/// Extension manifest (MV3-like)
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionManifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub author: Option<String>,
    pub homepage_url: Option<String>,
    pub icons: HashMap<String, String>,
    pub permissions: Vec<ExtensionPermission>,
    pub optional_permissions: Vec<ExtensionPermission>,
    pub host_permissions: Vec<String>,
    pub background: Option<ExtensionBackground>,
    pub content_scripts: Vec<ExtensionContentScript>,
    pub side_panel: Option<ExtensionSidePanel>,
    pub action: Option<ExtensionAction>,
    pub commands: HashMap<String, ExtensionCommand>,
    pub declarative_net_request: Option<ExtensionDNR>,
    pub web_accessible_resources: Vec<ExtensionWebAccessibleResource>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtensionPermission {
    ActiveTab,
    Tabs,
    History,
    Bookmarks,
    Downloads,
    Cookies,
    Storage,
    Scripting,
    WebNavigation,
    WebRequest,
    DeclarativeNetRequest,
    DeclarativeNetRequestWithHostAccess,
    Alarms,
    Identity,
    Notifications,
    ContextMenus,
    ClipboardRead,
    ClipboardWrite,
    DesktopCapture,
    TabCapture,
    TopSites,
    BrowsingData,
    Privacy,
    Proxy,
    FontSettings,
    InputIme,
    Management,
    OverrideKeys,
    PlatformKeys,
    Power,
    PrinterProvider,
    Printing,
    PrintingMetrics,
    Sessions,
    SystemCpu,
    SystemDisplay,
    SystemMemory,
    SystemStorage,
    Tts,
    VpnProvider,
    Wallpaper,
    AudioCapture,
    VideoCapture,
    DocumentScan,
    EnterpriseDeviceAttributes,
    EnterpriseHardwarePlatform,
    EnterpriseNetworkingAttributes,
    EnterprisePlatformKeys,
    FileBrowserHandler,
    FileSystem,
    FileSystemDirectory,
    FileSystemWrite,
    Hid,
    Serial,
    Usb,
    Bluetooth,
    Nfc,
    ScreenCapture,
    WindowManagement,
    LocalFontAccess,
    IdleDetection,
    WindowPlacement,
    // Custom
    AiAgent,
    Vault,
    Sync,
    Projects,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionBackground {
    pub service_worker: String,
    pub type_: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionContentScript {
    pub matches: Vec<String>,
    pub exclude_matches: Vec<String>,
    pub js: Vec<String>,
    pub css: Vec<String>,
    pub run_at: String,
    pub world: String,
    pub all_frames: bool,
    pub match_about_blank: bool,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionSidePanel {
    pub default_path: String,
    pub default_icon: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionAction {
    pub default_popup: Option<String>,
    pub default_icon: Option<String>,
    pub default_title: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionCommand {
    pub suggested_key: Option<HashMap<String, String>>,
    pub description: String,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionDNR {
    pub rule_resources: Vec<ExtensionDNRRuleResource>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionDNRRuleResource {
    pub id: String,
    pub enabled: bool,
    pub path: String,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct ExtensionWebAccessibleResource {
    pub resources: Vec<String>,
    pub matches: Vec<String>,
    pub extension_ids: Vec<String>,
    pub use_dynamic_url: bool,
}

use std::collections::HashMap;
use chrono::{DateTime, Utc};

/// Extension loader
pub struct ExtensionLoader {
    extensions_dir: Option<String>,
}

impl ExtensionLoader {
    pub fn new(extensions_dir: Option<String>) -> OxideResult<Self> {
        Ok(Self { extensions_dir })
    }
    
    /// Load extension from file (zip or directory)
    pub async fn load_from_file(&self, path: &str) -> OxideResult<LoadedExtension> {
        let path = Path::new(path);
        
        if path.is_dir() {
            self.load_from_directory(path).await
        } else if path.extension().map_or(false, |ext| ext == "zip" || ext == "crx") {
            self.load_from_archive(path).await
        } else {
            Err(OxideError::Extension("Invalid extension path".into()))
        }
    }
    
    async fn load_from_directory(&self, dir: &Path) -> OxideResult<LoadedExtension> {
        // Read manifest.json
        let manifest_path = dir.join("manifest.json");
        let manifest_content = fs::read_to_string(&manifest_path)
            .map_err(|e| OxideError::Extension(format!("Failed to read manifest: {}", e)))?;
        
        let mut manifest: ExtensionManifest = serde_json::from_str(&manifest_content)
            .map_err(|e| OxideError::Extension(format!("Invalid manifest: {}", e)))?;
        
        // Validate manifest
        self.validate_manifest(&manifest)?;
        
        // Generate ID if not present
        if manifest.id.is_empty() {
            manifest.id = Ulid::new().to_string();
        }
        
        Ok(LoadedExtension {
            id: manifest.id.clone(),
            manifest,
            path: dir.to_string_lossy().to_string(),
            enabled: true,
            loaded_at: Utc::now(),
        })
    }
    
    async fn load_from_archive(&self, archive_path: &Path) -> OxideResult<LoadedExtension> {
        // Extract zip and load
        Err(OxideError::Extension("Archive loading not implemented".into()))
    }
    
    fn validate_manifest(&self, manifest: &ExtensionManifest) -> OxideResult<()> {
        if manifest.manifest_version != 3 {
            return Err(OxideError::Extension("Only manifest version 3 supported".into()));
        }
        
        if manifest.name.is_empty() {
            return Err(OxideError::Extension("Extension name is required".into()));
        }
        
        if manifest.version.is_empty() {
            return Err(OxideError::Extension("Extension version is required".into()));
        }
        
        Ok(())
    }
}

use std::path::Path;
use std::fs;
use std::collections::HashMap;
use chrono::{DateTime, Utc};
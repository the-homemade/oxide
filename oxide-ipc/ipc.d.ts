// Oxide IPC — TypeScript definitions for webview

interface Window {
    __oxide_invoke: (cmd: string, data: any) => Promise<any>;
    __oxide_listen: (event: string, handler: (data: any) => void) => () => void;
    oxide: OxideApi;
    chrome: {
        webview: {
            postMessage: (message: any) => void;
            addEventListener: (event: string, handler: (e: MessageEvent) => void) => void;
        };
    };
}

interface OxideApi {
    tabs: {
        create: (config: TabConfig) => Promise<TabId>;
        close: (tabId: TabId) => Promise<void>;
        activate: (tabId: TabId) => Promise<void>;
        move: (tabId: TabId, index: number, groupId?: TabGroupId) => Promise<void>;
        pin: (tabId: TabId, pinned: boolean) => Promise<void>;
        mute: (tabId: TabId, muted: boolean) => Promise<void>;
        discard: (tabId: TabId, discarded: boolean) => Promise<void>;
        reload: (tabId: TabId, bypassCache: boolean) => Promise<void>;
        goBack: (tabId: TabId) => Promise<void>;
        goForward: (tabId: TabId) => Promise<void>;
        stop: (tabId: TabId) => Promise<void>;
    };
    
    navigate: (tabId: TabId, url: string) => Promise<NavigationId>;
    
    tabGroups: {
        create: (label: string, color: string, tabIds: TabId[]) => Promise<TabGroupId>;
        update: (groupId: TabGroupId, changes: TabGroupChanges) => Promise<void>;
        close: (groupId: TabGroupId) => Promise<void>;
    };
    
    scripts: {
        execute: (tabId: TabId, script: string, world: ScriptWorld) => Promise<ScriptResult>;
        evaluate: (tabId: TabId, script: string, world: ScriptWorld) => Promise<any>;
        getPageText: (tabId: TabId) => Promise<string>;
        getPageHtml: (tabId: TabId) => Promise<string>;
    };
    
    capture: {
        screenshot: (tabId: TabId, format: ScreenshotFormat, area?: ScreenshotArea) => Promise<Uint8Array>;
        pdf: (tabId: TabId, options: PrintOptions) => Promise<Uint8Array>;
    };
    
    devtools: {
        open: (tabId: TabId) => Promise<void>;
        close: (tabId: TabId) => Promise<void>;
    };
    
    bookmarks: {
        getAll: () => Promise<Bookmark[]>;
        create: (bookmark: Bookmark) => Promise<Bookmark>;
        update: (id: string, title?: string, url?: string) => Promise<void>;
        delete: (id: string) => Promise<void>;
    };
    
    history: {
        getAll: (limit?: number, offset?: number) => Promise<HistoryEntry[]>;
        search: (query: string, limit?: number) => Promise<HistoryEntry[]>;
        delete: (id: string) => Promise<void>;
        clear: () => Promise<void>;
    };
    
    readingList: {
        getAll: (includeArchived?: boolean) => Promise<ReadingListEntry[]>;
        add: (entry: ReadingListEntry) => Promise<ReadingListEntry>;
        update: (id: string, read?: boolean, archived?: boolean) => Promise<void>;
        delete: (id: string) => Promise<void>;
    };
    
    config: {
        get: (path: string) => Promise<any>;
        set: (path: string, value: any) => Promise<void>;
        getAll: () => Promise<Config>;
        reset: (path: string) => Promise<void>;
    };
    
    themes: {
        getCurrent: () => Promise<Theme>;
        set: (themeId: string) => Promise<void>;
        getAll: () => Promise<Theme[]>;
        import: (theme: Theme) => Promise<void>;
        export: (themeId: string) => Promise<Theme>;
        delete: (themeId: string) => Promise<void>;
    };
    
    ai: {
        chat: (request: AiChatRequest) => Promise<AiChatResponse>;
        cancel: (requestId: string) => Promise<void>;
        quickAction: (actionId: string, tabId?: TabId) => Promise<void>;
        getSettings: () => Promise<AiConfig>;
        updateSettings: (changes: Partial<AiConfig>) => Promise<void>;
    };
    
    agent: {
        run: (goal: string, permissions: AgentPermissions, tabIds: TabId[]) => Promise<string>;
        pause: (requestId: string) => Promise<void>;
        resume: (requestId: string) => Promise<void>;
        stop: (requestId: string) => Promise<void>;
        confirm: (requestId: string, stepId: string, allowed: boolean) => Promise<void>;
        getStatus: (requestId: string) => Promise<AgentStatus>;
    };
    
    adblock: {
        getStats: () => Promise<AdBlockStats>;
        setEnabled: (enabled: boolean) => Promise<void>;
        addRule: (rule: RequestRule) => Promise<void>;
        removeRule: (ruleId: string) => Promise<void>;
        getRules: () => Promise<RequestRule[]>;
        addAllowlist: (domain: string) => Promise<void>;
        removeAllowlist: (domain: string) => Promise<void>;
        elementPickerStart: (tabId: TabId) => Promise<void>;
        elementPickerCancel: () => Promise<void>;
    };
    
    vault: {
        unlock: (method: VaultUnlockMethod) => Promise<void>;
        lock: () => Promise<void>;
        getStatus: () => Promise<VaultStatus>;
        createEntry: (entry: VaultEntry) => Promise<VaultEntry>;
        updateEntry: (id: string, changes: Partial<VaultEntry>) => Promise<void>;
        deleteEntry: (id: string) => Promise<void>;
        getEntries: (type?: string) => Promise<VaultEntry[]>;
        autofill: (tabId: TabId, origin: string) => Promise<void>;
        generatePassword: (options: PasswordGeneratorOptions) => Promise<string>;
    };
    
    sync: {
        start: (types: SyncType[]) => Promise<void>;
        getStatus: () => Promise<SyncStatus>;
        getKeys: () => Promise<SyncKeys>;
        rotateKeys: () => Promise<void>;
        showRecoveryKey: () => Promise<string>;
    };
    
    extensions: {
        getAll: () => Promise<ExtensionInfo[]>;
        enable: (id: string, enabled: boolean) => Promise<void>;
        uninstall: (id: string) => Promise<void>;
        installFromFile: (path: string) => Promise<void>;
        installFromUrl: (url: string) => Promise<void>;
    };
    
    projects: {
        getAll: () => Promise<Project[]>;
        create: (project: Project) => Promise<Project>;
        update: (id: string, changes: Partial<Project>) => Promise<void>;
        delete: (id: string) => Promise<void>;
        openAllTabs: (id: string) => Promise<void>;
        sleepTabs: (id: string) => Promise<void>;
        export: (id: string) => Promise<string>;
    };
    
    resources: {
        getAll: (windowId: WindowId) => Promise<Record<TabId, ResourceUsage>>;
        getTab: (windowId: WindowId, tabId: TabId) => Promise<ResourceUsage>;
        sleepTab: (windowId: WindowId, tabId: TabId) => Promise<void>;
        stopTab: (windowId: WindowId, tabId: TabId) => Promise<void>;
    };
    
    panicLock: {
        trigger: () => Promise<void>;
        getStatus: () => Promise<PanicLockStatus>;
        unlock: (password: string) => Promise<void>;
    };
    
    custom: {
        getCss: () => Promise<string>;
        setCss: (css: string) => Promise<void>;
        getJs: () => Promise<string>;
        setJs: (js: string) => Promise<void>;
    };
    
    userscripts: {
        getAll: () => Promise<UserscriptConfig[]>;
        add: (script: UserscriptConfig) => Promise<UserscriptConfig>;
        update: (id: string, changes: Partial<UserscriptConfig>) => Promise<void>;
        delete: (id: string) => Promise<void>;
    };
    
    messenger: {
        addAccount: (account: MessengerAccount) => Promise<void>;
        removeAccount: (id: string) => Promise<void>;
        toggle: (id: string, enabled: boolean) => Promise<void>;
    };
    
    on: (event: string, handler: (data: any) => void) => () => void;
    off: (event: string, handler: (data: any) => void) => void;
}

// Type definitions matching Rust types

type Ulid = string;
type TabId = Ulid;
type TabGroupId = Ulid;
type WindowId = Ulid;
type WorkspaceId = Ulid;
type NavigationId = number;
type DownloadId = number;

interface TabConfig {
    url?: string;
    background?: boolean;
    group_id?: TabGroupId;
    pinned?: boolean;
    private?: boolean;
}

interface TabState {
    id: TabId;
    index: number;
    title: string;
    url: string;
    favicon?: string;
    loading: boolean;
    muted: boolean;
    pinned: boolean;
    group_id?: TabGroupId;
    is_private: boolean;
    discarded: boolean;
}

interface TabGroup {
    id: TabGroupId;
    label: string;
    color: string;
    collapsed: boolean;
    tab_ids: TabId[];
}

interface TabGroupChanges {
    label?: string;
    color?: string;
    collapsed?: boolean;
}

interface ScriptWorld {
    type: 'main' | 'isolated';
}

interface ScriptResult {
    value?: any;
    exception?: string;
}

interface ScreenshotFormat {
    type: 'png' | 'jpeg' | 'webp';
}

interface ScreenshotArea {
    x: number;
    y: number;
    width: number;
    height: number;
}

interface PrintOptions {
    landscape: boolean;
    paper_width: number;
    paper_height: number;
    margin_top: number;
    margin_right: number;
    margin_bottom: number;
    margin_left: number;
    print_background: boolean;
    scale: number;
}

interface Bookmark {
    id: Ulid;
    title: string;
    url: string;
    parent_id?: Ulid;
    index: number;
    created_at: string;
    updated_at: string;
}

interface HistoryEntry {
    id: Ulid;
    url: string;
    title: string;
    visit_count: number;
    last_visit: string;
    typed_count: number;
}

interface ReadingListEntry {
    id: Ulid;
    url: string;
    title: string;
    excerpt?: string;
    content_html?: string;
    added_at: string;
    read_at?: string;
    archived: boolean;
}

interface Config {
    version: number;
    general: GeneralConfig;
    appearance: AppearanceConfig;
    tabs: TabsConfig;
    toolbar: ToolbarConfig;
    sidebar: SidebarConfig;
    new_tab: NewTabConfig;
    search: SearchConfig;
    privacy: PrivacyConfig;
    ai: AiConfig;
    sync: SyncConfig;
    shortcuts: ShortcutsConfig;
    advanced: AdvancedConfig;
    extensions: ExtensionsConfig;
}

interface GeneralConfig {
    language: string;
    auto_update: boolean;
    check_updates_on_startup: boolean;
    send_crash_reports: boolean;
    send_usage_stats: boolean;
    hardware_acceleration: boolean;
    startup_behavior: 'new_tab_page' | 'homepage' | 'restore_session' | 'last_opened_tabs';
    restore_session: boolean;
    confirm_close_multiple_tabs: boolean;
    confirm_close_window: boolean;
}

interface AppearanceConfig {
    theme_mode: 'light' | 'dark' | 'system' | 'custom';
    theme_id: string;
    custom_theme?: ThemeOverride;
    font_ui: string;
    font_heading: string;
    font_mono: string;
    font_size: number;
    font_scale: number;
    density: 'compact' | 'normal' | 'spacious';
    animations: boolean;
    reduced_motion: boolean;
    seasonal_effects: boolean;
    theme_priority: 'season_over_time' | 'time_over_season' | 'manual_only';
}

interface ThemeOverride {
    variables: Record<string, string>;
}

interface TabsConfig {
    tab_bar_position: 'top' | 'left' | 'right';
    vertical_tabs_collapsed: boolean;
    show_tab_icons: boolean;
    show_tab_close_button: 'always' | 'hover' | 'active_only' | 'never';
    tab_width: 'fixed' | 'medium' | 'wide' | 'flexible';
    new_tab_position: 'after_current' | 'at_end' | 'at_start' | 'after_group';
    close_tab_behavior: 'activate_previous' | 'activate_next' | 'activate_last_used' | 'activate_first';
    discard_inactive_tabs: boolean;
    discard_timeout_minutes: number;
    tab_groups_enabled: boolean;
    tab_group_colors: string[];
    pinned_tab_size: number;
    double_click_to_close: boolean;
    middle_click_to_close: boolean;
}

interface ToolbarConfig {
    show_back_forward: boolean;
    show_reload: boolean;
    show_home: boolean;
    home_url: string;
    show_bookmarks_bar: boolean;
    bookmarks_bar_behavior: 'always' | 'new_tab_only' | 'never';
    address_bar_search: boolean;
    address_bar_suggestions: boolean;
    show_extension_icons: boolean;
    show_profile_avatar: boolean;
}

interface SidebarConfig {
    position: 'left' | 'right';
    width: number;
    collapsed_width: number;
    auto_collapse: boolean;
    show_workspaces: boolean;
    show_messengers: boolean;
    show_music: boolean;
    show_reading_list: boolean;
    show_history: boolean;
    show_downloads: boolean;
    show_extensions: boolean;
    messenger_accounts: MessengerAccount[];
}

interface MessengerAccount {
    id: string;
    service: 'whatsapp' | 'telegram' | 'discord' | 'slack' | 'messenger' | 'signal' | 'custom';
    name: string;
    enabled: boolean;
}

interface NewTabConfig {
    show_wordmark: boolean;
    show_search_box: boolean;
    search_box_engine: string;
    show_shortcuts: boolean;
    shortcuts_count: number;
    shortcuts_pinned_only: boolean;
    background: 'solid' | 'gradient' | 'image' | 'daily';
    widgets: ('clock' | 'weather' | 'todo' | 'notes' | 'focus_timer' | 'shortcuts' | 'bookmarks' | 'history' | 'reading_list')[];
}

interface SearchConfig {
    default_engine: string;
    engines: SearchEngine[];
    shortcuts: SearchShortcut[];
    show_suggestions: boolean;
    suggest_in_address_bar: boolean;
}

interface SearchEngine {
    id: string;
    name: string;
    url_template: string;
    suggest_url_template?: string;
    icon_url?: string;
    is_default: boolean;
    uses_post: boolean;
}

interface SearchShortcut {
    trigger: string;
    name: string;
    url_template: string;
    is_default: boolean;
}

interface PrivacyConfig {
    ad_blocker_enabled: boolean;
    ad_blocker_lists: string[];
    ad_blocker_custom_rules: string[];
    ad_blocker_allowlist: string[];
    block_third_party_cookies: boolean;
    block_cookie_banners: boolean;
    https_only_mode: boolean;
    do_not_track: boolean;
    clear_on_exit: ClearOnExitConfig;
    fingerprinting_protection: boolean;
    referral_header_trim: boolean;
}

interface ClearOnExitConfig {
    history: boolean;
    cookies: boolean;
    cache: boolean;
    downloads: boolean;
    form_data: boolean;
    passwords: boolean;
    site_settings: boolean;
}

interface AiConfig {
    enabled: boolean;
    endpoint: string;
    model: string;
    api_key_keychain_entry: string;
    system_prompt: string;
    send_page_context: boolean;
    temperature: number;
    max_tokens: number;
    quick_actions: AiQuickAction[];
    agent_permissions: AgentPermissions;
    project_ai_enabled: boolean;
}

interface AiQuickAction {
    id: string;
    name: string;
    prompt: string;
    icon: string;
}

interface AiChatRequest {
    messages: AiMessage[];
    model: string;
    temperature?: number;
    max_tokens?: number;
    stream: boolean;
    system_prompt?: string;
    page_context?: string;
}

interface AiMessage {
    role: 'system' | 'user' | 'assistant' | 'tool';
    content: string;
    timestamp: string;
    metadata?: AiMessageMetadata;
}

interface AiMessageMetadata {
    model?: string;
    tokens?: number;
    source_tabs?: Ulid[];
}

interface AiChatResponse {
    id: string;
    model: string;
    choices: AiChoice[];
    usage?: AiUsage;
}

interface AiChoice {
    index: number;
    message: AiMessage;
    finish_reason?: string;
}

interface AiUsage {
    prompt_tokens: number;
    completion_tokens: number;
    total_tokens: number;
}

interface AgentPermissions {
    allow_navigation: boolean;
    allow_click: boolean;
    allow_type: boolean;
    allow_scroll: boolean;
    allow_extract: boolean;
    allow_script: boolean;
    allow_form_fill: 'allow' | 'ask' | 'block';
    allow_submit: 'allow' | 'ask' | 'block';
    allow_purchase: 'allow' | 'ask' | 'block';
    allow_login: 'allow' | 'ask' | 'block';
}

interface AgentStatus {
    request_id: string;
    status: 'running' | 'paused' | 'completed' | 'failed' | 'cancelled';
    steps: AgentStep[];
}

interface AgentStep {
    id: Ulid;
    action: AgentAction;
    status: 'pending' | 'running' | 'paused' | 'completed' | 'failed' | 'cancelled' | 'awaiting_confirmation';
    result?: any;
    error?: string;
    started_at: string;
    completed_at?: string;
}

type AgentAction = 
    | { type: 'navigate'; url: string; tab_id?: Ulid }
    | { type: 'click'; selector: string; tab_id: Ulid }
    | { type: 'type'; selector: string; text: string; tab_id: Ulid; submit: boolean }
    | { type: 'scroll'; direction: 'up' | 'down' | 'left' | 'right'; amount: number; tab_id: Ulid }
    | { type: 'wait'; ms: number; condition?: string }
    | { type: 'extract_text'; selector?: string; tab_id: Ulid }
    | { type: 'extract_html'; selector?: string; tab_id: Ulid }
    | { type: 'execute_script'; script: string; tab_id: Ulid }
    | { type: 'new_tab'; url?: string }
    | { type: 'close_tab'; tab_id: Ulid }
    | { type: 'switch_tab'; tab_id: Ulid }
    | { type: 'screenshot'; tab_id: Ulid; area?: ScreenshotArea }
    | { type: 'form_fill'; selector: string; data: Record<string, string>; tab_id: Ulid }
    | { type: 'submit'; selector: string; tab_id: Ulid }
    | { type: 'purchase'; tab_id: Ulid }
    | { type: 'login'; tab_id: Ulid };

interface AdBlockStats {
    total_blocked: number;
    ads_blocked: number;
    trackers_blocked: number;
    cookies_blocked: number;
    cosmetic_filters_applied: number;
    per_domain: Record<string, DomainStats>;
    per_day: Record<string, DayStats>;
}

interface DomainStats {
    blocked: number;
    allowed: number;
}

interface DayStats {
    date: string;
    blocked: number;
}

interface RequestRule {
    id: string;
    pattern: string;
    action: 'block' | 'allow' | 'redirect' | 'upgrade_insecure';
    resource_types: ResourceType[];
    domains: string[];
    excluded_domains: string[];
}

type ResourceType = 
    | 'main_frame' | 'sub_frame' | 'stylesheet' | 'script' | 'image' | 'font'
    | 'object' | 'xmlhttprequest' | 'ping' | 'csp_report' | 'media'
    | 'websocket' | 'webtransport' | 'other';

interface VaultEntry {
    type: 'password' | 'card' | 'passkey' | 'secure_note';
    id: Ulid;
    // Password
    origin?: string;
    username?: string;
    password?: string;
    totp_secret?: string;
    notes?: string;
    // Card
    name?: string;
    number?: string;
    expiry_month?: number;
    expiry_year?: number;
    // Passkey
    credential_id?: number[];
    public_key?: number[];
    relying_party?: string;
    user_name?: string;
    user_display_name?: string;
    // Secure note
    title?: string;
    content?: string;
    created_at: string;
    updated_at: string;
}

interface VaultStatus {
    locked: boolean;
    unlock_method?: 'password' | 'biometric' | 'device_credential';
}

interface PasswordGeneratorOptions {
    length: number;
    uppercase: boolean;
    lowercase: boolean;
    numbers: boolean;
    symbols: boolean;
    exclude_similar: boolean;
    exclude_ambiguous: boolean;
}

interface SyncType {
    type: 'passwords' | 'cards' | 'bookmarks' | 'history' | 'tabs' | 'notes' | 'settings' | 'extensions';
}

interface SyncStatus {
    state: 'disconnected' | 'connecting' | 'connected' | 'syncing' | 'error' | 'paused';
    last_synced?: string;
    pending: number;
    error?: string;
}

interface SyncKeys {
    identity_keypair: X25519KeyPair;
    encryption_key: number[]; // 32 bytes
    recovery_mnemonic: string;
    created_at: string;
    rotated_at?: string;
}

interface X25519KeyPair {
    private: number[]; // 32 bytes
    public: number[]; // 32 bytes
}

interface ExtensionInfo {
    id: string;
    manifest: ExtensionManifest;
    enabled: boolean;
}

interface ExtensionManifest {
    manifest_version: number;
    name: string;
    version: string;
    description?: string;
    author?: string;
    homepage_url?: string;
    icons: Record<string, string>;
    permissions: ExtensionPermission[];
    optional_permissions: ExtensionPermission[];
    host_permissions: string[];
    background?: ExtensionBackground;
    content_scripts: ExtensionContentScript[];
    side_panel?: ExtensionSidePanel;
    action?: ExtensionAction;
    commands: Record<string, ExtensionCommand>;
    declarative_net_request?: ExtensionDNR;
    web_accessible_resources: ExtensionWebAccessibleResource[];
}

type ExtensionPermission = 
    | 'activeTab' | 'tabs' | 'history' | 'bookmarks' | 'downloads' | 'cookies'
    | 'storage' | 'scripting' | 'webNavigation' | 'webRequest' | 'declarativeNetRequest'
    | 'declarativeNetRequestWithHostAccess' | 'alarms' | 'identity' | 'notifications'
    | 'contextMenus' | 'clipboardRead' | 'clipboardWrite' | 'desktopCapture' | 'tabCapture'
    | 'topSites' | 'browsingData' | 'privacy' | 'proxy' | 'fontSettings' | 'inputIme'
    | 'management' | 'overrideKeys' | 'platformKeys' | 'power' | 'printerProvider'
    | 'printing' | 'printingMetrics' | 'sessions' | 'systemCpu' | 'systemDisplay'
    | 'systemMemory' | 'systemStorage' | 'tts' | 'vpnProvider' | 'wallpaper'
    | 'audioCapture' | 'videoCapture' | 'documentScan' | 'enterpriseDeviceAttributes'
    | 'enterpriseHardwarePlatform' | 'enterpriseNetworkingAttributes' | 'enterprisePlatformKeys'
    | 'fileBrowserHandler' | 'fileSystem' | 'fileSystemDirectory' | 'fileSystemWrite'
    | 'hid' | 'serial' | 'usb' | 'bluetooth' | 'nfc' | 'screenCapture' | 'windowManagement'
    | 'localFontAccess' | 'idleDetection' | 'windowPlacement'
    | 'aiAgent' | 'vault' | 'sync' | 'projects';

interface ExtensionBackground {
    service_worker: string;
    type?: string;
}

interface ExtensionContentScript {
    matches: string[];
    exclude_matches: string[];
    js: string[];
    css: string[];
    run_at: 'document_start' | 'document_end' | 'document_idle';
    world: 'ISOLATED' | 'MAIN';
    all_frames: boolean;
    match_about_blank: boolean;
}

interface ExtensionSidePanel {
    default_path: string;
    default_icon?: string;
}

interface ExtensionAction {
    default_popup?: string;
    default_icon?: string;
    default_title?: string;
}

interface ExtensionCommand {
    suggested_key?: Record<string, string>;
    description: string;
}

interface ExtensionDNR {
    rule_resources: ExtensionDNRRuleResource[];
}

interface ExtensionDNRRuleResource {
    id: string;
    enabled: boolean;
    path: string;
}

interface ExtensionWebAccessibleResource {
    resources: string[];
    matches: string[];
    extension_ids: string[];
    use_dynamic_url: boolean;
}

interface Project {
    id: Ulid;
    name: string;
    description?: string;
    color: string;
    icon?: string;
    tab_ids: Ulid[];
    note_ids: Ulid[];
    link_ids: Ulid[];
    created_at: string;
    updated_at: string;
    archived: boolean;
}

interface ResourceUsage {
    cpu_percent: number;
    memory_bytes: number;
    gpu_memory_bytes: number;
    network_rx_bytes: number;
    network_tx_bytes: number;
}

interface PanicLockStatus {
    enabled: boolean;
    locked: boolean;
    attempts: number;
    lockout_until?: string;
}

interface UserscriptConfig {
    id: Ulid;
    name: string;
    match_patterns: string[];
    exclude_patterns: string[];
    script: string;
    enabled: boolean;
    run_at: string;
}

interface VaultUnlockMethod =
    | { type: 'password'; password: string }
    | { type: 'biometric' }
    | { type: 'device_credential' };

interface Theme {
    id: string;
    name: string;
    description?: string;
    author?: string;
    version: string;
    variables: Record<string, string>;
    seasonal_variants?: SeasonalVariants;
    time_variants?: TimeVariants;
}

interface SeasonalVariants {
    spring: Record<string, string>;
    summer: Record<string, string>;
    autumn: Record<string, string>;
    winter: Record<string, string>;
}

interface TimeVariants {
    dawn: Record<string, string>;
    daylight: Record<string, string>;
    golden_hour: Record<string, string>;
    blue_hour: Record<string, string>;
    cybercore: Record<string, string>;
}
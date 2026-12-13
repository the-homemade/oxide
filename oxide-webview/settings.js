// Oxide Settings Page Logic

const DEFAULT_CONFIG = {
    version: 1,
    general: {
        language: 'en-US',
        auto_update: true,
        check_updates_on_startup: true,
        send_crash_reports: false,
        send_usage_stats: false,
        hardware_acceleration: true,
        startup_behavior: 'restore_session',
        restore_session: true,
        confirm_close_multiple_tabs: true,
        confirm_close_window: true,
    },
    appearance: {
        theme_mode: 'system',
        theme_id: 'autumn',
        custom_theme: null,
        font_ui: 'Inter',
        font_heading: 'Space Grotesk',
        font_mono: 'JetBrains Mono',
        font_size: 14,
        font_scale: 1.0,
        density: 'normal',
        animations: true,
        reduced_motion: false,
        seasonal_effects: true,
        theme_priority: 'season_over_time',
    },
    tabs: {
        tab_bar_position: 'top',
        vertical_tabs_collapsed: false,
        show_tab_icons: true,
        show_tab_close_button: 'hover',
        tab_width: 'medium',
        new_tab_position: 'after_current',
        close_tab_behavior: 'activate_previous',
        discard_inactive_tabs: true,
        discard_timeout_minutes: 30,
        tab_groups_enabled: true,
        tab_group_colors: ['#EE8434', '#3B82F6', '#22C55E', '#F59E0B', '#A855F7', '#EC4899', '#06B6D4', '#EF4444'],
        pinned_tab_size: 36,
        double_click_to_close: false,
        middle_click_to_close: true,
    },
    toolbar: {
        show_back_forward: true,
        show_reload: true,
        show_home: false,
        home_url: 'https://duckduckgo.com',
        show_bookmarks_bar: false,
        bookmarks_bar_behavior: 'new_tab_only',
        address_bar_search: true,
        address_bar_suggestions: true,
        show_extension_icons: true,
        show_profile_avatar: true,
    },
    sidebar: {
        position: 'left',
        width: 280,
        collapsed_width: 48,
        auto_collapse: false,
        show_workspaces: true,
        show_messengers: true,
        show_music: true,
        show_reading_list: true,
        show_history: true,
        show_downloads: true,
        show_extensions: true,
        messenger_accounts: [],
    },
    new_tab: {
        show_wordmark: true,
        show_search_box: true,
        search_box_engine: 'duckduckgo',
        show_shortcuts: true,
        shortcuts_count: 8,
        shortcuts_pinned_only: false,
        background: 'gradient',
        widgets: ['clock', 'weather', 'focus_timer'],
    },
    search: {
        default_engine: 'duckduckgo',
        engines: [
            { id: 'duckduckgo', name: 'DuckDuckGo', url_template: 'https://duckduckgo.com/?q={query}', suggest_url_template: 'https://duckduckgo.com/ac/?q={query}', icon_url: 'https://duckduckgo.com/favicon.ico', is_default: true, uses_post: false },
            { id: 'brave', name: 'Brave Search', url_template: 'https://search.brave.com/search?q={query}', suggest_url_template: 'https://search.brave.com/api/suggest?q={query}', icon_url: 'https://search.brave.com/favicon.ico', is_default: false, uses_post: false },
            { id: 'google', name: 'Google', url_template: 'https://www.google.com/search?q={query}', suggest_url_template: 'https://www.google.com/complete/search?q={query}', icon_url: 'https://www.google.com/favicon.ico', is_default: false, uses_post: false },
        ],
        shortcuts: [
            { trigger: 'gh', name: 'GitHub', url_template: 'https://github.com/search?q={query}', is_default: true },
            { trigger: 'ddg', name: 'DuckDuckGo', url_template: 'https://duckduckgo.com/?q={query}', is_default: true },
            { trigger: 'wiki', name: 'Wikipedia', url_template: 'https://en.wikipedia.org/w/index.php?search={query}', is_default: true },
            { trigger: 'yt', name: 'YouTube', url_template: 'https://www.youtube.com/results?search_query={query}', is_default: true },
            { trigger: 'npm', name: 'npm', url_template: 'https://www.npmjs.com/search?q={query}', is_default: true },
            { trigger: 'crates', name: 'crates.io', url_template: 'https://crates.io/search?q={query}', is_default: true },
        ],
        show_suggestions: true,
        suggest_in_address_bar: true,
    },
    privacy: {
        ad_blocker_enabled: true,
        ad_blocker_lists: ['easylist', 'easyprivacy'],
        ad_blocker_custom_rules: [],
        ad_blocker_allowlist: [],
        block_third_party_cookies: false,
        block_cookie_banners: true,
        https_only_mode: false,
        do_not_track: true,
        clear_on_exit: { history: false, cookies: false, cache: false, downloads: false, form_data: false, passwords: false, site_settings: false },
        fingerprinting_protection: false,
        referral_header_trim: false,
    },
    ai: {
        enabled: true,
        endpoint: 'https://integrate.api.nvidia.com/v1',
        model: 'meta/llama-3.3-70b-instruct',
        api_key_keychain_entry: 'oxide.ai.api_key',
        system_prompt: 'You are a helpful AI assistant integrated into the Oxide browser. You have access to the current page content when the user enables it. Be concise and helpful.',
        send_page_context: false,
        temperature: 0.7,
        max_tokens: 4096,
        quick_actions: [
            { id: 'summarize', name: 'Summarize Page', prompt: 'Summarize the current page in 3-5 bullet points.', icon: 'file-text' },
            { id: 'explain', name: 'Explain Selection', prompt: 'Explain the selected text in simple terms.', icon: 'lightbulb' },
            { id: 'translate', name: 'Translate', prompt: 'Translate the selected text or page to English.', icon: 'globe' },
        ],
        agent_permissions: {
            allow_navigation: true,
            allow_click: true,
            allow_type: true,
            allow_scroll: true,
            allow_extract: true,
            allow_script: true,
            allow_form_fill: 'ask',
            allow_submit: 'ask',
            allow_purchase: 'block',
            allow_login: 'block',
        },
        project_ai_enabled: true,
    },
    sync: {
        enabled: false,
        server_url: 'https://sync.oxide-browser.example',
        username: '',
        encrypt_local: true,
        sync_passwords: true,
        sync_cards: true,
        sync_bookmarks: true,
        sync_history: true,
        sync_tabs: true,
        sync_notes: true,
        sync_settings: false,
        sync_extensions: false,
    },
    shortcuts: {
        keybinds: [],
        mouse_gestures: [],
        command_bar_enabled: true,
        command_bar_shortcut: 'Ctrl+K',
    },
    advanced: {
        custom_css: '',
        custom_js: '',
        userscripts: [],
        experimental_flags: {},
        debug_menu: false,
        devtools_shortcut: true,
        log_level: 'info',
    },
    extensions: {
        enabled: true,
        developer_mode: false,
        allow_local_files: false,
        extensions_dir: null,
    },
};

const THEMES = [
    { id: 'autumn', name: 'Autumn', preview: 'linear-gradient(135deg, #EE8434 0%, #F59B5A 100%)' },
    { id: 'blossom', name: 'Blossom', preview: 'linear-gradient(135deg, #D67ADB 0%, #E095E5 100%)' },
    { id: 'sunny-coast', name: 'Sunny Coast', preview: 'linear-gradient(135deg, #00D4AA 0%, #2AE8C4 100%)' },
    { id: 'frost', name: 'Frost', preview: 'linear-gradient(135deg, #60C4E8 0%, #80D0F0 100%)' },
    { id: 'cybercore', name: 'Cybercore', preview: 'linear-gradient(135deg, #00FFFF 0%, #40FFFF 100%)' },
];

const AVAILABLE_WIDGETS = [
    { id: 'clock', name: 'Clock', description: 'Current time and date' },
    { id: 'weather', name: 'Weather', description: 'Current weather conditions' },
    { id: 'todo', name: 'To-Do', description: 'Quick task list' },
    { id: 'notes', name: 'Notes', description: 'Scratchpad for quick notes' },
    { id: 'focus_timer', name: 'Focus Timer', description: 'Pomodoro-style timer' },
    { id: 'shortcuts', name: 'Shortcuts', description: 'Frequently visited sites' },
    { id: 'bookmarks', name: 'Bookmarks', description: 'Quick access to bookmarks' },
    { id: 'history', name: 'History', description: 'Recently visited pages' },
    { id: 'reading_list', name: 'Reading List', description: 'Saved articles to read later' },
];

let config = { ...DEFAULT_CONFIG };
let currentCategory = 'general';

function getPath(obj, path) {
    return path.split('.').reduce((o, k) => o?.[k], obj);
}

function setPath(obj, path, value) {
    const keys = path.split('.');
    const last = keys.pop();
    const target = keys.reduce((o, k) => o[k] = o[k] || {}, obj);
    target[last] = value;
}

async function loadConfig() {
    try {
        if (window.oxide?.config?.getAll) {
            const loaded = await window.oxide.config.getAll();
            if (loaded) {
                config = deepMerge(DEFAULT_CONFIG, loaded);
            }
        }
    } catch (e) {
        console.warn('Failed to load config:', e);
    }
    applyConfigToUI();
}

function deepMerge(target, source) {
    const result = { ...target };
    for (const key of Object.keys(source)) {
        if (source[key] && typeof source[key] === 'object' && !Array.isArray(source[key])) {
            result[key] = deepMerge(target[key] || {}, source[key]);
        } else {
            result[key] = source[key];
        }
    }
    return result;
}

function applyConfigToUI() {
    // Apply all config values to form inputs
    document.querySelectorAll('[data-config-path]').forEach(el => {
        const path = el.dataset.configPath;
        const value = getPath(config, path);
        if (value !== undefined) {
            if (el.type === 'checkbox') {
                el.checked = value;
            } else if (el.type === 'select-multiple') {
                Array.from(el.options).forEach(opt => opt.selected = value.includes(opt.value));
            } else {
                el.value = value;
            }
        }
    });
    
    // Special handling for complex UI
    renderThemes();
    renderMessengerAccounts();
    renderEngines();
    renderBangs();
    renderWidgets();
    renderAgentPermissions();
    renderQuickActions();
    renderShortcutsEditor();
    renderGesturesEditor();
    renderExtensions();
    renderUserscripts();
    renderFlags();
    updateSyncUI();
}

async function saveConfig(path, value) {
    setPath(config, path, value);
    try {
        if (window.oxide?.config?.set) {
            await window.oxide.config.set(path, value);
        }
    } catch (e) {
        console.error('Failed to save config:', e);
    }
}

function setupEventListeners() {
    // Category navigation
    document.querySelectorAll('.settings-category').forEach(btn => {
        btn.addEventListener('click', () => switchCategory(btn.dataset.category));
    });
    
    // Config inputs
    document.querySelectorAll('[data-config-path]').forEach(el => {
        const path = el.dataset.configPath;
        if (el.type === 'checkbox') {
            el.addEventListener('change', () => saveConfig(path, el.checked));
        } else if (el.tagName === 'SELECT' && el.multiple) {
            el.addEventListener('change', () => {
                const values = Array.from(el.selectedOptions).map(o => o.value);
                saveConfig(path, values);
            });
        } else {
            el.addEventListener('change', () => saveConfig(path, el.value));
            el.addEventListener('input', () => saveConfig(path, el.value));
        }
    });
    
    // Range inputs
    document.querySelectorAll('input[type="range"][data-config-path]').forEach(el => {
        el.addEventListener('input', () => saveConfig(el.dataset.configPath, parseFloat(el.value)));
    });
    
    // Theme selection
    document.getElementById('theme-grid')?.addEventListener('click', e => {
        const themeEl = e.target.closest('.theme-option');
        if (themeEl) {
            selectTheme(themeEl.dataset.theme);
        }
    });
    
    // Messenger accounts
    document.getElementById('add-messenger-account')?.addEventListener('click', addMessengerAccount);
    
    // Search engines
    document.getElementById('add-engine')?.addEventListener('click', addSearchEngine);
    
    // Bangs
    document.getElementById('add-bang')?.addEventListener('click', addBang);
    
    // Quick actions
    document.getElementById('quick-actions-list')?.addEventListener('click', e => {
        if (e.target.closest('.quick-action-delete')) {
            deleteQuickAction(e.target.closest('.quick-action-item').dataset.id);
        }
    });
    
    // Extensions
    document.getElementById('extensions-list')?.addEventListener('click', e => {
        const ext = e.target.closest('.extension-item');
        if (!ext) return;
        
        const id = ext.dataset.id;
        if (e.target.closest('.extension-toggle')) {
            toggleExtension(id, e.target.closest('.extension-toggle').checked);
        } else if (e.target.closest('.extension-uninstall')) {
            uninstallExtension(id);
        }
    });
    
    // Theme import/export
    document.getElementById('export-theme')?.addEventListener('click', exportTheme);
    document.getElementById('import-theme')?.addEventListener('click', importTheme);
    
    // Sync
    document.getElementById('sync-signin')?.addEventListener('click', syncSignIn);
    document.getElementById('sync-show-recovery')?.addEventListener('click', showRecoveryKey);
    document.getElementById('sync-rotate-keys')?.addEventListener('click', rotateSyncKeys);
    
    // Custom CSS/JS
    document.getElementById('custom-css')?.addEventListener('change', applyCustomCSS);
    document.getElementById('custom-js')?.addEventListener('change', applyCustomJS);
}

function switchCategory(category) {
    document.querySelectorAll('.settings-category').forEach(btn => {
        btn.classList.toggle('active', btn.dataset.category === category);
    });
    document.querySelectorAll('.settings-panel').forEach(panel => {
        panel.hidden = panel.id !== `panel-${category}`;
    });
    currentCategory = category;
}

function selectTheme(themeId) {
    config.appearance.theme_id = themeId;
    saveConfig('appearance.theme_id', themeId);
    
    // Update theme stylesheet
    const link = document.getElementById('theme-stylesheet');
    if (link) {
        link.href = `themes/${themeId}.css`;
    }
    
    // Update UI
    document.querySelectorAll('.theme-option').forEach(el => {
        el.classList.toggle('active', el.dataset.theme === themeId);
    });
}

function renderThemes() {
    const grid = document.getElementById('theme-grid');
    if (!grid) return;
    
    grid.innerHTML = THEMES.map(theme => `
        <button class="theme-option ${theme.id === config.appearance.theme_id ? 'active' : ''}" data-theme="${theme.id}" aria-label="${theme.name}">
            <div class="theme-preview" style="background: ${theme.preview}"></div>
            <span class="theme-name">${theme.name}</span>
        </button>
    `).join('');
}

function renderMessengerAccounts() {
    const list = document.getElementById('messenger-accounts-list');
    if (!list) return;
    
    const accounts = config.sidebar.messenger_accounts || [];
    list.innerHTML = accounts.map((account, index) => `
        <div class="messenger-account-item" data-index="${index}">
            <div class="messenger-account-info">
                <span class="messenger-service">${account.service}</span>
                <span class="messenger-name">${account.name}</span>
            </div>
            <div class="messenger-account-actions">
                <label class="toggle-switch">
                    <input type="checkbox" ${account.enabled ? 'checked' : ''} onchange="toggleMessenger(${index}, this.checked)">
                    <span class="toggle-slider"></span>
                </label>
                <button class="btn btn-ghost btn-sm" onclick="removeMessenger(${index})" aria-label="Remove">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <line x1="18" y1="6" x2="6" y2="18"></line>
                        <line x1="6" y1="6" x2="18" y2="18"></line>
                    </svg>
                </button>
            </div>
        </div>
    `).join('');
}

function addMessengerAccount() {
    const services = ['WhatsApp', 'Telegram', 'Discord', 'Slack', 'Messenger', 'Signal', 'Custom'];
    const service = prompt('Messenger service:', services[0]);
    if (!service) return;
    
    const name = prompt('Account name:', service);
    if (!name) return;
    
    config.sidebar.messenger_accounts.push({
        id: crypto.randomUUID(),
        service: service.toLowerCase(),
        name,
        enabled: true,
    });
    saveConfig('sidebar.messenger_accounts', config.sidebar.messenger_accounts);
    renderMessengerAccounts();
}

function toggleMessenger(index, enabled) {
    config.sidebar.messenger_accounts[index].enabled = enabled;
    saveConfig('sidebar.messenger_accounts', config.sidebar.messenger_accounts);
}

function removeMessenger(index) {
    if (confirm('Remove this messenger account?')) {
        config.sidebar.messenger_accounts.splice(index, 1);
        saveConfig('sidebar.messenger_accounts', config.sidebar.messenger_accounts);
        renderMessengerAccounts();
    }
}

function renderEngines() {
    const list = document.getElementById('engine-list');
    if (!list) return;
    
    list.innerHTML = config.search.engines.map((engine, index) => `
        <div class="engine-item" data-index="${index}">
            <div class="engine-info">
                <input type="radio" name="default-engine" ${engine.is_default ? 'checked' : ''} onchange="setDefaultEngine(${index})">
                <span class="engine-name">${engine.name}</span>
                <span class="engine-url">${engine.url_template}</span>
            </div>
            <button class="btn btn-ghost btn-sm" onclick="removeEngine(${index})" aria-label="Remove">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        </div>
    `).join('');
}

function addSearchEngine() {
    const name = prompt('Engine name:');
    if (!name) return;
    const url = prompt('URL template (use {query} for search term):');
    if (!url) return;
    const suggest = prompt('Suggestion URL template (optional):') || '';
    const icon = prompt('Icon URL (optional):') || '';
    
    config.search.engines.push({
        id: name.toLowerCase().replace(/\s+/g, '-'),
        name,
        url_template: url,
        suggest_url_template: suggest || undefined,
        icon_url: icon || undefined,
        is_default: false,
        uses_post: false,
    });
    saveConfig('search.engines', config.search.engines);
    renderEngines();
}

function setDefaultEngine(index) {
    config.search.engines.forEach((e, i) => e.is_default = i === index);
    saveConfig('search.engines', config.search.engines);
    config.search.default_engine = config.search.engines[index].id;
    saveConfig('search.default_engine', config.search.default_engine);
    renderEngines();
}

function removeEngine(index) {
    if (config.search.engines.length <= 1) {
        alert('At least one search engine is required.');
        return;
    }
    config.search.engines.splice(index, 1);
    saveConfig('search.engines', config.search.engines);
    renderEngines();
}

function renderBangs() {
    const list = document.getElementById('bang-list');
    if (!list) return;
    
    list.innerHTML = config.search.shortcuts.map((bang, index) => `
        <div class="bang-item" data-index="${index}">
            <div class="bang-info">
                <span class="bang-trigger">!${bang.trigger}</span>
                <span class="bang-name">${bang.name}</span>
                <span class="bang-url">${bang.url_template}</span>
            </div>
            <button class="btn btn-ghost btn-sm" onclick="removeBang(${index})" aria-label="Remove">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        </div>
    `).join('');
}

function addBang() {
    const trigger = prompt('Trigger (without !):');
    if (!trigger) return;
    const name = prompt('Name:');
    if (!name) return;
    const url = prompt('URL template (use {query}):');
    if (!url) return;
    
    config.search.shortcuts.push({ trigger, name, url_template: url, is_default: false });
    saveConfig('search.shortcuts', config.search.shortcuts);
    renderBangs();
}

function removeBang(index) {
    config.search.shortcuts.splice(index, 1);
    saveConfig('search.shortcuts', config.search.shortcuts);
    renderBangs();
}

function renderWidgets() {
    const container = document.getElementById('widget-toggles');
    if (!container) return;
    
    const enabled = config.new_tab.widgets || [];
    container.innerHTML = AVAILABLE_WIDGETS.map(widget => `
        <label class="widget-toggle">
            <input type="checkbox" ${enabled.includes(widget.id) ? 'checked' : ''} onchange="toggleWidget('${widget.id}', this.checked)">
            <span class="toggle-slider"></span>
            <div class="widget-toggle-info">
                <span class="widget-toggle-name">${widget.name}</span>
                <span class="widget-toggle-desc">${widget.description}</span>
            </div>
        </label>
    `).join('');
}

function toggleWidget(id, enabled) {
    const widgets = config.new_tab.widgets || [];
    const index = widgets.indexOf(id);
    if (enabled && index === -1) {
        widgets.push(id);
    } else if (!enabled && index !== -1) {
        widgets.splice(index, 1);
    }
    saveConfig('new_tab.widgets', widgets);
}

function renderAgentPermissions() {
    const container = document.getElementById('agent-permissions');
    if (!container) return;
    
    const perms = config.ai.agent_permissions;
    const permissionItems = [
        { key: 'allow_navigation', label: 'Navigate', description: 'Open URLs, go back/forward' },
        { key: 'allow_click', label: 'Click elements', description: 'Click buttons, links, etc.' },
        { key: 'allow_type', label: 'Type text', description: 'Fill inputs, textareas' },
        { key: 'allow_scroll', label: 'Scroll pages', description: 'Scroll up/down' },
        { key: 'allow_extract', label: 'Extract content', description: 'Read page text, HTML' },
        { key: 'allow_script', label: 'Execute scripts', description: 'Run JavaScript on pages' },
    ];
    
    container.innerHTML = permissionItems.map(p => `
        <label class="permission-item">
            <input type="checkbox" ${perms[p.key] ? 'checked' : ''} onchange="setAgentPerm('${p.key}', this.checked)">
            <div class="permission-info">
                <span class="permission-label">${p.label}</span>
                <span class="permission-desc">${p.description}</span>
            </div>
        </label>
    `).join('');
    
    // Special permissions with ask/block
    const specialPerms = ['allow_form_fill', 'allow_submit', 'allow_purchase', 'allow_login'];
    container.innerHTML += specialPerms.map(key => {
        const label = key.replace('allow_', '').replace('_', ' ');
        return `
            <div class="permission-item-special">
                <span class="permission-label">${label.charAt(0).toUpperCase() + label.slice(1)}</span>
                <select onchange="setAgentPermSpecial('${key}', this.value)">
                    <option value="allow" ${perms[key] === 'allow' ? 'selected' : ''}>Allow</option>
                    <option value="ask" ${perms[key] === 'ask' ? 'selected' : ''}>Ask each time</option>
                    <option value="block" ${perms[key] === 'block' ? 'selected' : ''}>Block</option>
                </select>
            </div>
        `;
    }).join('');
}

function setAgentPerm(key, value) {
    config.ai.agent_permissions[key] = value;
    saveConfig(`ai.agent_permissions.${key}`, value);
}

function setAgentPermSpecial(key, value) {
    config.ai.agent_permissions[key] = value;
    saveConfig(`ai.agent_permissions.${key}`, value);
}

function renderQuickActions() {
    const list = document.getElementById('quick-actions-list');
    if (!list) return;
    
    list.innerHTML = config.ai.quick_actions.map((action, index) => `
        <div class="quick-action-item" data-id="${action.id}">
            <div class="quick-action-info">
                <span class="quick-action-icon">${action.icon}</span>
                <div>
                    <span class="quick-action-name">${action.name}</span>
                    <span class="quick-action-prompt">${action.prompt}</span>
                </div>
            </div>
            <button class="btn btn-ghost btn-sm quick-action-delete" aria-label="Delete">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        </div>
    `).join('');
}

function deleteQuickAction(id) {
    config.ai.quick_actions = config.ai.quick_actions.filter(a => a.id !== id);
    saveConfig('ai.quick_actions', config.ai.quick_actions);
    renderQuickActions();
}

function renderShortcutsEditor() {
    // Simplified - would need a full keybind editor
    const container = document.getElementById('shortcuts-editor');
    if (!container) return;
    container.innerHTML = '<p class="setting-help">Keyboard shortcut editor coming soon. Configure keybinds in the shortcuts panel.</p>';
}

function renderGesturesEditor() {
    const container = document.getElementById('gestures-editor');
    if (!container) return;
    container.innerHTML = '<p class="setting-help">Mouse gesture editor coming soon. Draw gestures with right-click + drag.</p>';
}

function renderExtensions() {
    const list = document.getElementById('extensions-list');
    if (!list) return;
    
    // Would load from extension system
    list.innerHTML = '<p class="setting-help">Extension management coming soon. Enable developer mode to load unpacked extensions.</p>';
}

function renderUserscripts() {
    const list = document.getElementById('userscripts-list');
    if (!list) return;
    
    const scripts = config.advanced.userscripts || [];
    if (scripts.length === 0) {
        list.innerHTML = '<p class="setting-help">No userscripts installed. Click "Add UserScript" to create one.</p>';
        return;
    }
    
    list.innerHTML = scripts.map((script, index) => `
        <div class="userscript-item" data-index="${index}">
            <div class="userscript-info">
                <input type="checkbox" ${script.enabled ? 'checked' : ''} onchange="toggleUserscript(${index}, this.checked)">
                <span class="userscript-name">${script.name}</span>
                <span class="userscript-matches">${script.match_patterns.join(', ')}</span>
            </div>
            <div class="userscript-actions">
                <button class="btn btn-ghost btn-sm" onclick="editUserscript(${index})">Edit</button>
                <button class="btn btn-ghost btn-sm danger" onclick="removeUserscript(${index})">Remove</button>
            </div>
        </div>
    `).join('');
}

function toggleUserscript(index, enabled) {
    config.advanced.userscripts[index].enabled = enabled;
    saveConfig('advanced.userscripts', config.advanced.userscripts);
}

function editUserscript(index) {
    // Would open a modal editor
    alert('UserScript editor coming soon');
}

function removeUserscript(index) {
    if (confirm('Remove this userscript?')) {
        config.advanced.userscripts.splice(index, 1);
        saveConfig('advanced.userscripts', config.advanced.userscripts);
        renderUserscripts();
    }
}

function renderFlags() {
    const list = document.getElementById('flags-list');
    if (!list) return;
    
    const flags = {
        'panic_lock': 'Panic lock (Ctrl+[ + ])',
        'command_bar': 'Command bar (Ctrl+K)',
        'split_view': 'Split view',
        'reader_view': 'Reader view with AI summary',
        'https_only': 'HTTPS-only mode',
        'send_tab': 'Send tab to device',
        'screenshot': 'Screenshot tool',
        'site_permissions': 'Site permissions panel',
        'dev_tools': 'Built-in DevTools',
        'containers': 'Containers (cookie isolation)',
        'pip': 'Picture-in-Picture',
    };
    
    list.innerHTML = Object.entries(flags).map(([key, label]) => `
        <label class="flag-item">
            <input type="checkbox" ${config.advanced.experimental_flags[key] ? 'checked' : ''} onchange="setFlag('${key}', this.checked)">
            <span class="flag-label">${label}</span>
        </label>
    `).join('');
}

function setFlag(key, value) {
    config.advanced.experimental_flags[key] = value;
    saveConfig(`advanced.experimental_flags.${key}`, value);
}

async function applyCustomCSS() {
    const css = document.getElementById('custom-css').value;
    config.advanced.custom_css = css;
    await saveConfig('advanced.custom_css', css);
    if (window.oxide?.custom?.setCss) {
        await window.oxide.custom.setCss(css);
    }
}

async function applyCustomJS() {
    const js = document.getElementById('custom-js').value;
    config.advanced.custom_js = js;
    await saveConfig('advanced.custom_js', js);
    if (window.oxide?.custom?.setJs) {
        await window.oxide.custom.setJs(js);
    }
}

function exportTheme() {
    const theme = {
        id: 'custom',
        name: 'Custom Theme',
        version: '1.0',
        variables: config.appearance.custom_theme?.variables || {},
    };
    const blob = new Blob([JSON.stringify(theme, null, 2)], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'oxide-theme.json';
    a.click();
    URL.revokeObjectURL(url);
}

function importTheme() {
    const file = document.getElementById('import-theme-file').files[0];
    if (!file) return;
    
    const reader = new FileReader();
    reader.onload = async (e) => {
        try {
            const theme = JSON.parse(e.target.result);
            if (theme.variables) {
                config.appearance.custom_theme = { variables: theme.variables };
                config.appearance.theme_mode = 'custom';
                await saveConfig('appearance.custom_theme', config.appearance.custom_theme);
                await saveConfig('appearance.theme_mode', 'custom');
                applyConfigToUI();
                showToast('Theme imported successfully', 'success');
            }
        } catch (err) {
            showToast('Invalid theme file', 'danger');
        }
    };
    reader.readAsText(file);
}

async function syncSignIn() {
    const username = document.getElementById('sync-username').value;
    const password = document.getElementById('sync-password').value;
    
    if (!username || !password) {
        showToast('Please enter username and password', 'warning');
        return;
    }
    
    try {
        if (window.oxide?.sync?.start) {
            await window.oxide.sync.start([
                'passwords', 'cards', 'bookmarks', 'history', 'tabs', 'notes'
            ]);
            showToast('Sync started', 'success');
        }
    } catch (e) {
        showToast('Sync failed: ' + e.message, 'danger');
    }
}

function showRecoveryKey() {
    // Would show modal with recovery key
    alert('Recovery key display coming soon. Check the sync panel for your 12-word phrase.');
}

function rotateSyncKeys() {
    if (confirm('This will generate new encryption keys. All devices will need to re-authenticate. Continue?')) {
        if (window.oxide?.sync?.rotateKeys) {
            window.oxide.sync.rotateKeys().then(() => {
                showToast('Keys rotated successfully', 'success');
                updateSyncUI();
            }).catch(e => showToast('Failed to rotate keys: ' + e.message, 'danger'));
        }
    }
}

function updateSyncUI() {
    // Update fingerprint and recovery key display
    if (window.oxide?.sync?.getKeys) {
        window.oxide.sync.getKeys().then(keys => {
            if (keys?.identity_keypair?.public) {
                // Calculate fingerprint
                const fp = keys.identity_keypair.public.slice(0, 8).map(b => b.toString(16).padStart(2, '0')).join(':');
                document.getElementById('sync-fingerprint').innerHTML = `<code>${fp.toUpperCase()}</code>`;
            }
        }).catch(console.warn);
    }
}

function showToast(message, type = 'info') {
    const container = document.getElementById('toasts-container') || createToastContainer();
    
    const toast = document.createElement('div');
    toast.className = `toast ${type}`;
    toast.innerHTML = `
        <div class="toast-content">${message}</div>
        <button class="toast-close" aria-label="Dismiss">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                <line x1="18" y1="6" x2="6" y2="18"></line>
                <line x1="6" y1="6" x2="18" y2="18"></line>
            </svg>
        </button>
    `;
    
    toast.querySelector('.toast-close').addEventListener('click', () => {
        toast.classList.add('removing');
        setTimeout(() => toast.remove(), 200);
    });
    
    container.appendChild(toast);
    
    setTimeout(() => {
        if (toast.parentNode) {
            toast.classList.add('removing');
            setTimeout(() => toast.remove(), 200);
        }
    }, 5000);
}

function createToastContainer() {
    const container = document.createElement('div');
    container.id = 'toasts-container';
    container.className = 'toasts-container';
    container.setAttribute('role', 'status');
    container.setAttribute('aria-live', 'polite');
    document.body.appendChild(container);
    return container;
}

// Initialize
document.addEventListener('DOMContentLoaded', async () => {
    await loadConfig();
    setupEventListeners();
});

// Listen for config changes from other tabs
if (window.oxide?.on) {
    window.oxide.on('config:changed', ({ path, value }) => {
        setPath(config, path, value);
        // Update specific UI element
        document.querySelectorAll(`[data-config-path="${path}"]`).forEach(el => {
            if (el.type === 'checkbox') el.checked = value;
            else el.value = value;
        });
    });
    
    window.oxide.on('theme:changed', ({ theme_id }) => {
        config.appearance.theme_id = theme_id;
        const link = document.getElementById('theme-stylesheet');
        if (link) link.href = `themes/${theme_id}.css`;
        renderThemes();
    });
}

// Make functions globally available for inline handlers
window.toggleWidget = toggleWidget;
window.toggleMessenger = toggleMessenger;
window.removeMessenger = removeMessenger;
window.setDefaultEngine = setDefaultEngine;
window.removeEngine = removeEngine;
window.removeBang = removeBang;
window.toggleUserscript = toggleUserscript;
window.removeUserscript = removeUserscript;
window.editUserscript = editUserscript;
window.setFlag = setFlag;
window.setAgentPerm = setAgentPerm;
window.setAgentPermSpecial = setAgentPermSpecial;
window.deleteQuickAction = deleteQuickAction;
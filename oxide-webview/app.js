// Oxide Browser — Main Application Entry Point
// This runs in the webview and manages the browser UI

import { initializeTabs } from './tabs.js';
import { initializeNavigation } from './navigation.js';
import { initializePageFrame } from './pageFrame.js';
import { getNewTabPageDataUrl, updateTopBarSpeedDial } from './newTabPage.js';
import { initializeShortcuts } from './shortcuts.js';
import { initializeThemes } from './themes.js';
import { initializeSettings } from './settings.js';
import { initializeToasts } from './toasts.js';
import { initializeModals } from './modals.js';
import { initializeContextMenus } from './contextmenus.js';
import { initializeDragDrop } from './dragdrop.js';
import { initializeIPC } from './ipc.js';
import { getVersion } from './version.js';

// Global state
export const state = {
    windows: new Map(),
    tabs: new Map(),
    activeTabId: null,
    activeWindowId: null,
    verticalTabsCollapsed: false,
    theme: 'autumn',
    config: null,
};

// Initialize the application
export async function initializeApp() {
    console.log('[Oxide] Initializing browser UI...');
    
    // Fix WebView2 DPI scaling - must run before UI initialization
    fixWebViewDPI();
    
    // Initialize IPC first
    await initializeIPC();
    
    // Load configuration
    await loadConfig();
    
    // Initialize UI components
    initializeTabs();
    initializeNavigation();
    initializePageFrame();  // Initialize iframe for page content
    initializeShortcuts();
    initializeThemes();
    initializeSettings();
    initializeToasts();
    initializeModals();
    initializeContextMenus();
    initializeDragDrop();
    
    // Apply theme
    applyTheme(state.theme);
    
    // Create initial tab
    await createInitialTab();
    
    // Set up global event listeners
    setupGlobalListeners();
    
    console.log('[Oxide] Browser UI initialized');
}

// Fix WebView2 DPI scaling blur - forces web content to render at native resolution
function fixWebViewDPI() {
    const dpr = window.devicePixelRatio || 1;
    console.log('[Oxide] Device Pixel Ratio:', dpr);
    document.documentElement.style.setProperty('--device-pixel-ratio', dpr);
    document.body.style.zoom = 1 / dpr;
}

// Load configuration from Rust
async function loadConfig() {
    try {
        if (window.oxide?.config?.get) {
            state.config = await window.oxide.config.get();
            console.log('[Oxide] Config loaded:', state.config);
        }
    } catch (e) {
        console.warn('[Oxide] Failed to load config:', e);
        state.config = getDefaultConfig();
    }
}

function getDefaultConfig() {
    return {
        appearance: { theme_id: 'autumn' },
        toolbar: {
            home_url: 'https://duckduckgo.com',
            shortcuts: [
                { title: 'GitHub', url: 'https://github.com', icon: '🐙' },
                { title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
                { title: 'Twitter', url: 'https://twitter.com', icon: '🐦' },
                { title: 'Reddit', url: 'https://reddit.com', icon: '🤖' },
                { title: 'Gmail', url: 'https://mail.google.com', icon: '✉️' },
                { title: 'Wikipedia', url: 'https://wikipedia.org', icon: '📖' },
            ],
        },
        search: {
            default_engine: 'duckduckgo',
            engines: [
                { id: 'duckduckgo', name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q={query}', suggest_url_template: 'https://duckduckgo.com/ac/?q={query}&type=list' },
                { id: 'google', name: 'Google', url: 'https://www.google.com/search?q={query}', suggest_url_template: 'https://suggestqueries.google.com/complete/search?client=firefox&q={query}' },
                { id: 'bing', name: 'Bing', url: 'https://www.bing.com/search?q={query}', suggest_url_template: 'https://api.bing.com/osjson.aspx?query={query}' },
            ],
        },
        webPanels: [
            { id: 'spotify', title: 'Spotify', url: 'https://open.spotify.com', icon: '🎵' },
            { id: 'youtube', title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
            { id: 'github', title: 'GitHub', url: 'https://github.com', icon: '🐙' },
            { id: 'twitter', title: 'Twitter', url: 'https://twitter.com', icon: '🐦' },
            { id: 'gmail', title: 'Gmail', url: 'https://mail.google.com', icon: '✉️' },
        ],
    };
}

async function createInitialTab() {
    try {
        const newTabUrl = getNewTabPageDataUrl(state.config);
        if (window.oxide?.tabs?.create) {
            const tab = await window.oxide.tabs.create({
                url: newTabUrl,
                background: false,
            });
            state.activeTabId = tab;
            state.tabs.set(tab, { id: tab, url: newTabUrl, title: 'New Tab' });
        }
    } catch (e) {
        console.error('[Oxide] Failed to create initial tab:', e);
    }
}

function setupGlobalListeners() {
    // Keyboard shortcuts
    document.addEventListener('keydown', handleGlobalKeydown);
    
    // Window focus/blur
    window.addEventListener('focus', () => document.body.classList.remove('window-blurred'));
    window.addEventListener('blur', () => document.body.classList.add('window-blurred'));
    
    // Theme changes
    if (window.oxide?.on) {
        window.oxide.on('theme:changed', ({ theme_id }) => {
            state.theme = theme_id;
            applyTheme(theme_id);
        });
        
        window.oxide.on('config:changed', ({ path, value }) => {
            handleConfigChange(path, value);
        });
        
        // Tab events
        window.oxide.on('tab:created', ({ tab }) => {
            state.tabs.set(tab.id, tab);
            // Tab UI is rendered by tabs.js via initializeTabs
        });
        
        window.oxide.on('tab:updated', ({ tab_id, changes }) => {
            const tab = state.tabs.get(tab_id);
            if (tab) {
                Object.assign(tab, changes);
                // Update tab UI
                import('./tabs.js').then(({ updateTabUI }) => updateTabUI(tab_id, changes));
            }
        });
        
        window.oxide.on('tab:closed', ({ id }) => {
            state.tabs.delete(id);
            import('./tabs.js').then(({ removeTabUI }) => removeTabUI(id));
        });
        
        window.oxide.on('tab:activated', ({ tab_id }) => {
            state.activeTabId = tab_id;
            import('./tabs.js').then(({ updateActiveTab }) => updateActiveTab(tab_id));
        });
        
        // Navigation events
        window.oxide.on('nav:started', ({ tab_id, url }) => {
            import('./tabs.js').then(({ updateTabLoading }) => updateTabLoading(tab_id, true));
            import('./navigation.js').then(({ updateAddressBar }) => updateAddressBar(url, tab_id));
        });
        
        window.oxide.on('nav:finished', ({ tab_id, url, success, error }) => {
            import('./tabs.js').then(({ updateTabLoading }) => updateTabLoading(tab_id, false));
            if (!success) {
                import('./toasts.js').then(({ showToast }) => showToast(`Navigation failed: ${error}`, 'danger'));
            }
        });
    }
}

function handleGlobalKeydown(e) {
    // Ctrl+T = New tab
    if ((e.ctrlKey || e.metaKey) && e.key === 't') {
        e.preventDefault();
        import('./tabs.js').then(({ createNewTab }) => createNewTab());
    }
    
    // Ctrl+W = Close tab
    if ((e.ctrlKey || e.metaKey) && e.key === 'w') {
        e.preventDefault();
        if (state.activeTabId) {
            import('./tabs.js').then(({ closeTab }) => closeTab(state.activeTabId));
        }
    }
    
    // Ctrl+Shift+T = Reopen closed tab
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 't') {
        e.preventDefault();
        if (window.oxide?.tabs?.reopenClosed) {
            window.oxide.tabs.reopenClosed().catch(console.error);
        }
    }
    
    // Ctrl+L = Focus address bar
    if ((e.ctrlKey || e.metaKey) && e.key === 'l') {
        e.preventDefault();
        document.getElementById('address-bar')?.focus();
    }
    
    // Ctrl+B = Toggle vertical tabs collapse
    if ((e.ctrlKey || e.metaKey) && e.key === 'b') {
        e.preventDefault();
        toggleVerticalTabsCollapse();
    }
}

function toggleVerticalTabsCollapse() {
    state.verticalTabsCollapsed = !state.verticalTabsCollapsed;
    const verticalTabs = document.getElementById('vertical-tabs');
    verticalTabs?.classList.toggle('collapsed', state.verticalTabsCollapsed);
    
    // Save state
    if (window.oxide?.config?.setVerticalTabsCollapsed) {
        window.oxide.config.setVerticalTabsCollapsed(state.verticalTabsCollapsed).catch(console.error);
    }
}

function handleConfigChange(path, value) {
    if (!state.config) return;
    
    const keys = path.split('.');
    let obj = state.config;
    for (let i = 0; i < keys.length - 1; i++) {
        obj = obj[keys[i]];
        if (!obj) return;
    }
    obj[keys[keys.length - 1]] = value;
    
    // Handle specific config changes
    if (path === 'appearance.theme_id') {
        applyTheme(value);
    }
}

function applyTheme(themeId) {
    state.theme = themeId;
    const link = document.getElementById('theme-stylesheet');
    if (link) {
        link.href = `themes/${themeId}.css`;
    }
    
    // Update top bar speed dial if on new tab
    const activeTab = state.tabs.get(state.activeTabId);
    const isNewTab = activeTab?.url?.startsWith('data:text/html');
    updateTopBarSpeedDial(state.config, isNewTab);
}

export function showToast(message, type = 'info') {
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}
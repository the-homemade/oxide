// Oxide Browser — Main Application Entry Point
// MVP Spec: Horizontal tabs, toolbar, bookmarks bar, AI side panel, settings

import { initializeTabs } from './tabs.js';
import { initializeNavigation } from './navigation.js';
import { initializePageFrame } from './pageFrame.js';
import { getNewTabPageDataUrl } from './newTabPage.js';
import { initializeAI } from './ai.js';
import { initializeShortcuts } from './shortcuts.js';
import { initializeSettings } from './settings.js';
import { initializeToasts } from './toasts.js';
import { initializeModals } from './modals.js';
import { initializeContextMenus } from './contextmenus.js';
import { initializeDragDrop } from './dragdrop.js';
import { initializeIPC } from './ipc.js';
import { initializeFind } from './find.js';
import { initializeDownloads } from './downloads.js';
import { initializeAdBlock } from './adblock.js';
import { getVersion } from './version.js';

// Global state
export const state = {
    windows: new Map(),
    tabs: new Map(),
    activeTabId: null,
    activeWindowId: null,
    bookmarksBarVisible: false,
    aiPanelOpen: false,
    theme: 'autumn',
    config: null,
    version: '0.1.0',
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
    initializePageFrame();
    initializeAI();
    initializeFind();
    initializeDownloads();
    initializeAdBlock();
    initializeShortcuts();
    initializeSettings();
    initializeToasts();
    initializeModals();
    initializeContextMenus();
    initializeDragDrop();
    
    // Apply theme
    applyTheme(state.theme);
    
    // Show/hide bookmarks bar
    const bookmarksBar = document.getElementById('bookmarks-bar');
    if (bookmarksBar) {
        bookmarksBar.classList.toggle('hidden', !state.bookmarksBarVisible);
    }
    
    // Create initial tab
    await createInitialTab();
    
    // Set up global event listeners
    setupGlobalListeners();
    
    console.log('[Oxide] Browser UI initialized');
}

// Fix WebView2 DPI scaling blur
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
            console.log('[Oxide] Config loaded');
            
            // Apply bookmarks bar setting
            if (state.config?.toolbar?.bookmarks_bar_visible) {
                state.bookmarksBarVisible = true;
            }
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
            bookmarks_bar_visible: false,
            shortcuts: [
                { title: 'GitHub', url: 'https://github.com', icon: 'G', color: '#24292e' },
                { title: 'YouTube', url: 'https://youtube.com', icon: '▶', color: '#FF0000' },
                { title: 'Twitter', url: 'https://twitter.com', icon: '𝕏', color: '#1DA1F2' },
                { title: 'Reddit', url: 'https://reddit.com', icon: 'R', color: '#FF4500' },
                { title: 'Gmail', url: 'https://mail.google.com', icon: 'M', color: '#EA4335' },
                { title: 'Wikipedia', url: 'https://wikipedia.org', icon: 'W', color: '#000000' },
                { title: 'Spotify', url: 'https://open.spotify.com', icon: '♪', color: '#1DB954' },
                { title: 'Discord', url: 'https://discord.com', icon: 'D', color: '#5865F2' },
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
        adblock: { enabled: true, lists: ['easylist', 'easyprivacy'] },
        ai: {
            endpoint: 'https://integrate.api.nvidia.com/v1',
            model: 'meta/llama-3.3-70b-instruct',
            system_prompt: 'You are a helpful AI assistant integrated into the Oxide browser. You can help summarize pages, explain selections, translate text, and answer questions about the current page.',
        },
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
        });
        
        window.oxide.on('tab:updated', ({ tab_id, changes }) => {
            const tab = state.tabs.get(tab_id);
            if (tab) {
                Object.assign(tab, changes);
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
        
        window.oxide.on('nav:finished', ({ tab_id, url, success, error, title, favicon }) => {
            import('./tabs.js').then(({ updateTabLoading }) => updateTabLoading(tab_id, false));
            if (title) {
                import('./tabs.js').then(({ updateTabUI }) => updateTabUI(tab_id, { title }));
            }
            if (favicon) {
                import('./tabs.js').then(({ updateTabUI }) => updateTabUI(tab_id, { favicon }));
            }
            if (!success) {
                import('./toasts.js').then(({ showToast }) => showToast(`Navigation failed: ${error}`, 'danger'));
            }
        });
        
        // AI events
        window.oxide.on('ai:token', ({ request_id, delta, done }) => {
            import('./ai.js').then(({ appendAIResponse }) => appendAIResponse(request_id, delta, done));
        });
        
        window.oxide.on('ai:error', ({ request_id, error }) => {
            import('./ai.js').then(({ showAIError }) => showAIError(request_id, error));
        });
        
        // Ad block events
        window.oxide.on('adblock:stats', ({ tab_id, stats }) => {
            import('./adblock.js').then(({ updateShieldCount }) => updateShieldCount(tab_id, stats));
        });
        
        // Download events
        window.oxide.on('download:progress', ({ download_id, progress, speed }) => {
            import('./downloads.js').then(({ updateDownloadProgress }) => updateDownloadProgress(download_id, progress, speed));
        });
        
        window.oxide.on('download:finished', ({ download_id, success, path }) => {
            import('./downloads.js').then(({ finishDownload }) => finishDownload(download_id, success, path));
        });
    }
}

function handleGlobalKeydown(e) {
    const isMac = navigator.platform.includes('Mac');
    const mod = isMac ? e.metaKey : e.ctrlKey;
    
    // Ctrl+T = New tab
    if (mod && e.key === 't') {
        e.preventDefault();
        import('./tabs.js').then(({ createNewTab }) => createNewTab());
    }
    
    // Ctrl+W = Close tab
    if (mod && e.key === 'w') {
        e.preventDefault();
        if (state.activeTabId) {
            import('./tabs.js').then(({ closeTab }) => closeTab(state.activeTabId));
        }
    }
    
    // Ctrl+Shift+T = Reopen closed tab
    if (mod && e.shiftKey && e.key === 't') {
        e.preventDefault();
        if (window.oxide?.tabs?.reopenClosed) {
            window.oxide.tabs.reopenClosed().catch(console.error);
        }
    }
    
    // Ctrl+L = Focus address bar
    if (mod && e.key === 'l') {
        e.preventDefault();
        document.getElementById('address-bar')?.focus();
    }
    
    // Ctrl+Shift+A = Toggle AI panel
    if (mod && e.shiftKey && e.key === 'a') {
        e.preventDefault();
        toggleAIPanel();
    }
    
    // Ctrl+F = Find in page
    if (mod && e.key === 'f') {
        e.preventDefault();
        import('./find.js').then(({ showFindBar }) => showFindBar());
    }
    
    // Ctrl+J = Downloads
    if (mod && e.key === 'j') {
        e.preventDefault();
        import('./downloads.js').then(({ toggleDownloadsBar }) => toggleDownloadsBar());
    }
    
    // Ctrl+Shift+B = Toggle bookmarks bar
    if (mod && e.shiftKey && e.key === 'b') {
        e.preventDefault();
        toggleBookmarksBar();
    }
    
    // Ctrl+Tab / Ctrl+Shift+Tab = Switch tabs
    if (mod && e.key === 'Tab') {
        e.preventDefault();
        if (e.shiftKey) {
            if (window.oxide?.tabs?.activatePrevious) window.oxide.tabs.activatePrevious().catch(console.error);
        } else {
            if (window.oxide?.tabs?.activateNext) window.oxide.tabs.activateNext().catch(console.error);
        }
    }
    
    // Ctrl+1..9 = Switch to tab by index
    if (mod && e.key >= '1' && e.key <= '9') {
        e.preventDefault();
        const index = parseInt(e.key, 10) - 1;
        if (window.oxide?.tabs?.activateByIndex) {
            window.oxide.tabs.activateByIndex(index).catch(console.error);
        }
    }
    
    // Escape = Close find bar, downloads bar, AI panel
    if (e.key === 'Escape') {
        import('./find.js').then(({ hideFindBar }) => hideFindBar());
        import('./downloads.js').then(({ hideDownloadsBar }) => hideDownloadsBar());
        if (state.aiPanelOpen) toggleAIPanel();
    }
    
    // F5 = Reload
    if (e.key === 'F5') {
        e.preventDefault();
        if (state.activeTabId && window.oxide?.tabs?.reload) {
            window.oxide.tabs.reload(state.activeTabId, e.shiftKey).catch(console.error);
        }
    }
}

function toggleAIPanel() {
    state.aiPanelOpen = !state.aiPanelOpen;
    const aiPanel = document.getElementById('ai-panel');
    const aiToggle = document.getElementById('ai-toggle');
    const webviewContainer = document.getElementById('webview-container');
    
    if (aiPanel) {
        aiPanel.classList.toggle('open', state.aiPanelOpen);
    }
    if (aiToggle) {
        aiToggle.classList.toggle('active', state.aiPanelOpen);
    }
    if (webviewContainer) {
        webviewContainer.classList.toggle('ai-panel-hidden', !state.aiPanelOpen);
    }
}

function toggleBookmarksBar() {
    state.bookmarksBarVisible = !state.bookmarksBarVisible;
    const bookmarksBar = document.getElementById('bookmarks-bar');
    if (bookmarksBar) {
        bookmarksBar.classList.toggle('hidden', !state.bookmarksBarVisible);
    }
    // Save to config
    if (window.oxide?.config?.setBookmarksBarVisible) {
        window.oxide.config.setBookmarksBarVisible(state.bookmarksBarVisible).catch(console.error);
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
    } else if (path === 'toolbar.bookmarks_bar_visible') {
        state.bookmarksBarVisible = value;
        const bookmarksBar = document.getElementById('bookmarks-bar');
        if (bookmarksBar) {
            bookmarksBar.classList.toggle('hidden', !value);
        }
    }
}

function applyTheme(themeId) {
    state.theme = themeId;
    const link = document.getElementById('theme-stylesheet');
    if (link) {
        link.href = `themes/${themeId}.css`;
    }
}

export function showToast(message, type = 'info') {
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}
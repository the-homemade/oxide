// Oxide Browser — Main Application Entry Point
// This runs in the webview and manages the browser UI

import { initializeTabs } from './tabs.js';
import { initializeNavigation } from './navigation.js';
import { initializeSidebar } from './sidebar.js';
import { initializeAI } from './ai.js';
import { initializeCommandBar } from './commandbar.js';
import { initializeShortcuts } from './shortcuts.js';
import { initializeThemes } from './themes.js';
import { initializeSettings } from './settings.js';
import { initializeToasts } from './toasts.js';
import { initializeModals } from './modals.js';
import { initializeContextMenus } from './contextmenus.js';
import { initializeDragDrop } from './dragdrop.js';
import { initializeIPC } from './ipc.js';
import { initializePageFrame } from './pageFrame.js';
import { getNewTabPageDataUrl } from './newTabPage.js';
import { getVersion } from './version.js';

// Global state
export const state = {
    windows: new Map(),
    tabs: new Map(),
    activeTabId: null,
    activeWindowId: null,
    sidebarOpen: true,
    sidebarCollapsed: false,
    aiPanelOpen: false,
    commandBarOpen: false,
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
    initializeSidebar();
    initializeAI();
    initializeCommandBar();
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
    // Detect actual device pixel ratio
    const dpr = window.devicePixelRatio || 1;
    console.log('[Oxide] Device Pixel Ratio:', dpr);
    
    // Set CSS custom property for use in stylesheets
    document.documentElement.style.setProperty('--device-pixel-ratio', dpr);
    
    // FORCE WebView2 content to render at native resolution
    // The key fix: WebView2's ZoomFactor affects web content rendering
    // When DPR != 1, we need to compensate with inverse zoom
    if (window.chrome?.webview) {
        // Set WebView2 zoom to compensate for DPI scaling
        // ZoomFactor of 1/DPR makes web content render at native pixels
        const zoomFactor = 1 / dpr;
        console.log('[Oxide] Setting WebView2 zoom factor to:', zoomFactor);
        
        window.chrome.webview.postMessage({
            type: 'command',
            payload: {
                cmd: 'set_zoom_factor',
                data: { zoom_factor: zoomFactor },
                correlation_id: '0'
            }
        });
        
        // Also set CSS zoom on the document as fallback
        document.body.style.zoom = zoomFactor;
        document.documentElement.style.zoom = zoomFactor;
    }
    
    // Handle zoom changes
    let lastZoom = dpr;
    setInterval(() => {
        const currentZoom = window.devicePixelRatio || 1;
        if (Math.abs(currentZoom - lastZoom) > 0.01) {
            lastZoom = currentZoom;
            document.documentElement.style.setProperty('--device-pixel-ratio', currentZoom);
            console.log('[Oxide] DPR changed:', currentZoom);
            
            // Update WebView2 zoom
            if (window.chrome?.webview) {
                const newZoomFactor = 1 / currentZoom;
                window.chrome.webview.postMessage({
                    type: 'command',
                    payload: {
                        cmd: 'set_zoom_factor',
                        data: { zoom_factor: newZoomFactor },
                        correlation_id: '0'
                    }
                });
                document.body.style.zoom = newZoomFactor;
                document.documentElement.style.zoom = newZoomFactor;
            }
        }
    }, 1000);
    
    // Also apply transform scale as alternative method
    // This can help when CSS zoom doesn't work
    const applyTransformScale = () => {
        const scale = 1 / dpr;
        document.body.style.transformOrigin = '0 0';
        document.body.style.transform = `scale(${scale})`;
        document.body.style.width = `${100 * dpr}%`;
        document.body.style.height = `${100 * dpr}%`;
    };
    
    // Try transform approach if CSS zoom doesn't work
    // applyTransformScale(); // Uncomment if needed
}

async function loadConfig() {
    try {
        if (window.oxide?.config?.getAll) {
            state.config = await window.oxide.config.getAll();
            applyConfig(state.config);
        }
    } catch (e) {
        console.warn('[Oxide] Failed to load config:', e);
        state.config = getDefaultConfig();
    }
}

function getDefaultConfig() {
    return {
        tabs: { tab_bar_position: 'top', vertical_tabs_collapsed: false },
        sidebar: { position: 'left', width: 280, collapsed_width: 48 },
        appearance: { theme_id: 'autumn', theme_mode: 'system' },
        shortcuts: { command_bar_enabled: true, command_bar_shortcut: 'Ctrl+K' },
    };
}

function applyConfig(config) {
    // Apply tab bar position
    if (config.tabs?.tab_bar_position) {
        document.body.dataset.tabPosition = config.tabs.tab_bar_position;
    }
    
    // Apply sidebar position
    if (config.sidebar?.position) {
        document.body.dataset.sidebarPosition = config.sidebar.position;
    }
    
    // Apply theme
    if (config.appearance?.theme_id) {
        state.theme = config.appearance.theme_id;
    }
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
            renderTab(tab);
        });
        
        window.oxide.on('tab:updated', ({ tab_id, changes }) => {
            const tab = state.tabs.get(tab_id);
            if (tab) {
                Object.assign(tab, changes);
                updateTabUI(tab_id, changes);
            }
        });
        
        window.oxide.on('tab:closed', ({ id }) => {
            state.tabs.delete(id);
            removeTabUI(id);
        });
        
        window.oxide.on('tab:activated', ({ tab_id }) => {
            state.activeTabId = tab_id;
            updateActiveTab(tab_id);
        });
        
        // Navigation events
        window.oxide.on('nav:started', ({ tab_id, url }) => {
            updateTabLoading(tab_id, true);
            updateAddressBar(url, tab_id);
        });
        
        window.oxide.on('nav:finished', ({ tab_id, url, success, error }) => {
            updateTabLoading(tab_id, false);
            if (!success) {
                showToast(`Navigation failed: ${error}`, 'danger');
            }
        });
        
        // AI events
        window.oxide.on('ai:token', ({ request_id, delta, done }) => {
            appendAIResponse(request_id, delta, done);
        });
        
        window.oxide.on('agent:step', ({ request_id, step }) => {
            updateAgentStep(request_id, step);
        });
        
        // Resource events
        window.oxide.on('resources:update', ({ tabs }) => {
            updateResourcesUI(tabs);
        });
        
        // Adblock events
        window.oxide.on('adblock:stats', (stats) => {
            updateAdblockStats(stats);
        });
    }
}

function handleGlobalKeydown(e) {
    // Command bar
    if ((e.ctrlKey || e.metaKey) && e.key === 'k') {
        e.preventDefault();
        toggleCommandBar();
    }
    
    // AI panel
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 'A') {
        e.preventDefault();
        toggleAIPanel();
    }
    
    // Sidebar toggle
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 'B') {
        e.preventDefault();
        toggleSidebar();
    }
    
    // New tab
    if ((e.ctrlKey || e.metaKey) && e.key === 't') {
        e.preventDefault();
        createNewTab();
    }
    
    // Close tab
    if ((e.ctrlKey || e.metaKey) && e.key === 'w') {
        e.preventDefault();
        closeActiveTab();
    }
    
    // Reopen closed tab
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 't') {
        e.preventDefault();
        reopenClosedTab();
    }
    
    // Tab switching
    if ((e.ctrlKey || e.metaKey) && e.key >= '1' && e.key <= '9') {
        e.preventDefault();
        switchToTabIndex(parseInt(e.key, 10) - 1);
    }
    
    // Escape key
    if (e.key === 'Escape') {
        if (state.commandBarOpen) {
            closeCommandBar();
        } else if (state.aiPanelOpen) {
            closeAIPanel();
        } else if (document.activeElement?.tagName === 'INPUT') {
            document.activeElement.blur();
        }
    }
}

function handleConfigChange(path, value) {
    switch (path) {
        case 'tabs.tab_bar_position':
            document.body.dataset.tabPosition = value;
            break;
        case 'sidebar.position':
            document.body.dataset.sidebarPosition = value;
            break;
        case 'appearance.theme_id':
            state.theme = value;
            applyTheme(value);
            break;
        case 'shortcuts.command_bar_enabled':
            // Command bar handled by toggle
            break;
    }
}

function applyTheme(themeId) {
    const link = document.getElementById('theme-stylesheet');
    if (link) {
        link.href = `themes/${themeId}.css`;
    }
    document.body.dataset.theme = themeId;
}

// Export for other modules
export function getActiveTabId() {
    return state.activeTabId;
}

export function getActiveWindowId() {
    return state.activeWindowId;
}

export function getState() {
    return state;
}

export function showToast(message, type = 'info') {
    // Import dynamically to avoid circular dependency
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}

export function openModal(content, options = {}) {
    import('./modals.js').then(({ openModal: modal }) => modal(content, options));
}

export function closeModal() {
    import('./modals.js').then(({ closeModal: modal }) => modal());
}

// Initialize when DOM is ready
if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', initializeApp);
} else {
    initializeApp();
}

// Version getter
export function getVersion() {
    return '__OXIDE_VERSION__'; // Replaced at build time
}
// Oxide Browser — Command Bar

import { state, showToast, getActiveTabId } from './app.js';

const elements = {
    bar: null,
    input: null,
    results: null,
    backdrop: null,
};

let selectedIndex = -1;
let commands = [];

export function initializeCommandBar() {
    elements.bar = document.getElementById('command-bar');
    elements.input = document.getElementById('command-bar-input');
    elements.results = document.getElementById('command-bar-results');
    elements.backdrop = document.querySelector('.command-bar-backdrop');
    
    if (!elements.bar) return;
    
    // Toggle with Ctrl+K
    document.addEventListener('keydown', (e) => {
        if ((e.ctrlKey || e.metaKey) && e.key === 'k') {
            e.preventDefault();
            toggleCommandBar();
        }
    });
    
    // Input handling
    elements.input?.addEventListener('input', filterCommands);
    elements.input?.addEventListener('keydown', handleKeydown);
    
    // Backdrop click to close
    elements.backdrop?.addEventListener('click', closeCommandBar);
    
    // Escape to close
    document.addEventListener('keydown', (e) => {
        if (e.key === 'Escape' && state.commandBarOpen) {
            closeCommandBar();
        }
    });
    
    // Build command list
    buildCommandList();
}

export function toggleCommandBar() {
    state.commandBarOpen = !state.commandBarOpen;
    elements.bar.hidden = !state.commandBarOpen;
    
    if (state.commandBarOpen) {
        elements.input.value = '';
        filterCommands();
        elements.input.focus();
        selectedIndex = -1;
    } else {
        elements.input.blur();
    }
}

export function closeCommandBar() {
    state.commandBarOpen = false;
    elements.bar.hidden = true;
    elements.input.blur();
}

function handleKeydown(e) {
    const items = elements.results.querySelectorAll('.command-result');
    
    switch (e.key) {
        case 'ArrowDown':
            e.preventDefault();
            selectedIndex = Math.min(selectedIndex + 1, items.length - 1);
            updateSelection(items);
            break;
        case 'ArrowUp':
            e.preventDefault();
            selectedIndex = Math.max(selectedIndex - 1, -1);
            updateSelection(items);
            break;
        case 'Enter':
            e.preventDefault();
            if (selectedIndex >= 0 && items[selectedIndex]) {
                executeCommand(items[selectedIndex].dataset.command);
            }
            break;
        case 'Escape':
            closeCommandBar();
            break;
    }
}

function updateSelection(items) {
    items.forEach((item, i) => {
        item.classList.toggle('selected', i === selectedIndex);
    });
    
    if (selectedIndex >= 0 && items[selectedIndex]) {
        items[selectedIndex].scrollIntoView({ block: 'nearest' });
    }
}

function buildCommandList() {
    commands = [
        // Navigation
        { id: 'nav-back', title: 'Go Back', description: 'Navigate back (Alt+Left)', icon: 'back', action: () => goBack() },
        { id: 'nav-forward', title: 'Go Forward', description: 'Navigate forward (Alt+Right)', icon: 'forward', action: () => goForward() },
        { id: 'nav-reload', title: 'Reload', description: 'Reload current page (F5)', icon: 'reload', action: () => reload() },
        { id: 'nav-reload-bypass', title: 'Reload (Bypass Cache)', description: 'Force reload ignoring cache (Ctrl+F5)', icon: 'reload', action: () => reload(true) },
        { id: 'nav-stop', title: 'Stop Loading', description: 'Stop current navigation (Esc)', icon: 'stop', action: () => stop() },
        
        // Tabs
        { id: 'tab-new', title: 'New Tab', description: 'Open a new tab (Ctrl+T)', icon: 'tab-new', action: () => createNewTab() },
        { id: 'tab-close', title: 'Close Tab', description: 'Close current tab (Ctrl+W)', icon: 'tab-close', action: () => closeActiveTab() },
        { id: 'tab-reopen', title: 'Reopen Closed Tab', description: 'Reopen the last closed tab (Ctrl+Shift+T)', icon: 'tab-reopen', action: () => reopenClosedTab() },
        { id: 'tab-next', title: 'Next Tab', description: 'Switch to next tab (Ctrl+Tab)', icon: 'tab-next', action: () => switchTab(1) },
        { id: 'tab-prev', title: 'Previous Tab', description: 'Switch to previous tab (Ctrl+Shift+Tab)', icon: 'tab-prev', action: () => switchTab(-1) },
        { id: 'tab-pin', title: 'Pin/Unpin Tab', description: 'Toggle pin for current tab', icon: 'pin', action: () => togglePin() },
        { id: 'tab-mute', title: 'Mute/Unmute Tab', description: 'Toggle mute for current tab', icon: 'volume', action: () => toggleMute() },
        { id: 'tab-duplicate', title: 'Duplicate Tab', description: 'Duplicate current tab', icon: 'copy', action: () => duplicateTab() },
        
        // Bookmarks
        { id: 'bookmark-add', title: 'Bookmark This Page', description: 'Add current page to bookmarks (Ctrl+D)', icon: 'bookmark', action: () => toggleBookmark() },
        { id: 'bookmarks-open', title: 'Open Bookmarks', description: 'Open bookmarks manager', icon: 'bookmarks', action: () => openPage('oxide://bookmarks') },
        
        // History
        { id: 'history-open', title: 'Open History', description: 'Open history page (Ctrl+H)', icon: 'history', action: () => openPage('oxide://history') },
        
        // Downloads
        { id: 'downloads-open', title: 'Open Downloads', description: 'Open downloads page (Ctrl+J)', icon: 'download', action: () => openPage('oxide://downloads') },
        
        // Extensions
        { id: 'extensions-open', title: 'Open Extensions', description: 'Open extensions page', icon: 'extensions', action: () => openPage('oxide://extensions') },
        
        // Settings
        { id: 'settings-open', title: 'Open Settings', description: 'Open settings page', icon: 'settings', action: () => openPage('oxide://settings') },
        
        // AI
        { id: 'ai-toggle', title: 'Toggle AI Panel', description: 'Open/close AI assistant (Ctrl+Shift+A)', icon: 'ai', action: () => toggleAIPanel() },
        { id: 'ai-summarize', title: 'Summarize Page', description: 'AI summarize current page', icon: 'summarize', action: () => runQuickAction('summarize') },
        { id: 'ai-explain', title: 'Explain Selection', description: 'AI explain selected text', icon: 'explain', action: () => runQuickAction('explain') },
        { id: 'ai-translate', title: 'Translate Page', description: 'AI translate current page', icon: 'translate', action: () => runQuickAction('translate') },
        
        // Developer
        { id: 'devtools-open', title: 'Open DevTools', description: 'Open developer tools (F12)', icon: 'devtools', action: () => openDevTools() },
        { id: 'devtools-close', title: 'Close DevTools', description: 'Close developer tools', icon: 'devtools-close', action: () => closeDevTools() },
        
        // Window
        { id: 'window-new', title: 'New Window', description: 'Open new browser window (Ctrl+N)', icon: 'window-new', action: () => newWindow() },
        { id: 'window-private', title: 'New Private Window', description: 'Open new private window (Ctrl+Shift+N)', icon: 'window-private', action: () => newPrivateWindow() },
        { id: 'window-fullscreen', title: 'Toggle Fullscreen', description: 'Toggle fullscreen mode', icon: 'fullscreen', action: () => toggleFullscreen() },
        
        // Panels
        { id: 'panel-sidebar', title: 'Toggle Sidebar', description: 'Show/hide sidebar (Ctrl+Shift+B)', icon: 'sidebar', action: () => toggleSidebar() },
        { id: 'panel-reading', title: 'Toggle Reading List', description: 'Show/hide reading list', icon: 'reading', action: () => togglePanel('readingList') },
        
        // System
        { id: 'clear-cache', title: 'Clear Cache', description: 'Clear browser cache', icon: 'clear', action: () => clearCache() },
        { id: 'clear-history', title: 'Clear History', description: 'Clear browsing history', icon: 'clear', action: () => clearHistory() },
        { id: 'clear-cookies', title: 'Clear Cookies', description: 'Clear cookies and site data', icon: 'clear', action: () => clearCookies() },
    ];
}

function filterCommands() {
    const query = elements.input.value.toLowerCase().trim();
    const items = elements.results.querySelectorAll('.command-result');
    
    if (!query) {
        items.forEach(item => item.hidden = false);
        return;
    }
    
    let visibleCount = 0;
    selectedIndex = -1;
    
    items.forEach(item => {
        const title = item.dataset.title.toLowerCase();
        const desc = item.dataset.desc.toLowerCase();
        const match = title.includes(query) || desc.includes(query);
        item.hidden = !match;
        if (match && selectedIndex === -1) selectedIndex = visibleCount;
        if (match) visibleCount++;
    });
    
    updateSelection(items);
}

function executeCommand(commandId) {
    const cmd = commands.find(c => c.id === commandId);
    if (cmd?.action) {
        try {
            cmd.action();
        } catch (e) {
            showToast('Command failed: ' + e.message, 'danger');
        }
    }
    closeCommandBar();
}

function renderCommands() {
    if (!elements.results) return;
    
    elements.results.innerHTML = commands.map(cmd => `
        <div class="command-result" 
             data-command="${cmd.id}" 
             data-title="${cmd.title}" 
             data-desc="${cmd.description}">
            <div class="command-result-icon">
                ${getCommandIcon(cmd.icon)}
            </div>
            <div class="command-result-info">
                <div class="command-result-title">${cmd.title}</div>
                <div class="command-result-description">${cmd.description}</div>
            </div>
            <kbd class="command-result-shortcut">${getShortcut(cmd.id)}</kbd>
        </div>
    `).join('');
    
    // Add click handlers
    elements.results.querySelectorAll('.command-result').forEach(item => {
        item.addEventListener('click', () => executeCommand(item.dataset.command));
    });
}

function getCommandIcon(name) {
    const icons = {
        'back': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 12H5M12 19l-7-7 7-7"></path></svg>',
        'forward': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14M12 5l7 7-7 7"></path></svg>',
        'reload': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M23 4v6h-6"></path><path d="M1 20v-6h6"></path><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path></svg>',
        'stop': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="18" height="18" rx="2"></rect></svg>',
        'tab-new': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="12" y1="5" x2="12" y2="19"></line><line x1="5" y1="12" x2="19" y2="12"></line></svg>',
        'tab-close': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>',
        'tab-reopen': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="17 8 12 3 7 8"></polyline><line x1="12" y1="3" x2="12" y2="15"></line></svg>',
        'tab-next': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14M12 5l7 7-7 7"></path></svg>',
        'tab-prev': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 12H5M12 19l-7-7 7-7"></path></svg>',
        'pin': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 17v5M9 12v5M15 12v5M6 9H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1"></path></svg>',
        'volume': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></path><line x1="19" y1="9" x2="23" y2="9"></line></svg>',
        'bookmark': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
        'bookmarks': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
        'history': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"></circle><path d="M12 6v6l4 2"></path></svg>',
        'download': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="7 10 12 15 17 10"></polyline><line x1="12" y1="15" x2="12" y2="3"></line></svg>',
        'extensions': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"></path></svg>',
        'settings': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>',
        'ai': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="12 2 22 8.5 22 15.5 12 22 2 15.5 2 8.5 12 2"></polygon><path d="M12 22V12"></path><path d="M22 13H12"></path><path d="M12 8H2"></path></svg>',
        'summarize': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="16" y1="13" x2="8" y2="13"></line><line x1="16" y1="17" x2="8" y2="17"></line><polyline points="10 9 9 9 8 9"></polyline></svg>',
        'explain': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"></circle><path d="M12 16v-4"></path><path d="M12 8h.01"></path></svg>',
        'translate': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"></path><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"></path></svg>',
        'devtools': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"></path></svg>',
        'devtools-close': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>',
        'window-new': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 5v14M5 12h14"></path></svg>',
        'window-private': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"></path></svg>',
        'fullscreen': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M8 3H5a2 2 0 0 0-2 2v3M21 8V5a2 2 0 0 0-2-2h-3M3 16v3a2 2 0 0 0 2 2h3M16 21h3a2 2 0 0 0 2-2v-3"></path></svg>',
        'sidebar': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M15 18l-6-6 6-6"></path></svg>',
        'reading': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M4 19.5A2.5 2.5 0 0 1 6.5 17H20"></path><path d="M6.5 2H20v20H6.5A2.5 2.5 0 0 1 4 19.5v-15A2.5 2.5 0 0 1 6.5 2z"></path></svg>',
        'clear': '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>',
    };
    return icons[name] || '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"></circle></svg>';
}

function getShortcut(commandId) {
    const shortcuts = {
        'nav-back': 'Alt+Left',
        'nav-forward': 'Alt+Right',
        'nav-reload': 'F5',
        'nav-reload-bypass': 'Ctrl+F5',
        'nav-stop': 'Esc',
        'tab-new': 'Ctrl+T',
        'tab-close': 'Ctrl+W',
        'tab-reopen': 'Ctrl+Shift+T',
        'tab-next': 'Ctrl+Tab',
        'tab-prev': 'Ctrl+Shift+Tab',
        'bookmark-add': 'Ctrl+D',
        'history-open': 'Ctrl+H',
        'downloads-open': 'Ctrl+J',
        'settings-open': 'Ctrl+,',
        'ai-toggle': 'Ctrl+Shift+A',
        'devtools-open': 'F12',
        'window-new': 'Ctrl+N',
        'window-private': 'Ctrl+Shift+N',
        'panel-sidebar': 'Ctrl+Shift+B',
    };
    return shortcuts[commandId] || '';
}

// Command implementations
function goBack() { if (window.oxide?.tabs?.goBack) window.oxide.tabs.goBack(getActiveTabId()); }
function goForward() { if (window.oxide?.tabs?.goForward) window.oxide.tabs.goForward(getActiveTabId()); }
function reload(bypass = false) { if (window.oxide?.tabs?.reload) window.oxide.tabs.reload(getActiveTabId(), bypass); }
function stop() { if (window.oxide?.tabs?.stop) window.oxide.tabs.stop(getActiveTabId()); }
function createNewTab() { if (window.oxide?.tabs?.create) window.oxide.tabs.create({ url: 'oxide://newtab' }); }
function closeActiveTab() { if (window.oxide?.tabs?.close) window.oxide.tabs.close(getActiveTabId()); }
function reopenClosedTab() { showToast('Reopen closed tab coming soon', 'info'); }
function switchTab(direction) { showToast('Tab switching via command bar coming soon', 'info'); }
function togglePin() { if (window.oxide?.tabs?.pin) window.oxide.tabs.pin(getActiveTabId(), true); }
function toggleMute() { if (window.oxide?.tabs?.mute) window.oxide.tabs.mute(getActiveTabId(), true); }
function duplicateTab() { showToast('Duplicate tab coming soon', 'info'); }
function toggleBookmark() { showToast('Bookmark toggled', 'success'); }
function openPage(url) { if (window.oxide?.tabs?.create) window.oxide.tabs.create({ url }); }
function runQuickAction(id) { if (window.oxide?.ai?.quickAction) window.oxide.ai.quickAction(id, getActiveTabId()); }
function openDevTools() { if (window.oxide?.tabs?.openDevTools) window.oxide.tabs.openDevTools(getActiveTabId()); }
function closeDevTools() { if (window.oxide?.tabs?.closeDevTools) window.oxide.tabs.closeDevTools(getActiveTabId()); }
function newWindow() { if (window.oxide?.window?.create) window.oxide.window.create({}); }
function newPrivateWindow() { if (window.oxide?.window?.create) window.oxide.window.create({ private: true }); }
function toggleFullscreen() { if (window.oxide?.window?.fullscreen) window.oxide.window.fullscreen(getActiveWindowId(), true); }
function toggleSidebar() { import('./sidebar.js').then(({ toggleSidebarCollapse }) => toggleSidebarCollapse()); }
function togglePanel(panelId) { import('./sidebar.js').then(({ openPanel }) => openPanel(panelId)); }
function clearCache() { showToast('Clear cache coming soon', 'info'); }
function clearHistory() { showToast('Clear history coming soon', 'info'); }
function clearCookies() { showToast('Clear cookies coming soon', 'info'); }

function getActiveTabId() {
    return state.activeTabId;
}

function getActiveWindowId() {
    return state.activeWindowId;
}

function showToast(message, type = 'info') {
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}
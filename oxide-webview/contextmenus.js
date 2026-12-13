// Oxide Browser — Context Menus

let currentMenu = null;

export function initializeContextMenus() {
    document.addEventListener('contextmenu', (e) => {
        // Don't show custom menu on inputs
        if (e.target.closest('input, textarea, [contenteditable="true"]')) return;
        
        // Show appropriate context menu based on target
        if (e.target.closest('.tab')) {
            e.preventDefault();
            showTabContextMenu(e);
        } else if (e.target.closest('.bookmark-btn')) {
            e.preventDefault();
            showBookmarkContextMenu(e);
        } else if (e.target.closest('.history-item')) {
            e.preventDefault();
            showHistoryContextMenu(e);
        } else if (e.target.closest('.download-item')) {
            e.preventDefault();
            showDownloadContextMenu(e);
        } else if (e.target.closest('.extension-item')) {
            e.preventDefault();
            showExtensionContextMenu(e);
        } else {
            // Default page context menu
            showPageContextMenu(e);
        }
    });
    
    // Close on click outside
    document.addEventListener('click', () => closeContextMenu());
    
    // Close on escape
    document.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') closeContextMenu();
    });
}

function showContextMenu(e, items) {
    closeContextMenu();
    
    const menu = document.createElement('div');
    menu.className = 'dropdown';
    menu.style.cssText = `
        position: fixed;
        left: ${e.clientX}px;
        top: ${e.clientY}px;
        z-index: 1000;
    `;
    
    menu.innerHTML = items.map(item => {
        if (item.divider) {
            return '<div class="dropdown-divider"></div>';
        }
        return `
            <button class="dropdown-item ${item.danger ? 'danger' : ''}" data-action="${item.action}" ${item.disabled ? 'disabled' : ''}>
                ${item.icon ? `<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">${item.icon}</svg>` : ''}
                <span>${escapeHtml(item.label)}</span>
                ${item.shortcut ? `<kbd class="command-result-shortcut">${item.shortcut}</kbd>` : ''}
            </button>
        `;
    }).join('');
    
    menu.querySelectorAll('.dropdown-item').forEach(btn => {
        btn.addEventListener('click', () => {
            const action = btn.dataset.action;
            if (action && items.find(i => i.action === action)?.handler) {
                items.find(i => i.action === action).handler();
            }
            closeContextMenu();
        });
    });
    
    document.body.appendChild(menu);
    currentMenu = menu;
    
    // Adjust if off-screen
    requestAnimationFrame(() => {
        const rect = menu.getBoundingClientRect();
        if (rect.right > window.innerWidth) {
            menu.style.left = (window.innerWidth - rect.width - 10) + 'px';
        }
        if (rect.bottom > window.innerHeight) {
            menu.style.top = (window.innerHeight - rect.height - 10) + 'px';
        }
    });
}

function closeContextMenu() {
    if (currentMenu) {
        currentMenu.remove();
        currentMenu = null;
    }
}

function showTabContextMenu(e) {
    const tab = e.target.closest('.tab');
    const tabId = tab.dataset.tabId;
    const isPinned = tab.classList.contains('pinned');
    const isMuted = tab.classList.contains('muted');
    const isDiscarded = tab.classList.contains('discarded');
    const isActive = tab.classList.contains('active');
    
    const items = [
        { label: 'New Tab', icon: tabNewIcon, action: 'new-tab', shortcut: 'Ctrl+T', handler: () => createNewTab() },
        { label: 'Close Tab', icon: tabCloseIcon, action: 'close-tab', shortcut: 'Ctrl+W', handler: () => closeTab(tabId) },
        { label: 'Close Other Tabs', action: 'close-others', handler: () => closeOtherTabs(tabId) },
        { label: 'Close Tabs to the Right', action: 'close-right', handler: () => closeTabsRight(tabId) },
        { divider: true },
        { label: isPinned ? 'Unpin Tab' : 'Pin Tab', icon: isPinned ? pinIcon : pinOffIcon, action: 'toggle-pin', handler: () => togglePin(tabId) },
        { label: isMuted ? 'Unmute Tab' : 'Mute Tab', icon: isMuted ? volumeOffIcon : volumeIcon, action: 'toggle-mute', handler: () => toggleMute(tabId) },
        { label: isDiscarded ? 'Reload Tab' : 'Discard Tab', icon: refreshIcon, action: 'toggle-discard', handler: () => toggleDiscard(tabId) },
        { label: 'Duplicate Tab', icon: copyIcon, action: 'duplicate', handler: () => duplicateTab(tabId) },
        { label: 'Copy URL', icon: copyIcon, action: 'copy-url', handler: () => copyTabUrl(tabId) },
        { divider: true },
        { label: 'Move to New Window', action: 'move-window', handler: () => moveTabToWindow(tabId) },
    ];
    
    showContextMenu(e, items);
}

function showPageContextMenu(e) {
    const items = [
        { label: 'Back', icon: backIcon, action: 'back', shortcut: 'Alt+Left', disabled: true, handler: () => goBack() },
        { label: 'Forward', icon: forwardIcon, action: 'forward', shortcut: 'Alt+Right', disabled: true, handler: () => goForward() },
        { label: 'Reload', icon: reloadIcon, action: 'reload', shortcut: 'F5', handler: () => reload() },
        { divider: true },
        { label: 'Save Page As...', icon: downloadIcon, action: 'save-page', shortcut: 'Ctrl+S', handler: () => savePage() },
        { label: 'Print...', icon: printIcon, action: 'print', shortcut: 'Ctrl+P', handler: () => printPage() },
        { divider: true },
        { label: 'View Page Source', icon: codeIcon, action: 'view-source', shortcut: 'Ctrl+U', handler: () => viewSource() },
        { label: 'Inspect Element', icon: inspectIcon, action: 'inspect', shortcut: 'Ctrl+Shift+I', handler: () => inspectElement() },
    ];
    
    showContextMenu(e, items);
}

function showBookmarkContextMenu(e) {
    // Implementation
}

function showHistoryContextMenu(e) {
    // Implementation
}

function showDownloadContextMenu(e) {
    // Implementation
}

function showExtensionContextMenu(e) {
    // Implementation
}

function closeContextMenu() {
    if (currentMenu) {
        currentMenu.remove();
        currentMenu = null;
    }
}

// Icon SVG strings
const tabNewIcon = '<line x1="12" y1="5" x2="12" y2="19"></line><line x1="5" y1="12" x2="19" y2="12"></line>';
const tabCloseIcon = '<line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line>';
const pinIcon = '<path d="M12 17v5M9 12v5M15 12v5M6 9H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1"></path>';
const pinOffIcon = '<path d="M12 17v5M9 12v5M15 12v5M6 9H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v1"></path><line x1="1" y1="1" x2="23" y2="23"></line>';
const volumeIcon = '<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="19" y1="9" x2="23" y2="9"></line>';
const volumeOffIcon = '<polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line>';
const refreshIcon = '<path d="M23 4v6h-6"></path><path d="M1 20v-6h6"></path><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path>';
const copyIcon = '<rect x="9" y="9" width="13" height="13" rx="2" ry="2"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path>';
const backIcon = '<path d="M19 12H5M12 19l-7-7 7-7"></path>';
const forwardIcon = '<path d="M5 12h14M12 5l7 7-7 7"></path>';
const reloadIcon = '<path d="M23 4v6h-6"></path><path d="M1 20v-6h6"></path><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path>';
const downloadIcon = '<path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="7 10 12 15 17 10"></polyline><line x1="12" y1="15" x2="12" y2="3"></line>';
const printIcon = '<path d="M6 9V2a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v7"></path><path d="M6 18H4a2 2 0 0 1-2-2v-5"></path><path d="M18 18h2a2 2 0 0 0 2-2v-5"></path>';
const codeIcon = '<polyline points="16 18 22 12 16 6"></polyline><polyline points="8 6 2 12 8 18"></polyline>';
const inspectIcon = '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"></path>';

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

// Handlers (would be implemented)
function createNewTab() {}
function closeTab(id) {}
function closeOtherTabs(id) {}
function closeTabsRight(id) {}
function togglePin(id) {}
function toggleMute(id) {}
function toggleDiscard(id) {}
function duplicateTab(id) {}
function copyTabUrl(id) {}
function moveTabToWindow(id) {}
function goBack() {}
function goForward() {}
function reload() {}
function savePage() {}
function printPage() {}
function viewSource() {}
function inspectElement() {}
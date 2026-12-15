// Oxide Browser — Keyboard Shortcuts

// This module is mostly handled in app.js for global shortcuts
// This file provides a central registry for shortcut definitions

export const shortcuts = {
    // Tab management
    'new-tab': { key: 't', ctrl: true, action: 'newTab', description: 'New tab' },
    'close-tab': { key: 'w', ctrl: true, action: 'closeTab', description: 'Close tab' },
    'reopen-tab': { key: 't', ctrl: true, shift: true, action: 'reopenClosedTab', description: 'Reopen closed tab' },
    'next-tab': { key: 'Tab', ctrl: true, action: 'nextTab', description: 'Next tab' },
    'prev-tab': { key: 'Tab', ctrl: true, shift: true, action: 'prevTab', description: 'Previous tab' },
    'tab-1': { key: '1', ctrl: true, action: 'tab1', description: 'Switch to tab 1' },
    'tab-2': { key: '2', ctrl: true, action: 'tab2', description: 'Switch to tab 2' },
    'tab-3': { key: '3', ctrl: true, action: 'tab3', description: 'Switch to tab 3' },
    'tab-4': { key: '4', ctrl: true, action: 'tab4', description: 'Switch to tab 4' },
    'tab-5': { key: '5', ctrl: true, action: 'tab5', description: 'Switch to tab 5' },
    'tab-6': { key: '6', ctrl: true, action: 'tab6', description: 'Switch to tab 6' },
    'tab-7': { key: '7', ctrl: true, action: 'tab7', description: 'Switch to tab 7' },
    'tab-8': { key: '8', ctrl: true, action: 'tab8', description: 'Switch to tab 8' },
    'tab-9': { key: '9', ctrl: true, action: 'tab9', description: 'Switch to last tab' },
    
    // Navigation
    'focus-address': { key: 'l', ctrl: true, action: 'focusAddressBar', description: 'Focus address bar' },
    'find': { key: 'f', ctrl: true, action: 'findInPage', description: 'Find in page' },
    'back': { key: 'ArrowLeft', alt: true, action: 'goBack', description: 'Go back' },
    'forward': { key: 'ArrowRight', alt: true, action: 'goForward', description: 'Go forward' },
    'reload': { key: 'F5', action: 'reload', description: 'Reload page' },
    'force-reload': { key: 'F5', ctrl: true, action: 'forceReload', description: 'Force reload' },
    'stop': { key: 'Escape', action: 'stop', description: 'Stop loading' },
    'home': { key: 'h', alt: true, action: 'goHome', description: 'Go home' },
    
    // Zoom
    'zoom-in': { key: '=', ctrl: true, action: 'zoomIn', description: 'Zoom in' },
    'zoom-out': { key: '-', ctrl: true, action: 'zoomOut', description: 'Zoom out' },
    'zoom-reset': { key: '0', ctrl: true, action: 'zoomReset', description: 'Reset zoom' },
    
    // UI
    'downloads': { key: 'j', ctrl: true, action: 'toggleDownloads', description: 'Open downloads' },
    'history': { key: 'h', ctrl: true, action: 'openHistory', description: 'Open history' },
    'bookmarks': { key: 'b', ctrl: true, shift: true, action: 'toggleBookmarksBar', description: 'Toggle bookmarks bar' },
    'ai-panel': { key: 'a', ctrl: true, shift: true, action: 'toggleAI', description: 'Toggle AI panel' },
    'command-bar': { key: 'k', ctrl: true, action: 'commandBar', description: 'Open command bar' },
    'fullscreen': { key: 'F11', action: 'fullscreen', description: 'Toggle fullscreen' },
    'devtools': { key: 'F12', action: 'devtools', description: 'Open devtools' },
    
    // Bookmarks
    'bookmark-page': { key: 'd', ctrl: true, action: 'bookmarkPage', description: 'Bookmark current page' },
    
    // Settings
    'settings': { key: ',', ctrl: true, action: 'openSettings', description: 'Open settings' },
};

export function initializeShortcuts() {
    // Shortcuts are handled in app.js handleGlobalKeydown
    // This is just a registry for the settings page
}

export function getShortcutDisplay(action) {
    const shortcut = shortcuts[action];
    if (!shortcut) return '';
    
    const parts = [];
    if (shortcut.ctrl) parts.push('Ctrl');
    if (shortcut.shift) parts.push('Shift');
    if (shortcut.alt) parts.push('Alt');
    if (shortcut.meta) parts.push('Cmd');
    parts.push(shortcut.key);
    
    return parts.join(' + ');
}

export function getAllShortcuts() {
    return Object.entries(shortcuts).map(([id, s]) => ({
        id,
        ...s,
        display: getShortcutDisplay(id),
    }));
}
// Oxide Browser — Keyboard Shortcuts & Mouse Gestures

import { state } from './app.js';

export function initializeShortcuts() {
    // Global keydown handler for shortcuts
    document.addEventListener('keydown', handleGlobalKeydown);
    
    // Mouse gestures
    initializeMouseGestures();
}

let gesturePath = [];
let gestureStart = null;
let isGesturing = false;

function handleGlobalKeydown(e) {
    // Don't handle shortcuts when typing in inputs
    const active = document.activeElement;
    if (active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable)) {
        // Allow some shortcuts even in inputs
        const allowedInInput = ['Escape', 'Tab'];
        if (!allowedInInput.includes(e.key) && !(e.ctrlKey || e.metaKey)) return;
    }
    
    const key = getKeyString(e);
    const binding = findKeyBinding(key);
    
    if (binding) {
        e.preventDefault();
        executeKeyBinding(binding);
    }
}

function getKeyString(e) {
    const parts = [];
    if (e.ctrlKey) parts.push('Ctrl');
    if (e.metaKey) parts.push('Meta');
    if (e.shiftKey) parts.push('Shift');
    if (e.altKey) parts.push('Alt');
    
    let key = e.key;
    if (key.length === 1) key = key.toUpperCase();
    else key = key.charAt(0).toUpperCase() + key.slice(1).toLowerCase();
    
    parts.push(key);
    return parts.join('+');
}

function findKeyBinding(key) {
    const keybinds = state.config?.shortcuts?.keybinds || [];
    return keybinds.find(kb => kb.enabled && kb.key === key);
}

function executeKeyBinding(binding) {
    const action = binding.action;
    
    switch (action.type) {
        case 'command':
            executeCommand(action.command);
            break;
        case 'tab_action':
            executeTabAction(action.action);
            break;
        case 'window_action':
            executeWindowAction(action.action);
            break;
        case 'nav_action':
            executeNavAction(action.action);
            break;
        case 'panel_action':
            executePanelAction(action.action);
            break;
    }
}

function executeCommand(commandId) {
    // Would trigger command bar command
    console.log('Execute command:', commandId);
}

function executeTabAction(action) {
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    switch (action) {
        case 'new':
            if (window.oxide?.tabs?.create) window.oxide.tabs.create({ url: 'oxide://newtab' });
            break;
        case 'close':
            if (window.oxide?.tabs?.close) window.oxide.tabs.close(tabId);
            break;
        case 'reopen':
            // Reopen closed tab
            break;
        case 'pin':
            if (window.oxide?.tabs?.pin) window.oxide.tabs.pin(tabId, true);
            break;
        case 'mute':
            if (window.oxide?.tabs?.mute) window.oxide.tabs.mute(tabId, true);
            break;
        case 'duplicate':
            // Duplicate tab
            break;
        case 'move_left':
            if (window.oxide?.tabs?.move) window.oxide.tabs.move(tabId, 0);
            break;
        case 'move_right':
            // Move right
            break;
        case 'select':
            // Select by index
            break;
    }
}

function executeWindowAction(action) {
    switch (action) {
        case 'new':
            if (window.oxide?.window?.create) window.oxide.window.create({});
            break;
        case 'private':
            if (window.oxide?.window?.create) window.oxide.window.create({ private: true });
            break;
        case 'close':
            // Close window
            break;
        case 'fullscreen':
            if (window.oxide?.window?.fullscreen) window.oxide.window.fullscreen(state.activeWindowId, true);
            break;
    }
}

function executeNavAction(action) {
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    switch (action) {
        case 'back':
            if (window.oxide?.tabs?.goBack) window.oxide.tabs.goBack(tabId);
            break;
        case 'forward':
            if (window.oxide?.tabs?.goForward) window.oxide.tabs.goForward(tabId);
            break;
        case 'reload':
            if (window.oxide?.tabs?.reload) window.oxide.tabs.reload(tabId, false);
            break;
        case 'reload_bypass':
            if (window.oxide?.tabs?.reload) window.oxide.tabs.reload(tabId, true);
            break;
        case 'stop':
            if (window.oxide?.tabs?.stop) window.oxide.tabs.stop(tabId);
            break;
        case 'focus_address':
            document.getElementById('address-bar')?.focus();
            break;
        case 'focus_search':
            document.getElementById('address-bar')?.focus();
            break;
    }
}

function executePanelAction(action) {
    switch (action) {
        case 'toggle_ai':
            import('./ai.js').then(({ toggleAIPanel }) => toggleAIPanel());
            break;
        case 'toggle_sidebar':
            import('./sidebar.js').then(({ toggleSidebarCollapse }) => toggleSidebarCollapse());
            break;
        case 'toggle_bookmarks':
            import('./sidebar.js').then(({ openPanel }) => openPanel('bookmarks'));
            break;
        case 'toggle_history':
            import('./sidebar.js').then(({ openPanel }) => openPanel('history'));
            break;
        case 'toggle_reading':
            import('./sidebar.js').then(({ openPanel }) => openPanel('readingList'));
            break;
        case 'toggle_downloads':
            import('./sidebar.js').then(({ openPanel }) => openPanel('downloads'));
            break;
        case 'toggle_devtools':
            if (window.oxide?.tabs?.openDevTools) window.oxide.tabs.openDevTools(state.activeTabId);
            break;
        case 'toggle_command_bar':
            import('./commandbar.js').then(({ toggleCommandBar }) => toggleCommandBar());
            break;
    }
}

// Mouse Gestures
function initializeMouseGestures() {
    const gestures = state.config?.shortcuts?.mouse_gestures || [];
    if (gestures.length === 0) return;
    
    document.addEventListener('mousedown', onGestureStart);
    document.addEventListener('mousemove', onGestureMove);
    document.addEventListener('mouseup', onGestureEnd);
}

function onGestureStart(e) {
    if (e.button !== 2) return; // Right click only
    if (e.target.closest('.webview-placeholder')) return; // Not on webview
    
    isGesturing = true;
    gesturePath = [];
    gestureStart = { x: e.clientX, y: e.clientY };
    gesturePath.push({ x: e.clientX, y: e.clientY });
    
    // Show gesture trail
    showGestureTrail(e.clientX, e.clientY);
}

function onGestureMove(e) {
    if (!isGesturing) return;
    
    gesturePath.push({ x: e.clientX, y: e.clientY });
    updateGestureTrail(e.clientX, e.clientY);
}

function onGestureEnd(e) {
    if (!isGesturing) return;
    isGesturing = false;
    
    hideGestureTrail();
    
    const gesture = recognizeGesture(gesturePath);
    if (gesture) {
        executeGesture(gesture);
    }
    
    gesturePath = [];
    gestureStart = null;
}

function recognizeGesture(path) {
    if (path.length < 2) return null;
    
    // Simplified gesture recognition
    const start = path[0];
    const end = path[path.length - 1];
    const dx = end.x - start.x;
    const dy = end.y - start.y;
    const threshold = 50;
    
    let pattern = '';
    if (Math.abs(dx) > Math.abs(dy)) {
        pattern = dx > threshold ? '→' : dx < -threshold ? '←' : '';
    } else {
        pattern = dy > threshold ? '↓' : dy < -threshold ? '↑' : '';
    }
    
    // Check for multi-direction gestures
    if (path.length > 10) {
        // Could implement more complex recognition
    }
    
    const gestures = state.config?.shortcuts?.mouse_gestures || [];
    return gestures.find(g => g.enabled && g.pattern === pattern);
}

function executeGesture(gesture) {
    switch (gesture.action.type) {
        case 'back':
            if (window.oxide?.tabs?.goBack) window.oxide.tabs.goBack(state.activeTabId);
            break;
        case 'forward':
            if (window.oxide?.tabs?.goForward) window.oxide.tabs.goForward(state.activeTabId);
            break;
        case 'close_tab':
            if (window.oxide?.tabs?.close) window.oxide.tabs.close(state.activeTabId);
            break;
        case 'new_tab':
            if (window.oxide?.tabs?.create) window.oxide.tabs.create({ url: 'oxide://newtab' });
            break;
        case 'previous_tab':
            // Switch to previous tab
            break;
        case 'next_tab':
            // Switch to next tab
            break;
        case 'reload':
            if (window.oxide?.tabs?.reload) window.oxide.tabs.reload(state.activeTabId, false);
            break;
    }
}

function showGestureTrail(x, y) {
    let trail = document.getElementById('gesture-trail');
    if (!trail) {
        trail = document.createElement('div');
        trail.id = 'gesture-trail';
        trail.style.cssText = `
            position: fixed;
            pointer-events: none;
            z-index: 9999;
            width: 4px;
            height: 4px;
            background: var(--accent);
            border-radius: 50%;
            transform: translate(-50%, -50%);
        `;
        document.body.appendChild(trail);
    }
    trail.style.left = x + 'px';
    trail.style.top = y + 'px';
    trail.hidden = false;
}

function updateGestureTrail(x, y) {
    const trail = document.getElementById('gesture-trail');
    if (trail) {
        trail.style.left = x + 'px';
        trail.style.top = y + 'px';
    }
}

function hideGestureTrail() {
    const trail = document.getElementById('gesture-trail');
    if (trail) trail.hidden = true;
}
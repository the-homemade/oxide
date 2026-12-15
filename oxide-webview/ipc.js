// Oxide Browser — IPC Bridge
// Communication layer between webview (JS) and Rust backend

(function() {
    'use strict';
    
    const listeners = new Map();
    let correlationId = 0;
    const pendingRequests = new Map();
    
    // Expose IPC API to window
    window.__oxide_receive = function(message) {
        handleIncomingMessage(message);
    };
    
    window.__oxide_invoke = function(command, data) {
        return invoke(command, data);
    };
    
    window.__oxide_on = function(event, handler) {
        if (!listeners.has(event)) {
            listeners.set(event, new Set());
        }
        listeners.get(event).add(handler);
        return () => listeners.get(event)?.delete(handler);
    };
    
    window.__oxide_emit = function(event, data) {
        const handlers = listeners.get(event);
        if (handlers) {
            handlers.forEach(h => {
                try { h(data); } catch (e) { console.error('IPC handler error:', e); }
            });
        }
    };
    
    function handleIncomingMessage(message) {
        if (!message || !message.type) return;
        
        switch (message.type) {
            case 'response':
                handleResponse(message);
                break;
            case 'event':
                handleEvent(message);
                break;
            case 'stream':
                handleStream(message);
                break;
        }
    }
    
    function handleResponse(message) {
        const { correlation_id, success, data, error } = message;
        const pending = pendingRequests.get(correlation_id);
        if (pending) {
            pendingRequests.delete(correlation_id);
            if (pending.timeout) clearTimeout(pending.timeout);
            if (success) {
                pending.resolve(data);
            } else {
                pending.reject(new Error(error || 'Unknown error'));
            }
        }
    }
    
    function handleEvent(message) {
        const { event, data } = message;
        window.__oxide_emit(event, data);
    }
    
    function handleStream(message) {
        const { request_id, delta, done } = message;
        window.__oxide_emit('ai:token', { request_id, delta, done });
        if (done) {
            window.__oxide_emit('ai:done', { request_id });
        }
    }
    
    function invoke(command, data) {
        return new Promise((resolve, reject) => {
            const id = ++correlationId;
            const timeout = setTimeout(() => {
                pendingRequests.delete(id);
                reject(new Error('IPC timeout'));
            }, 30000);
            
            pendingRequests.set(id, { resolve, reject, timeout });
            
            // Send to Rust via chrome.webview.postMessage
            if (window.chrome?.webview) {
                window.chrome.webview.postMessage({
                    type: 'command',
                    payload: {
                        cmd: command,
                        data: data || {},
                        correlation_id: id,
                    },
                });
            } else {
                // Fallback for testing
                console.warn('chrome.webview not available, command:', command);
                reject(new Error('WebView not available'));
            }
        });
    }
    
    // Convenience API for common operations
    window.oxide = {
        // Tab management
        tabs: {
            create: (config) => invoke('create_tab', config),
            close: (tabId) => invoke('close_tab', { tab_id: tabId }),
            activate: (tabId) => invoke('activate_tab', { tab_id: tabId }),
            navigate: (tabId, url) => invoke('navigate', { tab_id: tabId, url }),
            goBack: (tabId) => invoke('go_back', { tab_id: tabId }),
            goForward: (tabId) => invoke('go_forward', { tab_id: tabId }),
            reload: (tabId, bypassCache) => invoke('reload', { tab_id: tabId, bypass_cache: bypassCache }),
            stop: (tabId) => invoke('stop', { tab_id: tabId }),
            move: (tabId, index) => invoke('move_tab', { tab_id: tabId, index }),
            reopenClosed: () => invoke('reopen_closed_tab', {}),
            activateNext: () => invoke('activate_next_tab', {}),
            activatePrevious: () => invoke('activate_previous_tab', {}),
            activateByIndex: (index) => invoke('activate_tab_by_index', { index }),
            updateTitle: (tabId, title) => invoke('update_tab_title', { tab_id: tabId, title }),
            getPageText: (tabId) => invoke('get_page_text', { tab_id: tabId }),
            findInPage: (tabId, query, matchIndex) => invoke('find_in_page', { tab_id: tabId, query, match_index: matchIndex }),
            stopFinding: (tabId) => invoke('stop_finding', { tab_id: tabId }),
        },
        
        // Navigation
        navigation: {
            navigate: (url) => invoke('navigate', { url }),
        },
        
        // Bookmarks
        bookmarks: {
            getAll: () => invoke('bookmarks_get_all', {}),
            add: (bookmark) => invoke('bookmarks_add', { bookmark }),
            delete: (id) => invoke('bookmarks_delete', { id }),
        },
        
        // History
        history: {
            getRecent: (limit) => invoke('history_get_recent', { limit: limit || 100 }),
            clear: () => invoke('history_clear', {}),
            delete: (id) => invoke('history_delete', { id }),
        },
        
        // Downloads
        downloads: {
            getAll: () => invoke('downloads_get_all', {}),
            pause: (id) => invoke('downloads_pause', { id }),
            resume: (id) => invoke('downloads_resume', { id }),
            cancel: (id) => invoke('downloads_cancel', { id }),
            remove: (id) => invoke('downloads_remove', { id }),
            open: (id) => invoke('downloads_open', { id }),
            clear: () => invoke('downloads_clear', {}),
        },
        
        // Ad Blocker
        adblock: {
            getStats: () => invoke('adblock_get_stats', {}),
            setEnabled: (tabId, enabled) => invoke('adblock_set_enabled', { tab_id: tabId, enabled }),
            toggleSite: (tabId, domain, allowed) => invoke('adblock_toggle_site', { tab_id: tabId, domain, allowed }),
        },
        
        // AI
        ai: {
            chat: (params) => invoke('ai_chat', params),
        },
        
        // Config
        config: {
            get: () => invoke('config_get', {}),
            set: (path, value) => invoke('config_set', { path, value }),
            setBookmarksBarVisible: (visible) => invoke('config_set', { path: 'toolbar.bookmarks_bar_visible', value: visible }),
            setVerticalTabsCollapsed: (collapsed) => invoke('config_set', { path: 'ui.vertical_tabs_collapsed', value: collapsed }),
            addWebPanel: (panel) => invoke('config_add_web_panel', { panel }),
        },
        
        // Event emitter
        on: window.__oxide_on,
        emit: window.__oxide_emit,
    };
    
    console.log('[Oxide] IPC bridge initialized');
})();
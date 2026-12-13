// Oxide IPC — JavaScript runtime for webview
// This script is injected into the webview to enable Rust ⇄ JS communication

(function() {
    'use strict';

    // Message correlation ID generator
    let correlationId = 0;
    const pendingCommands = new Map();
    const eventListeners = new Map();

    // Send a command to Rust (request/response)
    window.__oxide_invoke = function(cmd, data) {
        return new Promise((resolve, reject) => {
            const id = ++correlationId;
            const message = {
                type: 'command',
                payload: {
                    cmd: cmd,
                    data: data,
                    correlation_id: id.toString()
                }
            };
            
            pendingCommands.set(id, { resolve, reject });
            
            // Send via postMessage to the host
            window.chrome.webview.postMessage(message);
            
            // Timeout after 30 seconds
            setTimeout(() => {
                if (pendingCommands.has(id)) {
                    pendingCommands.delete(id);
                    reject(new Error(`Command timeout: ${cmd}`));
                }
            }, 30000);
        });
    };

    // Listen for events from Rust
    window.__oxide_listen = function(event, handler) {
        if (!eventListeners.has(event)) {
            eventListeners.set(event, new Set());
        }
        eventListeners.get(event).add(handler);
        
        // Return unlisten function
        return function() {
            const listeners = eventListeners.get(event);
            if (listeners) {
                listeners.delete(handler);
            }
        };
    };

    // Handle messages from Rust
    window.chrome.webview.addEventListener('message', function(e) {
        const message = e.data;
        if (!message || !message.type) return;
        
        switch (message.type) {
            case 'response':
                handleResponse(message.payload);
                break;
            case 'event':
                handleEvent(message.payload);
                break;
        }
    });

    function handleResponse(payload) {
        const { correlation_id, success, data, error } = payload;
        const id = parseInt(correlation_id, 10);
        const pending = pendingCommands.get(id);
        
        if (pending) {
            pendingCommands.delete(id);
            if (success) {
                pending.resolve(data);
            } else {
                pending.reject(new Error(error || 'Unknown error'));
            }
        }
    }

    function handleEvent(payload) {
        const { event, data } = payload;
        const listeners = eventListeners.get(event);
        if (listeners) {
            listeners.forEach(handler => {
                try {
                    handler(data);
                } catch (e) {
                    console.error(`Error in event handler for ${event}:`, e);
                }
            });
        }
    }

    // Convenience methods for common commands
    window.oxide = {
        // Tabs
        tabs: {
            create: (config) => window.__oxide_invoke('tab:create', config),
            close: (tabId) => window.__oxide_invoke('tab:close', { tab_id: tabId }),
            activate: (tabId) => window.__oxide_invoke('tab:activate', { tab_id: tabId }),
            move: (tabId, index, groupId) => window.__oxide_invoke('tab:move', { tab_id: tabId, index, group_id: groupId }),
            pin: (tabId, pinned) => window.__oxide_invoke('tab:pin', { tab_id: tabId, pinned }),
            mute: (tabId, muted) => window.__oxide_invoke('tab:mute', { tab_id: tabId, muted }),
            discard: (tabId, discarded) => window.__oxide_invoke('tab:discard', { tab_id: tabId, discarded }),
            reload: (tabId, bypassCache) => window.__oxide_invoke('tab:reload', { tab_id: tabId, bypass_cache: bypassCache }),
            goBack: (tabId) => window.__oxide_invoke('tab:back', { tab_id: tabId }),
            goForward: (tabId) => window.__oxide_invoke('tab:forward', { tab_id: tabId }),
            stop: (tabId) => window.__oxide_invoke('tab:stop', { tab_id: tabId }),
        },
        
        // Navigation
        navigate: (tabId, url) => window.__oxide_invoke('navigate', { tab_id: tabId, url }),
        
        // Tab Groups
        tabGroups: {
            create: (label, color, tabIds) => window.__oxide_invoke('tab_group:create', { label, color, tab_ids: tabIds }),
            update: (groupId, changes) => window.__oxide_invoke('tab_group:update', { group_id: groupId, changes }),
            close: (groupId) => window.__oxide_invoke('tab_group:close', { group_id: groupId }),
        },
        
        // Scripts
        scripts: {
            execute: (tabId, script, world) => window.__oxide_invoke('execute_script', { tab_id: tabId, script, world }),
            evaluate: (tabId, script, world) => window.__oxide_invoke('evaluate_script', { tab_id: tabId, script, world }),
            getPageText: (tabId) => window.__oxide_invoke('get_page_text', { tab_id: tabId }),
            getPageHtml: (tabId) => window.__oxide_invoke('get_page_html', { tab_id: tabId }),
        },
        
        // Screenshot/Print
        capture: {
            screenshot: (tabId, format, area) => window.__oxide_invoke('screenshot', { tab_id: tabId, format, area }),
            pdf: (tabId, options) => window.__oxide_invoke('print_to_pdf', { tab_id: tabId, options }),
        },
        
        // DevTools
        devtools: {
            open: (tabId) => window.__oxide_invoke('open_devtools', { tab_id: tabId }),
            close: (tabId) => window.__oxide_invoke('close_devtools', { tab_id: tabId }),
        },
        
        // Bookmarks
        bookmarks: {
            getAll: () => window.__oxide_invoke('bookmarks:get_all', {}),
            create: (bookmark) => window.__oxide_invoke('bookmark:create', { bookmark }),
            update: (id, title, url) => window.__oxide_invoke('bookmark:update', { id, title, url }),
            delete: (id) => window.__oxide_invoke('bookmark:delete', { id }),
        },
        
        // History
        history: {
            getAll: (limit, offset) => window.__oxide_invoke('history:get_all', { limit, offset }),
            search: (query, limit) => window.__oxide_invoke('history:search', { query, limit }),
            delete: (id) => window.__oxide_invoke('history:delete', { id }),
            clear: () => window.__oxide_invoke('history:clear', {}),
        },
        
        // Reading List
        readingList: {
            getAll: (includeArchived) => window.__oxide_invoke('reading_list:get_all', { include_archived: includeArchived }),
            add: (entry) => window.__oxide_invoke('reading_list:add', { entry }),
            update: (id, read, archived) => window.__oxide_invoke('reading_list:update', { id, read, archived }),
            delete: (id) => window.__oxide_invoke('reading_list:delete', { id }),
        },
        
        // Settings
        config: {
            get: (path) => window.__oxide_invoke('config:get', { path }),
            set: (path, value) => window.__oxide_invoke('config:set', { path, value }),
            getAll: () => window.__oxide_invoke('config:get_all', {}),
            reset: (path) => window.__oxide_invoke('config:reset', { path }),
        },
        
        // Themes
        themes: {
            getCurrent: () => window.__oxide_invoke('theme:get_current', {}),
            set: (themeId) => window.__oxide_invoke('theme:set', { theme_id: themeId }),
            getAll: () => window.__oxide_invoke('theme:get_all', {}),
            import: (theme) => window.__oxide_invoke('theme:import', { theme }),
            export: (themeId) => window.__oxide_invoke('theme:export', { theme_id: themeId }),
            delete: (themeId) => window.__oxide_invoke('theme:delete', { theme_id: themeId }),
        },
        
        // AI
        ai: {
            chat: (request) => window.__oxide_invoke('ai:chat', { request }),
            cancel: (requestId) => window.__oxide_invoke('ai:cancel', { request_id: requestId }),
            quickAction: (actionId, tabId) => window.__oxide_invoke('ai:quick_action', { action_id: actionId, tab_id: tabId }),
            getSettings: () => window.__oxide_invoke('ai:settings:get', {}),
            updateSettings: (changes) => window.__oxide_invoke('ai:settings:update', { changes }),
        },
        
        // Agent
        agent: {
            run: (goal, permissions, tabIds) => window.__oxide_invoke('agent:run', { goal, permissions, tab_ids: tabIds }),
            pause: (requestId) => window.__oxide_invoke('agent:pause', { request_id: requestId }),
            resume: (requestId) => window.__oxide_invoke('agent:resume', { request_id: requestId }),
            stop: (requestId) => window.__oxide_invoke('agent:stop', { request_id: requestId }),
            confirm: (requestId, stepId, allowed) => window.__oxide_invoke('agent:confirm', { request_id: requestId, step_id: stepId, allowed }),
            getStatus: (requestId) => window.__oxide_invoke('agent:status', { request_id: requestId }),
        },
        
        // Adblock
        adblock: {
            getStats: () => window.__oxide_invoke('adblock:stats', {}),
            setEnabled: (enabled) => window.__oxide_invoke('adblock:set_enabled', { enabled }),
            addRule: (rule) => window.__oxide_invoke('adblock:add_rule', { rule }),
            removeRule: (ruleId) => window.__oxide_invoke('adblock:remove_rule', { rule_id: ruleId }),
            getRules: () => window.__oxide_invoke('adblock:get_rules', {}),
            addAllowlist: (domain) => window.__oxide_invoke('adblock:add_allowlist', { domain }),
            removeAllowlist: (domain) => window.__oxide_invoke('adblock:remove_allowlist', { domain }),
            elementPickerStart: (tabId) => window.__oxide_invoke('adblock:element_picker_start', { tab_id: tabId }),
            elementPickerCancel: () => window.__oxide_invoke('adblock:element_picker_cancel', {}),
        },
        
        // Vault
        vault: {
            unlock: (method) => window.__oxide_invoke('vault:unlock', { method }),
            lock: () => window.__oxide_invoke('vault:lock', {}),
            getStatus: () => window.__oxide_invoke('vault:status', {}),
            createEntry: (entry) => window.__oxide_invoke('vault:create', { entry }),
            updateEntry: (id, changes) => window.__oxide_invoke('vault:update', { id, changes }),
            deleteEntry: (id) => window.__oxide_invoke('vault:delete', { id }),
            getEntries: (type) => window.__oxide_invoke('vault:get_all', { entry_type: type }),
            autofill: (tabId, origin) => window.__oxide_invoke('vault:autofill', { tab_id: tabId, origin }),
            generatePassword: (options) => window.__oxide_invoke('vault:generate_password', { options }),
        },
        
        // Sync
        sync: {
            start: (types) => window.__oxide_invoke('sync:start', { types }),
            getStatus: () => window.__oxide_invoke('sync:status', {}),
            getKeys: () => window.__oxide_invoke('sync:keys', {}),
            rotateKeys: () => window.__oxide_invoke('sync:rotate_keys', {}),
            showRecoveryKey: () => window.__oxide_invoke('sync:show_recovery', {}),
        },
        
        // Extensions
        extensions: {
            getAll: () => window.__oxide_invoke('extensions:get_all', {}),
            enable: (id, enabled) => window.__oxide_invoke('extension:enable', { id, enabled }),
            uninstall: (id) => window.__oxide_invoke('extension:uninstall', { id }),
            installFromFile: (path) => window.__oxide_invoke('extension:install_file', { path }),
            installFromUrl: (url) => window.__oxide_invoke('extension:install_url', { url }),
        },
        
        // Projects
        projects: {
            getAll: () => window.__oxide_invoke('projects:get_all', {}),
            create: (project) => window.__oxide_invoke('project:create', { project }),
            update: (id, changes) => window.__oxide_invoke('project:update', { id, changes }),
            delete: (id) => window.__oxide_invoke('project:delete', { id }),
            openAllTabs: (id) => window.__oxide_invoke('project:open_all', { id }),
            sleepTabs: (id) => window.__oxide_invoke('project:sleep_tabs', { id }),
            export: (id) => window.__oxide_invoke('project:export', { id }),
        },
        
        // Resources
        resources: {
            getAll: (windowId) => window.__oxide_invoke('resources:get_all', { window_id: windowId }),
            getTab: (windowId, tabId) => window.__oxide_invoke('resources:get_tab', { window_id: windowId, tab_id: tabId }),
            sleepTab: (windowId, tabId) => window.__oxide_invoke('resources:sleep_tab', { window_id: windowId, tab_id: tabId }),
            stopTab: (windowId, tabId) => window.__oxide_invoke('resources:stop_tab', { window_id: windowId, tab_id: tabId }),
        },
        
        // Panic Lock
        panicLock: {
            trigger: () => window.__oxide_invoke('panic_lock:trigger', {}),
            getStatus: () => window.__oxide_invoke('panic_lock:status', {}),
            unlock: (password) => window.__oxide_invoke('panic_lock:unlock', { password }),
        },
        
        // Custom CSS/JS
        custom: {
            getCss: () => window.__oxide_invoke('custom:css:get', {}),
            setCss: (css) => window.__oxide_invoke('custom:css:set', { css }),
            getJs: () => window.__oxide_invoke('custom:js:get', {}),
            setJs: (js) => window.__oxide_invoke('custom:js:set', { js }),
        },
        
        // Userscripts
        userscripts: {
            getAll: () => window.__oxide_invoke('userscripts:get_all', {}),
            add: (script) => window.__oxide_invoke('userscript:add', { script }),
            update: (id, changes) => window.__oxide_invoke('userscript:update', { id, changes }),
            delete: (id) => window.__oxide_invoke('userscript:delete', { id }),
        },
        
        // Messenger
        messenger: {
            addAccount: (account) => window.__oxide_invoke('messenger:add', { account }),
            removeAccount: (id) => window.__oxide_invoke('messenger:remove', { id }),
            toggle: (id, enabled) => window.__oxide_invoke('messenger:toggle', { id, enabled }),
        },
        
        // Events
        on: (event, handler) => window.__oxide_listen(event, handler),
        off: (event, handler) => {
            const listeners = eventListeners.get(event);
            if (listeners) {
                listeners.delete(handler);
            }
        },
    };

    console.log('[Oxide] IPC runtime loaded');
})();
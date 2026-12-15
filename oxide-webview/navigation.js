// Oxide Browser — Navigation Toolbar (Address Bar)

import { state, showToast } from './app.js';
import { navigateFrame, reloadFrame, goBackFrame, goForwardFrame, getFrameUrl } from './pageFrame.js';

const elements = {
    backBtn: null,
    forwardBtn: null,
    reloadBtn: null,
    stopBtn: null,
    addressBar: null,
    searchSuggestions: null,
    starBtn: null,
    siteInfoBtn: null,
};

export function initializeNavigation() {
    elements.backBtn = document.getElementById('back-btn');
    elements.forwardBtn = document.getElementById('forward-btn');
    elements.reloadBtn = document.getElementById('reload-btn');
    elements.stopBtn = document.getElementById('stop-btn');
    elements.addressBar = document.getElementById('address-bar');
    elements.searchSuggestions = document.getElementById('search-suggestions');
    elements.starBtn = document.getElementById('star-btn');
    elements.siteInfoBtn = document.getElementById('site-info-btn');
    
    if (!elements.addressBar) return;
    
    // Navigation buttons
    elements.backBtn?.addEventListener('click', goBack);
    elements.forwardBtn?.addEventListener('click', goForward);
    elements.reloadBtn?.addEventListener('click', reload);
    elements.stopBtn?.addEventListener('click', stop);
    
    // Address bar
    elements.addressBar.addEventListener('focus', onAddressBarFocus);
    elements.addressBar.addEventListener('blur', onAddressBarBlur);
    elements.addressBar.addEventListener('keydown', onAddressBarKeydown);
    elements.addressBar.addEventListener('input', onAddressBarInput);
    
    // Star/bookmark button
    elements.starBtn?.addEventListener('click', toggleBookmark);
    
    // Site info
    elements.siteInfoBtn?.addEventListener('click', showSiteInfo);
    
    // Click outside to close suggestions
    document.addEventListener('click', (e) => {
        if (!e.target.closest('.addressbar-wrapper') && !e.target.closest('.search-suggestions')) {
            hideSuggestions();
        }
    });
}

function goBack() {
    goBackFrame();
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.goBack) {
        window.oxide.tabs.goBack(tabId).catch(console.error);
    }
}

function goForward() {
    goForwardFrame();
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.goForward) {
        window.oxide.tabs.goForward(tabId).catch(console.error);
    }
}

function reload() {
    reloadFrame(false);
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.reload) {
        window.oxide.tabs.reload(tabId, false).catch(console.error);
    }
}

function stop() {
    const frame = document.getElementById('page-frame');
    frame?.contentWindow?.stop?.();
    
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.stop) {
        window.oxide.tabs.stop(tabId).catch(console.error);
    }
}

function onAddressBarFocus() {
    elements.addressBar?.select();
    showSuggestions('');
    // Show reload button, hide stop button
    elements.reloadBtn?.classList.remove('hidden');
    elements.stopBtn?.classList.add('hidden');
}

function onAddressBarBlur() {
    // Delay to allow clicks on suggestions
    setTimeout(hideSuggestions, 200);
}

function onAddressBarKeydown(e) {
    if (e.key === 'Enter') {
        e.preventDefault();
        navigateFromAddressBar();
    } else if (e.key === 'Escape') {
        elements.addressBar?.blur();
        hideSuggestions();
    } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        focusSuggestion(1);
    } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        focusSuggestion(-1);
    }
}

function onAddressBarInput(e) {
    const query = e.target.value;
    showSuggestions(query);
}

function navigateFromAddressBar() {
    const input = elements.addressBar.value.trim();
    if (!input) return;
    
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    // Check if it's a URL
    let url = input;
    const isUrl = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(input) || 
                  /^[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}(\/.*)?$/.test(input);
    
    if (!isUrl) {
        // Check for !bang
        if (input.startsWith('!')) {
            handleBang(input, tabId);
            return;
        }
        // Search
        const engine = state.config?.search?.default_engine || 'duckduckgo';
        const searchEngine = state.config?.search?.engines?.find(e => e.id === engine);
        if (searchEngine) {
            url = searchEngine.url_template.replace('{query}', encodeURIComponent(input));
        }
    }
    
    navigateToUrl(tabId, url);
    hideSuggestions();
}

function navigateToUrl(tabId, url) {
    // Navigate the iframe
    navigateFrame(tabId, url);
    
    // Also notify Rust for state tracking (history, tab state, etc.)
    if (window.oxide?.tabs?.navigate) {
        window.oxide.tabs.navigate(tabId, url).catch(err => {
            showToast('Navigation failed: ' + err.message, 'danger');
        });
    }
}

function handleBang(input, tabId) {
    const parts = input.slice(1).split(' ');
    const bang = parts[0].toLowerCase();
    const query = parts.slice(1).join(' ');
    
    const bangs = {
        'gh': 'https://github.com/search?q={query}',
        'ddg': 'https://duckduckgo.com/?q={query}',
        'g': 'https://www.google.com/search?q={query}',
        'wiki': 'https://en.wikipedia.org/w/index.php?search={query}',
        'yt': 'https://www.youtube.com/results?search_query={query}',
        'npm': 'https://www.npmjs.com/search?q={query}',
        'crates': 'https://crates.io/search?q={query}',
        'mdn': 'https://developer.mozilla.org/en-US/search?q={query}',
        'so': 'https://stackoverflow.com/search?q={query}',
    };
    
    if (bangs[bang]) {
        const url = bangs[bang].replace('{query}', encodeURIComponent(query));
        if (window.oxide?.tabs?.navigate) {
            window.oxide.tabs.navigate(tabId, url).catch(console.error);
        }
    }
}

function showSuggestions(query) {
    if (!elements.searchSuggestions) return;
    
    // Show default suggestions for empty query
    if (!query) {
        elements.searchSuggestions.innerHTML = `
            <div class="search-suggestion" data-url="oxide://history">
                <svg class="search-suggestion-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <circle cx="12" cy="12" r="10"></circle>
                    <path d="M12 6v6l4 2"></path>
                </svg>
                <span class="search-suggestion-text">History</span>
                <span class="search-suggestion-action">Ctrl+H</span>
            </div>
            <div class="search-suggestion" data-url="oxide://bookmarks">
                <svg class="search-suggestion-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path>
                </svg>
                <span class="search-suggestion-text">Bookmarks</span>
                <span class="search-suggestion-action">Ctrl+Shift+B</span>
            </div>
            <div class="search-suggestion" data-url="oxide://settings">
                <svg class="search-suggestion-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <circle cx="12" cy="12" r="3"></circle>
                    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06-.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06-.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
                </svg>
                <span class="search-suggestion-text">Settings</span>
            </div>
        `;
    } else {
        // Fetch search suggestions
        fetchSuggestions(query);
    }
    
    elements.searchSuggestions.hidden = false;
}

async function fetchSuggestions(query) {
    const engine = state.config?.search?.default_engine || 'duckduckgo';
    const searchEngine = state.config?.search?.engines?.find(e => e.id === engine);
    
    if (!searchEngine?.suggest_url_template) {
        elements.searchSuggestions.hidden = true;
        return;
    }
    
    try {
        const url = searchEngine.suggest_url_template.replace('{query}', encodeURIComponent(query));
        const response = await fetch(url);
        const data = await response.json();
        
        // Parse suggestions (format varies by engine)
        let suggestions = [];
        if (Array.isArray(data)) {
            // DuckDuckGo format: [query, [suggestions], ...]
            suggestions = data[1] || [];
        } else if (data.suggestions) {
            suggestions = data.suggestions.map(s => s.value || s);
        }
        
        renderSuggestions(suggestions.slice(0, 8));
    } catch (e) {
        console.warn('Failed to fetch suggestions:', e);
        elements.searchSuggestions.hidden = true;
    }
}

function renderSuggestions(suggestions) {
    if (!elements.searchSuggestions) return;
    
    if (suggestions.length === 0) {
        elements.searchSuggestions.hidden = true;
        return;
    }
    
    elements.searchSuggestions.innerHTML = suggestions.map((s, i) => `
        <div class="search-suggestion" data-index="${i}" data-query="${escapeHtml(s)}" role="option">
            <svg class="search-suggestion-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                <circle cx="11" cy="11" r="8"></circle>
                <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
            </svg>
            <span class="search-suggestion-text">${escapeHtml(s)}</span>
        </div>
    `).join('');
    
    // Add click handlers
    elements.searchSuggestions.querySelectorAll('.search-suggestion').forEach(el => {
        el.addEventListener('click', () => {
            elements.addressBar.value = el.dataset.query;
            navigateFromAddressBar();
        });
    });
    
    elements.searchSuggestions.hidden = false;
}

function hideSuggestions() {
    if (elements.searchSuggestions) {
        elements.searchSuggestions.hidden = true;
    }
}

function focusSuggestion(direction) {
    const suggestions = elements.searchSuggestions?.querySelectorAll('.search-suggestion');
    if (!suggestions?.length) return;
    
    let current = elements.searchSuggestions.querySelector('.search-suggestion.selected');
    let index = current ? parseInt(current.dataset.index, 10) : -1;
    
    index = (index + direction + suggestions.length) % suggestions.length;
    
    suggestions.forEach((el, i) => {
        el.classList.toggle('selected', i === index);
    });
    
    if (suggestions[index]) {
        elements.addressBar.value = suggestions[index].dataset.query;
    }
}

export function updateAddressBar(url, tabId) {
    if (elements.addressBar && tabId === state.activeTabId) {
        elements.addressBar.value = url;
    }
    
    // Update navigation button states
    updateNavButtons(tabId);
}

function updateNavButtons(tabId) {
    if (!elements.backBtn || !elements.forwardBtn) return;
    
    // Would check actual history state from iframe
    // For now, just enable based on iframe history
    try {
        const frame = document.getElementById('page-frame');
        if (frame?.contentWindow?.history) {
            elements.backBtn.disabled = frame.contentWindow.history.length <= 1;
            // Can't easily check forward state
        }
    } catch {
        // Cross-origin, can't access
    }
}

function toggleBookmark() {
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    const tab = state.tabs.get(tabId);
    if (tab && window.oxide?.bookmarks?.add) {
        window.oxide.bookmarks.add({
            title: tab.title,
            url: tab.url,
        }).then(() => showToast('Bookmark added', 'success'))
          .catch(() => showToast('Failed to add bookmark', 'danger'));
    }
}

function showSiteInfo() {
    // Would show site permissions, connection info, etc.
    showToast('Site info panel coming soon', 'info');
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

function showToast(message, type = 'info') {
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}
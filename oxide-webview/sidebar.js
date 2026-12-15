// Oxide Browser — Sidebar Management

import { state, showToast } from './app.js';

const elements = {
    sidebar: null,
    sidebarToggle: null,
    sidebarNav: null,
    sidebarPanels: null,
    panels: {},
    navItems: {},
};

export function initializeSidebar() {
    elements.sidebar = document.getElementById('sidebar');
    elements.sidebarToggle = document.getElementById('sidebar-toggle');
    elements.sidebarNav = document.getElementById('sidebar-nav');
    elements.sidebarPanels = document.getElementById('sidebar-panels');
    
    elements.panels = {
        bookmarks: document.getElementById('panel-bookmarks'),
        history: document.getElementById('panel-history'),
        downloads: document.getElementById('panel-downloads'),
    };
    
    elements.navItems = {
        bookmarks: document.getElementById('nav-bookmarks'),
        history: document.getElementById('nav-history'),
        downloads: document.getElementById('nav-downloads'),
    };
    
    if (!elements.sidebar) return;
    
    // Toggle sidebar collapse
    elements.sidebarToggle?.addEventListener('click', toggleSidebarCollapse);
    
    // Navigation items
    Object.entries(elements.navItems).forEach(([key, item]) => {
        item?.addEventListener('click', () => openPanel(key));
    });
    
    // Panel close buttons (would be in each panel)
    // Click outside to close panels
    document.addEventListener('click', (e) => {
        if (!e.target.closest('.sidebar') && !e.target.closest('.sidebar-panels')) {
            closeAllPanels();
        }
    });
    
    // Initialize panel content
    initializePanels();
    
    // Load config for sidebar state
    loadSidebarState();
}

function toggleSidebarCollapse() {
    state.sidebarCollapsed = !state.sidebarCollapsed;
    elements.sidebar.classList.toggle('collapsed', state.sidebarCollapsed);
    
    // Update toggle icon
    const icon = elements.sidebarToggle?.querySelector('svg');
    if (icon) {
        icon.innerHTML = state.sidebarCollapsed 
            ? '<path d="M9 18l6-6-6-6"></path>'
            : '<path d="M15 18l-6-6 6-6"></path>';
    }
    
    // Save state
    saveSidebarState();
}

function openPanel(panelId) {
    // Close all panels first
    closeAllPanels();
    
    // Open selected panel
    const panel = elements.panels[panelId];
    const navItem = elements.navItems[panelId];
    
    if (panel && navItem) {
        panel.hidden = false;
        navItem.classList.add('active');
        elements.sidebarPanels.classList.add('open');
        
        // Load panel content
        loadPanelContent(panelId);
    }
}

function closeAllPanels() {
    Object.values(elements.panels).forEach(panel => {
        if (panel) panel.hidden = true;
    });
    Object.values(elements.navItems).forEach(item => {
        item.classList.remove('active');
    });
    elements.sidebarPanels.classList.remove('open');
}

function loadPanelContent(panelId) {
    switch (panelId) {
        case 'bookmarks':
            loadBookmarks();
            break;
        case 'history':
            loadHistoryPanel();
            break;
        case 'downloads':
            loadDownloadsPanel();
            break;
    }
}

async function loadBookmarks() {
    const list = document.getElementById('bookmarks-list');
    if (!list) return;
    
    try {
        if (window.oxide?.bookmarks?.getAll) {
            const bookmarks = await window.oxide.bookmarks.getAll();
            list.innerHTML = bookmarks.map(b => `
                <div class="bookmark-item" data-id="${b.id}">
                    <div class="bookmark-icon">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path>
                        </svg>
                    </div>
                    <div class="bookmark-info">
                        <div class="bookmark-title">${escapeHtml(b.title)}</div>
                        <div class="bookmark-url">${escapeHtml(b.url)}</div>
                    </div>
                    <button class="bookmark-delete" onclick="deleteBookmark('${b.id}')" aria-label="Delete bookmark">
                        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <line x1="18" y1="6" x2="6" y2="18"></line>
                            <line x1="6" y1="6" x2="18" y2="18"></line>
                        </svg>
                    </button>
                </div>
            `).join('') || '<div class="empty-state">No bookmarks yet. Press Ctrl+D to bookmark this page.</div>';
        }
    } catch (e) {
        console.warn('Failed to load bookmarks:', e);
        list.innerHTML = '<div class="empty-state">Failed to load bookmarks</div>';
    }
}

async function loadHistoryPanel() {
    const list = document.getElementById('history-list');
    if (!list) return;
    
    try {
        if (window.oxide?.history?.getRecent) {
            const history = await window.oxide.history.getRecent(100);
            list.innerHTML = history.map(h => `
                <div class="history-item" data-id="${h.id}">
                    <div class="history-icon">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <circle cx="12" cy="12" r="10"></circle>
                            <path d="M12 6v6l4 2"></path>
                        </svg>
                    </div>
                    <div class="history-info">
                        <div class="history-title">${escapeHtml(h.title)}</div>
                        <div class="history-meta">
                            <span class="history-url">${escapeHtml(h.url)}</span>
                            <span class="history-time">${formatTime(h.visited_at)}</span>
                        </div>
                    </div>
                    <button class="history-delete" onclick="deleteHistory('${h.id}')" aria-label="Remove from history">
                        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <line x1="18" y1="6" x2="6" y2="18"></line>
                            <line x1="6" y1="6" x2="18" y2="18"></line>
                        </svg>
                    </button>
                </div>
            `).join('') || '<div class="empty-state">No history yet</div>';
        }
    } catch (e) {
        console.warn('Failed to load history:', e);
        list.innerHTML = '<div class="empty-state">Failed to load history</div>';
    }
}

async function loadDownloadsPanel() {
    const list = document.getElementById('downloads-list');
    if (!list) return;
    
    try {
        if (window.oxide?.downloads?.getAll) {
            const downloads = await window.oxide.downloads.getAll();
            list.innerHTML = downloads.map(d => `
                <div class="download-item ${d.state}" data-id="${d.id}">
                    <div class="download-icon">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                            <polyline points="7 10 12 15 17 10"></polyline>
                            <line x1="12" y1="15" x2="12" y2="3"></line>
                        </svg>
                    </div>
                    <div class="download-info">
                        <div class="download-filename">${escapeHtml(d.filename)}</div>
                        <div class="download-meta">
                            <span class="download-url">${escapeHtml(d.url)}</span>
                            <span class="download-progress">${d.progress}%</span>
                        </div>
                    </div>
                    <div class="download-actions">
                        ${d.state === 'in_progress' ? `
                            <button class="download-pause" onclick="pauseDownload('${d.id}')" aria-label="Pause">
                                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                    <rect x="6" y="4" width="4" height="16"></rect>
                                    <rect x="14" y="4" width="4" height="16"></rect>
                                </svg>
                            </button>
                        ` : d.state === 'completed' ? `
                            <button class="download-open" onclick="openDownload('${d.id}')" aria-label="Open file">
                                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                    <path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"></path>
                                </svg>
                            </button>
                        ` : ''}
                        <button class="download-cancel" onclick="cancelDownload('${d.id}')" aria-label="Cancel/Remove">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <line x1="18" y1="6" x2="6" y2="18"></line>
                                <line x1="6" y1="6" x2="18" y2="18"></line>
                            </svg>
                        </button>
                    </div>
                </div>
            `).join('') || '<div class="empty-state">No downloads</div>';
        }
    } catch (e) {
        console.warn('Failed to load downloads:', e);
        list.innerHTML = '<div class="empty-state">Failed to load downloads</div>';
    }
}

function initializePanels() {
    // Add event listeners for panel action buttons
    const addBookmarkBtn = document.getElementById('add-bookmark-btn');
    addBookmarkBtn?.addEventListener('click', addCurrentPageBookmark);
    
    const clearHistoryBtn = document.getElementById('clear-history-btn');
    clearHistoryBtn?.addEventListener('click', clearHistory);
    
    const clearDownloadsBtn = document.getElementById('clear-downloads-btn');
    clearDownloadsBtn?.addEventListener('click', clearDownloads);
    
    const historySearch = document.getElementById('history-search');
    historySearch?.addEventListener('input', debounce(searchHistory, 300));
}

async function addCurrentPageBookmark() {
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    try {
        const tab = state.tabs.get(tabId);
        if (tab && window.oxide?.bookmarks?.add) {
            await window.oxide.bookmarks.add({
                title: tab.title,
                url: tab.url,
            });
            showToast('Bookmark added', 'success');
            loadBookmarks();
        }
    } catch (e) {
        console.error('Failed to add bookmark:', e);
        showToast('Failed to add bookmark', 'danger');
    }
}

async function clearHistory() {
    if (confirm('Clear all browsing history?')) {
        try {
            if (window.oxide?.history?.clear) {
                await window.oxide.history.clear();
                showToast('History cleared', 'success');
                loadHistoryPanel();
            }
        } catch (e) {
            console.error('Failed to clear history:', e);
            showToast('Failed to clear history', 'danger');
        }
    }
}

async function clearDownloads() {
    if (confirm('Clear downloads list?')) {
        try {
            if (window.oxide?.downloads?.clear) {
                await window.oxide.downloads.clear();
                showToast('Downloads cleared', 'success');
                loadDownloadsPanel();
            }
        } catch (e) {
            console.error('Failed to clear downloads:', e);
            showToast('Failed to clear downloads', 'danger');
        }
    }
}

function searchHistory(e) {
    const query = e.target.value.toLowerCase();
    const items = document.querySelectorAll('#history-list .history-item');
    items.forEach(item => {
        const title = item.querySelector('.history-title')?.textContent?.toLowerCase() || '';
        const url = item.querySelector('.history-url')?.textContent?.toLowerCase() || '';
        item.style.display = (title.includes(query) || url.includes(query)) ? '' : 'none';
    });
}

function debounce(fn, delay) {
    let timeoutId;
    return (...args) => {
        clearTimeout(timeoutId);
        timeoutId = setTimeout(() => fn(...args), delay);
    };
}

function formatTime(dateString) {
    const date = new Date(dateString);
    const now = new Date();
    const diff = now - date;
    
    if (diff < 60000) return 'Just now';
    if (diff < 3600000) return `${Math.floor(diff / 60000)}m ago`;
    if (diff < 86400000) return `${Math.floor(diff / 3600000)}h ago`;
    if (diff < 604800000) return `${Math.floor(diff / 86400000)}d ago`;
    return date.toLocaleDateString();
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

function saveSidebarState() {
    if (window.oxide?.config?.setSidebarState) {
        window.oxide.config.setSidebarState({
            collapsed: state.sidebarCollapsed,
        }).catch(console.error);
    }
}

function loadSidebarState() {
    if (window.oxide?.config?.getSidebarState) {
        window.oxide.config.getSidebarState().then(sidebarState => {
            if (sidebarState?.collapsed) {
                state.sidebarCollapsed = true;
                elements.sidebar.classList.add('collapsed');
                const icon = elements.sidebarToggle?.querySelector('svg');
                if (icon) {
                    icon.innerHTML = '<path d="M9 18l6-6-6-6"></path>';
                }
            }
        }).catch(console.error);
    }
}

// Global functions for inline onclick handlers
window.openWorkspace = function(id) { console.log('Open workspace:', id); };
window.sleepWorkspace = function(id) { console.log('Sleep workspace:', id); };
window.deleteBookmark = function(id) { 
    if (window.oxide?.bookmarks?.delete) {
        window.oxide.bookmarks.delete(id).then(() => loadBookmarks()).catch(console.error);
    }
};
window.deleteHistory = function(id) { 
    if (window.oxide?.history?.delete) {
        window.oxide.history.delete(id).then(() => loadHistoryPanel()).catch(console.error);
    }
};
window.pauseDownload = function(id) { console.log('Pause download:', id); };
window.openDownload = function(id) { console.log('Open download:', id); };
window.cancelDownload = function(id) { 
    if (window.oxide?.downloads?.cancel) {
        window.oxide.downloads.cancel(id).then(() => loadDownloadsPanel()).catch(console.error);
    }
};
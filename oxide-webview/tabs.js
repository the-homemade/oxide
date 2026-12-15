// Oxide Browser — Horizontal Tab Strip Management

import { state, showToast } from './app.js';
import { navigateFrame } from './pageFrame.js';
import { getNewTabPageDataUrl } from './newTabPage.js';

const elements = {
    tabsContainer: null,
    tabGroupsBar: null,
    newTabBtn: null,
};

export function initializeTabs() {
    elements.tabsContainer = document.getElementById('tabs-container');
    elements.tabGroupsBar = document.getElementById('tab-groups-bar');
    elements.newTabBtn = document.getElementById('new-tab-btn');
    
    if (!elements.tabsContainer) return;
    
    // New tab button
    elements.newTabBtn?.addEventListener('click', createNewTab);
    
    // Load existing tabs from state
    state.tabs.forEach(tab => renderTab(tab));
    
    // Update active tab
    if (state.activeTabId) {
        updateActiveTab(state.activeTabId);
    }
    
    // Set up drag and drop for tab reordering
    setupTabDragDrop();
}

function createNewTab() {
    const newTabUrl = getNewTabPageDataUrl(state.config);
    if (window.oxide?.tabs?.create) {
        window.oxide.tabs.create({
            url: newTabUrl,
            background: false,
        }).catch(e => showToast('Failed to create tab: ' + e.message, 'danger'));
    }
}

function renderTab(tab) {
    if (!elements.tabsContainer) return;
    
    // Check if tab already exists
    let tabEl = elements.tabsContainer.querySelector(`[data-tab-id="${tab.id}"]`);
    if (tabEl) {
        updateTabUI(tab.id, tab);
        return;
    }
    
    tabEl = document.createElement('button');
    tabEl.className = 'tab';
    tabEl.dataset.tabId = tab.id;
    tabEl.setAttribute('role', 'tab');
    tabEl.setAttribute('aria-selected', 'false');
    
    const isActive = tab.id === state.activeTabId;
    const isPinned = tab.pinned;
    const isDiscarded = tab.discarded;
    const isLoading = tab.loading;
    
    if (isActive) tabEl.classList.add('active');
    if (isPinned) tabEl.classList.add('pinned');
    if (isDiscarded) tabEl.classList.add('discarded');
    
    // Get favicon or generate letter
    const favicon = tab.favicon || getFaviconLetter(tab.title, tab.url);
    
    tabEl.innerHTML = `
        <div class="tab-favicon" style="background: var(--deep);">${favicon.startsWith('<') ? favicon : `<img src="${favicon}" alt="" width="14" height="14">`}</div>
        <span class="tab-title" title="${escapeHtml(tab.title)}">${escapeHtml(tab.title)}</span>
        ${isLoading ? '<div class="tab-loading"></div>' : ''}
        ${!isPinned ? `
            <button class="tab-close" aria-label="Close tab" title="Close tab (Ctrl+W)">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        ` : ''}
    `;
    
    // Click to activate
    tabEl.addEventListener('click', (e) => {
        if (e.target.closest('.tab-close')) return;
        activateTab(tab.id);
    });
    
    // Close button
    tabEl.querySelector('.tab-close')?.addEventListener('click', (e) => {
        e.stopPropagation();
        closeTab(tab.id);
    });
    
    // Context menu
    tabEl.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        showTabContextMenu(e, tab);
    });
    
    // Insert before new tab button
    elements.tabsContainer.insertBefore(tabEl, elements.newTabBtn);
}

function updateTabUI(tabId, changes) {
    const tabEl = elements.tabsContainer?.querySelector(`[data-tab-id="${tabId}"]`);
    if (!tabEl) return;
    
    const tab = state.tabs.get(tabId);
    if (!tab) return;
    
    Object.assign(tab, changes);
    
    if (changes.title) {
        tabEl.querySelector('.tab-title').textContent = changes.title;
        tabEl.querySelector('.tab-title').title = changes.title;
    }
    
    if (changes.favicon) {
        const faviconEl = tabEl.querySelector('.tab-favicon');
        if (changes.favicon.startsWith('data:') || changes.favicon.startsWith('http')) {
            faviconEl.innerHTML = `<img src="${changes.favicon}" alt="" width="14" height="14">`;
        } else {
            faviconEl.textContent = changes.favicon;
        }
    }
    
    if (changes.loading !== undefined) {
        const loadingEl = tabEl.querySelector('.tab-loading');
        if (changes.loading) {
            if (!loadingEl) {
                const newLoading = document.createElement('div');
                newLoading.className = 'tab-loading';
                tabEl.insertBefore(newLoading, tabEl.firstChild);
            }
        } else if (loadingEl) {
            loadingEl.remove();
        }
    }
    
    if (changes.pinned !== undefined) {
        tabEl.classList.toggle('pinned', changes.pinned);
        const closeBtn = tabEl.querySelector('.tab-close');
        if (closeBtn) closeBtn.style.display = changes.pinned ? 'none' : '';
        const title = tabEl.querySelector('.tab-title');
        if (title) title.style.display = changes.pinned ? 'none' : '';
    }
    
    if (changes.discarded !== undefined) {
        tabEl.classList.toggle('discarded', changes.discarded);
        const favicon = tabEl.querySelector('.tab-favicon');
        if (favicon) favicon.style.filter = changes.discarded ? 'grayscale(1) opacity(0.5)' : '';
    }
}

function updateActiveTab(tabId) {
    state.activeTabId = tabId;
    
    elements.tabsContainer?.querySelectorAll('.tab').forEach(el => {
        const isActive = el.dataset.tabId === tabId;
        el.classList.toggle('active', isActive);
        el.setAttribute('aria-selected', isActive);
    });
    
    // Update address bar and navigate iframe
    const tab = state.tabs.get(tabId);
    if (tab) {
        import('./navigation.js').then(({ updateAddressBar }) => updateAddressBar(tab.url, tabId));
        navigateFrame(tabId, tab.url);
    }
}

function activateTab(tabId) {
    if (window.oxide?.tabs?.activate) {
        window.oxide.tabs.activate(tabId).catch(console.error);
    }
}

function closeTab(tabId) {
    if (window.oxide?.tabs?.close) {
        window.oxide.tabs.close(tabId).catch(console.error);
    }
}

function removeTabUI(tabId) {
    const tabEl = elements.tabsContainer?.querySelector(`[data-tab-id="${tabId}"]`);
    tabEl?.remove();
    
    // If we closed the active tab, activate another
    if (tabId === state.activeTabId) {
        const remaining = elements.tabsContainer?.querySelector('.tab:not(.tab-new)');
        if (remaining) {
            activateTab(remaining.dataset.tabId);
        }
    }
}

function showTabContextMenu(e, tab) {
    // Would show a context menu with options like:
    // - New tab
    // - Close tab
    // - Close other tabs
    // - Close tabs to the right
    // - Pin/Unpin
    // - Mute/Unmute
    // - Duplicate
    // - Copy URL
    console.log('Tab context menu for:', tab.id);
}

function setupTabDragDrop() {
    let draggedTab = null;
    
    elements.tabsContainer?.addEventListener('dragstart', (e) => {
        const tab = e.target.closest('.tab');
        if (tab && !tab.classList.contains('tab-new')) {
            draggedTab = tab;
            tab.classList.add('dragging');
            e.dataTransfer.effectAllowed = 'move';
        }
    });
    
    elements.tabsContainer?.addEventListener('dragend', (e) => {
        const tab = e.target.closest('.tab');
        if (tab) tab.classList.remove('dragging');
        draggedTab = null;
    });
    
    elements.tabsContainer?.addEventListener('dragover', (e) => {
        e.preventDefault();
        const target = e.target.closest('.tab');
        if (target && target !== draggedTab && !target.classList.contains('tab-new')) {
            const rect = target.getBoundingClientRect();
            const mid = rect.left + rect.width / 2;
            target.style.borderLeft = '';
            target.style.borderRight = '';
            if (e.clientX < mid) {
                target.style.borderLeft = '2px solid var(--accent)';
            } else {
                target.style.borderRight = '2px solid var(--accent)';
            }
        }
    });
    
    elements.tabsContainer?.addEventListener('dragleave', (e) => {
        const target = e.target.closest('.tab');
        if (target) {
            target.style.borderLeft = '';
            target.style.borderRight = '';
        }
    });
    
    elements.tabsContainer?.addEventListener('drop', (e) => {
        e.preventDefault();
        const target = e.target.closest('.tab');
        if (target && draggedTab && target !== draggedTab && !target.classList.contains('tab-new')) {
            const rect = target.getBoundingClientRect();
            const mid = rect.left + rect.width / 2;
            const before = e.clientX < mid;
            
            target.style.borderLeft = '';
            target.style.borderRight = '';
            
            // Move tab
            if (window.oxide?.tabs?.move) {
                const draggedId = draggedTab.dataset.tabId;
                const targetId = target.dataset.tabId;
                const tabs = Array.from(elements.tabsContainer.querySelectorAll('.tab:not(.tab-new)'));
                const newIndex = tabs.indexOf(target) + (before ? 0 : 1);
                window.oxide.tabs.move(draggedId, newIndex).catch(console.error);
            }
        }
    });
}

// Tab group rendering
export function renderTabGroups(groups) {
    if (!elements.tabGroupsBar) return;
    
    elements.tabGroupsBar.innerHTML = '';
    elements.tabGroupsBar.hidden = groups.length === 0;
    
    groups.forEach(group => {
        const groupEl = document.createElement('button');
        groupEl.className = 'tab-group-label';
        groupEl.dataset.groupId = group.id;
        if (group.collapsed) groupEl.classList.add('collapsed');
        
        groupEl.innerHTML = `
            <span class="tab-group-color" style="background: ${group.color}"></span>
            <span class="tab-group-name">${escapeHtml(group.label)}</span>
            <span class="tab-group-count">${group.tab_ids.length}</span>
            <button class="tab-group-toggle" aria-label="Toggle group">
                <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <polyline points="6 9 12 15 18 9"></polyline>
                </svg>
            </button>
        `;
        
        groupEl.addEventListener('click', (e) => {
            if (e.target.closest('.tab-group-toggle')) {
                toggleTabGroup(group.id);
            } else {
                activateTabGroup(group.id);
            }
        });
        
        elements.tabGroupsBar.appendChild(groupEl);
    });
}

function toggleTabGroup(groupId) {
    if (window.oxide?.tabs?.updateGroup) {
        window.oxide.tabs.updateGroup(groupId, { collapsed: true }).catch(console.error);
    }
}

function activateTabGroup(groupId) {
    // Focus first tab in group
    const group = Array.from(state.tabs.values()).find(t => t.group_id === groupId);
    if (group) activateTab(group.id);
}

function getFaviconLetter(title, url) {
    // Try to get domain for letter
    try {
        const domain = new URL(url).hostname.replace('www.', '');
        return domain.charAt(0).toUpperCase();
    } catch {
        return title.charAt(0).toUpperCase();
    }
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

export function updateTabLoading(tabId, loading) {
    const tabEl = elements.tabsContainer?.querySelector(`[data-tab-id="${tabId}"]`);
    if (!tabEl) return;
    
    let loader = tabEl.querySelector('.tab-loading');
    if (loading) {
        if (!loader) {
            loader = document.createElement('div');
            loader.className = 'tab-loading';
            tabEl.insertBefore(loader, tabEl.firstChild);
        }
    } else if (loader) {
        loader.remove();
    }
}
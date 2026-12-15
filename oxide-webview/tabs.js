// Oxide Browser — Vertical Tab Strip Management

import { state, showToast } from './app.js';
import { navigateFrame } from './pageFrame.js';
import { getNewTabPageDataUrl } from './newTabPage.js';

const elements = {
    tabsList: null,
    newTabBtn: null,
    webPanels: null,
    addPanelBtn: null,
};

export function initializeTabs() {
    elements.tabsList = document.getElementById('tabs-list');
    elements.newTabBtn = document.getElementById('new-tab-btn');
    elements.webPanels = document.getElementById('web-panels');
    elements.addPanelBtn = document.getElementById('add-panel-btn');
    
    if (!elements.tabsList) return;
    
    // New tab button
    elements.newTabBtn?.addEventListener('click', createNewTab);
    
    // Load existing tabs from state
    state.tabs.forEach(tab => renderTab(tab));
    
    // Update active tab
    if (state.activeTabId) {
        updateActiveTab(state.activeTabId);
    }
    
    // Initialize web panels
    initializeWebPanels();
    
    // Add panel button
    elements.addPanelBtn?.addEventListener('click', showAddPanelModal);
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
    if (!elements.tabsList) return;
    
    // Check if tab already exists
    let tabEl = elements.tabsList.querySelector(`[data-tab-id="${tab.id}"]`);
    if (tabEl) {
        updateTabUI(tab.id, tab);
        return;
    }
    
    tabEl = document.createElement('button');
    tabEl.className = 'vertical-tab';
    tabEl.dataset.tabId = tab.id;
    tabEl.setAttribute('role', 'tab');
    tabEl.setAttribute('aria-selected', 'false');
    
    const isActive = tab.id === state.activeTabId;
    const isPinned = tab.pinned;
    const isDiscarded = tab.discarded;
    
    if (isActive) tabEl.classList.add('active');
    if (isDiscarded) tabEl.classList.add('discarded');
    
    // Get favicon or generate letter
    const favicon = tab.favicon || getFaviconLetter(tab.title, tab.url);
    
    tabEl.innerHTML = `
        <div class="vertical-tab-icon">${favicon.startsWith('<') ? favicon : `<img src="${favicon}" alt="" width="20" height="20">`}</div>
        <span class="vertical-tab-title" title="${escapeHtml(tab.title)}">${escapeHtml(tab.title)}</span>
        ${!isPinned ? `
            <button class="vertical-tab-close" aria-label="Close tab" title="Close tab (Ctrl+W)">
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        ` : ''}
    `;
    
    // Click to activate
    tabEl.addEventListener('click', (e) => {
        if (e.target.closest('.vertical-tab-close')) return;
        activateTab(tab.id);
    });
    
    // Close button
    tabEl.querySelector('.vertical-tab-close')?.addEventListener('click', (e) => {
        e.stopPropagation();
        closeTab(tab.id);
    });
    
    // Context menu
    tabEl.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        showTabContextMenu(e, tab);
    });
    
    // Drag and drop
    setupTabDragDrop(tabEl);
    
    elements.tabsList.appendChild(tabEl);
}

function updateTabUI(tabId, changes) {
    const tabEl = elements.tabsList?.querySelector(`[data-tab-id="${tabId}"]`);
    if (!tabEl) return;
    
    const tab = state.tabs.get(tabId);
    if (!tab) return;
    
    Object.assign(tab, changes);
    
    if (changes.title) {
        tabEl.querySelector('.vertical-tab-title').textContent = changes.title;
        tabEl.querySelector('.vertical-tab-title').title = changes.title;
    }
    
    if (changes.favicon) {
        const iconEl = tabEl.querySelector('.vertical-tab-icon');
        if (changes.favicon.startsWith('data:') || changes.favicon.startsWith('http')) {
            iconEl.innerHTML = `<img src="${changes.favicon}" alt="" width="20" height="20">`;
        } else {
            iconEl.textContent = changes.favicon;
        }
    }
    
    if (changes.pinned !== undefined) {
        const closeBtn = tabEl.querySelector('.vertical-tab-close');
        if (closeBtn) closeBtn.style.display = changes.pinned ? 'none' : '';
    }
    
    if (changes.discarded !== undefined) {
        tabEl.classList.toggle('discarded', changes.discarded);
    }
}

function updateActiveTab(tabId) {
    state.activeTabId = tabId;
    
    elements.tabsList?.querySelectorAll('.vertical-tab').forEach(el => {
        const isActive = el.dataset.tabId === tabId;
        el.classList.toggle('active', isActive);
        el.setAttribute('aria-selected', isActive);
    });
    
    // Update iframe
    const tab = state.tabs.get(tabId);
    if (tab) {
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
    const tabEl = elements.tabsList?.querySelector(`[data-tab-id="${tabId}"]`);
    tabEl?.remove();
    
    // If we closed the active tab, activate another
    if (tabId === state.activeTabId) {
        const remaining = elements.tabsList?.querySelector('.vertical-tab:not(.new-tab-btn)');
        if (remaining) {
            activateTab(remaining.dataset.tabId);
        }
    }
}

function showTabContextMenu(e, tab) {
    // Would show context menu
    console.log('Tab context menu for:', tab.id);
}

function setupTabDragDrop(tabEl) {
    tabEl.draggable = true;
    
    tabEl.addEventListener('dragstart', (e) => {
        tabEl.classList.add('dragging');
        e.dataTransfer.effectAllowed = 'move';
    });
    
    tabEl.addEventListener('dragend', () => {
        tabEl.classList.remove('dragging');
    });
}

elements.tabsList?.addEventListener('dragover', (e) => {
    e.preventDefault();
    const target = e.target.closest('.vertical-tab:not(.new-tab-btn)');
    if (target && !target.classList.contains('dragging')) {
        const rect = target.getBoundingClientRect();
        const mid = rect.top + rect.height / 2;
        target.style.borderTop = '';
        target.style.borderBottom = '';
        if (e.clientY < mid) target.style.borderTop = '2px solid var(--accent)';
        else target.style.borderBottom = '2px solid var(--accent)';
    }
});

elements.tabsList?.addEventListener('dragleave', (e) => {
    const target = e.target.closest('.vertical-tab');
    if (target) {
        target.style.borderTop = '';
        target.style.borderBottom = '';
    }
});

elements.tabsList?.addEventListener('drop', (e) => {
    e.preventDefault();
    const target = e.target.closest('.vertical-tab:not(.new-tab-btn)');
    const dragged = elements.tabsList?.querySelector('.vertical-tab.dragging');
    if (target && dragged && target !== dragged) {
        target.style.borderTop = '';
        target.style.borderBottom = '';
        const draggedId = dragged.dataset.tabId;
        const targetId = target.dataset.tabId;
        const tabs = Array.from(elements.tabsList.querySelectorAll('.vertical-tab:not(.new-tab-btn)'));
        const newIndex = tabs.indexOf(target) + (e.clientY < target.getBoundingClientRect().top + target.getBoundingClientRect().height / 2 ? 0 : 1);
        if (window.oxide?.tabs?.move) {
            window.oxide.tabs.move(draggedId, newIndex).catch(console.error);
        }
    }
});

/* ==========================================================================
   Web Panels
   ========================================================================== */

function initializeWebPanels() {
    if (!elements.webPanels) return;
    
    // Load panels from config
    const panels = state.config?.webPanels || [
        { id: 'spotify', title: 'Spotify', url: 'https://open.spotify.com', icon: '🎵' },
        { id: 'youtube', title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
        { id: 'github', title: 'GitHub', url: 'https://github.com', icon: '🐙' },
    ];
    
    renderWebPanels(panels);
}

function renderWebPanels(panels) {
    if (!elements.webPanels) return;
    
    elements.webPanels.innerHTML = panels.map(panel => `
        <button class="web-panel" data-panel-id="${panel.id}" title="${escapeHtml(panel.title)}">
            <span class="web-panel-icon">${escapeHtml(panel.icon)}</span>
            <span class="web-panel-title">${escapeHtml(panel.title)}</span>
        </button>
    `).join('');
    
    // Add click handlers
    elements.webPanels.querySelectorAll('.web-panel').forEach(el => {
        el.addEventListener('click', () => openWebPanel(el.dataset.panelId));
    });
}

function openWebPanel(panelId) {
    // Open in a new tab or in a split view
    const panel = state.config?.webPanels?.find(p => p.id === panelId);
    if (panel && window.oxide?.tabs?.create) {
        window.oxide.tabs.create({ url: panel.url, background: false }).catch(console.error);
    }
}

function showAddPanelModal() {
    // Simple prompt for now
    const title = prompt('Panel name:');
    if (!title) return;
    const url = prompt('URL:');
    if (!url) return;
    const icon = prompt('Emoji icon:', '🌐') || '🌐';
    
    const newPanel = { id: 'panel-' + Date.now(), title, url, icon };
    
    if (window.oxide?.config?.addWebPanel) {
        window.oxide.config.addWebPanel(newPanel).then(() => {
            const panels = state.config?.webPanels || [];
            panels.push(newPanel);
            renderWebPanels(panels);
            showToast('Web panel added', 'success');
        }).catch(e => showToast('Failed to add panel: ' + e.message, 'danger'));
    }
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
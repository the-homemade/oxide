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
        workspaces: document.getElementById('panel-workspaces'),
        messengers: document.getElementById('panel-messengers'),
        music: document.getElementById('panel-music'),
        readingList: document.getElementById('panel-reading-list'),
        history: document.getElementById('panel-history'),
        downloads: document.getElementById('panel-downloads'),
        extensions: document.getElementById('panel-extensions'),
    };
    
    elements.navItems = {
        workspaces: document.getElementById('nav-workspaces'),
        messengers: document.getElementById('nav-messengers'),
        music: document.getElementById('nav-music'),
        readingList: document.getElementById('nav-reading-list'),
        history: document.getElementById('nav-history'),
        downloads: document.getElementById('nav-downloads'),
        extensions: document.getElementById('nav-extensions'),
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
        case 'workspaces':
            loadWorkspaces();
            break;
        case 'messengers':
            loadMessengers();
            break;
        case 'music':
            loadMusic();
            break;
        case 'readingList':
            loadReadingList();
            break;
        case 'history':
            loadHistoryPanel();
            break;
        case 'downloads':
            loadDownloadsPanel();
            break;
        case 'extensions':
            loadExtensionsPanel();
            break;
    }
}

async function loadWorkspaces() {
    const list = document.getElementById('workspaces-list');
    if (!list) return;
    
    try {
        if (window.oxide?.projects?.getAll) {
            const projects = await window.oxide.projects.getAll();
            list.innerHTML = projects.map(p => `
                <div class="workspace-item" data-id="${p.id}">
                    <div class="workspace-icon" style="background: ${p.color}20; color: ${p.color};">
                        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <rect x="3" y="3" width="7" height="7" rx="1"></rect>
                            <rect x="14" y="3" width="7" height="7" rx="1"></rect>
                            <rect x="3" y="14" width="7" height="7" rx="1"></rect>
                            <rect x="14" y="14" width="7" height="7" rx="1"></rect>
                        </svg>
                    </div>
                    <div class="workspace-info">
                        <div class="workspace-name">${escapeHtml(p.name)}</div>
                        <div class="workspace-meta">${p.tab_ids.length} tabs · ${p.note_ids.length} notes</div>
                    </div>
                    <div class="workspace-actions">
                        <button class="workspace-action-btn" onclick="openWorkspace('${p.id}')" aria-label="Open all tabs">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path>
                                <polyline points="15 3 21 3 21 9"></polyline>
                                <line x1="10" y1="14" x2="21" y2="3"></line>
                            </svg>
                        </button>
                        <button class="workspace-action-btn" onclick="sleepWorkspace('${p.id}')" aria-label="Sleep tabs">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <path d="M4 22h16"></path>
                                <path d="M6 10V4"></path>
                                <path d="M10 10V4"></path>
                                <path d="M14 10V4"></path>
                                <path d="M18 10V4"></path>
                            </svg>
                        </button>
                    </div>
                </div>
            `).join('') || '<div class="empty-state">No workspaces yet. Create one in Settings.</div>';
        }
    } catch (e) {
        console.warn('Failed to load workspaces:', e);
    }
}

async function loadMessengers() {
    const list = document.getElementById('messengers-list');
    if (!list) return;
    
    const accounts = state.config?.sidebar?.messenger_accounts || [];
    list.innerHTML = accounts.map((account, index) => `
        <div class="messenger-item" data-index="${index}">
            <div class="messenger-avatar" style="background: var(--accent-muted); color: var(--accent);">
                ${getMessengerIcon(account.service)}
            </div>
            <div class="messenger-info">
                <div class="messenger-name">${escapeHtml(account.name)}</div>
                <div class="messenger-status">${account.service}</div>
            </div>
            <label class="toggle-switch">
                <input type="checkbox" ${account.enabled ? 'checked' : ''} onchange="toggleMessenger(${index}, this.checked)">
                <span class="toggle-slider"></span>
            </label>
        </div>
    `).join('') || '<div class="empty-state">No messengers configured. Add one in Settings.</div>';
}

function getMessengerIcon(service) {
    const icons = {
        whatsapp: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M17.472 14.382c-.297-.149-1.758-.867-2.03-.967-.273-.099-.471-.148-.67.15-.197.297-.767.966-.94 1.164-.173.199-.347.223-.644.075-.297-.15-1.255-.463-2.39-1.475-.883-.788-1.48-1.48-1.653-1.68-.173-.2-.017-.271-.017-.271s.142-.212.127-.347c-.015-.134-.117-.214-.207-.333-.089-.117-.199-.187-.338-.25-.14-.063-.29-.094-.45-.094-.16 0-.463.118-.748.446-.846.963-1.074 2.273-1.074 3.305 0 1.177.244 2.335.725 3.165.436.763.824 1.488 1.25 1.873.472.426.92.788 1.268 1.062.347.274.71.436 1.074.49.608.094 1.583-.027 2.298-.626.617-.53 1.07-1.182 1.07-2.048 0-.805-.347-1.498-.906-2.048-.605-.605-1.583-1.206-2.36-1.206-.788 0-1.488.553-1.873 1.145-.387.574-.688 1.042-.859 1.289-.195.286-.274.474-.482.474-.197 0-.458-.038-.69-.215"></path></svg>',
        telegram: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M11.944 20.352l-4.807 1.223 1.582-5.628 4.597-3.81.006-.046c4.04-3.69 6.402-9.343 5.546-14.234-.41-2.366-1.527-4.613-3.28-6.355-1.75-1.74-4.213-2.73-6.93-2.73-2.597 0-5.133 1.118-6.93 2.946-1.708 1.797-2.956 4.27-3.143 6.636-.148 1.948-.36 3.977-.36 6.049 0 3.268 2.107 6.11 5.02 7.113 2.943 1.01 5.99.293 8.314-2.14l-.023-.076-4.124 3.105z"></path></svg>',
        discord: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M20.317 4.37a19.791 19.791 0 0 0-4.885-1.515.074.074 0 0 0-.079.037c-.21.375-.444.864-.608 1.25a18.27 18.27 0 0 0-5.487 0 12.64 12.64 0 0 0-.617-1.25.077.077 0 0 0-.079-.037A19.736 19.736 0 0 0 3.681 4.37a.07.07 0 0 0-.032.027C.533 9.046-.32 13.58.099 18.057a.083.083 0 0 0 .031.057 19.9 19.9 0 0 0 5.993 3.03.078.078 0 0 0 .084-.028 14.09 14.09 0 0 0 1.226-.46.077.077 0 0 0 .042-.106 13.107 13.107 0 0 0-.502-1.49.076.076 0 0 0-.107-.007 7.961 7.961 0 0 1-.631-.27.076.076 0 0 0-.106.007 13.107 13.107 0 0 0-.502 1.49.077.077 0 0 0 .042.106 14.09 14.09 0 0 0 1.226.46.078.078 0 0 0 .084.028 19.839 19.839 0 0 0 6.01-3.03.077.077 0 0 0 .032-.054c.48-5.177-.81-9.672-3.576-13.705a.061.061 0 0 0-.031-.027zM8.02 15.33c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.956-2.419 2.157-2.419 1.212 0 2.176 1.096 2.157 2.42 0 1.333-.956 2.419-2.157 2.419zm7.975 0c-1.183 0-2.157-1.085-2.157-2.419 0-1.333.955-2.419 2.157-2.419 1.212 0 2.176 1.096 2.157 2.42 0 1.333-.945 2.419-2.157 2.419z"></path></svg>',
        slack: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M19.59,10.41c0.34,0.34,0.34,0.89,0,1.24l-5.89,5.89c-0.34,0.34-0.89,0.34-1.24,0l-4.86-4.86c-0.34-0.34-0.34-0.89,0-1.24l5.89-5.89C18.7,4.52,19.25,4.52,19.59,4.86L19.59,10.41zM17.51,7.75l3.54,3.54L14.74,14.83L11.2,11.29l3.54-3.54L17.51,7.75zM13.24,16.51c0.34,0.34,0.34,0.89,0,1.24l-3.54,3.54c-0.34,0.34-0.89,0.34-1.24,0l-2.31-2.31c-0.34-0.34-0.34-0.89,0-1.24l3.54-3.54C11.55,12.07,12.1,12.07,12.44,12.41L13.24,16.51zM10.76,9.59c0.34,0.34,0.34,0.89,0,1.24L7.22,13.15c-0.34,0.34-0.89,0.34-1.24,0L3.68,9.6c-0.34-0.34-0.34-0.89,0-1.24L7.22,6.06C7.56,5.74,8.11,5.74,8.45,6.06L10.76,9.59z"></path></svg>',
        messenger: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2C6.477 2 2 6.477 2 12c0 2.347.878 4.522 2.345 6.227L2 22l5.428-1.478C12.724 19.574 14.372 20 16.129 20c5.523 0 10-4.477 10-10S17.523 2 12 2zm0 18c-3.181 0-6.012-1.249-8.123-3.356L3.356 15.877C4.299 17.376 5.475 18 6.827 18c2.619 0 5.006-1.088 6.827-2.911 1.821-1.822 2.911-4.208 2.911-6.827 0-2.619-1.09-5.006-2.911-6.827C14.208 3.356 11.821 2.266 9.173 2.266 6.525 2.266 4.138 3.356 2.313 4.934 1.485 6.762 1 8.954 1 11.592c0 2.638 1.088 5.025 2.911 6.847 1.822 1.822 4.209 2.911 6.827 2.911 2.352 0 4.538-.938 6.211-2.621L20.644 17.123C18.54 19.235 15.71 20 12 20c-5.523 0-10-4.477-10-10S6.477 2 12 2z"></path></svg>',
        signal: '<svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor"><path d="M12 2C6.477 2 2 6.477 2 12c0 2.485.892 4.778 2.388 6.577L2 22l5.423-1.478C12.695 19.668 14.502 20 16.362 20c5.523 0 10-4.477 10-10S17.523 2 12 2zm0 18c-2.935 0-5.585-1.062-7.587-2.855L3.255 15.89C4.095 17.235 5.248 18 6.56 18c2.658 0 5.053-1.134 6.83-2.912 1.777-1.778 2.855-4.172 2.855-6.83 0-2.658-1.134-5.053-2.912-6.83C14.585 2.062 12.19 1 9.44 1 6.792 1 4.399 2.062 2.618 3.835.846 5.607.5 7.997.5 10.645c0 2.648 1.134 5.041 2.912 6.82C8.415 20.938 10.808 22 13.456 22c2.648 0 5.041-1.134 6.82-2.912 1.778-1.778 2.855-4.171 2.855-6.82C22 6.477 17.523 2 12 2z"></path></svg>',
    };
    return icons[service] || icons.messenger;
}

function toggleMessenger(index, enabled) {
    if (window.oxide?.messenger?.toggle) {
        const accounts = state.config?.sidebar?.messenger_accounts || [];
        const account = accounts[index];
        if (account) {
            window.oxide.messenger.toggle(account.id, enabled).catch(console.error);
        }
    }
}

async function loadMusic() {
    // Would connect to media session API
    const player = document.getElementById('music-player');
    if (player) {
        player.innerHTML = '<div class="music-empty">No music playing. Open a music service in a tab.</div>';
    }
}

async function loadReadingList() {
    const list = document.getElementById('reading-list');
    if (!list) return;
    
    try {
        if (window.oxide?.readingList?.getAll) {
            const entries = await window.oxide.readingList.getAll({ include_archived: false });
            list.innerHTML = entries.map(entry => `
                <div class="reading-item" data-id="${entry.id}">
                    ${entry.favicon ? `<img class="reading-favicon" src="${entry.favicon}" alt="">` : '<div class="reading-favicon"></div>'}
                    <div class="reading-info">
                        <div class="reading-title">${escapeHtml(entry.title)}</div>
                        ${entry.excerpt ? `<div class="reading-excerpt">${escapeHtml(entry.excerpt)}</div>` : ''}
                        <div class="reading-meta">Added ${formatDate(entry.added_at)}</div>
                    </div>
                    <div class="reading-actions">
                        <button class="reading-action-btn" onclick="toggleRead('${entry.id}')" aria-label="${entry.read_at ? 'Mark unread' : 'Mark read'}">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <path d="M20 6L9 17l-5-5"></path>
                            </svg>
                        </button>
                        <button class="reading-action-btn" onclick="removeFromReadingList('${entry.id}')" aria-label="Remove">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <line x1="18" y1="6" x2="6" y2="18"></line>
                                <line x1="6" y1="6" x2="18" y2="18"></line>
                            </svg>
                        </button>
                    </div>
                </div>
            `).join('') || '<div class="empty-state">Reading list is empty. Save pages from the address bar.</div>';
        }
    } catch (e) {
        console.warn('Failed to load reading list:', e);
    }
}

async function loadHistoryPanel() {
    const list = document.getElementById('history-list');
    if (!list) return;
    
    try {
        if (window.oxide?.history?.getAll) {
            const entries = await window.oxide.history.getAll({ limit: 100 });
            // Group by date
            const grouped = groupByDate(entries);
            list.innerHTML = Object.entries(grouped).map(([date, items]) => `
                <div class="history-group">
                    <div class="history-date">${formatDateLabel(date)}</div>
                    ${items.map(entry => `
                        <div class="history-item" data-id="${entry.id}">
                            ${entry.favicon ? `<img class="history-favicon" src="${entry.favicon}" alt="">` : '<div class="history-favicon"></div>'}
                            <div class="history-info">
                                <div class="history-title">${escapeHtml(entry.title)}</div>
                                <div class="history-url">${escapeHtml(entry.url)}</div>
                            </div>
                            <span class="history-time">${formatTime(entry.last_visit)}</span>
                            <div class="history-actions">
                                <button class="history-action-btn" onclick="removeHistory('${entry.id}')" aria-label="Remove">
                                    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                        <line x1="18" y1="6" x2="6" y2="18"></line>
                                        <line x1="6" y1="6" x2="18" y2="18"></line>
                                    </svg>
                                </button>
                            </div>
                        </div>
                    `).join('')}
                </div>
            `).join('');
        }
    } catch (e) {
        console.warn('Failed to load history:', e);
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
                        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                            <polyline points="7 10 12 15 17 10"></polyline>
                            <line x1="12" y1="15" x2="12" y2="3"></line>
                        </svg>
                    </div>
                    <div class="download-info">
                        <div class="download-filename">${escapeHtml(d.filename)}</div>
                        <div class="download-progress">
                            <div class="download-progress-bar" style="width: ${d.progress}%"></div>
                        </div>
                        <div class="download-meta">
                            <span>${formatBytes(d.received)} / ${formatBytes(d.total)}</span>
                            <span>${d.speed} KB/s</span>
                        </div>
                    </div>
                    <div class="download-actions">
                        ${d.state === 'in_progress' ? `
                            <button class="download-action-btn" onclick="pauseDownload('${d.id}')" aria-label="Pause">
                                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                    <rect x="6" y="4" width="4" height="16"></rect>
                                    <rect x="14" y="4" width="4" height="16"></rect>
                                </svg>
                            </button>
                        ` : ''}
                        ${d.state === 'paused' ? `
                            <button class="download-action-btn" onclick="resumeDownload('${d.id}')" aria-label="Resume">
                                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                    <polygon points="5 3 19 12 5 21 5 3"></polygon>
                                </svg>
                            </button>
                        ` : ''}
                        ${d.state === 'complete' ? `
                            <button class="download-action-btn" onclick="showInFolder('${d.id}')" aria-label="Show in folder">
                                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                    <path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path>
                                </svg>
                            </button>
                        ` : ''}
                        <button class="download-action-btn" onclick="removeDownload('${d.id}')" aria-label="Remove">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <line x1="18" y1="6" x2="6" y2="18"></line>
                                <line x1="6" y1="6" x2="18" y2="18"></line>
                            </svg>
                        </button>
                    </div>
                </div>
            `).join('');
        }
    } catch (e) {
        console.warn('Failed to load downloads:', e);
    }
}

async function loadExtensionsPanel() {
    const list = document.getElementById('extensions-list');
    if (!list) return;
    
    try {
        if (window.oxide?.extensions?.getAll) {
            const extensions = await window.oxide.extensions.getAll();
            list.innerHTML = extensions.map(ext => `
                <div class="extension-item" data-id="${ext.id}">
                    <img class="extension-icon" src="${ext.manifest.icons?.['128'] || ext.manifest.icons?.['48'] || ''}" alt="">
                    <div class="extension-info">
                        <div class="extension-name">${escapeHtml(ext.manifest.name)}</div>
                        <div class="extension-description">${escapeHtml(ext.manifest.description || '')}</div>
                    </div>
                    <label class="extension-toggle ${ext.enabled ? 'enabled' : ''}" onclick="toggleExtension('${ext.id}', !${ext.enabled})">
                        <input type="checkbox" ${ext.enabled ? 'checked' : ''} onchange="toggleExtension('${ext.id}', this.checked)">
                        <span class="toggle-slider"></span>
                    </label>
                    <div class="extension-actions">
                        <button class="extension-action-btn" onclick="openExtensionOptions('${ext.id}')" aria-label="Options">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <circle cx="12" cy="12" r="3"></circle>
                                <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
                            </svg>
                        </button>
                        <button class="extension-action-btn danger" onclick="uninstallExtension('${ext.id}')" aria-label="Remove">
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <polyline points="3 6 5 6 21 6"></polyline>
                                <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path>
                            </svg>
                        </button>
                    </div>
                </div>
            `).join('') || '<div class="empty-state">No extensions installed. Enable developer mode to load unpacked extensions.</div>';
        }
    } catch (e) {
        console.warn('Failed to load extensions:', e);
    }
}

function groupByDate(entries) {
    const grouped = {};
    entries.forEach(entry => {
        const date = new Date(entry.last_visit).toDateString();
        if (!grouped[date]) grouped[date] = [];
        grouped[date].push(entry);
    });
    return grouped;
}

function formatDate(dateStr) {
    return new Date(dateStr).toLocaleDateString();
}

function formatDateLabel(dateStr) {
    const date = new Date(dateStr);
    const today = new Date();
    const yesterday = new Date(today);
    yesterday.setDate(yesterday.getDate() - 1);
    
    if (date.toDateString() === today.toDateString()) return 'Today';
    if (date.toDateString() === yesterday.toDateString()) return 'Yesterday';
    return date.toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric', year: 'numeric' });
}

function formatTime(dateStr) {
    return new Date(dateStr).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
}

function formatBytes(bytes) {
    if (bytes === 0) return '0 B';
    const k = 1024;
    const sizes = ['B', 'KB', 'MB', 'GB'];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

function loadSidebarState() {
    // Load from config
    if (state.config?.sidebar) {
        state.sidebarCollapsed = state.config.sidebar.auto_collapse || false;
        elements.sidebar.classList.toggle('collapsed', state.sidebarCollapsed);
    }
}

function saveSidebarState() {
    if (window.oxide?.config?.set) {
        window.oxide.config.set('sidebar.auto_collapse', state.sidebarCollapsed).catch(console.warn);
    }
}

// Global functions for inline handlers
window.openWorkspace = function(id) {
    if (window.oxide?.projects?.openAllTabs) {
        window.oxide.projects.openAllTabs(id).catch(console.error);
    }
};

window.sleepWorkspace = function(id) {
    if (window.oxide?.projects?.sleepTabs) {
        window.oxide.projects.sleepTabs(id).catch(console.error);
    }
};

window.toggleMessenger = toggleMessenger;

window.toggleRead = function(id) {
    if (window.oxide?.readingList?.update) {
        window.oxide.readingList.update(id, { read: true }).catch(console.error);
    }
};

window.removeFromReadingList = function(id) {
    if (window.oxide?.readingList?.delete) {
        window.oxide.readingList.delete(id).catch(console.error);
    }
};

window.removeHistory = function(id) {
    if (window.oxide?.history?.delete) {
        window.oxide.history.delete(id).catch(console.error);
    }
};

window.pauseDownload = function(id) {
    if (window.oxide?.downloads?.pause) {
        window.oxide.downloads.pause(id).catch(console.error);
    }
};

window.resumeDownload = function(id) {
    if (window.oxide?.downloads?.resume) {
        window.oxide.downloads.resume(id).catch(console.error);
    }
};

window.removeDownload = function(id) {
    if (window.oxide?.downloads?.cancel) {
        window.oxide.downloads.cancel(id).catch(console.error);
    }
};

window.showInFolder = function(id) {
    if (window.oxide?.downloads?.showInFolder) {
        window.oxide.downloads.showInFolder(id).catch(console.error);
    }
};

window.toggleExtension = function(id, enabled) {
    if (window.oxide?.extensions?.enable) {
        window.oxide.extensions.enable(id, enabled).catch(console.error);
    }
};

window.uninstallExtension = function(id) {
    if (confirm('Uninstall this extension?')) {
        if (window.oxide?.extensions?.uninstall) {
            window.oxide.extensions.uninstall(id).catch(console.error);
        }
    }
};

window.openExtensionOptions = function(id) {
    showToast('Extension options coming soon', 'info');
};
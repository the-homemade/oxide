// Oxide Browser — Context Menus

let currentContextMenu = null;

export function initializeContextMenus() {
    document.addEventListener('click', () => hideContextMenu());
    document.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') hideContextMenu();
    });
}

export function showContextMenu(x, y, items) {
    hideContextMenu();
    
    const menu = document.createElement('div');
    menu.className = 'context-menu';
    menu.style.left = `${x}px`;
    menu.style.top = `${y}px`;
    menu.setAttribute('role', 'menu');
    
    menu.innerHTML = items.map(item => {
        if (item.type === 'separator') {
            return '<div class="context-menu-separator"></div>';
        }
        return `
            <button class="context-menu-item${item.disabled ? ' disabled' : ''}" data-action="${item.action}" ${item.disabled ? 'disabled' : ''}>
                ${item.icon ? `<span class="context-menu-icon">${item.icon}</span>` : ''}
                <span class="context-menu-label">${escapeHtml(item.label)}</span>
                ${item.shortcut ? `<span class="context-menu-shortcut">${escapeHtml(item.shortcut)}</span>` : ''}
            </button>
        `;
    }).join('');
    
    document.body.appendChild(menu);
    currentContextMenu = menu;
    
    // Adjust if off-screen
    const rect = menu.getBoundingClientRect();
    if (rect.right > window.innerWidth) {
        menu.style.left = `${window.innerWidth - rect.width - 4}px`;
    }
    if (rect.bottom > window.innerHeight) {
        menu.style.top = `${window.innerHeight - rect.height - 4}px`;
    }
    
    // Handle clicks
    menu.addEventListener('click', (e) => {
        const item = e.target.closest('.context-menu-item');
        if (item && !item.disabled) {
            const action = item.dataset.action;
            hideContextMenu();
            if (item.onclick) item.onclick();
            if (window.oxide?.contextMenu?.action) {
                window.oxide.contextMenu.action(action).catch(console.error);
            }
        }
    });
    
    // Focus first item
    const firstItem = menu.querySelector('.context-menu-item:not(.disabled)');
    firstItem?.focus();
    
    // Keyboard navigation
    menu.addEventListener('keydown', (e) => {
        const items = menu.querySelectorAll('.context-menu-item:not(.disabled)');
        const currentIndex = Array.from(items).findIndex(el => el === document.activeElement);
        
        if (e.key === 'ArrowDown') {
            e.preventDefault();
            const next = items[(currentIndex + 1) % items.length];
            next?.focus();
        } else if (e.key === 'ArrowUp') {
            e.preventDefault();
            const prev = items[(currentIndex - 1 + items.length) % items.length];
            prev?.focus();
        } else if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            document.activeElement?.click();
        } else if (e.key === 'Escape') {
            hideContextMenu();
        }
    });
}

export function hideContextMenu() {
    if (currentContextMenu) {
        currentContextMenu.remove();
        currentContextMenu = null;
    }
}

// Page context menu
document.addEventListener('contextmenu', (e) => {
    // Don't show custom menu in address bar, inputs, etc.
    if (e.target.closest('input, textarea, .addressbar-input, .search-input, [contenteditable]')) {
        return;
    }
    
    // Check if it's a link
    const link = e.target.closest('a[href]');
    if (link) {
        e.preventDefault();
        showContextMenu(e.clientX, e.clientY, [
            { label: 'Open link in new tab', action: 'open-link-new-tab', shortcut: 'Ctrl+Click', icon: '➕' },
            { label: 'Open link in new window', action: 'open-link-new-window', icon: '🪟' },
            { label: 'Copy link address', action: 'copy-link', shortcut: 'Ctrl+C', icon: '📋' },
            { type: 'separator' },
            { label: 'Save link as...', action: 'save-link', icon: '💾' },
        ]);
        return;
    }
    
    // Check if it's an image
    const img = e.target.closest('img');
    if (img) {
        e.preventDefault();
        showContextMenu(e.clientX, e.clientY, [
            { label: 'Open image in new tab', action: 'open-image-new-tab', icon: '🖼️' },
            { label: 'Copy image', action: 'copy-image', shortcut: 'Ctrl+C', icon: '📋' },
            { label: 'Copy image address', action: 'copy-image-url', icon: '🔗' },
            { type: 'separator' },
            { label: 'Save image as...', action: 'save-image', icon: '💾' },
        ]);
        return;
    }
    
    // Check if text is selected
    const selection = window.getSelection();
    if (selection && selection.toString().trim()) {
        e.preventDefault();
        showContextMenu(e.clientX, e.clientY, [
            { label: 'Copy', action: 'copy', shortcut: 'Ctrl+C', icon: '📋' },
            { label: 'Search for "${selection}"', action: 'search-selection', icon: '🔍' },
            { type: 'separator' },
            { label: 'Explain with AI', action: 'ai-explain', icon: '🤖' },
            { label: 'Translate with AI', action: 'ai-translate', icon: '🌐' },
        ]);
        return;
    }
    
    // Default page context menu
    e.preventDefault();
    showContextMenu(e.clientX, e.clientY, [
        { label: 'Back', action: 'back', shortcut: 'Alt+←', icon: '←' },
        { label: 'Forward', action: 'forward', shortcut: 'Alt+→', icon: '→' },
        { label: 'Reload', action: 'reload', shortcut: 'F5', icon: '⟳' },
        { type: 'separator' },
        { label: 'Save page as...', action: 'save-page', shortcut: 'Ctrl+S', icon: '💾' },
        { label: 'Print...', action: 'print', shortcut: 'Ctrl+P', icon: '🖨️' },
        { type: 'separator' },
        { label: 'View page source', action: 'view-source', icon: '📄' },
        { label: 'Inspect element', action: 'inspect', shortcut: 'Ctrl+Shift+I', icon: '🔍' },
    ]);
});

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}
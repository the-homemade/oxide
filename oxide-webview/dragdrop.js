// Oxide Browser — Drag and Drop

export function initializeDragDrop() {
    // Tab reordering is handled in tabs.js
    // This handles other drag/drop operations
    
    // File drops on address bar
    const addressBar = document.getElementById('address-bar');
    if (addressBar) {
        addressBar.addEventListener('dragover', handleDragOver);
        addressBar.addEventListener('drop', handleFileDrop);
    }
    
    // File drops on new tab page shortcuts area
    const shortcutsGrid = document.getElementById('shortcuts-grid');
    if (shortcutsGrid) {
        shortcutsGrid.addEventListener('dragover', handleDragOver);
        shortcutsGrid.addEventListener('drop', handleShortcutDrop);
    }
    
    // Bookmark drops
    const bookmarksBar = document.getElementById('bookmarks-bar-content');
    if (bookmarksBar) {
        bookmarksBar.addEventListener('dragover', handleDragOver);
        bookmarksBar.addEventListener('drop', handleBookmarkDrop);
    }
}

function handleDragOver(e) {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    e.currentTarget.classList.add('drag-over');
}

function handleDragLeave(e) {
    e.currentTarget.classList.remove('drag-over');
}

async function handleFileDrop(e) {
    e.preventDefault();
    e.currentTarget.classList.remove('drag-over');
    
    const files = e.dataTransfer.files;
    if (files.length === 0) return;
    
    const file = files[0];
    
    // Check if it's an HTML file or URL
    if (file.type === 'text/html' || file.name.endsWith('.html') || file.name.endsWith('.htm')) {
        // Open HTML file
        const url = URL.createObjectURL(file);
        if (window.oxide?.tabs?.create) {
            await window.oxide.tabs.create({ url });
        }
    } else if (file.type.startsWith('text/')) {
        // Try to read as text (might be a URL)
        const text = await readFileAsText(file);
        if (isValidUrl(text.trim())) {
            if (window.oxide?.tabs?.create) {
                await window.oxide.tabs.create({ url: text.trim() });
            }
        }
    }
}

async function handleShortcutDrop(e) {
    e.preventDefault();
    e.currentTarget.classList.remove('drag-over');
    
    const files = e.dataTransfer.files;
    if (files.length === 0) return;
    
    // Handle text/uri-list (URLs dragged from address bar)
    const url = e.dataTransfer.getData('text/uri-list');
    if (url && isValidUrl(url.trim())) {
        // Add as shortcut
        const title = await fetchPageTitle(url.trim());
        if (window.oxide?.config?.set) {
            // Would add to shortcuts config
            console.log('Add shortcut:', title, url.trim());
        }
    }
    
    // Handle files
    for (const file of files) {
        if (file.type === 'text/html' || file.name.endsWith('.html')) {
            const url = URL.createObjectURL(file);
            const title = file.name.replace(/\.html?$/, '');
            console.log('Add shortcut:', title, url);
        }
    }
}

async function handleBookmarkDrop(e) {
    e.preventDefault();
    e.currentTarget.classList.remove('drag-over');
    
    const url = e.dataTransfer.getData('text/uri-list');
    if (url && isValidUrl(url.trim())) {
        const title = await fetchPageTitle(url.trim());
        if (window.oxide?.bookmarks?.create) {
            await window.oxide.bookmarks.create({ title, url: url.trim() });
        }
    }
}

function handleDragOver(e) {
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    e.currentTarget.classList.add('drag-over');
}

function isValidUrl(string) {
    try {
        new URL(string);
        return true;
    } catch {
        // Check if it's a valid domain-like string
        return /^[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}(\/.*)?$/.test(string);
    }
}

function readFileAsText(file) {
    return new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onload = () => resolve(reader.result);
        reader.onerror = reject;
        reader.readAsText(file);
    });
}

async function fetchPageTitle(url) {
    try {
        const response = await fetch(url, { method: 'HEAD', mode: 'no-cors' });
        // Can't get title from HEAD/no-cors, return hostname
        return new URL(url).hostname;
    } catch {
        return new URL(url).hostname;
    }
}
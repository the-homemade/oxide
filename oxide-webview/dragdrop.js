// Oxide Browser — Drag and Drop

export function initializeDragDrop() {
    // Handle file drops on the page
    document.addEventListener('dragover', (e) => {
        e.preventDefault();
        e.dataTransfer.dropEffect = 'copy';
    });
    
    document.addEventListener('drop', (e) => {
        e.preventDefault();
        
        const files = e.dataTransfer.files;
        if (files.length > 0) {
            // Handle dropped files (images, etc.)
            handleDroppedFiles(files);
        }
    });
    
    // Handle link drops
    document.addEventListener('drop', (e) => {
        const url = e.dataTransfer.getData('text/uri-list');
        if (url && isValidUrl(url)) {
            e.preventDefault();
            navigateToUrl(url);
        }
    });
    
    // Handle text drops
    document.addEventListener('drop', (e) => {
        const text = e.dataTransfer.getData('text/plain');
        if (text && !isValidUrl(text)) {
            // Could search for dropped text
            console.log('Dropped text:', text);
        }
    });
}

function handleDroppedFiles(files) {
    // For now, just log - would upload or open images
    console.log('Dropped files:', Array.from(files).map(f => f.name));
    
    // If it's an image, could create a data URL and open in new tab
    for (const file of files) {
        if (file.type.startsWith('image/')) {
            const reader = new FileReader();
            reader.onload = (e) => {
                // Open image in new tab
                if (window.oxide?.tabs?.create) {
                    window.oxide.tabs.create({ url: e.target.result, background: false }).catch(console.error);
                }
            };
            reader.readAsDataURL(file);
            break; // Only handle first image for now
        }
    }
}

function isValidUrl(string) {
    try {
        new URL(string);
        return true;
    } catch {
        return false;
    }
}

function navigateToUrl(url) {
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.navigate) {
        window.oxide.tabs.navigate(tabId, url).catch(console.error);
    }
}

// Need to import state
import { state } from './app.js';
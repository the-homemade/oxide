// Oxide Browser — Page Frame Manager (iframe-based navigation)

import { state } from './app.js';

const elements = {
    pageFrame: null,
};

let currentFrameTabId = null;
let frameLoadTimeout = null;

export function initializePageFrame() {
    elements.pageFrame = document.getElementById('page-frame');
    
    if (!elements.pageFrame) {
        console.error('Page frame not found');
        return;
    }
    
    // Listen for iframe load events
    elements.pageFrame.addEventListener('load', onFrameLoad);
    elements.pageFrame.addEventListener('error', onFrameError);
    
    // Listen for title changes from iframe (via postMessage)
    window.addEventListener('message', onFrameMessage);
    
    console.log('Page frame initialized');
}

function onFrameLoad() {
    console.log('Frame loaded for tab:', currentFrameTabId);
    
    // Clear loading state
    if (currentFrameTabId) {
        import('./tabs.js').then(({ updateTabLoading }) => 
            updateTabLoading(currentFrameTabId, false)
        );
    }
    
    // Try to get favicon and title from iframe
    try {
        const frameDoc = elements.pageFrame.contentDocument || elements.pageFrame.contentWindow?.document;
        if (frameDoc) {
            // Get title
            const title = frameDoc.title;
            if (title && currentFrameTabId) {
                import('./tabs.js').then(({ updateTabUI }) => 
                    updateTabUI(currentFrameTabId, { title })
                );
                
                // Notify Rust of title change
                if (window.oxide?.tabs?.updateTitle) {
                    window.oxide.tabs.updateTitle(currentFrameTabId, title).catch(console.error);
                }
            }
            
            // Get favicon
            const favicon = getFaviconFromDoc(frameDoc);
            if (favicon && currentFrameTabId) {
                import('./tabs.js').then(({ updateTabUI }) => 
                    updateTabUI(currentFrameTabId, { favicon })
                );
            }
        }
    } catch (e) {
        // Cross-origin, can't access
        console.log('Cross-origin frame, limited access');
    }
}

function onFrameError() {
    console.error('Frame load error for tab:', currentFrameTabId);
    if (currentFrameTabId) {
        import('./tabs.js').then(({ updateTabLoading }) => 
            updateTabLoading(currentFrameTabId, false)
        );
        import('./tabs.js').then(({ updateTabUI }) => 
            updateTabUI(currentFrameTabId, { title: 'Error loading page' })
        );
    }
}

function onFrameMessage(event) {
    // Handle messages from iframe (if we inject a content script)
    if (event.data?.type === 'oxide:page-title') {
        if (currentFrameTabId) {
            import('./tabs.js').then(({ updateTabUI }) => 
                updateTabUI(currentFrameTabId, { title: event.data.title })
            );
        }
    } else if (event.data?.type === 'oxide:page-favicon') {
        if (currentFrameTabId) {
            import('./tabs.js').then(({ updateTabUI }) => 
                updateTabUI(currentFrameTabId, { favicon: event.data.favicon })
            );
        }
    }
}

function getFaviconFromDoc(doc) {
    // Try to find favicon
    const selectors = [
        'link[rel="icon"]',
        'link[rel="shortcut icon"]',
        'link[rel="apple-touch-icon"]',
    ];
    
    for (const selector of selectors) {
        const link = doc.querySelector(selector);
        if (link?.href) return link.href;
    }
    
    // Default favicon location
    try {
        const baseUrl = new URL(doc.location.href);
        return `${baseUrl.origin}/favicon.ico`;
    } catch {
        return null;
    }
}

/**
 * Navigate the page frame to a URL for a specific tab
 */
export function navigateFrame(tabId, url) {
    if (!elements.pageFrame) return;
    
    currentFrameTabId = tabId;
    
    // Show loading state
    import('./tabs.js').then(({ updateTabLoading }) => 
        updateTabLoading(tabId, true)
    );
    
    // Clear any pending timeout
    if (frameLoadTimeout) {
        clearTimeout(frameLoadTimeout);
    }
    
    // Set timeout for loading indicator
    frameLoadTimeout = setTimeout(() => {
        import('./tabs.js').then(({ updateTabLoading }) => 
            updateTabLoading(tabId, false)
        );
    }, 30000); // 30 second timeout
    
    // Navigate iframe
    console.log('Navigating frame to:', url);
    elements.pageFrame.src = url;
    
    // Update address bar
    import('./navigation.js').then(({ updateAddressBar }) => 
        updateAddressBar(url, tabId)
    );
}

/**
 * Reload the current frame
 */
export function reloadFrame(bypassCache = false) {
    if (!elements.pageFrame || !currentFrameTabId) return;
    
    if (bypassCache) {
        // Force reload by appending cache buster
        const url = new URL(elements.pageFrame.src);
        url.searchParams.set('_', Date.now().toString());
        elements.pageFrame.src = url.toString();
    } else {
        elements.pageFrame.contentWindow?.location.reload();
    }
}

/**
 * Go back in frame history
 */
export function goBackFrame() {
    if (!elements.pageFrame || !currentFrameTabId) return;
    try {
        elements.pageFrame.contentWindow?.history.back();
    } catch (e) {
        console.log('Cannot go back:', e);
    }
}

/**
 * Go forward in frame history
 */
export function goForwardFrame() {
    if (!elements.pageFrame || !currentFrameTabId) return;
    try {
        elements.pageFrame.contentWindow?.history.forward();
    } catch (e) {
        console.log('Cannot go forward:', e);
    }
}

/**
 * Stop loading
 */
export function stopFrame() {
    if (!elements.pageFrame) return;
    try {
        elements.pageFrame.contentWindow?.stop?.();
    } catch (e) {
        console.log('Cannot stop:', e);
    }
}

/**
 * Get current frame URL
 */
export function getFrameUrl() {
    if (!elements.pageFrame) return '';
    try {
        return elements.pageFrame.contentWindow?.location.href || elements.pageFrame.src;
    } catch {
        return elements.pageFrame.src;
    }
}

/**
 * Execute script in frame
 */
export function executeInFrame(script) {
    if (!elements.pageFrame) return Promise.reject(new Error('No frame'));
    
    try {
        return elements.pageFrame.contentWindow?.eval(script);
    } catch (e) {
        return Promise.reject(e);
    }
}

/**
 * Get page text content
 */
export async function getPageText() {
    if (!elements.pageFrame) return '';
    try {
        return await elements.pageFrame.contentWindow?.document?.body?.innerText || '';
    } catch {
        return '';
    }
}

/**
 * Get page HTML content
 */
export async function getPageHtml() {
    if (!elements.pageFrame) return '';
    try {
        return elements.pageFrame.contentWindow?.document?.documentElement?.outerHTML || '';
    } catch {
        return '';
    }
}

export { elements as pageFrameElements };
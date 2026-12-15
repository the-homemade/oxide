// Oxide Browser — Find in Page

let findMatches = [];
let currentMatchIndex = -1;

export function initializeFind() {
    const findInput = document.getElementById('find-input');
    const findPrev = document.getElementById('find-prev');
    const findNext = document.getElementById('find-next');
    const findClose = document.getElementById('find-close');
    
    findInput?.addEventListener('input', debounce(doFind, 150));
    findPrev?.addEventListener('click', () => goToMatch(-1));
    findNext?.addEventListener('click', () => goToMatch(1));
    findClose?.addEventListener('click', hideFindBar);
    
    findInput?.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
            e.preventDefault();
            if (e.shiftKey) goToMatch(-1);
            else goToMatch(1);
        } else if (e.key === 'Escape') {
            hideFindBar();
        }
    });
}

export function showFindBar() {
    const findBar = document.getElementById('find-bar');
    const findInput = document.getElementById('find-input');
    if (findBar && findInput) {
        findBar.hidden = false;
        findInput.focus();
        findInput.select();
    }
}

export function hideFindBar() {
    const findBar = document.getElementById('find-bar');
    if (findBar) {
        findBar.hidden = true;
        clearFind();
    }
}

async function doFind(e) {
    const query = e.target.value.trim();
    if (!query) {
        clearFind();
        return;
    }
    
    const tabId = state.activeTabId;
    if (!tabId) return;
    
    try {
        if (window.oxide?.tabs?.findInPage) {
            const result = await window.oxide.tabs.findInPage(tabId, query);
            findMatches = result.matches || [];
            currentMatchIndex = result.active_match_index || -1;
            updateFindCount();
            highlightCurrentMatch();
        }
    } catch (e) {
        console.warn('Find failed:', e);
    }
}

function goToMatch(direction) {
    if (findMatches.length === 0) return;
    
    currentMatchIndex = (currentMatchIndex + direction + findMatches.length) % findMatches.length;
    
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.findInPage) {
        window.oxide.tabs.findInPage(tabId, '', currentMatchIndex).catch(console.error);
    }
    
    updateFindCount();
    highlightCurrentMatch();
}

function updateFindCount() {
    const countEl = document.getElementById('find-count');
    if (countEl) {
        if (findMatches.length > 0) {
            countEl.textContent = `${currentMatchIndex + 1} of ${findMatches.length}`;
        } else {
            countEl.textContent = '';
        }
    }
}

function highlightCurrentMatch() {
    // The actual highlighting is done in the iframe via Rust
    // This just updates the UI
}

function clearFind() {
    findMatches = [];
    currentMatchIndex = -1;
    updateFindCount();
    
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.tabs?.stopFinding) {
        window.oxide.tabs.stopFinding(tabId).catch(console.error);
    }
}

function debounce(fn, delay) {
    let timeoutId;
    return (...args) => {
        clearTimeout(timeoutId);
        timeoutId = setTimeout(() => fn(...args), delay);
    };
}

// Need to import state
import { state } from './app.js';
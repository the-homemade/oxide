// Oxide Browser — Ad Blocker Shield

export function initializeAdBlock() {
    const shieldBtn = document.getElementById('shield-btn');
    shieldBtn?.addEventListener('click', toggleShieldPopover);
    
    // Close popover when clicking outside
    document.addEventListener('click', (e) => {
        const popover = document.getElementById('shield-popover');
        const shield = document.getElementById('adblock-shield');
        if (popover && shield && !shield.contains(e.target)) {
            popover.remove();
        }
    });
}

export function updateShieldCount(tabId, stats) {
    const shieldCount = document.getElementById('shield-count');
    if (!shieldCount) return;
    
    const count = stats?.blocked_count || 0;
    shieldCount.textContent = count;
    shieldCount.classList.toggle('zero', count === 0);
}

function toggleShieldPopover() {
    const shield = document.getElementById('adblock-shield');
    let popover = document.getElementById('shield-popover');
    
    if (popover) {
        popover.remove();
        return;
    }
    
    const tabId = state.activeTabId;
    const stats = getCurrentStats(tabId);
    
    popover = document.createElement('div');
    popover.id = 'shield-popover';
    popover.className = 'shield-popover';
    popover.innerHTML = `
        <div class="shield-popover-header">
            <span class="shield-popover-title">Ad Blocker</span>
            <button class="shield-popover-close" aria-label="Close">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <line x1="18" y1="6" x2="6" y2="18"></line>
                    <line x1="6" y1="6" x2="18" y2="18"></line>
                </svg>
            </button>
        </div>
        <div class="shield-popover-body">
            <div class="shield-stat">
                <span class="shield-stat-label">Blocked on this page</span>
                <span class="shield-stat-value">${stats.blocked_on_page || 0}</span>
            </div>
            <div class="shield-stat">
                <span class="shield-stat-label">Blocked today</span>
                <span class="shield-stat-value">${stats.blocked_today || 0}</span>
            </div>
            <div class="shield-stat">
                <span class="shield-stat-label">Total blocked</span>
                <span class="shield-stat-value">${stats.total_blocked || 0}</span>
            </div>
            <div class="shield-toggle-row">
                <div>
                    <div class="shield-toggle-label">Block ads & trackers</div>
                    <div class="shield-toggle-desc">Uses EasyList and EasyPrivacy</div>
                </div>
                <label class="switch">
                    <input type="checkbox" id="adblock-master-toggle" ${stats.enabled ? 'checked' : ''}>
                    <span class="switch-slider"></span>
                </label>
            </div>
            <div class="shield-toggle-row">
                <div>
                    <div class="shield-toggle-label">Allow on this site</div>
                    <div class="shield-toggle-desc">Disable protection for ${getCurrentDomain()}</div>
                </div>
                <label class="switch">
                    <input type="checkbox" id="adblock-site-toggle" ${stats.site_allowed ? 'checked' : ''}>
                    <span class="switch-slider"></span>
                </label>
            </div>
        </div>
    `;
    
    shield.appendChild(popover);
    
    // Add event listeners
    popover.querySelector('#shield-popover-close')?.addEventListener('click', () => popover.remove());
    popover.querySelector('#adblock-master-toggle')?.addEventListener('change', (e) => {
        toggleAdBlock(e.target.checked);
    });
    popover.querySelector('#adblock-site-toggle')?.addEventListener('change', (e) => {
        toggleSiteAllow(e.target.checked);
    });
    
    // Close on escape
    const handleEscape = (e) => {
        if (e.key === 'Escape') {
            popover.remove();
            document.removeEventListener('keydown', handleEscape);
        }
    };
    document.addEventListener('keydown', handleEscape);
}

function getCurrentStats(tabId) {
    // Return cached stats or defaults
    return {
        blocked_on_page: 0,
        blocked_today: 0,
        total_blocked: 0,
        enabled: true,
        site_allowed: false,
    };
}

function getCurrentDomain() {
    try {
        const frame = document.getElementById('page-frame');
        if (frame?.contentWindow?.location?.hostname) {
            return frame.contentWindow.location.hostname;
        }
    } catch {
        // Cross-origin
    }
    return 'this site';
}

function toggleAdBlock(enabled) {
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.adblock?.setEnabled) {
        window.oxide.adblock.setEnabled(tabId, enabled).catch(console.error);
    }
}

function toggleSiteAllow(allowed) {
    const domain = getCurrentDomain();
    const tabId = state.activeTabId;
    if (tabId && window.oxide?.adblock?.toggleSite) {
        window.oxide.adblock.toggleSite(tabId, domain, allowed).catch(console.error);
    }
}

// Need to import state
import { state } from './app.js';
// Oxide Browser — Downloads Bar

let downloads = new Map();

export function initializeDownloads() {
    const downloadsClose = document.getElementById('downloads-close');
    downloadsClose?.addEventListener('click', hideDownloadsBar);
}

export function toggleDownloadsBar() {
    const downloadsBar = document.getElementById('downloads-bar');
    if (downloadsBar) {
        downloadsBar.hidden = !downloadsBar.hidden;
    }
}

export function hideDownloadsBar() {
    const downloadsBar = document.getElementById('downloads-bar');
    if (downloadsBar) {
        downloadsBar.hidden = true;
    }
}

export function addDownload(download) {
    downloads.set(download.id, download);
    renderDownloads();
    showDownloadsBar();
}

export function updateDownloadProgress(downloadId, progress, speed) {
    const download = downloads.get(downloadId);
    if (download) {
        download.progress = progress;
        download.speed = speed;
        renderDownloadItem(downloadId);
    }
}

export function finishDownload(downloadId, success, path) {
    const download = downloads.get(downloadId);
    if (download) {
        download.state = success ? 'completed' : 'failed';
        download.path = path;
        renderDownloadItem(downloadId);
    }
}

export function removeDownload(downloadId) {
    downloads.delete(downloadId);
    renderDownloads();
}

function showDownloadsBar() {
    const downloadsBar = document.getElementById('downloads-bar');
    if (downloadsBar && downloads.size > 0) {
        downloadsBar.hidden = false;
    }
}

function renderDownloads() {
    const list = document.getElementById('downloads-list');
    if (!list) return;
    
    if (downloads.size === 0) {
        list.innerHTML = '';
        hideDownloadsBar();
        return;
    }
    
    list.innerHTML = Array.from(downloads.values()).map(d => renderDownloadItemHtml(d)).join('');
}

function renderDownloadItem(downloadId) {
    const itemEl = document.getElementById(`download-${downloadId}`);
    if (itemEl) {
        const download = downloads.get(downloadId);
        if (download) {
            itemEl.outerHTML = renderDownloadItemHtml(download);
        }
    }
}

function renderDownloadItemHtml(download) {
    const isInProgress = download.state === 'in_progress';
    const isCompleted = download.state === 'completed';
    const isFailed = download.state === 'failed';
    
    return `
        <div class="download-item" id="download-${download.id}">
            <div class="download-icon">
                <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                    <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path>
                    <polyline points="7 10 12 15 17 10"></polyline>
                    <line x1="12" y1="15" x2="12" y2="3"></line>
                </svg>
            </div>
            <div class="download-info">
                <div class="download-filename">${escapeHtml(download.filename)}</div>
                <div class="download-progress-bar">
                    <div class="download-progress-fill" style="width: ${download.progress}%"></div>
                </div>
                <div class="download-speed">${isInProgress ? formatSpeed(download.speed) : (isCompleted ? 'Completed' : 'Failed')}</div>
            </div>
            <div class="download-actions">
                ${isInProgress ? `
                    <button class="download-btn" onclick="pauseDownload('${download.id}')" aria-label="Pause">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <rect x="6" y="4" width="4" height="16"></rect>
                            <rect x="14" y="4" width="4" height="16"></rect>
                        </svg>
                    </button>
                ` : ''}
                ${isCompleted ? `
                    <button class="download-btn" onclick="openDownload('${download.id}')" aria-label="Open file">
                        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                            <path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"></path>
                        </svg>
                    </button>
                ` : ''}
                <button class="download-btn" onclick="removeDownload('${download.id}')" aria-label="Remove">
                    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <line x1="18" y1="6" x2="6" y2="18"></line>
                        <line x1="6" y1="6" x2="18" y2="18"></line>
                    </svg>
                </button>
            </div>
        </div>
    `;
}

function formatSpeed(bytesPerSecond) {
    if (!bytesPerSecond) return '...';
    const units = ['B/s', 'KB/s', 'MB/s', 'GB/s'];
    let speed = bytesPerSecond;
    let unitIndex = 0;
    while (speed >= 1024 && unitIndex < units.length - 1) {
        speed /= 1024;
        unitIndex++;
    }
    return `${speed.toFixed(1)} ${units[unitIndex]}`;
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

// Global functions for inline handlers
window.pauseDownload = function(id) {
    if (window.oxide?.downloads?.pause) {
        window.oxide.downloads.pause(id).catch(console.error);
    }
};

window.openDownload = function(id) {
    if (window.oxide?.downloads?.open) {
        window.oxide.downloads.open(id).catch(console.error);
    }
};

window.removeDownload = function(id) {
    if (window.oxide?.downloads?.remove) {
        window.oxide.downloads.remove(id).then(() => {
            // Local removal handled by event
        }).catch(console.error);
    }
};
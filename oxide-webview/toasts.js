// Oxide Browser — Toast Notifications

let container = null;

export function showToast(message, type = 'info', duration = 5000) {
    if (!container) {
        container = document.getElementById('toasts-container');
        if (!container) {
            container = document.createElement('div');
            container.id = 'toasts-container';
            container.className = 'toasts-container';
            container.setAttribute('role', 'status');
            container.setAttribute('aria-live', 'polite');
            document.body.appendChild(container);
        }
    }
    
    const toast = document.createElement('div');
    toast.className = `toast ${type}`;
    toast.innerHTML = `
        <div class="toast-content">${escapeHtml(message)}</div>
        <button class="toast-close" aria-label="Dismiss">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                <line x1="18" y1="6" x2="6" y2="18"></line>
                <line x1="6" y1="6" x2="18" y2="18"></line>
            </svg>
        </button>
    `;
    
    const closeBtn = toast.querySelector('.toast-close');
    closeBtn.addEventListener('click', () => removeToast(toast));
    
    container.appendChild(toast);
    
    // Trigger animation
    requestAnimationFrame(() => {
        toast.style.opacity = '1';
        toast.style.transform = 'translateX(0)';
    });
    
    // Auto-remove
    if (duration > 0) {
        setTimeout(() => removeToast(toast), duration);
    }
    
    return toast;
}

function removeToast(toast) {
    toast.classList.add('removing');
    setTimeout(() => toast.remove(), 200);
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

export function toastSuccess(message, duration) { return showToast(message, 'success', duration); }
export function toastError(message, duration) { return showToast(message, 'danger', duration); }
export function toastWarning(message, duration) { return showToast(message, 'warning', duration); }
export function toastInfo(message, duration) { return showToast(message, 'info', duration); }
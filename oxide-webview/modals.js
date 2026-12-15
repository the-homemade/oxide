// Oxide Browser — Modal Dialogs

const modalsContainer = document.getElementById('modals-container');

export function initializeModals() {
    // Close modal on backdrop click
    modalsContainer?.addEventListener('click', (e) => {
        if (e.target === modalsContainer) {
            closeModal();
        }
    });
    
    // Close on Escape
    document.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') {
            closeModal();
        }
    });
}

export function showModal(content, options = {}) {
    if (!modalsContainer) return;
    
    const { title = '', onConfirm, onCancel, confirmText = 'Confirm', cancelText = 'Cancel', danger = false } = options;
    
    modalsContainer.innerHTML = `
        <div class="modal-backdrop"></div>
        <div class="modal" role="dialog" aria-modal="true" aria-labelledby="modal-title">
            <div class="modal-header">
                <h3 id="modal-title" class="modal-title">${escapeHtml(title)}</h3>
                <button class="modal-close" aria-label="Close">
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <line x1="18" y1="6" x2="6" y2="18"></line>
                        <line x1="6" y1="6" x2="18" y2="18"></line>
                    </svg>
                </button>
            </div>
            <div class="modal-body">${content}</div>
            <div class="modal-footer">
                <button class="btn btn-secondary modal-cancel">${escapeHtml(cancelText)}</button>
                <button class="btn ${danger ? 'btn-danger' : 'btn-primary'} modal-confirm">${escapeHtml(confirmText)}</button>
            </div>
        </div>
    `;
    
    modalsContainer.hidden = false;
    
    const modal = modalsContainer.querySelector('.modal');
    const closeBtn = modalsContainer.querySelector('.modal-close');
    const cancelBtn = modalsContainer.querySelector('.modal-cancel');
    const confirmBtn = modalsContainer.querySelector('.modal-confirm');
    
    closeBtn?.addEventListener('click', () => closeModal(false));
    cancelBtn?.addEventListener('click', () => closeModal(false));
    confirmBtn?.addEventListener('click', () => closeModal(true));
    
    // Focus first focusable element
    const focusable = modal.querySelector('button, input, select, textarea, [tabindex]:not([tabindex="-1"])');
    focusable?.focus();
    
    return new Promise((resolve) => {
        modal.dataset.resolve = 'pending';
        const checkResolve = setInterval(() => {
            if (modal.dataset.resolve !== 'pending') {
                clearInterval(checkResolve);
                resolve(modal.dataset.resolve === 'true');
            }
        }, 50);
    });
}

export function closeModal(result = false) {
    if (!modalsContainer) return;
    
    const modal = modalsContainer.querySelector('.modal');
    if (modal) {
        modal.dataset.resolve = result.toString();
    }
    modalsContainer.hidden = true;
    modalsContainer.innerHTML = '';
}

export function showAlert(message, title = 'Alert') {
    return showModal(`<p>${escapeHtml(message)}</p>`, { title, confirmText: 'OK', cancelText: '' });
}

export function showConfirm(message, title = 'Confirm', danger = false) {
    return showModal(`<p>${escapeHtml(message)}</p>`, { title, danger, confirmText: 'Confirm', cancelText: 'Cancel' });
}

export function showPrompt(message, title = 'Prompt', defaultValue = '', placeholder = '') {
    return showModal(`
        <p>${escapeHtml(message)}</p>
        <input type="text" class="text-field" id="modal-prompt-input" value="${escapeHtml(defaultValue)}" placeholder="${escapeHtml(placeholder)}" style="margin-top: var(--space-3); width: 100%;">
    `, { title, confirmText: 'OK', cancelText: 'Cancel' }).then(result => {
        if (result) {
            const input = document.getElementById('modal-prompt-input');
            return input?.value || '';
        }
        return null;
    });
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}
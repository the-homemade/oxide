// Oxide Browser — Modal Dialogs

let currentModal = null;
let modalStack = [];

export function openModal(content, options = {}) {
    const { title = '', size = 'medium', onClose, closable = true } = options;
    
    // Close existing modal if not stacking
    if (currentModal && !options.stack) {
        closeModal();
    }
    
    const modal = document.createElement('div');
    modal.className = 'modal';
    modal.setAttribute('role', 'dialog');
    modal.setAttribute('aria-modal', 'true');
    modal.setAttribute('aria-labelledby', 'modal-title');
    
    const sizeClass = size === 'small' ? 'modal-sm' : size === 'large' ? 'modal-lg' : '';
    
    modal.innerHTML = `
        <div class="modal-backdrop"></div>
        <div class="modal-window ${sizeClass}">
            ${title ? `
                <header class="modal-header">
                    <h3 id="modal-title">${escapeHtml(title)}</h3>
                    ${closable ? `
                        <button class="modal-close" aria-label="Close">
                            <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                <line x1="18" y1="6" x2="6" y2="18"></line>
                                <line x1="6" y1="6" x2="18" y2="18"></line>
                            </svg>
                        </button>
                    ` : ''}
                </header>
            ` : ''}
            <div class="modal-body">${content}</div>
        </div>
    `;
    
    // Close handlers
    const backdrop = modal.querySelector('.modal-backdrop');
    const closeBtn = modal.querySelector('.modal-close');
    
    const close = () => {
        modal.classList.add('closing');
        setTimeout(() => {
            modal.remove();
            modalStack = modalStack.filter(m => m !== modal);
            currentModal = modalStack[modalStack.length - 1] || null;
            if (onClose) onClose();
        }, 150);
    };
    
    backdrop?.addEventListener('click', close);
    closeBtn?.addEventListener('click', close);
    
    // Escape key
    const escapeHandler = (e) => {
        if (e.key === 'Escape' && modalStack[modalStack.length - 1] === modal) {
            close();
        }
    };
    document.addEventListener('keydown', escapeHandler);
    
    modalStack.push(modal);
    currentModal = modal;
    document.getElementById('modals-container')?.appendChild(modal);
    
    // Focus first focusable element
    setTimeout(() => {
        const focusable = modal.querySelector('button, input, select, textarea, [tabindex]:not([tabindex="-1"])');
        focusable?.focus();
    }, 50);
    
    return { close, element: modal };
}

export function closeModal() {
    if (currentModal) {
        const closeBtn = currentModal.querySelector('.modal-close');
        closeBtn?.click();
    }
}

export function confirmModal(message, options = {}) {
    const { title = 'Confirm', confirmText = 'Confirm', cancelText = 'Cancel', danger = false } = options;
    
    return new Promise((resolve) => {
        openModal(`
            <p>${escapeHtml(message)}</p>
            <div class="modal-footer">
                <button class="btn btn-secondary" data-result="cancel">${escapeHtml(cancelText)}</button>
                <button class="btn ${danger ? 'btn-danger' : 'btn-primary'}" data-result="confirm">${escapeHtml(confirmText)}</button>
            </div>
        `, { title, onClose: () => resolve(false) }).element.addEventListener('click', (e) => {
            const btn = e.target.closest('[data-result]');
            if (btn) {
                closeModal();
                resolve(btn.dataset.result === 'confirm');
            }
        });
    });
}

export function promptModal(message, defaultValue = '', options = {}) {
    const { title = 'Input', placeholder = '', inputType = 'text' } = options;
    
    return new Promise((resolve) => {
        openModal(`
            <p>${escapeHtml(message)}</p>
            <input type="${inputType}" class="input" value="${escapeHtml(defaultValue)}" placeholder="${escapeHtml(placeholder)}" autofocus>
            <div class="modal-footer">
                <button class="btn btn-secondary" data-result="cancel">Cancel</button>
                <button class="btn btn-primary" data-result="confirm">OK</button>
            </div>
        `, { title }).element.addEventListener('click', (e) => {
            const btn = e.target.closest('[data-result]');
            if (btn) {
                const input = currentModal.querySelector('input');
                closeModal();
                resolve(btn.dataset.result === 'confirm' ? input.value : null);
            }
        });
    });
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}
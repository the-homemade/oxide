// Oxide Browser — AI Side Panel (NVIDIA NIM)

import { state, showToast } from './app.js';

let currentRequestId = 0;
let abortController = null;

export function initializeAI() {
    // AI toggle button
    const aiToggle = document.getElementById('ai-toggle');
    aiToggle?.addEventListener('click', () => {
        import('./app.js').then(({ toggleAIPanel }) => toggleAIPanel());
    });
    
    // Close AI panel
    const aiClose = document.getElementById('ai-close');
    aiClose?.addEventListener('click', () => {
        import('./app.js').then(({ toggleAIPanel }) => toggleAIPanel());
    });
    
    // Quick actions
    document.getElementById('ai-quick-actions')?.addEventListener('click', (e) => {
        const action = e.target.closest('.quick-action')?.dataset.action;
        if (action) handleQuickAction(action);
    });
    
    // Chat input form
    const aiInputForm = document.getElementById('ai-input-form');
    aiInputForm?.addEventListener('submit', (e) => {
        e.preventDefault();
        sendMessage();
    });
    
    // Auto-resize textarea
    const aiInput = document.getElementById('ai-input');
    aiInput?.addEventListener('input', () => {
        aiInput.style.height = 'auto';
        aiInput.style.height = Math.min(aiInput.scrollHeight, 120) + 'px';
    });
    
    // Enter to send, Shift+Enter for newline
    aiInput?.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' && !e.shiftKey) {
            e.preventDefault();
            sendMessage();
        }
    });
    
    // Load model name from config
    if (state.config?.ai?.model) {
        const modelNameEl = document.getElementById('ai-model-name');
        if (modelNameEl) modelNameEl.textContent = state.config.ai.model;
    }
}

function handleQuickAction(action) {
    const tabId = state.activeTabId;
    if (!tabId) {
        showToast('No active tab', 'warning');
        return;
    }
    
    let prompt = '';
    switch (action) {
        case 'summarize':
            prompt = 'Summarize this page in 3-5 bullet points.';
            break;
        case 'explain':
            prompt = 'Explain the selected text in simple terms.';
            break;
        case 'translate':
            prompt = 'Translate the selected text or page to English.';
            break;
    }
    
    // Get page text or selection
    getPageContent(tabId, action).then(content => {
        if (content) {
            const fullPrompt = `${prompt}\n\n--- Page Content ---\n${content}`;
            sendUserMessage(fullPrompt);
        }
    }).catch(() => {
        showToast('Could not read page content', 'danger');
    });
}

async function getPageContent(tabId, action) {
    try {
        if (window.oxide?.tabs?.getPageText) {
            return await window.oxide.tabs.getPageText(tabId);
        }
    } catch (e) {
        console.warn('Failed to get page text:', e);
    }
    return null;
}

function sendMessage() {
    const input = document.getElementById('ai-input');
    if (!input) return;
    
    const text = input.value.trim();
    if (!text) return;
    
    input.value = '';
    input.style.height = 'auto';
    
    sendUserMessage(text);
}

function sendUserMessage(text) {
    // Add user message to chat
    const requestId = 'req-' + Date.now() + '-' + Math.random().toString(36).slice(2);
    currentRequestId = requestId;
    
    addMessageToChat('user', text);
    
    // Show typing indicator
    const assistantId = addMessageToChat('assistant', '', true);
    
    // Send to Rust
    if (window.oxide?.ai?.chat) {
        const config = state.config?.ai || {};
        window.oxide.ai.chat({
            request_id: requestId,
            message: text,
            model: config.model || 'meta/llama-3.3-70b-instruct',
            endpoint: config.endpoint || 'https://integrate.api.nvidia.com/v1',
            system_prompt: config.system_prompt || '',
            stream: true,
        }).catch(err => {
            showAIError(requestId, err.message);
        });
    }
    
    // Focus input
    document.getElementById('ai-input')?.focus();
}

function addMessageToChat(role, content, isStreaming = false) {
    const chat = document.getElementById('ai-chat');
    if (!chat) return;
    
    // Remove welcome message if present
    const welcome = chat.querySelector('.ai-welcome');
    if (welcome) welcome.remove();
    
    const messageEl = document.createElement('div');
    messageEl.className = `chat-message ${role}`;
    messageEl.dataset.requestId = currentRequestId;
    
    const avatar = role === 'user' ? '👤' : '🤖';
    const avatarBg = role === 'user' ? 'var(--accent)' : 'var(--surface-2)';
    const avatarColor = role === 'user' ? 'var(--deep)' : 'var(--accent)';
    
    messageEl.innerHTML = `
        <div class="message-avatar" style="background: ${avatarBg}; color: ${avatarColor};">${avatar}</div>
        <div class="message-bubble${isStreaming ? ' streaming' : ''}" ${isStreaming ? `data-request-id="${currentRequestId}"` : ''}>${escapeHtml(content)}${isStreaming ? '<span class="streaming-cursor"></span>' : ''}</div>
    `;
    
    chat.appendChild(messageEl);
    chat.scrollTop = chat.scrollHeight;
    
    return currentRequestId;
}

export function appendAIResponse(requestId, delta, done) {
    if (requestId !== currentRequestId) return;
    
    const bubble = document.querySelector(`.message-bubble[data-request-id="${requestId}"]`);
    if (bubble) {
        bubble.textContent += delta;
        bubble.parentElement.parentElement.scrollTop = bubble.parentElement.parentElement.scrollHeight;
    }
    
    if (done) {
        const streamingBubble = document.querySelector(`.message-bubble.streaming[data-request-id="${requestId}"]`);
        if (streamingBubble) {
            streamingBubble.classList.remove('streaming');
            const cursor = streamingBubble.querySelector('.streaming-cursor');
            if (cursor) cursor.remove();
        }
    }
}

export function showAIError(requestId, error) {
    if (requestId !== currentRequestId) return;
    
    const bubble = document.querySelector(`.message-bubble[data-request-id="${requestId}"]`);
    if (bubble) {
        bubble.innerHTML = `<span style="color: var(--danger);">Error: ${escapeHtml(error)}</span>`;
        bubble.classList.remove('streaming');
        const cursor = bubble.querySelector('.streaming-cursor');
        if (cursor) cursor.remove();
    }
    
    showToast('AI error: ' + error, 'danger');
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}
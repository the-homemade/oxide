// Oxide Browser — AI Side Panel

import { state, showToast, getActiveTabId } from './app.js';

const elements = {
    panel: null,
    chat: null,
    input: null,
    sendBtn: null,
    attachBtn: null,
    quickActions: null,
    modelSelect: null,
    closeBtn: null,
    agentStatus: null,
    agentSteps: null,
    agentPause: null,
    agentStop: null,
};

let currentRequestId = null;
let agentRequestId = null;
let includePageContext = false;

export function initializeAI() {
    elements.panel = document.getElementById('ai-panel');
    elements.chat = document.getElementById('ai-chat');
    elements.input = document.getElementById('ai-input');
    elements.sendBtn = document.getElementById('ai-send');
    elements.attachBtn = document.getElementById('ai-attach');
    elements.quickActions = document.getElementById('ai-quick-actions');
    elements.modelSelect = document.getElementById('ai-model-select');
    elements.closeBtn = document.getElementById('ai-close');
    elements.agentStatus = document.getElementById('ai-agent-status');
    elements.agentSteps = document.getElementById('agent-steps');
    elements.agentPause = document.getElementById('agent-pause');
    elements.agentStop = document.getElementById('agent-stop');
    
    if (!elements.panel) return;
    
    // Toggle panel
    document.addEventListener('keydown', (e) => {
        if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key === 'A') {
            e.preventDefault();
            toggleAIPanel();
        }
    });
    
    // Input form
    const form = document.getElementById('ai-input-form');
    form?.addEventListener('submit', (e) => {
        e.preventDefault();
        sendMessage();
    });
    
    // Auto-resize textarea
    elements.input?.addEventListener('input', autoResizeTextarea);
    
    // Send button
    elements.sendBtn?.addEventListener('click', sendMessage);
    
    // Attach page context
    elements.attachBtn?.addEventListener('click', togglePageContext);
    
    // Quick actions
    elements.quickActions?.addEventListener('click', (e) => {
        const action = e.target.closest('[data-action]');
        if (action) runQuickAction(action.dataset.action);
    });
    
    // Close button
    elements.closeBtn?.addEventListener('click', closeAIPanel);
    
    // Agent controls
    elements.agentPause?.addEventListener('click', pauseAgent);
    elements.agentStop?.addEventListener('click', stopAgent);
    
    // Listen for AI events
    if (window.oxide?.on) {
        window.oxide.on('ai:token', handleAIToken);
        window.oxide.on('ai:chat_completed', handleAICompleted);
        window.oxide.on('ai:error', handleAIError);
        window.oxide.on('agent:step_started', handleAgentStepStarted);
        window.oxide.on('agent:step_completed', handleAgentStepCompleted);
        window.oxide.on('agent:step_failed', handleAgentStepFailed);
        window.oxide.on('agent:step_awaiting_confirmation', handleAgentAwaitingConfirmation);
        window.oxide.on('agent:paused', handleAgentPaused);
        window.oxide.on('agent:resumed', handleAgentResumed);
        window.oxide.on('agent:stopped', handleAgentStopped);
        window.oxide.on('agent:completed', handleAgentCompleted);
    }
}

export function toggleAIPanel() {
    state.aiPanelOpen = !state.aiPanelOpen;
    elements.panel.classList.toggle('open', state.aiPanelOpen);
    
    if (state.aiPanelOpen) {
        elements.input?.focus();
    }
}

export function closeAIPanel() {
    state.aiPanelOpen = false;
    elements.panel.classList.remove('open');
}

function autoResizeTextarea() {
    elements.input.style.height = 'auto';
    elements.input.style.height = Math.min(elements.input.scrollHeight, 160) + 'px';
}

async function sendMessage() {
    const message = elements.input.value.trim();
    if (!message) return;
    
    const tabId = getActiveTabId();
    
    // Add user message to chat
    addMessage('user', message);
    elements.input.value = '';
    autoResizeTextarea();
    
    // Show typing indicator
    const assistantMsg = addMessage('assistant', '', true);
    
    try {
        const request = {
            messages: getChatMessages(),
            model: state.config?.ai?.model || 'meta/llama-3.3-70b-instruct',
            temperature: state.config?.ai?.temperature || 0.7,
            max_tokens: state.config?.ai?.max_tokens || 4096,
            stream: true,
            system_prompt: state.config?.ai?.system_prompt,
            page_context: includePageContext && tabId ? await getPageContext(tabId) : undefined,
        };
        
        currentRequestId = crypto.randomUUID();
        
        if (window.oxide?.ai?.chat) {
            await window.oxide.ai.chat({ request });
        }
    } catch (e) {
        showToast('Failed to send message: ' + e.message, 'danger');
        assistantMsg.remove();
    }
}

function getChatMessages() {
    const messages = [];
    elements.chat.querySelectorAll('.ai-message').forEach(el => {
        if (el.classList.contains('user')) {
            messages.push({ role: 'user', content: el.querySelector('.ai-message-text').textContent });
        } else if (el.classList.contains('assistant')) {
            messages.push({ role: 'assistant', content: el.querySelector('.ai-message-text').textContent });
        }
    });
    return messages;
}

async function getPageContext(tabId) {
    try {
        if (window.oxide?.scripts?.getPageText) {
            return await window.oxide.scripts.getPageText(tabId);
        }
    } catch (e) {
        console.warn('Failed to get page context:', e);
    }
    return '';
}

function addMessage(role, content, streaming = false) {
    const welcome = elements.chat.querySelector('.ai-welcome');
    if (welcome) welcome.remove();
    
    const div = document.createElement('div');
    div.className = `ai-message ${role} ${streaming ? 'streaming' : ''}`;
    div.innerHTML = `
        <div class="ai-message-avatar">
            ${role === 'user' 
                ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M20 21v-2a4 4 0 0 0-4-4H8a4 4 0 0 0-4 4v2"></path><circle cx="12" cy="7" r="4"></circle>' 
                : '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="12 2 22 8.5 22 15.5 12 22 2 15.5 2 8.5 12 2"></polygon><path d="M12 22V12"></path><path d="M22 13H12"></path><path d="M12 8H2"></path>'}
        </div>
        <div class="ai-message-content">
            <div class="ai-message-text">${escapeHtml(content)}</div>
        </div>
    `;
    
    elements.chat.appendChild(div);
    elements.chat.scrollTop = elements.chat.scrollHeight;
    
    return div;
}

function handleAIToken({ request_id, delta, done }) {
    if (request_id !== currentRequestId) return;
    
    const streamingMsg = elements.chat.querySelector('.ai-message.streaming');
    if (streamingMsg) {
        const textEl = streamingMsg.querySelector('.ai-message-text');
        textEl.textContent += delta;
        elements.chat.scrollTop = elements.chat.scrollHeight;
    }
    
    if (done) {
        const streamingMsg = elements.chat.querySelector('.ai-message.streaming');
        if (streamingMsg) {
            streamingMsg.classList.remove('streaming');
        }
        currentRequestId = null;
    }
}

function handleAICompleted({ request_id, response }) {
    if (request_id !== currentRequestId) return;
    currentRequestId = null;
}

function handleAIError({ request_id, error }) {
    if (request_id !== currentRequestId) return;
    
    const streamingMsg = elements.chat.querySelector('.ai-message.streaming');
    if (streamingMsg) {
        streamingMsg.remove();
    }
    
    addMessage('assistant', `Error: ${error}`);
    currentRequestId = null;
    showToast('AI error: ' + error, 'danger');
}

function togglePageContext() {
    includePageContext = !includePageContext;
    elements.attachBtn.classList.toggle('active', includePageContext);
}

async function runQuickAction(actionId) {
    const action = state.config?.ai?.quick_actions?.find(a => a.id === actionId);
    if (!action) return;
    
    const tabId = getActiveTabId();
    if (!tabId) {
        showToast('No active tab', 'warning');
        return;
    }
    
    if (window.oxide?.ai?.quickAction) {
        await window.oxide.ai.quickAction(actionId, tabId);
    }
}

function renderQuickActions() {
    if (!elements.quickActions) return;
    
    const actions = state.config?.ai?.quick_actions || [];
    elements.quickActions.innerHTML = actions.map(action => `
        <button class="ai-quick-action" data-action="${action.id}" aria-label="${action.name}">
            <span class="ai-quick-action-icon">${action.icon}</span>
            <span>${action.name}</span>
        </button>
    `).join('');
}

// Agent handling
function handleAgentStepStarted({ request_id, step }) {
    agentRequestId = request_id;
    elements.agentStatus.hidden = false;
    addAgentStep(step);
}

function handleAgentStepCompleted({ request_id, step_id, result }) {
    if (request_id !== agentRequestId) return;
    updateAgentStep(step_id, 'completed', result);
}

function handleAgentStepFailed({ request_id, step_id, error }) {
    if (request_id !== agentRequestId) return;
    updateAgentStep(step_id, 'failed', null, error);
}

function handleAgentAwaitingConfirmation({ request_id, step }) {
    if (request_id !== agentRequestId) return;
    addAgentStep(step);
}

function handleAgentPaused({ request_id }) {
    if (request_id !== agentRequestId) return;
    // Update UI
}

function handleAgentResumed({ request_id }) {
    if (request_id !== agentRequestId) return;
}

function handleAgentStopped({ request_id, reason }) {
    if (request_id !== agentRequestId) return;
    agentRequestId = null;
    elements.agentStatus.hidden = true;
    elements.agentSteps.innerHTML = '';
    showToast('Agent stopped: ' + reason, 'info');
}

function handleAgentCompleted({ request_id }) {
    if (request_id !== agentRequestId) return;
    agentRequestId = null;
    showToast('Agent task completed', 'success');
}

function addAgentStep(step) {
    const div = document.createElement('div');
    div.className = `agent-step ${step.status}`;
    div.dataset.stepId = step.id;
    div.innerHTML = `
        <div class="agent-step-icon">
            ${getActionIcon(step.action.type)}
        </div>
        <div class="agent-step-text">${formatAction(step.action)}</div>
    `;
    elements.agentSteps.appendChild(div);
    elements.agentSteps.scrollTop = elements.agentSteps.scrollHeight;
}

function updateAgentStep(stepId, status, result, error) {
    const stepEl = elements.agentSteps.querySelector(`[data-step-id="${stepId}"]`);
    if (stepEl) {
        stepEl.className = `agent-step ${status}`;
        if (result) {
            stepEl.querySelector('.agent-step-text').textContent += ` → ${JSON.stringify(result).slice(0, 100)}`;
        }
        if (error) {
            stepEl.querySelector('.agent-step-text').textContent += ` → Error: ${error}`;
        }
    }
}

function pauseAgent() {
    if (agentRequestId && window.oxide?.agent?.pause) {
        window.oxide.agent.pause(agentRequestId).catch(console.error);
    }
}

function stopAgent() {
    if (agentRequestId && window.oxide?.agent?.stop) {
        window.oxide.agent.stop(agentRequestId).catch(console.error);
    }
}

function getActionIcon(type) {
    const icons = {
        navigate: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path><polyline points="15 3 21 3 21 9"></polyline><line x1="10" y1="14" x2="21" y2="3"></line></svg>',
        click: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 2L2 7l10 5 10-5-10-5z"></path><path d="M2 17l10 5 10-5"></path><path d="M2 12l10 5 10-5"></path></svg>',
        type: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="4 7 4 4 20 4 20 7"></polyline><line x1="9" y1="20" x2="15" y2="20"></line><line x1="12" y1="4" x2="12" y2="20"></line></svg>',
        scroll: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 2v20M17 7l-5 5-5-5"></path></svg>',
        wait: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"></circle><path d="M12 6v6l4 2"></path></svg>',
        extract_text: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline><line x1="16" y1="13" x2="8" y2="13"></line><line x1="16" y1="17" x2="8" y2="17"></line><polyline points="10 9 9 9 8 9"></polyline></svg>',
        extract_html: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline></svg>',
        execute_script: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="16 18 22 12 16 6"></polyline><polyline points="8 6 2 12 8 18"></polyline></svg>',
        new_tab: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="12" y1="5" x2="12" y2="19"></line><line x1="5" y1="12" x2="19" y2="12"></line></svg>',
        close_tab: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>',
        switch_tab: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 2L2 7l10 5 10-5-10-5z"></path><path d="M2 17l10 5 10-5"></path><path d="M2 12l10 5 10-5"></path></svg>',
        screenshot: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"></path><circle cx="12" cy="12" r="4"></path></svg>',
        form_fill: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"></path><polyline points="7 10 12 15 17 10"></polyline><line x1="12" y1="15" x2="12" y2="3"></line></svg>',
        submit: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="22" y1="2" x2="11" y2="13"></line><polygon points="22 2 15 22 11 13 2 9 22 2"></polygon></svg>',
        purchase: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="7" width="20" height="14" rx="2"></rect><path d="M12 2v20M17 7l-5 5 5 5"></path></svg>',
        login: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M15 3h4a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-4"></path><polyline points="10 17 15 12 10 7"></path><line x1="15" y1="12" x2="3" y2="12"></line></svg>',
    };
    return icons[type] || '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="10"></circle></svg>';
}

function formatAction(action) {
    switch (action.type) {
        case 'navigate': return `Navigate to ${action.url}`;
        case 'click': return `Click "${action.selector}"`;
        case 'type': return `Type "${action.text}" into "${action.selector}"${action.submit ? ' and submit' : ''}`;
        case 'scroll': return `Scroll ${action.direction} by ${action.amount}%`;
        case 'wait': return `Wait ${action.ms}ms${action.condition ? ` until ${action.condition}` : ''}`;
        case 'extract_text': return `Extract text${action.selector ? ` from "${action.selector}"` : ' from page'}`;
        case 'extract_html': return `Extract HTML${action.selector ? ` from "${action.selector}"` : ' from page'}`;
        case 'execute_script': return `Execute script`;
        case 'new_tab': return `New tab${action.url ? ` (${action.url})` : ''}`;
        case 'close_tab': return `Close tab`;
        case 'switch_tab': return `Switch to tab`;
        case 'screenshot': return `Take screenshot`;
        case 'form_fill': return `Fill form`;
        case 'submit': return `Submit form`;
        case 'purchase': return `Complete purchase`;
        case 'login': return `Log in`;
        default: return action.type;
    }
}

function escapeHtml(text) {
    const div = document.createElement('div');
    div.textContent = text;
    return div.innerHTML;
}

function showToast(message, type = 'info') {
    import('./toasts.js').then(({ showToast: toast }) => toast(message, type));
}
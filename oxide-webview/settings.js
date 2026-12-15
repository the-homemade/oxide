// Oxide Browser — Settings Page (oxide://settings)

export function initializeSettings() {
    // Handle navigation to settings page
    if (window.oxide?.on) {
        window.oxide.on('nav:finished', ({ url }) => {
            if (url === 'oxide://settings') {
                loadSettingsPage();
            }
        });
    }
    
    // Settings nav clicks
    document.addEventListener('click', (e) => {
        const navItem = e.target.closest('.settings-nav-item');
        if (navItem) {
            const section = navItem.dataset.section;
            showSettingsSection(section);
        }
    });
}

export function loadSettingsPage() {
    const webviewContainer = document.getElementById('webview-container');
    if (!webviewContainer) return;
    
    const frame = document.getElementById('page-frame');
    if (frame) {
        frame.src = getSettingsPageDataUrl();
    }
}

function getSettingsPageDataUrl() {
    const html = generateSettingsPage();
    return 'data:text/html;charset=utf-8,' + encodeURIComponent(html);
}

function generateSettingsPage() {
    const config = state.config || getDefaultConfig();
    
    return `<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Settings</title>
    <style>
        * { margin: 0; padding: 0; box-sizing: border-box; }
        :root {
            --bg: #1E1510; --surface: #2A1D14; --surface-2: #3A2A1D;
            --deep: #150E0A; --border: #54402E; --text: #F4E8D8;
            --muted: #BFA98F; --text-dim: #8B7355; --accent: #EE8434;
            --accent-2: #D4A24C; --olive: #8FA84B; --danger: #EF4444;
            --font-ui: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
            --font-heading: 'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif;
            --radius: 8px; --radius-lg: 12px; --radius-full: 9999px;
            --space-1: 4px; --space-2: 8px; --space-3: 12px; --space-4: 16px;
            --space-5: 20px; --space-6: 24px; --space-8: 32px;
            --transition: 150ms ease;
        }
        @font-face { font-family: 'Space Grotesk'; src: url('fonts/SpaceGrotesk-VariableFont_wght.ttf') format('truetype'); font-weight: 400 700; font-display: swap; }
        @font-face { font-family: 'Inter'; src: url('fonts/Inter-VariableFont_wght.ttf') format('truetype'); font-weight: 100 900; font-display: swap; }
        body { font-family: var(--font-ui); background: var(--bg); color: var(--text); min-height: 100vh; padding: var(--space-6) var(--space-8); }
        .settings-page { max-width: 900px; margin: 0 auto; }
        .settings-layout { display: grid; grid-template-columns: 220px 1fr; gap: var(--space-8); }
        .settings-nav { display: flex; flex-direction: column; gap: var(--space-1); }
        .settings-nav-item { padding: var(--space-3) var(--space-4); font-size: 13px; font-weight: 500; color: var(--muted); background: transparent; border: none; border-radius: var(--radius); text-align: left; cursor: pointer; transition: background var(--transition), color var(--transition); }
        .settings-nav-item:hover { background: var(--surface); color: var(--text); }
        .settings-nav-item.active { background: var(--accent-muted); color: var(--accent); }
        .settings-section { display: none; animation: fade-in 200ms ease-out; }
        .settings-section.active { display: block; }
        @keyframes fade-in { from { opacity: 0; transform: translateY(10px); } to { opacity: 1; transform: translateY(0); } }
        .settings-section h2 { font-family: var(--font-heading); font-size: 20px; font-weight: 700; color: var(--text); margin-bottom: var(--space-2); }
        .section-desc { color: var(--muted); margin-bottom: var(--space-6); font-size: 13px; }
        .settings-card { background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius-lg); padding: var(--space-5); margin-bottom: var(--space-4); }
        .settings-card h3 { font-family: var(--font-heading); font-size: 14px; font-weight: 700; color: var(--text); margin-bottom: var(--space-4); }
        .settings-row { display: flex; align-items: center; justify-content: space-between; gap: var(--space-4); padding: var(--space-3) 0; border-bottom: 1px solid var(--border); }
        .settings-row:last-child { border-bottom: none; }
        .settings-label { display: flex; flex-direction: column; gap: 4px; }
        .settings-label span { font-size: 13px; font-weight: 500; color: var(--text); }
        .settings-label small { font-size: 11px; color: var(--text-dim); }
        .switch { position: relative; width: 44px; height: 24px; flex-shrink: 0; }
        .switch input { opacity: 0; width: 0; height: 0; }
        .switch-slider { position: absolute; inset: 0; background: var(--border); border-radius: var(--radius-full); transition: background var(--transition); cursor: pointer; }
        .switch-slider::before { content: ''; position: absolute; width: 20px; height: 20px; left: 2px; top: 2px; background: var(--text); border-radius: 50%; transition: transform var(--transition); box-shadow: 0 1px 3px rgba(0,0,0,0.3); }
        .switch input:checked + .switch-slider { background: var(--accent); }
        .switch input:checked + .switch-slider::before { transform: translateX(20px); }
        .switch input:focus-visible + .switch-slider { outline: 2px solid var(--accent); outline-offset: 2px; }
        .segmented { display: flex; background: var(--deep); border: 1px solid var(--border); border-radius: var(--radius); overflow: hidden; }
        .segmented input { display: none; }
        .segmented label { padding: var(--space-2) var(--space-4); font-size: 12px; font-weight: 500; color: var(--muted); cursor: pointer; transition: background var(--transition), color var(--transition); border-right: 1px solid var(--border); }
        .segmented label:last-child { border-right: none; }
        .segmented input:checked + label { background: var(--surface); color: var(--accent); }
        .text-field { width: 280px; padding: var(--space-2) var(--space-3); font-size: 13px; background: var(--deep); border: 1px solid var(--border); border-radius: var(--radius); color: var(--text); outline: none; transition: border-color var(--transition), box-shadow var(--transition); }
        .text-field:focus { border-color: var(--accent); box-shadow: 0 0 0 3px #EE843420; }
        .key-input-wrapper { position: relative; display: flex; gap: var(--space-2); }
        .key-input-wrapper .text-field { flex: 1; }
        .toggle-key { width: 44px; height: 44px; display: flex; align-items: center; justify-content: center; background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius); color: var(--muted); transition: background var(--transition), color var(--transition); }
        .toggle-key:hover { background: var(--surface-2); color: var(--text); }
        .accent-presets { display: flex; gap: var(--space-2); flex-wrap: wrap; }
        .accent-preset { width: 36px; height: 36px; border-radius: var(--radius); border: 3px solid transparent; cursor: pointer; transition: transform var(--transition), border-color var(--transition); }
        .accent-preset:hover { transform: scale(1.1); }
        .accent-preset.active { border-color: var(--text); }
        .shortcut-row { display: flex; align-items: center; justify-content: space-between; padding: var(--space-2) 0; font-size: 13px; border-bottom: 1px solid var(--border); }
        .shortcut-row:last-child { border-bottom: none; }
        .shortcut-keys { display: flex; gap: 4px; font-family: var(--font-mono); font-size: 11px; color: var(--muted); }
        .kbd { padding: 2px 6px; background: var(--deep); border: 1px solid var(--border); border-radius: 4px; }
    </style>
</head>
<body>
    <div class="settings-page">
        <div class="settings-layout">
            <nav class="settings-nav" role="navigation" aria-label="Settings sections">
                <button class="settings-nav-item active" data-section="general">General</button>
                <button class="settings-nav-item" data-section="appearance">Appearance</button>
                <button class="settings-nav-item" data-section="privacy">Privacy</button>
                <button class="settings-nav-item" data-section="ai">AI Assistant</button>
                <button class="settings-nav-item" data-section="shortcuts">Shortcuts</button>
            </nav>
            <div class="settings-content">
                <section class="settings-section active" id="section-general">
                    <h2>General</h2>
                    <p class="section-desc">Startup, search, and basic browser behavior.</p>
                    <div class="settings-card">
                        <h3>Startup</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>On startup</span>
                                <small>What to open when Oxide starts</small>
                            </div>
                            <div class="segmented" role="radiogroup">
                                <input type="radio" name="startup" id="startup-newtab" value="newtab" ${config.startup === 'newtab' ? 'checked' : ''}>
                                <label for="startup-newtab">New Tab page</label>
                                <input type="radio" name="startup" id="startup-restore" value="restore" ${config.startup === 'restore' ? 'checked' : ''}>
                                <label for="startup-restore">Continue where I left off</label>
                            </div>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>Search Engine</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Default search engine</span>
                                <small>Used for address bar searches</small>
                            </div>
                            <div class="segmented" role="radiogroup">
                                ${config.search?.engines?.map((e, i) => `
                                    <input type="radio" name="search-engine" id="engine-${e.id}" value="${e.id}" ${config.search.default_engine === e.id ? 'checked' : ''}>
                                    <label for="engine-${e.id}">${e.name}</label>
                                `).join('') || ''}
                            </div>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>Bookmarks Bar</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Show bookmarks bar</span>
                                <small>Shows below the address bar</small>
                            </div>
                            <label class="switch">
                                <input type="checkbox" id="bookmarks-bar-toggle" ${config.toolbar?.bookmarks_bar_visible ? 'checked' : ''}>
                                <span class="switch-slider"></span>
                            </label>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>Zoom</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Default zoom</span>
                                <small>Page zoom level</small>
                            </div>
                            <select class="text-field" style="width: auto;" id="default-zoom">
                                <option value="0.75" ${config.default_zoom === 0.75 ? 'selected' : ''}>75%</option>
                                <option value="0.9" ${config.default_zoom === 0.9 ? 'selected' : ''}>90%</option>
                                <option value="1.0" ${config.default_zoom === 1.0 ? 'selected' : ''}>100%</option>
                                <option value="1.1" ${config.default_zoom === 1.1 ? 'selected' : ''}>110%</option>
                                <option value="1.25" ${config.default_zoom === 1.25 ? 'selected' : ''}>125%</option>
                                <option value="1.5" ${config.default_zoom === 1.5 ? 'selected' : ''}>150%</option>
                            </select>
                        </div>
                    </div>
                </section>
                
                <section class="settings-section" id="section-appearance">
                    <h2>Appearance</h2>
                    <p class="section-desc">Theme and color customization.</p>
                    <div class="settings-card">
                        <h3>Theme</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Theme</span>
                                <small>Autumn is the default theme</small>
                            </div>
                            <div class="segmented">
                                <input type="radio" name="theme" id="theme-autumn" value="autumn" checked>
                                <label for="theme-autumn">Autumn (Dark)</label>
                            </div>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>Accent Color</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Accent color</span>
                                <small>Used for buttons, links, and highlights</small>
                            </div>
                            <div class="accent-presets" role="radiogroup">
                                <button class="accent-preset" style="background: #EE8434;" data-color="#EE8434" role="radio" aria-label="Pumpkin (default)"></button>
                                <button class="accent-preset" style="background: #D4A24C;" data-color="#D4A24C" role="radio" aria-label="Mustard"></button>
                                <button class="accent-preset" style="background: #8FA84B;" data-color="#8FA84B" role="radio" aria-label="Olive"></button>
                                <button class="accent-preset" style="background: #3B82F6;" data-color="#3B82F6" role="radio" aria-label="Blue"></button>
                                <button class="accent-preset" style="background: #EF4444;" data-color="#EF4444" role="radio" aria-label="Red"></button>
                                <button class="accent-preset" style="background: #EC4899;" data-color="#EC4899" role="radio" aria-label="Pink"></button>
                            </div>
                        </div>
                    </div>
                </section>
                
                <section class="settings-section" id="section-privacy">
                    <h2>Privacy</h2>
                    <p class="section-desc">Ad blocking, data clearing, and security.</p>
                    <div class="settings-card">
                        <h3>Ad Blocker</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Block ads and trackers</span>
                                <small>Uses EasyList and EasyPrivacy lists</small>
                            </div>
                            <label class="switch">
                                <input type="checkbox" id="adblock-enabled" checked>
                                <span class="switch-slider"></span>
                            </label>
                        </div>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Allowlist</span>
                                <small>Manage sites where ads are allowed</small>
                            </div>
                            <button class="btn btn-secondary" style="padding: var(--space-1) var(--space-3); font-size: 12px;">Manage Allowlist</button>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>Clear Browsing Data</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Clear history, cookies, and cache</span>
                                <small>Cannot be undone</small>
                            </div>
                            <button class="btn btn-danger" id="clear-data-btn">Clear Data</button>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>HTTPS-Only Mode</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Upgrade connections to HTTPS</span>
                                <small>Warn when HTTPS is not available</small>
                            </div>
                            <label class="switch">
                                <input type="checkbox" id="https-only">
                                <span class="switch-slider"></span>
                            </label>
                        </div>
                    </div>
                </section>
                
                <section class="settings-section" id="section-ai">
                    <h2>AI Assistant</h2>
                    <p class="section-desc">Configure the AI side panel (NVIDIA NIM).</p>
                    <div class="settings-card">
                        <h3>Connection</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>API Endpoint</span>
                                <small>OpenAI-compatible endpoint</small>
                            </div>
                            <input type="url" class="text-field" id="ai-endpoint" value="${config.ai?.endpoint || 'https://integrate.api.nvidia.com/v1'}" placeholder="https://...">
                        </div>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>Model</span>
                                <small>Model identifier</small>
                            </div>
                            <input type="text" class="text-field" id="ai-model" value="${config.ai?.model || 'meta/llama-3.3-70b-instruct'}" placeholder="meta/llama-3.3-70b-instruct">
                        </div>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>System Prompt</span>
                                <small>Instructions for the AI</small>
                            </div>
                            <textarea class="text-field" id="ai-system-prompt" rows="3" style="resize: vertical; min-height: 80px;">${config.ai?.system_prompt || 'You are a helpful AI assistant integrated into the Oxide browser.'}</textarea>
                        </div>
                    </div>
                    <div class="settings-card">
                        <h3>API Key</h3>
                        <div class="settings-row">
                            <div class="settings-label">
                                <span>API Key</span>
                                <small>Stored securely in OS keychain</small>
                            </div>
                            <div class="key-input-wrapper">
                                <input type="password" class="text-field" id="ai-api-key" placeholder="Enter API key..." value="">
                                <button class="toggle-key" id="toggle-api-key" aria-label="Show/hide key">
                                    <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                                        <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"></path>
                                        <circle cx="12" cy="12" r="3"></circle>
                                    </svg>
                                </button>
                            </div>
                        </div>
                    </div>
                </section>
                
                <section class="settings-section" id="section-shortcuts">
                    <h2>Keyboard Shortcuts</h2>
                    <p class="section-desc">All keyboard shortcuts. Customization coming soon.</p>
                    <div class="settings-card">
                        ${[
                            ['New Tab', 'Ctrl+T'],
                            ['Close Tab', 'Ctrl+W'],
                            ['Reopen Closed Tab', 'Ctrl+Shift+T'],
                            ['Next Tab', 'Ctrl+Tab'],
                            ['Previous Tab', 'Ctrl+Shift+Tab'],
                            ['Tab 1-9', 'Ctrl+1..9'],
                            ['Focus Address Bar', 'Ctrl+L'],
                            ['Find in Page', 'Ctrl+F'],
                            ['Downloads', 'Ctrl+J'],
                            ['History', 'Ctrl+H'],
                            ['Bookmarks', 'Ctrl+Shift+B'],
                            ['Toggle Bookmarks Bar', 'Ctrl+Shift+B'],
                            ['Toggle AI Panel', 'Ctrl+Shift+A'],
                            ['Reload', 'F5'],
                            ['Force Reload', 'Ctrl+F5'],
                            ['Stop Loading', 'Escape'],
                            ['Zoom In', 'Ctrl++'],
                            ['Zoom Out', 'Ctrl+-'],
                            ['Reset Zoom', 'Ctrl+0'],
                            ['Toggle Fullscreen', 'F11'],
                            ['Developer Tools', 'F12'],
                        ].map(([action, keys]) => `
                            <div class="shortcut-row">
                                <span>${action}</span>
                                <div class="shortcut-keys">${keys.split('+').map(k => `<kbd class="kbd">${k}</kbd>`).join(' + ')}</div>
                            </div>
                        `).join('')}
                    </div>
                </section>
            </div>
        </div>
    </div>
    
    <script>
        // Settings page interactivity
        document.querySelectorAll('.settings-nav-item').forEach(item => {
            item.addEventListener('click', () => {
                document.querySelectorAll('.settings-nav-item').forEach(i => i.classList.remove('active'));
                item.classList.add('active');
                document.querySelectorAll('.settings-section').forEach(s => s.classList.remove('active'));
                document.getElementById('section-' + item.dataset.section).classList.add('active');
            });
        });
        
        // Toggle API key visibility
        document.getElementById('toggle-api-key')?.addEventListener('click', () => {
            const input = document.getElementById('ai-api-key');
            const icon = document.querySelector('#toggle-api-key svg');
            if (input.type === 'password') {
                input.type = 'text';
                icon.innerHTML = '<path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19m-6.72-1.07a3 3 0 1 1-4.24-4.24"></path><line x1="1" y1="1" x2="23" y2="23"></line>';
            } else {
                input.type = 'password';
                icon.innerHTML = '<path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"></path><circle cx="12" cy="12" r="3"></circle>';
            }
        });
        
        // Accent preset selection
        document.querySelectorAll('.accent-preset').forEach(btn => {
            btn.addEventListener('click', () => {
                document.querySelectorAll('.accent-preset').forEach(b => b.classList.remove('active'));
                btn.classList.add('active');
            });
        });
        
        // Save settings (would send to Rust)
        function saveSettings() {
            // Collect all settings and send to Rust
            console.log('Save settings');
        }
        
        // Auto-save on change
        document.querySelectorAll('input, select, textarea').forEach(el => {
            el.addEventListener('change', saveSettings);
        });
    </script>
</body>
</html>`;
}

function getDefaultConfig() {
    return {
        startup: 'newtab',
        default_zoom: 1.0,
        toolbar: { bookmarks_bar_visible: false },
        search: {
            default_engine: 'duckduckgo',
            engines: [
                { id: 'duckduckgo', name: 'DuckDuckGo' },
                { id: 'google', name: 'Google' },
                { id: 'bing', name: 'Bing' },
            ],
        },
        ai: {
            endpoint: 'https://integrate.api.nvidia.com/v1',
            model: 'meta/llama-3.3-70b-instruct',
            system_prompt: 'You are a helpful AI assistant integrated into the Oxide browser.',
        },
    };
}

// Need to import state
import { state } from './app.js';

function showSettingsSection(section) {
    document.querySelectorAll('.settings-nav-item').forEach(item => {
        item.classList.toggle('active', item.dataset.section === section);
    });
    document.querySelectorAll('.settings-section').forEach(s => {
        s.classList.toggle('active', s.id === 'section-' + section);
    });
}
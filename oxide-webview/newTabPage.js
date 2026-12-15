// Oxide Browser — New Tab Page
// Generates HTML for the new tab page that loads in the iframe

export function generateNewTabPage(config = {}) {
    const searchEngine = config.search?.default_engine || 'duckduckgo';
    const searchEngines = config.search?.engines || [
        { id: 'duckduckgo', name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q={query}' },
        { id: 'google', name: 'Google', url: 'https://www.google.com/search?q={query}' },
        { id: 'bing', name: 'Bing', url: 'https://www.bing.com/search?q={query}' },
    ];
    
    const engine = searchEngines.find(e => e.id === searchEngine) || searchEngines[0];
    
    // Get shortcuts from config
    const shortcuts = config.toolbar?.shortcuts || [
        { title: 'GitHub', url: 'https://github.com', icon: '🐙' },
        { title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
        { title: 'Twitter', url: 'https://twitter.com', icon: '🐦' },
        { title: 'Reddit', url: 'https://reddit.com', icon: '🤖' },
        { title: 'Gmail', url: 'https://mail.google.com', icon: '✉️' },
        { title: 'Wikipedia', url: 'https://wikipedia.org', icon: '📖' },
    ];
    
    // Get web panels for speed dial
    const webPanels = config.webPanels || [
        { id: 'spotify', title: 'Spotify', url: 'https://open.spotify.com', icon: '🎵' },
        { id: 'youtube', title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
        { id: 'github', title: 'GitHub', url: 'https://github.com', icon: '🐙' },
        { id: 'twitter', title: 'Twitter', url: 'https://twitter.com', icon: '🐦' },
        { id: 'gmail', title: 'Gmail', url: 'https://mail.google.com', icon: '✉️' },
    ];
    
    return `<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>New Tab</title>
    <style>
        * { margin: 0; padding: 0; box-sizing: border-box; }
        :root {
            --bg: #faf9f5; --fg: #1f1e1d; --muted: #6b6a68; --accent: #c4530e;
            --card: #ffffff; --border: #e8e6e1; --hover: #f5f4ef;
        }
        @media (prefers-color-scheme: dark) {
            :root { --bg: #1e1d1a; --fg: #f5f4ef; --muted: #9a9893; --accent: #f59e0b; --card: #292520; --border: #44403c; --hover: #2f2b25; }
        }
        body {
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
            background: var(--bg); color: var(--fg); min-height: 100vh;
            display: flex; flex-direction: column; align-items: center; justify-content: flex-start;
            padding: 4rem 2rem 2rem;
        }
        .new-tab-container { width: 100%; max-width: 720px; }
        
        .brand { text-align: center; margin-bottom: 3rem; }
        .brand-mark {
            font-family: "VCR OSD Mono", "Courier New", monospace;
            font-size: 4rem; font-weight: 700; color: var(--accent); letter-spacing: -0.02em;
        }
        
        .speed-dial {
            display: grid; grid-template-columns: repeat(auto-fill, minmax(100px, 1fr));
            gap: 1rem; margin-bottom: 3rem;
        }
        .speed-dial-item {
            display: flex; flex-direction: column; align-items: center; gap: 0.5rem;
            padding: 1.5rem 1rem; background: var(--card); border: 1px solid var(--border);
            border-radius: 12px; text-decoration: none; color: var(--fg);
            transition: background 0.15s, border-color 0.15s, transform 0.1s;
        }
        .speed-dial-item:hover { background: var(--hover); border-color: var(--accent); transform: translateY(-2px); text-decoration: none; }
        .speed-dial-icon { width: 40px; height: 40px; border-radius: 10px; background: var(--border); display: flex; align-items: center; justify-content: center; font-size: 1.5rem; }
        .speed-dial-title { font-size: 0.85rem; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; text-align: center; }
        
        .shortcuts {
            display: grid; grid-template-columns: repeat(auto-fill, minmax(100px, 1fr));
            gap: 0.75rem; margin-top: 1.5rem;
        }
        .shortcut {
            display: flex; flex-direction: column; align-items: center; gap: 0.5rem;
            padding: 1rem; background: var(--card); border: 1px solid var(--border);
            border-radius: 12px; text-decoration: none; color: var(--fg);
            transition: background 0.15s, border-color 0.15s, transform 0.1s;
        }
        .shortcut:hover { background: var(--hover); border-color: var(--accent); transform: translateY(-1px); }
        .shortcut-icon { width: 32px; height: 32px; border-radius: 8px; background: var(--border); display: flex; align-items: center; justify-content: center; font-size: 1.25rem; }
        .shortcut-title { font-size: 0.8rem; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; }
        
        .footer { margin-top: 3rem; text-align: center; color: var(--muted); font-size: 0.75rem; }
        .footer a { color: var(--accent); text-decoration: none; }
        .footer a:hover { text-decoration: underline; }
    </style>
</head>
<body>
    <div class="new-tab-container">
        <div class="brand">
            <div class="brand-mark">Oxide</div>
        </div>
        
        <div class="speed-dial" id="speed-dial">
            ${webPanels.map(p => `
                <a href="${p.url}" class="speed-dial-item" target="_top">
                    <div class="speed-dial-icon">${escapeHtml(p.icon)}</div>
                    <span class="speed-dial-title">${escapeHtml(p.title)}</span>
                </a>
            `).join('')}
        </div>
        
        <div class="shortcuts" id="shortcuts">
            ${shortcuts.map(s => `
                <a href="${s.url}" class="shortcut" target="_top">
                    <div class="shortcut-icon">${escapeHtml(s.icon)}</div>
                    <span class="shortcut-title">${escapeHtml(s.title)}</span>
                </a>
            `).join('')}
        </div>
        
        <div class="footer">
            Oxide Browser — <a href="https://github.com/the-homemade/oxide" target="_blank">GitHub</a>
        </div>
    </div>
    
    <script>
        function escapeHtml(text) {
            const div = document.createElement('div');
            div.textContent = text;
            return div.innerHTML;
        }
    </script>
</body>
</html>`;
}

export function getNewTabPageDataUrl(config) {
    const html = generateNewTabPage(config);
    return 'data:text/html;charset=utf-8,' + encodeURIComponent(html);
}

// Called from main app to show/hide speed dial in top bar
export function updateTopBarSpeedDial(config, isNewTab) {
    const speedDialEl = document.getElementById('speed-dial');
    if (!speedDialEl) return;
    
    if (isNewTab) {
        const webPanels = config.webPanels || [
            { id: 'spotify', title: 'Spotify', url: 'https://open.spotify.com', icon: '🎵' },
            { id: 'youtube', title: 'YouTube', url: 'https://youtube.com', icon: '▶️' },
            { id: 'github', title: 'GitHub', url: 'https://github.com', icon: '🐙' },
            { id: 'twitter', title: 'Twitter', url: 'https://twitter.com', icon: '🐦' },
            { id: 'gmail', title: 'Gmail', url: 'https://mail.google.com', icon: '✉️' },
        ];
        
        speedDialEl.innerHTML = webPanels.map(p => `
            <a href="${p.url}" class="speed-dial-item" target="_top">
                <div class="speed-dial-icon">${escapeHtml(p.icon)}</div>
                <span class="speed-dial-title">${escapeHtml(p.title)}</span>
            </a>
        `).join('');
        speedDialEl.hidden = false;
    } else {
        speedDialEl.hidden = true;
    }
}
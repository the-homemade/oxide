// Oxide Browser — New Tab Page
// MVP Spec: Centered wordmark "oxide" in Space Grotesk 700, 72px, orange
// Pill search box 560x52px, 4x2 grid of shortcut tiles 128x104px

export function generateNewTabPage(config = {}) {
    const searchEngine = config.search?.default_engine || 'duckduckgo';
    const searchEngines = config.search?.engines || [
        { id: 'duckduckgo', name: 'DuckDuckGo', url: 'https://duckduckgo.com/?q={query}' },
        { id: 'google', name: 'Google', url: 'https://www.google.com/search?q={query}' },
        { id: 'bing', name: 'Bing', url: 'https://www.bing.com/search?q={query}' },
    ];
    
    const engine = searchEngines.find(e => e.id === searchEngine) || searchEngines[0];
    
    // Get shortcuts from config (most visited sites)
    const shortcuts = config.toolbar?.shortcuts || [
        { title: 'GitHub', url: 'https://github.com', icon: 'G', color: '#24292e' },
        { title: 'YouTube', url: 'https://youtube.com', icon: '▶', color: '#FF0000' },
        { title: 'Twitter', url: 'https://twitter.com', icon: '𝕏', color: '#1DA1F2' },
        { title: 'Reddit', url: 'https://reddit.com', icon: 'R', color: '#FF4500' },
        { title: 'Gmail', url: 'https://mail.google.com', icon: 'M', color: '#EA4335' },
        { title: 'Wikipedia', url: 'https://wikipedia.org', icon: 'W', color: '#000000' },
        { title: 'Spotify', url: 'https://open.spotify.com', icon: '♪', color: '#1DB954' },
        { title: 'Discord', url: 'https://discord.com', icon: 'D', color: '#5865F2' },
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
            --bg: #1E1510;
            --surface: #2A1D14;
            --surface-2: #3A2A1D;
            --deep: #150E0A;
            --border: #54402E;
            --text: #F4E8D8;
            --muted: #BFA98F;
            --accent: #EE8434;
            --accent-2: #D4A24C;
            --olive: #8FA84B;
            --font-heading: 'Space Grotesk', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
            --font-ui: 'Inter', -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
        }
        @font-face {
            font-family: 'Space Grotesk';
            src: url('fonts/SpaceGrotesk-VariableFont_wght.ttf') format('truetype');
            font-weight: 400 700;
            font-display: swap;
        }
        @font-face {
            font-family: 'Inter';
            src: url('fonts/Inter-VariableFont_wght.ttf') format('truetype');
            font-weight: 100 900;
            font-display: swap;
        }
        body {
            font-family: var(--font-ui);
            background: var(--bg);
            color: var(--text);
            min-height: 100vh;
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            padding: 2rem;
            position: relative;
            overflow: hidden;
        }
        /* Subtle radial glow background */
        body::before {
            content: '';
            position: fixed;
            inset: 0;
            background: radial-gradient(ellipse 80% 60% at 50% 30%, #3A2A1D33 0%, transparent 70%);
            pointer-events: none;
            z-index: -1;
        }
        /* Faint leaf shapes */
        body::after {
            content: '';
            position: fixed;
            inset: 0;
            background-image: 
                url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Cpath d='M50 0 Q70 20 50 50 Q30 30 50 0' fill='%23EE8434' opacity='0.015'/%3E%3C/svg%3E"),
                url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Cpath d='M50 100 Q70 80 50 50 Q30 70 50 100' fill='%23D4A24C' opacity='0.01'/%3E%3C/svg%3E"),
                url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Cpath d='M0 50 Q20 70 50 50 Q30 30 0 50' fill='%238FA84B' opacity='0.01'/%3E%3C/svg%3E"),
                url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100'%3E%3Cpath d='M100 50 Q80 30 50 50 Q70 70 100 50' fill='%23EE8434' opacity='0.01'/%3E%3C/svg%3E");
            background-position: 10% 10%, 90% 20%, 15% 85%, 85% 75%;
            background-repeat: no-repeat;
            background-size: 200px 200px;
            pointer-events: none;
            z-index: -1;
        }
        .new-tab-container {
            width: 100%;
            max-width: 720px;
            text-align: center;
        }
        .wordmark {
            font-family: var(--font-heading);
            font-weight: 700;
            font-size: 72px;
            letter-spacing: -0.03em;
            color: var(--accent);
            margin-bottom: 48px;
            line-height: 1;
            user-select: none;
        }
        .search-box {
            margin-bottom: 56px;
        }
        .search-form {
            position: relative;
            max-width: 560px;
            margin: 0 auto;
        }
        .search-input-wrapper {
            position: relative;
        }
        .search-icon {
            position: absolute;
            left: 20px;
            top: 50%;
            transform: translateY(-50%);
            width: 20px;
            height: 20px;
            color: var(--muted);
            pointer-events: none;
        }
        .search-input {
            width: 100%;
            height: 52px;
            padding: 0 60px 0 56px;
            font-family: var(--font-ui);
            font-size: 16px;
            border: none;
            border-radius: 26px;
            background: var(--deep);
            color: var(--text);
            outline: none;
            box-shadow: 0 0 0 1px var(--border);
            transition: box-shadow 150ms ease, background 150ms ease;
        }
        .search-input:focus {
            box-shadow: 0 0 0 1px var(--accent), 0 0 0 4px var(--accent-muted);
            background: var(--surface);
        }
        .search-input::placeholder {
            color: var(--text-dim);
        }
        .search-engine-select {
            position: absolute;
            right: 4px;
            top: 50%;
            transform: translateY(-50%);
            padding: 8px 12px;
            font-family: var(--font-ui);
            font-size: 12px;
            font-weight: 500;
            color: var(--text);
            background: var(--surface);
            border: 1px solid var(--border);
            border-radius: 20px;
            cursor: pointer;
            outline: none;
            transition: border-color 150ms ease;
        }
        .search-engine-select:hover { border-color: var(--accent); }
        .search-engine-select:focus { border-color: var(--accent); box-shadow: 0 0 0 3px var(--accent-muted); }
        
        .shortcuts-grid {
            display: grid;
            grid-template-columns: repeat(4, 128px);
            grid-template-rows: repeat(2, 104px);
            gap: 16px;
            justify-content: center;
            margin-top: 16px;
        }
        .shortcut-tile {
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            gap: 10px;
            width: 128px;
            height: 104px;
            background: var(--surface);
            border: 1px solid var(--border);
            border-radius: 14px;
            text-decoration: none;
            color: var(--text);
            transition: background 150ms ease, border-color 150ms ease, transform 100ms ease, box-shadow 150ms ease;
            position: relative;
        }
        .shortcut-tile:hover {
            background: var(--surface-2);
            border-color: var(--accent);
            transform: translateY(-2px);
            box-shadow: 0 8px 24px rgba(0,0,0,0.3);
            text-decoration: none;
        }
        .shortcut-tile:active { transform: translateY(0); }
        .shortcut-tile.add-tile {
            background: transparent;
            border-style: dashed;
            border-color: var(--border);
            color: var(--muted);
        }
        .shortcut-tile.add-tile:hover {
            background: var(--surface);
            border-color: var(--accent);
            color: var(--accent);
            border-style: solid;
        }
        .shortcut-icon {
            width: 40px;
            height: 40px;
            border-radius: 10px;
            display: flex;
            align-items: center;
            justify-content: center;
            font-size: 18px;
            font-weight: 700;
            font-family: var(--font-heading);
            flex-shrink: 0;
        }
        .shortcut-tile.add-tile .shortcut-icon {
            background: transparent;
            border: 2px dashed var(--border);
            color: var(--muted);
            font-size: 24px;
        }
        .shortcut-tile.add-tile:hover .shortcut-icon {
            border-color: var(--accent);
            color: var(--accent);
        }
        .shortcut-title {
            font-size: 13px;
            font-weight: 500;
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
            max-width: 100%;
        }
        .footer {
            margin-top: 64px;
            text-align: center;
            color: var(--muted);
            font-size: 12px;
        }
        .footer a { color: var(--accent); text-decoration: none; }
        .footer a:hover { text-decoration: underline; }
    </style>
</head>
<body>
    <div class="new-tab-container">
        <div class="wordmark">oxide</div>
        
        <div class="search-box">
            <form class="search-form" id="search-form" action="${engine.url.replace('{query}', '')}" method="GET" target="_top">
                <div class="search-input-wrapper">
                    <svg class="search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                        <circle cx="11" cy="11" r="8"></circle>
                        <line x1="21" y1="21" x2="16.65" y2="16.65"></line>
                    </svg>
                    <input 
                        type="search" 
                        class="search-input" 
                        name="q" 
                        placeholder="Search the web or type a URL"
                        autocomplete="off"
                        autocorrect="off"
                        autocapitalize="off"
                        spellcheck="false"
                        autofocus
                    >
                    <select class="search-engine-select" id="engine-select">
                        ${searchEngines.map(e => `<option value="${e.url}" ${e.id === engine.id ? 'selected' : ''}>${e.name}</option>`).join('')}
                    </select>
                </div>
            </form>
        </div>
        
        <div class="shortcuts-grid" id="shortcuts-grid">
            ${shortcuts.map(s => `
                <a href="${s.url}" class="shortcut-tile" target="_top" style="--tile-color: ${s.color};">
                    <div class="shortcut-icon" style="background: ${s.color}; color: white;">${escapeHtml(s.icon)}</div>
                    <span class="shortcut-title">${escapeHtml(s.title)}</span>
                </a>
            `).join('')}
            <a href="oxide://add-shortcut" class="shortcut-tile add-tile" target="_top">
                <div class="shortcut-icon">+</div>
                <span class="shortcut-title">Add</span>
            </a>
        </div>
        
        <div class="footer">
            Oxide Browser — <a href="https://github.com/the-homemade/oxide" target="_blank">GitHub</a>
        </div>
    </div>
    
    <script>
        const form = document.getElementById('search-form');
        const engineSelect = document.getElementById('engine-select');
        const input = form.querySelector('input[name="q"]');
        
        engineSelect.addEventListener('change', () => {
            form.action = engineSelect.value;
        });
        
        form.addEventListener('submit', (e) => {
            e.preventDefault();
            const query = input.value.trim();
            if (!query) return;
            const url = form.action.replace('{query}', encodeURIComponent(query));
            window.top.location.href = url;
        });
        
        input.addEventListener('keydown', (e) => {
            if (e.key === 'Enter') {
                e.preventDefault();
                form.dispatchEvent(new Event('submit'));
            }
        });
        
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

// Update top bar search box visibility (not used in horizontal tab layout but kept for compatibility)
export function updateTopBarSpeedDial(config, isNewTab) {
    // No-op for horizontal tab layout
}
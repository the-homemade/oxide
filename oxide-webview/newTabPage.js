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
        { title: 'GitHub', url: 'https://github.com' },
        { title: 'YouTube', url: 'https://youtube.com' },
        { title: 'Reddit', url: 'https://reddit.com' },
        { title: 'Twitter', url: 'https://twitter.com' },
        { title: 'Gmail', url: 'https://mail.google.com' },
        { title: 'Wikipedia', url: 'https://wikipedia.org' },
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
            --bg: #faf9f5;
            --fg: #1f1e1d;
            --muted: #6b6a68;
            --accent: #c4530e;
            --card: #ffffff;
            --border: #e8e6e1;
            --hover: #f5f4ef;
        }
        @media (prefers-color-scheme: dark) {
            :root {
                --bg: #1e1d1a;
                --fg: #f5f4ef;
                --muted: #9a9893;
                --accent: #f59e0b;
                --card: #292520;
                --border: #44403c;
                --hover: #2f2b25;
            }
        }
        body {
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
            background: var(--bg);
            color: var(--fg);
            min-height: 100vh;
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            padding: 2rem;
        }
        .new-tab-container {
            width: 100%;
            max-width: 720px;
        }
        .brand {
            text-align: center;
            margin-bottom: 2.5rem;
        }
        .brand-mark {
            font-family: "VCR OSD Mono", "Courier New", monospace;
            font-size: 3rem;
            font-weight: 700;
            color: var(--accent);
            letter-spacing: -0.02em;
        }
        .search-box {
            position: relative;
            margin-bottom: 2.5rem;
        }
        .search-form {
            display: flex;
            gap: 0.5rem;
        }
        .search-input-wrapper {
            flex: 1;
            position: relative;
        }
        .search-icon {
            position: absolute;
            left: 1rem;
            top: 50%;
            transform: translateY(-50%);
            width: 20px;
            height: 20px;
            color: var(--muted);
            pointer-events: none;
        }
        .search-input {
            width: 100%;
            padding: 0.875rem 1rem 0.875rem 3rem;
            font-size: 1rem;
            border: 1px solid var(--border);
            border-radius: 9999px;
            background: var(--card);
            color: var(--fg);
            outline: none;
            transition: border-color 0.15s, box-shadow 0.15s;
        }
        .search-input:focus {
            border-color: var(--accent);
            box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 20%, transparent);
        }
        .search-input::placeholder {
            color: var(--muted);
        }
        .search-engine-select {
            padding: 0.875rem 1rem;
            font-size: 0.875rem;
            border: 1px solid var(--border);
            border-radius: 9999px;
            background: var(--card);
            color: var(--fg);
            cursor: pointer;
            outline: none;
            white-space: nowrap;
        }
        .search-engine-select:focus {
            border-color: var(--accent);
        }
        .shortcuts {
            display: grid;
            grid-template-columns: repeat(auto-fill, minmax(100px, 1fr));
            gap: 0.75rem;
            margin-top: 1.5rem;
        }
        .shortcut {
            display: flex;
            flex-direction: column;
            align-items: center;
            gap: 0.5rem;
            padding: 1rem;
            background: var(--card);
            border: 1px solid var(--border);
            border-radius: 12px;
            text-decoration: none;
            color: var(--fg);
            transition: background 0.15s, border-color 0.15s, transform 0.1s;
        }
        .shortcut:hover {
            background: var(--hover);
            border-color: var(--accent);
            transform: translateY(-1px);
        }
        .shortcut:active {
            transform: translateY(0);
        }
        .shortcut-icon {
            width: 32px;
            height: 32px;
            border-radius: 8px;
            background: var(--border);
            display: flex;
            align-items: center;
            justify-content: center;
            font-size: 1.25rem;
        }
        .shortcut-title {
            font-size: 0.8rem;
            font-weight: 500;
            white-space: nowrap;
            overflow: hidden;
            text-overflow: ellipsis;
            max-width: 100%;
        }
        .footer {
            margin-top: 3rem;
            text-align: center;
            color: var(--muted);
            font-size: 0.75rem;
        }
        .footer a {
            color: var(--accent);
            text-decoration: none;
        }
        .footer a:hover {
            text-decoration: underline;
        }
    </style>
</head>
<body>
    <div class="new-tab-container">
        <div class="brand">
            <div class="brand-mark">th</div>
        </div>
        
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
                        placeholder="Search or enter address"
                        autocomplete="off"
                        autocorrect="off"
                        autocapitalize="off"
                        spellcheck="false"
                        autofocus
                    >
                </div>
                <select class="search-engine-select" id="engine-select">
                    ${searchEngines.map(e => `<option value="${e.url}" ${e.id === engine.id ? 'selected' : ''}>${e.name}</option>`).join('')}
                </select>
            </form>
        </div>
        
        <div class="shortcuts" id="shortcuts">
            ${shortcuts.map(s => `
                <a href="${s.url}" class="shortcut" target="_top">
                    <div class="shortcut-icon">${getFaviconLetter(s.title)}</div>
                    <span class="shortcut-title">${escapeHtml(s.title)}</span>
                </a>
            `).join('')}
        </div>
        
        <div class="footer">
            Oxide Browser — <a href="https://github.com/the-homemade/oxide" target="_blank">GitHub</a>
        </div>
    </div>
    
    <script>
        // Handle form submission with selected engine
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
        
        // Allow Enter key in input to submit
        input.addEventListener('keydown', (e) => {
            if (e.key === 'Enter') {
                e.preventDefault();
                form.dispatchEvent(new Event('submit'));
            }
        });
        
        function getFaviconLetter(title) {
            return title.charAt(0).toUpperCase();
        }
        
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
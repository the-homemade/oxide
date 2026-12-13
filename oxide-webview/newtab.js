// Oxide New Tab Page Logic

// Default search engines
const SEARCH_ENGINES = {
    duckduckgo: {
        name: 'DuckDuckGo',
        url: 'https://duckduckgo.com/?q={query}',
        suggest: 'https://duckduckgo.com/ac/?q={query}'
    },
    brave: {
        name: 'Brave Search',
        url: 'https://search.brave.com/search?q={query}',
        suggest: 'https://search.brave.com/api/suggest?q={query}'
    },
    google: {
        name: 'Google',
        url: 'https://www.google.com/search?q={query}',
        suggest: 'https://www.google.com/complete/search?q={query}'
    }
};

// Default shortcuts
const DEFAULT_SHORTCUTS = [
    { title: 'GitHub', url: 'https://github.com', icon: 'https://github.githubassets.com/favicon.ico' },
    { title: 'Twitter', url: 'https://twitter.com', icon: 'https://abs.twimg.com/favicons/twitter.ico' },
    { title: 'YouTube', url: 'https://youtube.com', icon: 'https://www.youtube.com/s/desktop/8f7ba98d/img/favicon.ico' },
    { title: 'Reddit', url: 'https://reddit.com', icon: 'https://www.redditstatic.com/desktop2x/img/favicon/favicon.ico' },
    { title: 'MDN', url: 'https://developer.mozilla.org', icon: 'https://developer.mozilla.org/static/img/favicon.ico' },
    { title: 'npm', url: 'https://npmjs.com', icon: 'https://static.npmjs.com/favicon.ico' },
    { title: 'crates.io', url: 'https://crates.io', icon: 'https://crates.io/favicon.ico' },
    { title: 'Discord', url: 'https://discord.com', icon: 'https://discord.com/assets/favicon.ico' }
];

let currentEngine = 'duckduckgo';
let shortcuts = [...DEFAULT_SHORTCUTS];
let focusTimer = { duration: 25 * 60, remaining: 25 * 60, interval: null, running: false };

export async function initializeNewTab() {
    // Load saved data from storage
    await loadSettings();
    await loadShortcuts();
    
    // Initialize components
    initializeSearch();
    initializeShortcuts();
    initializeClock();
    initializeWeather();
    initializeFocusTimer();
    
    // Apply theme
    applyTheme();
    
    // Focus search input
    const searchInput = document.getElementById('search-input');
    if (searchInput) {
        searchInput.focus();
    }
}

async function loadSettings() {
    try {
        if (window.oxide?.config?.getAll) {
            const config = await window.oxide.config.getAll();
            if (config?.search?.default_engine) {
                currentEngine = config.search.default_engine;
            }
            if (config?.new_tab?.widgets) {
                // Widget visibility handled by config
            }
        }
    } catch (e) {
        console.warn('Failed to load settings:', e);
    }
}

async function loadShortcuts() {
    try {
        if (window.oxide?.bookmarks?.getAll) {
            const bookmarks = await window.oxide.bookmarks.getAll();
            // Use frequently visited bookmarks as shortcuts
            const freqBookmarks = bookmarks
                .filter(b => b.visit_count > 0)
                .sort((a, b) => b.visit_count - a.visit_count)
                .slice(0, 8);
            
            if (freqBookmarks.length > 0) {
                shortcuts = freqBookmarks.map(b => ({
                    title: b.title,
                    url: b.url,
                    icon: `https://www.google.com/s2/favicons?sz=64&domain=${new URL(b.url).hostname}`
                }));
            }
        }
    } catch (e) {
        console.warn('Failed to load shortcuts:', e);
    }
}

function initializeSearch() {
    const form = document.getElementById('search-form');
    const input = document.getElementById('search-input');
    
    if (!form || !input) return;
    
    form.addEventListener('submit', (e) => {
        e.preventDefault();
        const query = input.value.trim();
        if (!query) return;
        
        performSearch(query);
    });
    
    // Handle !bang shortcuts
    input.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' && !e.shiftKey) {
            const query = input.value.trim();
            if (query.startsWith('!')) {
                e.preventDefault();
                handleBang(query);
            }
        }
    });
}

function performSearch(query) {
    const engine = SEARCH_ENGINES[currentEngine] || SEARCH_ENGINES.duckduckgo;
    const url = engine.url.replace('{query}', encodeURIComponent(query));
    
    // Navigate via IPC
    if (window.oxide?.tabs?.create) {
        window.oxide.tabs.create({ url }).catch(console.error);
    } else {
        window.location.href = url;
    }
}

function handleBang(query) {
    const bangs = {
        '!gh': 'https://github.com/search?q={query}',
        '!ddg': 'https://duckduckgo.com/?q={query}',
        '!g': 'https://www.google.com/search?q={query}',
        '!wiki': 'https://en.wikipedia.org/w/index.php?search={query}',
        '!yt': 'https://www.youtube.com/results?search_query={query}',
        '!npm': 'https://www.npmjs.com/search?q={query}',
        '!crates': 'https://crates.io/search?q={query}',
        '!mdn': 'https://developer.mozilla.org/en-US/search?q={query}',
        '!so': 'https://stackoverflow.com/search?q={query}',
        '!aws': 'https://aws.amazon.com/search/results/?q={query}',
        '!docker': 'https://hub.docker.com/search?q={query}',
    };
    
    const parts = query.slice(1).split(' ');
    const bang = parts[0].toLowerCase();
    const searchQuery = parts.slice(1).join(' ');
    
    if (bangs[bang]) {
        const url = bangs[bang].replace('{query}', encodeURIComponent(searchQuery));
        if (window.oxide?.tabs?.create) {
            window.oxide.tabs.create({ url }).catch(console.error);
        } else {
            window.location.href = url;
        }
    }
}

function initializeShortcuts() {
    const grid = document.getElementById('shortcuts-grid');
    if (!grid) return;
    
    grid.innerHTML = '';
    
    shortcuts.slice(0, 8).forEach((shortcut, index) => {
        const tile = createShortcutTile(shortcut, index);
        grid.appendChild(tile);
    });
}

function createShortcutTile(shortcut, index) {
    const a = document.createElement('a');
    a.href = shortcut.url;
    a.className = 'shortcut-tile';
    a.setAttribute('role', 'listitem');
    a.setAttribute('tabindex', '0');
    a.style.position = 'relative';
    
    const domain = new URL(shortcut.url).hostname.replace('www.', '');
    
    a.innerHTML = `
        <div class="shortcut-icon">
            ${shortcut.icon 
                ? `<img src="${shortcut.icon}" alt="" onerror="this.style.display='none'; this.nextElementSibling.style.display='flex';"><span class="fallback" style="display:none;">${domain.charAt(0).toUpperCase()}</span>`
                : `<span class="fallback">${domain.charAt(0).toUpperCase()}</span>`
            }
        </div>
        <span class="shortcut-title" title="${shortcut.title}">${shortcut.title}</span>
    `;
    
    a.addEventListener('click', (e) => {
        e.preventDefault();
        if (window.oxide?.tabs?.create) {
            window.oxide.tabs.create({ url: shortcut.url }).catch(console.error);
        } else {
            window.location.href = shortcut.url;
        }
    });
    
    a.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            a.click();
        }
    });
    
    return a;
}

function initializeClock() {
    const timeEl = document.getElementById('clock-time');
    const dateEl = document.getElementById('clock-date');
    
    if (!timeEl || !dateEl) return;
    
    function updateClock() {
        const now = new Date();
        
        timeEl.textContent = now.toLocaleTimeString(undefined, {
            hour: '2-digit',
            minute: '2-digit',
            second: '2-digit',
            hour12: false
        });
        
        dateEl.textContent = now.toLocaleDateString(undefined, {
            weekday: 'long',
            year: 'numeric',
            month: 'long',
            day: 'numeric'
        });
    }
    
    updateClock();
    setInterval(updateClock, 1000);
}

async function initializeWeather() {
    const tempEl = document.getElementById('weather-temp');
    const descEl = document.getElementById('weather-desc');
    
    if (!tempEl || !descEl) return;
    
    try {
        // Try to get location and weather
        const position = await getCurrentPosition();
        const weather = await fetchWeather(position.coords.latitude, position.coords.longitude);
        
        if (weather) {
            tempEl.textContent = `${Math.round(weather.temperature)}°`;
            descEl.textContent = weather.description;
        } else {
            tempEl.textContent = '--°';
            descEl.textContent = 'Weather unavailable';
        }
    } catch (e) {
        console.warn('Weather unavailable:', e);
        tempEl.textContent = '--°';
        descEl.textContent = 'Enable location for weather';
    }
}

function getCurrentPosition() {
    return new Promise((resolve, reject) => {
        if (!navigator.geolocation) {
            reject(new Error('Geolocation not supported'));
            return;
        }
        
        navigator.geolocation.getCurrentPosition(resolve, reject, {
            timeout: 5000,
            maximumAge: 300000 // 5 minutes
        });
    });
}

async function fetchWeather(lat, lon) {
    // Using Open-Meteo (no API key required)
    const url = `https://api.open-meteo.com/v1/forecast?latitude=${lat}&longitude=${lon}&current_weather=true&timezone=auto`;
    
    try {
        const response = await fetch(url);
        const data = await response.json();
        
        if (data.current_weather) {
            const codes = {
                0: 'Clear sky', 1: 'Mainly clear', 2: 'Partly cloudy', 3: 'Overcast',
                45: 'Fog', 48: 'Depositing rime fog', 51: 'Light drizzle', 53: 'Moderate drizzle',
                55: 'Dense drizzle', 56: 'Light freezing drizzle', 57: 'Dense freezing drizzle',
                61: 'Slight rain', 63: 'Moderate rain', 65: 'Heavy rain', 66: 'Light freezing rain',
                67: 'Heavy freezing rain', 71: 'Slight snow fall', 73: 'Moderate snow fall',
                75: 'Heavy snow fall', 77: 'Snow grains', 80: 'Slight rain showers',
                81: 'Moderate rain showers', 82: 'Violent rain showers', 85: 'Slight snow showers',
                86: 'Heavy snow showers', 95: 'Thunderstorm', 96: 'Thunderstorm with slight hail',
                99: 'Thunderstorm with heavy hail'
            };
            
            return {
                temperature: data.current_weather.temperature,
                windspeed: data.current_weather.windspeed,
                weathercode: data.current_weather.weathercode,
                description: codes[data.current_weather.weathercode] || 'Unknown'
            };
        }
    } catch (e) {
        console.warn('Weather fetch failed:', e);
    }
    
    return null;
}

function initializeFocusTimer() {
    const timerEl = document.getElementById('focus-timer');
    const startBtn = document.getElementById('focus-start');
    
    if (!timerEl || !startBtn) return;
    
    function formatTime(seconds) {
        const mins = Math.floor(seconds / 60);
        const secs = seconds % 60;
        return `${mins.toString().padStart(2, '0')}:${secs.toString().padStart(2, '0')}`;
    }
    
    function updateDisplay() {
        timerEl.textContent = formatTime(focusTimer.remaining);
    }
    
    function startTimer() {
        if (focusTimer.running) return;
        
        focusTimer.running = true;
        startBtn.textContent = 'Pause';
        startBtn.classList.remove('btn-primary');
        startBtn.classList.add('btn-secondary');
        
        focusTimer.interval = setInterval(() => {
            focusTimer.remaining--;
            updateDisplay();
            
            if (focusTimer.remaining <= 0) {
                clearInterval(focusTimer.interval);
                focusTimer.running = false;
                focusTimer.remaining = focusTimer.duration;
                startBtn.textContent = 'Start Focus';
                startBtn.classList.remove('btn-secondary');
                startBtn.classList.add('btn-primary');
                
                // Show notification
                showToast('Focus session complete!', 'success');
            }
        }, 1000);
    }
    
    function pauseTimer() {
        if (!focusTimer.running) return;
        
        clearInterval(focusTimer.interval);
        focusTimer.running = false;
        startBtn.textContent = 'Resume';
        startBtn.classList.remove('btn-secondary');
        startBtn.classList.add('btn-primary');
    }
    
    function resetTimer() {
        clearInterval(focusTimer.interval);
        focusTimer.running = false;
        focusTimer.remaining = focusTimer.duration;
        startBtn.textContent = 'Start Focus';
        startBtn.classList.remove('btn-secondary');
        startBtn.classList.add('btn-primary');
        updateDisplay();
    }
    
    startBtn.addEventListener('click', () => {
        if (focusTimer.running) {
            pauseTimer();
        } else {
            startTimer();
        }
    });
    
    // Double-click to reset
    timerEl.addEventListener('dblclick', resetTimer);
    
    updateDisplay();
}

function applyTheme() {
    // Theme is applied via CSS variable stylesheet
    // This function could listen for theme changes
}

function showToast(message, type = 'info') {
    // Simple toast implementation
    const container = document.getElementById('toasts-container') || createToastContainer();
    
    const toast = document.createElement('div');
    toast.className = `toast ${type}`;
    toast.innerHTML = `
        <div class="toast-content">${message}</div>
        <button class="toast-close" aria-label="Dismiss">
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                <line x1="18" y1="6" x2="6" y2="18"></line>
                <line x1="6" y1="6" x2="18" y2="18"></line>
            </svg>
        </button>
    `;
    
    toast.querySelector('.toast-close').addEventListener('click', () => {
        toast.classList.add('removing');
        setTimeout(() => toast.remove(), 200);
    });
    
    container.appendChild(toast);
    
    setTimeout(() => {
        if (toast.parentNode) {
            toast.classList.add('removing');
            setTimeout(() => toast.remove(), 200);
        }
    }, 5000);
}

function createToastContainer() {
    const container = document.createElement('div');
    container.id = 'toasts-container';
    container.className = 'toasts-container';
    container.setAttribute('role', 'status');
    container.setAttribute('aria-live', 'polite');
    document.body.appendChild(container);
    return container;
}

// Listen for theme changes
if (window.oxide?.on) {
    window.oxide.on('theme:changed', ({ theme_id, variables }) => {
        // Update theme stylesheet
        const link = document.getElementById('theme-stylesheet');
        if (link) {
            link.href = `themes/${theme_id}.css`;
        }
    });
}
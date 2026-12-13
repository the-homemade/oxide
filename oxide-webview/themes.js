// Oxide Browser — Theme System

import { state } from './app.js';

const SEASONS = {
    spring: { start: { month: 3, day: 20 }, end: { month: 6, day: 20 }, theme: 'blossom' },
    summer: { start: { month: 6, day: 21 }, end: { month: 9, day: 22 }, theme: 'sunny-coast' },
    autumn: { start: { month: 9, day: 23 }, end: { month: 12, day: 20 }, theme: 'autumn' },
    winter: { start: { month: 12, day: 21 }, end: { month: 3, day: 19 }, theme: 'frost' },
};

const TIME_PERIODS = [
    { name: 'dawn', start: 5, end: 8, theme: 'blossom' },
    { name: 'daylight', start: 8, end: 17, theme: 'autumn' },
    { name: 'golden_hour', start: 17, end: 19, theme: 'sunny-coast' },
    { name: 'blue_hour', start: 19, end: 21, theme: 'frost' },
    { name: 'cybercore', start: 21, end: 5, theme: 'cybercore' },
];

let seasonalInterval = null;

export function initializeThemes() {
    // Apply initial theme
    applyTheme(state.theme);
    
    // Start seasonal/time updates
    startThemeScheduler();
    
    // Listen for manual theme changes
    if (window.oxide?.on) {
        window.oxide.on('theme:changed', ({ theme_id }) => {
            state.theme = theme_id;
            applyTheme(theme_id);
        });
    }
}

function applyTheme(themeId) {
    const link = document.getElementById('theme-stylesheet');
    if (link) {
        link.href = `themes/${themeId}.css`;
    }
    document.body.dataset.theme = themeId;
    state.theme = themeId;
}

function startThemeScheduler() {
    // Update immediately
    updateAutoTheme();
    
    // Update every minute
    seasonalInterval = setInterval(updateAutoTheme, 60000);
}

function updateAutoTheme() {
    const config = state.config?.appearance;
    if (!config || config.theme_mode !== 'system') return;
    
    const priority = config.theme_priority || 'season_over_time';
    const now = new Date();
    
    let seasonalTheme = getSeasonalTheme(now);
    let timeTheme = getTimeTheme(now);
    
    let selectedTheme;
    if (priority === 'season_over_time') {
        selectedTheme = seasonalTheme;
    } else if (priority === 'time_over_season') {
        selectedTheme = timeTheme;
    } else {
        return; // Manual only
    }
    
    if (selectedTheme && selectedTheme !== state.theme) {
        applyTheme(selectedTheme);
    }
}

function getSeasonalTheme(date) {
    const month = date.getMonth() + 1;
    const day = date.getDate();
    
    for (const [season, info] of Object.entries(SEASONS)) {
        if (isDateInRange(month, day, info.start, info.end)) {
            return info.theme;
        }
    }
    return 'autumn'; // Default
}

function getTimeTheme(date) {
    const hour = date.getHours();
    
    for (const period of TIME_PERIODS) {
        if (isHourInRange(hour, period.start, period.end)) {
            return period.theme;
        }
    }
    return 'autumn';
}

function isDateInRange(month, day, start, end) {
    const startMonth = start.month;
    const startDay = start.day;
    const endMonth = end.month;
    const endDay = end.day;
    
    if (startMonth < endMonth) {
        return (month > startMonth || (month === startMonth && day >= startDay)) &&
               (month < endMonth || (month === endMonth && day <= endDay));
    } else {
        // Wraps around year end (winter)
        return (month > startMonth || (month === startMonth && day >= startDay)) ||
               (month < endMonth || (month === endMonth && day <= endDay));
    }
}

function isHourInRange(hour, start, end) {
    if (start < end) {
        return hour >= start && hour < end;
    } else {
        // Wraps around midnight (cybercore)
        return hour >= start || hour < end;
    }
}

// Seasonal effects
export function initializeSeasonalEffects() {
    if (!state.config?.appearance?.seasonal_effects) return;
    
    const canvas = createSeasonalCanvas();
    animateSeasonalEffects(canvas);
}

function createSeasonalCanvas() {
    const canvas = document.createElement('canvas');
    canvas.id = 'seasonal-effects';
    canvas.style.cssText = `
        position: fixed;
        top: 0;
        left: 0;
        width: 100%;
        height: 100%;
        pointer-events: none;
        z-index: 0;
        opacity: 0.1;
    `;
    document.body.appendChild(canvas);
    return canvas;
}

function animateSeasonalEffects(canvas) {
    const ctx = canvas.getContext('2d');
    const particles = [];
    const theme = state.theme;
    
    // Initialize particles based on theme
    const particleCount = 50;
    for (let i = 0; i < particleCount; i++) {
        particles.push(createParticle(canvas, theme));
    }
    
    function animate() {
        ctx.clearRect(0, 0, canvas.width, canvas.height);
        
        particles.forEach(p => {
            updateParticle(p, canvas);
            drawParticle(ctx, p, theme);
        });
        
        requestAnimationFrame(animate);
    }
    
    // Handle resize
    const resize = () => {
        canvas.width = window.innerWidth;
        canvas.height = window.innerHeight;
    };
    window.addEventListener('resize', resize);
    resize();
    
    animate();
}

function createParticle(canvas, theme) {
    const colors = {
        autumn: ['#EE8434', '#F59B5A', '#D67A2E', '#C46A1A'],
        blossom: ['#D67ADB', '#E095E5', '#C870C0', '#B060A8'],
        'sunny-coast': ['#00D4AA', '#2AE8C4', '#00B890', '#009C78'],
        frost: ['#60C4E8', '#80D0F0', '#40B0D0', '#2098B8'],
        cybercore: ['#00FFFF', '#40FFFF', '#00CCCC', '#00AAAA'],
    };
    
    const palette = colors[theme] || colors.autumn;
    
    return {
        x: Math.random() * canvas.width,
        y: Math.random() * canvas.height,
        size: Math.random() * 4 + 1,
        speedX: (Math.random() - 0.5) * 0.5,
        speedY: Math.random() * 0.5 + 0.2,
        color: palette[Math.floor(Math.random() * palette.length)],
        opacity: Math.random() * 0.5 + 0.1,
        rotation: Math.random() * Math.PI * 2,
        rotationSpeed: (Math.random() - 0.5) * 0.02,
    };
}

function updateParticle(p, canvas) {
    p.y += p.speedY;
    p.x += p.speedX;
    p.rotation += p.rotationSpeed;
    
    // Wrap around
    if (p.y > canvas.height + 10) {
        p.y = -10;
        p.x = Math.random() * canvas.width;
    }
    if (p.x > canvas.width + 10) p.x = -10;
    if (p.x < -10) p.x = canvas.width + 10;
}

function drawParticle(ctx, p, theme) {
    ctx.save();
    ctx.translate(p.x, p.y);
    ctx.rotate(p.rotation);
    ctx.globalAlpha = p.opacity;
    ctx.fillStyle = p.color;
    
    if (theme === 'autumn') {
        // Leaf shape
        ctx.beginPath();
        ctx.ellipse(0, 0, p.size, p.size * 0.6, 0, 0, Math.PI * 2);
        ctx.fill();
    } else if (theme === 'blossom') {
        // Petal
        ctx.beginPath();
        ctx.arc(0, 0, p.size, 0, Math.PI * 2);
        ctx.fill();
    } else if (theme === 'frost') {
        // Snowflake
        ctx.beginPath();
        for (let i = 0; i < 6; i++) {
            const angle = (i / 6) * Math.PI * 2;
            ctx.moveTo(0, 0);
            ctx.lineTo(Math.cos(angle) * p.size * 2, Math.sin(angle) * p.size * 2);
        }
        ctx.stroke();
    } else if (theme === 'cybercore') {
        // Digital particle
        ctx.fillRect(-p.size/2, -p.size/2, p.size, p.size);
    } else {
        // Default circle
        ctx.beginPath();
        ctx.arc(0, 0, p.size, 0, Math.PI * 2);
        ctx.fill();
    }
    
    ctx.restore();
}

export function stopSeasonalEffects() {
    const canvas = document.getElementById('seasonal-effects');
    if (canvas) canvas.remove();
}
// Oxide Browser — Theme Management

export function initializeThemes() {
    // Theme is applied in app.js applyTheme()
    // This module could handle dynamic theme switching
}

export const themes = {
    autumn: {
        id: 'autumn',
        name: 'Autumn',
        dark: true,
        colors: {
            bg: '#1E1510',
            surface: '#2A1D14',
            'surface-2': '#3A2A1D',
            deep: '#150E0A',
            border: '#54402E',
            text: '#F4E8D8',
            muted: '#BFA98F',
            accent: '#EE8434',
            'accent-2': '#D4A24C',
            olive: '#8FA84B',
        },
    },
};

export function getTheme(themeId) {
    return themes[themeId] || themes.autumn;
}

export function applyThemeVariables(theme) {
    const root = document.documentElement;
    Object.entries(theme.colors).forEach(([key, value]) => {
        root.style.setProperty(`--${key}`, value);
    });
}

export function getAvailableThemes() {
    return Object.values(themes);
}
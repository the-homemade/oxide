// Oxide Browser — Version Info

export const version = '0.1.0';
export const brandName = 'Oxide';
export const buildDate = new Date().toISOString().split('T')[0];

export function getVersion() {
    return version;
}

export function getBrandName() {
    return brandName;
}

export function getUserAgent() {
    return `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Oxide/${version} Chrome/120.0.0.0 Safari/537.36`;
}
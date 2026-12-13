// Oxide Browser — Version Information
// This file is generated at build time

// Version will be replaced at build time by the build script
export const VERSION = '__OXIDE_VERSION__';
export const BUILD_DATE = '__OXIDE_BUILD_DATE__';
export const COMMIT_HASH = '__OXIDE_COMMIT_HASH__';
export const RUST_VERSION = '__OXIDE_RUST_VERSION__';

export function getVersion() {
    return VERSION;
}

export function getFullVersion() {
    return `${VERSION} (${BUILD_DATE})`;
}

export function getUserAgent() {
    return `Oxide/${VERSION} (${navigator.platform})`;
}
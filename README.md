# Oxide Browser

Oxide is a small desktop web browser written in Rust. It uses [`tao`](https://crates.io/crates/tao) for windows and [`wry`](https://crates.io/crates/wry) to embed each platform's native webview. It does not ship its own rendering engine: pages are rendered by WebView2 on Windows, WKWebView on macOS and WebKitGTK on Linux.

MVP features: tabs (including a private window), an address bar that tells URLs from searches, bookmarks with a bookmarks bar, history with "most visited" tiles on New Tab, session restore, built-in ad and tracker blocking (EasyList + EasyPrivacy), downloads, a local password vault, and TOML settings.

Power-user layout features (no AI, no telemetry):

- **Vertical Tabs** — switch the tab strip to a 232 px left sidebar (collapsible to a 52 px icon rail). Toggle in Settings → Appearance, the toolbar / `...` menu, or `Ctrl+Shift+V`.
- **Split View** — show two tabs side by side, with a draggable divider, pane focus, Swap Panes, and Close Split. Toggle with the split toolbar button, the `...` menu, or `Ctrl+Shift+S`.
- **Reader View** — distraction-free article view for `http://` / `https://` pages, with font, size, and column-width controls. Toggle with the book icon in the address bar or `Ctrl+Alt+R`.
- **Passwords** — local encrypted vault (`oxide://passwords`) with a master password, auto-lock, generator, CSV import/export, and user-initiated autofill. Private windows cannot use the vault. Toggle with the `...` menu or `Ctrl+Shift+P`.
- **Command Palette** — `Ctrl+K` (or the `...` menu) searches open tabs, browser actions, bookmarks, recent history, and themes, with URL/search fallbacks. Works on internal pages and live sites, including Split View and Vertical Tabs.
- **Themes & `.tob` files** — Warm Autumn plus Midnight Slate, Forest Moss, Ember Rose, Nordic Dusk, and Parchment Light. Custom themes live in `themes/` as validated JSON `.tob` files and can be imported or exported from Settings → Appearance.
- **Extensions** — Chrome `.crx` / unpacked MV2 & MV3 and Firefox `.xpi` / unpacked WebExtensions. Supported in v1: content scripts on `http://` and `https://` pages, isolated action popups, persistent `storage.local` / `storage.sync`, and i18n. `webRequest`, `declarativeNetRequest`, and background service workers are out of scope. Install from Settings → Extensions. Private windows cannot install extensions; extensions stay off in private windows unless you turn on **Allow in Private Windows**.

> **Status:** early MVP. Check the feature list below against what actually builds before relying on any of it.

## Branding

The product name is defined in one place, `src/brand.rs` (`BRAND_NAME`, currently `"Oxide"`), together with `BRAND_WORDMARK`, `BRAND_TAG`, `SCHEME` (`oxide`, used for `oxide://` internal pages) and `APP_DIR_NAME`. The small brand tag `{th}` (`BRAND_TAG`) is drawn in the **VCR OSD Mono** font, which is bundled at `assets/fonts/VCR_OSD_Mono.ttf`. The logo is `assets/logo.svg`.

## Build & run

Requirements: Rust **1.89** or newer (`rust-version` in `Cargo.toml`), plus the platform webview described below. The locked dependencies currently need at least 1.89 (`uuid` 1.29 as a dev-dependency; `icu_*` 2.4 needs 1.88). If the build fails with "requires rustc …", update to a current stable toolchain.

```bash
cargo build            # debug build
cargo build --release  # optimized build
cargo run              # build and launch
cargo test             # unit tests
```

### Where files are stored

`directories::ProjectDirs` picks the folders, using `APP_DIR_NAME` (`oxide-browser`):

| | Settings (`config.toml`) | Data (`oxide.db`, `adblock/`) |
|---|---|---|
| Windows | `%APPDATA%\oxide-browser\config\` | `%APPDATA%\oxide-browser\data\` |
| macOS | `~/Library/Application Support/oxide-browser/` | `~/Library/Application Support/oxide-browser/` |
| Linux | `$XDG_CONFIG_HOME/oxide-browser/` (usually `~/.config/oxide-browser/`) | `$XDG_DATA_HOME/oxide-browser/` (usually `~/.local/share/oxide-browser/`) |

Custom themes are stored as individual `.tob` files in `<config dir>/themes/`. The active theme id is saved in `config.toml` as `active_theme` (default `warm-autumn`).

Downloads go to the system Downloads folder.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+T` | New tab |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+Shift+V` | Toggle Vertical Tabs |
| `Ctrl+Shift+S` | Toggle Split View |
| `Ctrl+Alt+R` | Toggle Reader View |
| `Ctrl+Shift+B` | Show / hide bookmarks bar |
| `Ctrl+L` | Focus address bar |
| `Ctrl+F` | Find in page |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+P` | Passwords |
| `Ctrl+K` | Command Palette |

## OS support

| OS | Webview | Status | Notes and limits |
|---|---|---|---|
| Windows 10/11 | WebView2 (Chromium) | **Primary target** | Needs the WebView2 Runtime. It comes preinstalled on Windows 11 and on most up-to-date Windows 10 machines. WebView2 is the only desktop backend where the app can hook every sub-resource request, through the WebView2 `WebResourceRequested` event (`webview2-com` is already a Windows dependency). That hook is what network-level ad blocking needs. |
| macOS | WKWebView | Secondary, not yet verified | `wry` 0.57 has no API for intercepting sub-resource requests on macOS. Network blocking would need native `WKContentRuleList` integration outside `wry`. Cosmetic (CSS) hiding can still work through injected scripts. Live-page shortcuts, including `Cmd+K` for the Command Palette, are not yet wired on macOS; they work when the chrome UI has focus. Toolbar popovers use a borderless floating popup window so they can paint over a live page. |
| Linux | WebKitGTK 4.1 (via `wry`/`webkit2gtk`) | Secondary, not yet verified | Needs the system libraries `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libsoup-3.0-dev` and their runtime packages. `wry` 0.57 has no sub-resource interception API on Linux. WebKitGTK's own content filters are not exposed by `wry`. On Linux, `wry` builds the webview as a GTK child, so the window setup has to use the GTK integration. Wayland support depends on that setup. `wry`'s `with_download_started_handler` may not fire on Linux/WebKitGTK, so browser-initiated downloads can land in the working directory instead of `~/Downloads` and `oxide://downloads`. Windows WebView2 remains the primary target. |

**About ad blocking:** `wry` 0.57 does not offer a general "intercept every request" callback on any desktop platform. `src/adblock_engine.rs` decides whether a request should be blocked, but it can only cancel requests where the app installs a platform hook (WebView2 on Windows). On macOS and Linux, only cosmetic filtering can be relied on unless such a hook is added. The UI's `AdblockStats.request_blocking_supported` flag should report this truthfully for each platform.

**About downloads on Linux:** Oxide points native downloads at `~/Downloads` through `wry`'s `with_download_started_handler`. That callback may not fire on Linux/WebKitGTK, so a browser-initiated download can be written to the process working directory and never show up in `~/Downloads` or on `oxide://downloads`. Windows WebView2 remains the primary target, and download handling is verified there.

## CI & Releases

GitHub Actions runs [`.github/workflows/ci.yml`](.github/workflows/ci.yml) on pushes to `main` and on pull requests that target `main`. CI checks `ui/chrome.js` with `node --check`, then installs stable Rust (the crate requires 1.89 or newer) and runs `cargo test` plus a build on Ubuntu with GTK3 and WebKitGTK 4.1, and on Windows with a `--release` build to confirm the WebView2 target compiles.

To cut a release, push a `v*` tag such as `v0.1.0`:

```bash
git tag v0.1.0
git push origin v0.1.0
```

[`.github/workflows/release.yml`](.github/workflows/release.yml) then builds `oxide-browser` in `--release` mode for Windows (`x86_64-pc-windows-msvc`) and Linux (`x86_64-unknown-linux-gnu`). Each archive contains the binary, `README.md`, `LICENSE`, the `ui/` and `assets/` files the browser loads at runtime, and a `SHA256SUMS.txt`. The workflow publishes a GitHub Release with `oxide-browser-<version>-windows-x86_64.zip`, `oxide-browser-<version>-linux-x86_64.tar.gz`, and a combined `SHA256SUMS.txt`. Running the Release workflow from the Actions tab (`workflow_dispatch`) builds the same archives and uploads them as workflow artifacts without creating a GitHub Release.

## Modules

| File | Purpose |
|---|---|
| `src/app.rs` | Window/tab coordinator, IPC routing, private-window policy, session restore |
| `src/webview.rs` | `tao` + `wry` windows, chrome/tab webviews, `oxide://` protocol, download hooks |
| `src/ipc.rs` | Typed chrome ↔ Rust IPC commands and events |
| `src/tabs.rs` | Tab strip state, split-view panes, per-tab back/forward history, internal pages |
| `src/layout.rs` | Chrome, vertical-sidebar, and split-pane bounds math |
| `src/popup.rs` | Floating popup window math and native menu layer |
| `src/reader.rs` | Reader View extraction helpers and HTML sanitization |
| `src/config.rs` | TOML settings, search engines, tab layout, ad-block allowlist helpers, OS paths |
| `src/storage.rs` | SQLite bookmarks, history, top sites, session restore |
| `src/url.rs` | Address-bar resolution (URL vs search), scheme allowlist, `oxide://` pages, security state |
| `src/adblock_engine.rs` | `adblock`-crate engine, list updater, allowlist, daily counter |
| `src/downloads.rs` | Download tracking, filename sanitizing, collision-free paths |
| `src/vault.rs` | Encrypted local password vault (Argon2id + AES-256-GCM), generator, CSV, origin matching |
| `src/themes.rs` | Built-in themes, `.tob` validation, custom theme CRUD, atomic export |
| `src/palette.rs` | Command Palette query matching and ranking |
| `src/extensions/` | CRX/XPI/unpacked install, manifests, match patterns, storage, i18n, content-script injection |
| `src/ext_popup.rs` | Isolated `oxide-ext://` action popup window, CSP, and gated extension IPC |

### `.tob` theme files

A `.tob` file is UTF-8 JSON with a `.tob` extension. Unknown fields are rejected. Colors must be `#RGB` or `#RRGGBB`. Files larger than 32 KiB are rejected.

```json
{
  "format": "oxide-theme",
  "version": 1,
  "id": "warm-autumn",
  "name": "Warm Autumn",
  "author": "Oxide",
  "description": "Default dark warm autumn palette.",
  "colors": {
    "bg": "#1E1510",
    "surface": "#2A1D14",
    "surface_2": "#3A2A1D",
    "deep": "#150E0A",
    "border": "#54402E",
    "text": "#F4E8D8",
    "muted": "#BFA98F",
    "accent": "#EE8434",
    "accent_2": "#D4A24C",
    "olive": "#8FA84B"
  }
}
```

The chrome applies tokens with `document.documentElement.style.setProperty` and escapes theme names with `esc()`. Export writes `<slug>.tob` from Rust into the Downloads folder (temp file + rename) because the chrome webview cannot navigate to `blob:` URLs.

### Chrome / tab security boundary

The chrome webview is the only view with an IPC handler. It loads the UI through the `oxide://` protocol, which serves files from `ui/` and `assets/` only. Chrome navigation is limited to that protocol (`oxide://` on Linux/macOS; on Windows/Android the exact rewritten host `oxide.localhost` is also accepted). Tab webviews have **no** IPC handler and cannot navigate into the internal UI origin or `oxide-ext://`, so a page cannot call browser commands or impersonate Settings/History. Address-bar navigation allowlists `http`, `https`, `oxide`, `about`, and `file`; `javascript:`, `data:`, and `view-source:` are treated as searches and are never stored in history or New Tab shortcuts.

Extension action popups use a separate borderless window and `WebContext`. They load `oxide-ext://<ext_id>/...` (on Windows, `http://oxide-ext.<ext_id>/...`) and a small permission-gated IPC surface. Content scripts receive a read-only `browser` / `chrome` shim with no IPC bridge.

## Manual test checklist

- [ ] **Navigation:** `example.com` loads `https://example.com/`. `rust lang` searches with the selected engine. `localhost:3000` works. With HTTPS-only on, `http://example.com` becomes `https://`. The lock icon shows for HTTPS, and `oxide://settings` shows as internal.
- [ ] **Tabs & private window:** open, close, reorder and switch tabs. Reopen a closed tab. Right-click a tab → Delete Multiple Tabs closes tabs to the left/right (or above/below in Vertical Tabs) while keeping the right-clicked tab. A private window does not write history or session data.
- [ ] **Bookmarks & bar:** star a page and unstar it. The bookmark appears on the bookmarks bar. Toggle the bar in Settings. Delete a bookmark from the Bookmarks page.
- [ ] **History & top sites:** visited pages show up in History. Search and clear history both work. New Tab tiles show the most visited sites and never list `oxide://` pages.
- [ ] **Session restore:** with startup set to "continue", quit with several tabs open and relaunch. The same tabs come back. With "new tab", a fresh New Tab opens.
- [ ] **Ad block:** the shield shows the blocked count for the page and for today. On a live `https://` page the shield popover is visible in horizontal tabs, vertical tabs, and Split View, and the page stays visible below it. Toolbar popovers inset the live tab webview so chrome can draw the menu; if that would leave less than 24 px of page, the tab webview hides instead. Clicking the inset page dismisses the popover on Windows and Linux. On macOS, tab focus is not wired, so click-outside does not dismiss an open popover; use Esc or click the chrome. Turn the master switch off, and ads load again. Turn blocking off for one site, and it stays off after a restart. Disconnect from the network and relaunch: blocking still works from the cache or the built-in rules.
- [ ] **Downloads:** download a file. It lands in the Downloads folder. Downloading the same file again creates `name (1).ext`. The Downloads page lists it.
- [ ] **Settings persistence:** change the search engine, accent, zoom, bookmarks bar, tab layout, ad block and HTTPS-only settings, then restart. All of them are kept.
- [ ] **Vertical tabs:** `Ctrl+Shift+V` hides the top tab strip and shows the left sidebar. Collapse it to the icon rail. Tab webviews sit to the right of the sidebar with no overlap. The Private badge stays visible.
- [ ] **Split view:** `Ctrl+Shift+S` opens a second pane. Click a pane to focus it (accent indicator). Drag the divider, double-click to reset 50/50, Swap Panes, Close Split. Closing either split tab exits split cleanly.
- [ ] **Reader View:** on an article page, `Ctrl+Alt+R` or the book icon opens Reader View. Change font, size, and width, then Exit Reader View to restore the live page.
- [ ] **Passwords:** `Ctrl+Shift+P` opens `oxide://passwords`. Create a master password, add a login, Reveal/Hide, Copy, lock, and unlock. Generate a password. Export and re-import CSV. On an `https://` page the key icon lists matching logins for that exact origin; Fill populates the form. A private window shows that passwords are unavailable and hides the key icon. Auto-lock timeout in Settings is kept after restart.
- [ ] **Command Palette:** `Ctrl+K` opens the palette on New Tab and on a live `https://` page, including Split View and Vertical Tabs. The page does not paint over the palette. Category labels stay in their own column and do not overlap titles. Arrow keys wrap, Enter runs the selection, Esc or backdrop click closes and restores tab webviews. `Ctrl+T`, `Ctrl+Tab`, `Ctrl+1–9`, `Ctrl+H`, and `Ctrl+J` close the palette first so overlay state stays in sync. Search finds tabs, actions, bookmarks, history, and themes. Typing a host offers “Go to …”; other text offers “Search …”. On macOS, `Cmd+K` from a live web page is not yet wired.
- [ ] **Themes:** Settings → Appearance lists built-in and custom themes with swatches. Apply Forest Moss and Parchment Light and confirm Settings, New Tab, Reader View, and the palette stay readable, including danger and empty-state text. Duplicate & Customize opens the editor for the new copy. New custom theme creates a new file instead of overwriting the active custom theme. Save stays open if validation fails. Export `.tob` lands in Downloads without changing the Downloads folder permissions. Import the exported file. Restart keeps the active theme and saved accent preset. A private window can switch themes for the session but cannot save, import, export, or delete custom themes, and launching with `--private` does not create `<config>/themes`.
- [ ] **Extensions:** Settings → Extensions installs `tests/fixtures/extensions/chrome-mv3-sample.crx`, `firefox-sample.xpi`, or an unpacked folder. The puzzle-piece button lists enabled extensions; pin up to six. Clicking an extension with a popup opens an isolated window, not the chrome UI. On `https://example.com/` the sample content scripts run; they do not run on `oxide://` pages. A private window cannot install extensions.

## Known issues

- **Rust version:** the crate requires Rust 1.89 or newer. Use a current stable toolchain.
- **`AdblockEngine` is not `Send`/`Sync`.** `adblock` 0.13 is built with its default `single-thread` feature. Code that puts it in an `Arc<Mutex<_>>` or moves it to another thread will not compile; keep it on the UI thread, e.g. in an `Rc<RefCell<_>>`. Alternatively, disable that feature in `Cargo.toml`: `adblock = { version = "0.13", default-features = false, features = ["embedded-domain-resolver", "full-regex-handling"] }`. The crate's README says this makes `Engine` `Send + Sync`.

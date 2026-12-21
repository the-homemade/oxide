# Oxide Browser

Oxide is a small desktop web browser written in Rust. It uses [`tao`](https://crates.io/crates/tao) for windows and [`wry`](https://crates.io/crates/wry) to embed each platform's native webview. It does not ship its own rendering engine: pages are rendered by WebView2 on Windows, WKWebView on macOS and WebKitGTK on Linux.

Planned MVP features: tabs (including a private window), an address bar that tells URLs from searches, bookmarks with a bookmarks bar, history with "most visited" tiles on New Tab, session restore, built-in ad and tracker blocking (EasyList + EasyPrivacy), downloads, and TOML settings.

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

Downloads go to the system Downloads folder.

## OS support

| OS | Webview | Status | Notes and limits |
|---|---|---|---|
| Windows 10/11 | WebView2 (Chromium) | **Primary target** | Needs the WebView2 Runtime. It comes preinstalled on Windows 11 and on most up-to-date Windows 10 machines. WebView2 is the only desktop backend where the app can hook every sub-resource request, through the WebView2 `WebResourceRequested` event (`webview2-com` is already a Windows dependency). That hook is what network-level ad blocking needs. |
| macOS | WKWebView | Secondary, not yet verified | `wry` 0.57 has no API for intercepting sub-resource requests on macOS. Network blocking would need native `WKContentRuleList` integration outside `wry`. Cosmetic (CSS) hiding can still work through injected scripts. |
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
| `src/tabs.rs` | Tab strip state, per-tab back/forward history, internal pages |
| `src/config.rs` | TOML settings, search engines, ad-block allowlist helpers, OS paths |
| `src/storage.rs` | SQLite bookmarks, history, top sites, session restore |
| `src/url.rs` | Address-bar resolution (URL vs search), scheme allowlist, `oxide://` pages, security state |
| `src/adblock_engine.rs` | `adblock`-crate engine, list updater, allowlist, daily counter |
| `src/downloads.rs` | Download tracking, filename sanitizing, collision-free paths |

### Chrome / tab security boundary

The chrome webview is the only view with an IPC handler. It loads the UI through the `oxide://` protocol, which serves files from `ui/` and `assets/` only. Chrome navigation is limited to that protocol (`oxide://` on Linux/macOS; on Windows/Android the exact rewritten host `oxide.localhost` is also accepted). Tab webviews have **no** IPC handler and cannot navigate into the internal UI origin, so a page cannot call browser commands or impersonate Settings/History. Address-bar navigation allowlists `http`, `https`, `oxide`, `about`, and `file`; `javascript:`, `data:`, and `view-source:` are treated as searches and are never stored in history or New Tab shortcuts.

## Manual test checklist

- [ ] **Navigation:** `example.com` loads `https://example.com/`. `rust lang` searches with the selected engine. `localhost:3000` works. With HTTPS-only on, `http://example.com` becomes `https://`. The lock icon shows for HTTPS, and `oxide://settings` shows as internal.
- [ ] **Tabs & private window:** open, close, reorder and switch tabs. Reopen a closed tab. A private window does not write history or session data.
- [ ] **Bookmarks & bar:** star a page and unstar it. The bookmark appears on the bookmarks bar. Toggle the bar in Settings. Delete a bookmark from the Bookmarks page.
- [ ] **History & top sites:** visited pages show up in History. Search and clear history both work. New Tab tiles show the most visited sites and never list `oxide://` pages.
- [ ] **Session restore:** with startup set to "continue", quit with several tabs open and relaunch. The same tabs come back. With "new tab", a fresh New Tab opens.
- [ ] **Ad block:** the shield shows the blocked count for the page and for today. Turn the master switch off, and ads load again. Turn blocking off for one site, and it stays off after a restart. Disconnect from the network and relaunch: blocking still works from the cache or the built-in rules.
- [ ] **Downloads:** download a file. It lands in the Downloads folder. Downloading the same file again creates `name (1).ext`. The Downloads page lists it.
- [ ] **Settings persistence:** change the search engine, accent, zoom, bookmarks bar, ad block and HTTPS-only settings, then restart. All of them are kept.

## Known issues

- **Rust version:** the crate requires Rust 1.89 or newer. Use a current stable toolchain.
- **`AdblockEngine` is not `Send`/`Sync`.** `adblock` 0.13 is built with its default `single-thread` feature. Code that puts it in an `Arc<Mutex<_>>` or moves it to another thread will not compile; keep it on the UI thread, e.g. in an `Rc<RefCell<_>>`. Alternatively, disable that feature in `Cargo.toml`: `adblock = { version = "0.13", default-features = false, features = ["embedded-domain-resolver", "full-regex-handling"] }`. The crate's README says this makes `Engine` `Send + Sync`.

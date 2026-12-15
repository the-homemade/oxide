# oxide browser

> a privacy-focused, ai-enhanced web browser built with rust, cef/webview2, and a modern webview ui.

[![rust](https://img.shields.io/badge/rust-1.75+-orange.svg)](https://www.rust-lang.org)
[![license](https://img.shields.io/badge/license-mit%2Fapache--2.0-blue.svg)](license)
[![build](https://img.shields.io/badge/build-passing-brightgreen.svg)]()

---

## features

### phase 1 — core browser
- **multi-tab browsing** with drag-to-reorder, pinning, muting, groups
- **address bar** with search suggestions, bookmarks, site info
- **sidebar** with workspaces, messengers, music, reading list, history, downloads, extensions
- **new tab page** with quick links, recent history, search
- **command bar** (ctrl+k) for rapid actions
- **ai assistant panel** (phase 2) — page summarization, explanation, translation

### phase 2 — branding
- **"th" vcr osd mark** in phosphor green (#00ff41)
- **warm autumn dark theme** with css custom properties
- **system font stack** with inter fallback

### phase 3 — privacy & security (in progress)
- **ad blocker** — easylist/easyprivacy request interception
- **vault** — encrypted credential storage (passwords, cards, passkeys)
- **sync** — end-to-end encrypted cloud sync
- **panic lock** — emergency hotkey (clears session, locks vault)

### phase 4 — extras (planned)
- **extensions api** (manifest v3 compatible)
- **theme engine** with marketplace
- **mobile companion** (react native)

---

## architecture

```
oxide/
├── oxide-core/          # core types, config, ipc protocol, engine trait
├── oxide-shell/         # window management (wry/tao), ipc handler, hotkeys
├── oxide-engine-cef/    # cef engine implementation (stub)
├── oxide-engine-wry/    # wry/webview2 engine (disabled: send/sync issues)
├── oxide-webview/       # browser ui (html/css/js — runs in webview)
├── oxide-ipc/           # ipc runtime (invoke, events, channels)
├── oxide-ai/            # ai integration (phase 2)
├── oxide-privacy/       # ad blocker, vault, sync, panic lock (phase 3)
├── oxide-extensions/    # extensions framework (phase 4)
├── oxide-themes/        # theme engine (phase 4)
└── oxide-crypto/        # cryptographic primitives
```

### tech stack

| layer | technology |
|-------|------------|
| language | rust 2021 edition |
| async runtime | tokio |
| windowing | wry (webview2 on windows) + tao |
| web engine | cef (primary) / webview2 (fallback) |
| ui | html5 + css variables + vanilla js (es modules) |
| config | toml + serde |
| logging | tracing + tracing-subscriber |
| crypto | chacha20poly1305, argon2, x25519-dalek |

---

## quick start

### prerequisites
- **rust 1.75+** (`rustup update`)
- **windows 10/11** (webview2 runtime required)
- **visual studio build tools** (for cef linking)

### build & run
```bash
# clone
git clone https://github.com/your-org/oxide.git
cd oxide

# build (debug)
cargo build --bin oxide

# run
cargo run --bin oxide

# release build
cargo build --release --bin oxide
./target/release/oxide
```

### configuration
config file: `%appdata%\oxide\config.toml` (windows) / `~/.config/oxide/config.toml` (linux/macos)

```toml
# example config.toml
[window]
width = 1280
height = 800
tab_bar_position = "top"

[theme]
name = "autumn"
custom_css = ""

[privacy]
adblock_enabled = true
adblock_lists = ["easylist", "easyprivacy"]
panic_lock_hotkey = "ctrl+shift+x"

[sync]
enabled = false
endpoint = "https://sync.oxide-browser.org"
```

---

## theming (css variables)

oxide uses a **css custom property** theme system. the default **autumn dark** theme:

```css
/* themes/autumn.css */
:root {
  /* base */
  --bg-primary: #1a1612;
  --bg-secondary: #231d18;
  --bg-tertiary: #2d251f;
  --bg-hover: #3a3028;
  --bg-active: #45382e;

  /* text */
  --fg-primary: #f5ede3;
  --fg-secondary: #d4c4b0;
  --fg-muted: #9a8a7a;
  --fg-inverse: #1a1612;

  /* accent (phosphor green) */
  --accent-primary: #00ff41;
  --accent-secondary: #00cc33;
  --accent-muted: #004411;
  --accent-glow: rgba(0, 255, 65, 0.4);

  /* semantic */
  --border-primary: #3a3028;
  --border-focus: #00ff41;
  --danger: #ff3333;
  --warning: #ffaa00;
  --success: #00cc66;
  --info: #0099ff;

  /* shadows & effects */
  --shadow-sm: 0 1px 2px rgba(0,0,0,0.3);
  --shadow-md: 0 4px 12px rgba(0,0,0,0.4);
  --shadow-lg: 0 8px 24px rgba(0,0,0,0.5);
  --glow-accent: 0 0 12px var(--accent-glow);

  /* typography */
  --font-sans: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, sans-serif;
  --font-mono: "JetBrains Mono", "Fira Code", Consolas, monospace;
  --font-vcr: "VCR OSD Mono", "VT323", monospace;

  /* spacing */
  --space-xs: 2px;
  --space-sm: 4px;
  --space-md: 8px;
  --space-lg: 12px;
  --space-xl: 16px;
  --space-2xl: 24px;

  /* radius */
  --radius-sm: 3px;
  --radius-md: 6px;
  --radius-lg: 10px;
  --radius-full: 9999px;

  /* transitions */
  --transition-fast: 80ms ease;
  --transition-normal: 160ms ease;
  --transition-slow: 240ms ease;

  /* z-index */
  --z-dropdown: 100;
  --z-modal: 200;
  --z-toast: 300;
  --z-tooltip: 400;
}

/* brand mark — "th" in vcr osd */
.brand-mark {
  font-family: var(--font-vcr);
  font-size: 1.125rem;
  font-weight: 400;
  color: var(--accent-primary);
  text-shadow: var(--glow-accent);
  letter-spacing: -0.02em;
  user-select: none;
}
```

### adding a custom theme
1. create `themes/my-theme.css` with your `:root` overrides
2. add to `index.html`:
   ```html
   <link rel="stylesheet" id="theme-stylesheet" href="themes/my-theme.css">
   ```
3. switch via settings → appearance → theme

---

## keyboard shortcuts

| shortcut | action |
|----------|--------|
| `ctrl+t` | new tab |
| `ctrl+w` | close tab |
| `ctrl+shift+t` | reopen closed tab |
| `ctrl+tab` / `ctrl+shift+tab` | next / previous tab |
| `ctrl+1-9` | switch to tab 1-9 |
| `ctrl+l` | focus address bar |
| `ctrl+k` | open command bar |
| `ctrl+shift+b` | toggle sidebar |
| `ctrl+h` | open history panel |
| `ctrl+j` | open downloads panel |
| `ctrl+shift+x` | **panic lock** (phase 3) |
| `f5` / `ctrl+r` | reload |
| `ctrl+shift+i` | devtools |

---

## development

### project structure (key files)
```
oxide-webview/
├── index.html           # main html structure
├── app.js               # app entry point, state, initialization
├── ipc.js               # ipc bridge (window.__oxide_invoke)
├── tabs.js              # tab strip management
├── navigation.js        # address bar, navigation
├── sidebar.js           # sidebar panels
├── themes.js            # theme switching
├── shortcuts.js         # keyboard shortcuts
├── styles/
│   ├── main.css         # core styles (css variables)
│   └── components.css   # component styles
└── themes/
    ├── autumn.css       # default warm dark theme
    └── ...
```

### ipc protocol (webview ↔ rust)
```javascript
// webview → rust (invoke)
await window.oxide.invoke('TabCreate', { window_id, config });
await window.oxide.invoke('Navigate', { window_id, tab_id, url: 'https://example.com' });

// rust → webview (events)
window.__oxide_on('TabCreated', (data) => { ... });
window.__oxide_on('NavigationComplete', (data) => { ... });
```

### adding a new ipc command
1. **define** in `oxide-core/src/ipc.rs` → `IpcCommand` enum
2. **handle** in `oxide-shell/src/ipc_handler.rs` → `handle_command`
3. **expose** in `oxide-webview/ipc.js` → `window.oxide.<command>`
4. **call** from ui: `await window.oxide.invoke('CommandName', { ... })`

---

## testing

```bash
# unit tests
cargo test --workspace

# integration tests (requires running browser)
cargo test --test integration -- --nocapture

# lint
cargo clippy --workspace -- -D warnings

# format
cargo fmt --all --check
```

---

## release

### windows (msi installer)
```bash
cargo install cargo-wix
cargo wix --bin oxide
```

### portable zip
```bash
cargo build --release --bin oxide
# package target/release/oxide.exe with oxide-webview/ assets
```

---

## contributing

1. fork the repository
2. create a feature branch: `git checkout -b feature/amazing-feature`
3. commit changes: `git commit -m 'feat: add amazing feature'`
4. push: `git push origin feature/amazing-feature`
5. open a pull request

### commit convention (conventional commits)
```
feat:     new feature
fix:      bug fix
docs:     documentation only
style:    formatting, missing semicolons, etc.
refactor: code change that neither fixes a bug nor adds a feature
perf:     performance improvement
test:     adding missing tests
chore:    maintenance tasks
```

example: `git commit -m 'feat(privacy): implement ad blocker request interception'`

---

## license

dual-licensed under **mit or apache-2.0** at your option.

see [license-mit](license-mit) and [license-apache](license-apache).

---

## acknowledgments

- [wry](https://github.com/tauri-apps/wry) — webview abstraction
- [tao](https://github.com/tauri-apps/tao) — window event loop
- [cef](https://bitbucket.org/chromiumembedded/cef) — chromium embedded framework
- [vcr osd mono](https://www.dafont.com/vcr-osd-mono.font) — brand font
- [phosphor icons](https://phosphoricons.com/) — icon inspiration

---

<div align="center">
  <span class="brand-mark">th</span>
  <br>
  <sub>built with rust</sub>
</div>
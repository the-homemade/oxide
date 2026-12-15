# Oxide Browser

> A privacy-focused, AI-enhanced web browser built with Rust, CEF/WebView2, and a modern webview UI.

[![Rust](https://img.shields.io/badge/rust-1.75+-orange.svg)](https://www.rust-lang.org)
[![License](https://img.shields.io/badge/license-MIT%2FApache--2.0-blue.svg)](LICENSE)
[![Build](https://img.shields.io/badge/build-passing-brightgreen.svg)]()

---

## ✨ Features

### Phase 1 — Core Browser ✅
- **Multi-tab browsing** with drag-to-reorder, pinning, muting, groups
- **Address bar** with search suggestions, bookmarks, site info
- **Sidebar** with workspaces, messengers, music, reading list, history, downloads, extensions
- **New Tab Page** with quick links, recent history, search
- **Command Bar** (Ctrl+K) for rapid actions
- **AI Assistant Panel** (Phase 2) — page summarization, explanation, translation

### Phase 2 — Branding ✅
- **"th" VCR OSD mark** in phosphor green (#00FF41)
- **Warm Autumn Dark Theme** with CSS custom properties
- **System font stack** with Inter fallback

### Phase 3 — Privacy & Security (In Progress)
- 🔒 **Ad Blocker** — EasyList/EasyPrivacy request interception
- 🔐 **Vault** — Encrypted credential storage (passwords, cards, passkeys)
- ☁️ **Sync** — End-to-end encrypted cloud sync
- 🚨 **Panic Lock** — Emergency hotkey (clears session, locks vault)

### Phase 4 — Extras (Planned)
- 📦 **Extensions API** (Manifest V3 compatible)
- 🎨 **Theme Engine** with marketplace
- 📱 **Mobile Companion** (React Native)

---

## 🏗 Architecture

```
oxide/
├── oxide-core/          # Core types, config, IPC protocol, engine trait
├── oxide-shell/         # Window management (wry/tao), IPC handler, hotkeys
├── oxide-engine-cef/    # CEF engine implementation (stub)
├── oxide-engine-wry/    # Wry/WebView2 engine (disabled: Send/Sync issues)
├── oxide-webview/       # Browser UI (HTML/CSS/JS — runs in webview)
├── oxide-ipc/           # IPC runtime (invoke, events, channels)
├── oxide-ai/            # AI integration (Phase 2)
├── oxide-privacy/       # Ad blocker, vault, sync, panic lock (Phase 3)
├── oxide-extensions/    # Extensions framework (Phase 4)
├── oxide-themes/        # Theme engine (Phase 4)
└── oxide-crypto/        # Cryptographic primitives
```

### Tech Stack
| Layer | Technology |
|-------|------------|
| **Language** | Rust 2021 edition |
| **Async Runtime** | Tokio |
| **Windowing** | wry (WebView2 on Windows) + tao |
| **Web Engine** | CEF (primary) / WebView2 (fallback) |
| **UI** | HTML5 + CSS Variables + Vanilla JS (ES Modules) |
| **Config** | TOML + serde |
| **Logging** | tracing + tracing-subscriber |
| **Crypto** | chacha20poly1305, argon2, x25519-dalek |

---

## 🚀 Quick Start

### Prerequisites
- **Rust 1.75+** (`rustup update`)
- **Windows 10/11** (WebView2 runtime required)
- **Visual Studio Build Tools** (for CEF linking)

### Build & Run
```bash
# Clone
git clone https://github.com/your-org/oxide.git
cd oxide

# Build (debug)
cargo build --bin oxide

# Run
cargo run --bin oxide

# Release build
cargo build --release --bin oxide
./target/release/oxide
```

### Configuration
Config file: `%APPDATA%\oxide\config.toml` (Windows) / `~/.config/oxide/config.toml` (Linux/macOS)

```toml
# Example config.toml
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
panic_lock_hotkey = "Ctrl+Shift+X"

[sync]
enabled = false
endpoint = "https://sync.oxide-browser.org"
```

---

## 🎨 Theming (CSS Variables)

Oxide uses a **CSS custom property** theme system. The default **Autumn Dark** theme:

```css
/* themes/autumn.css */
:root {
  /* Base */
  --bg-primary: #1a1612;
  --bg-secondary: #231d18;
  --bg-tertiary: #2d251f;
  --bg-hover: #3a3028;
  --bg-active: #45382e;

  /* Text */
  --fg-primary: #f5ede3;
  --fg-secondary: #d4c4b0;
  --fg-muted: #9a8a7a;
  --fg-inverse: #1a1612;

  /* Accent (Phosphor Green) */
  --accent-primary: #00ff41;
  --accent-secondary: #00cc33;
  --accent-muted: #004411;
  --accent-glow: rgba(0, 255, 65, 0.4);

  /* Semantic */
  --border-primary: #3a3028;
  --border-focus: #00ff41;
  --danger: #ff3333;
  --warning: #ffaa00;
  --success: #00cc66;
  --info: #0099ff;

  /* Shadows & Effects */
  --shadow-sm: 0 1px 2px rgba(0,0,0,0.3);
  --shadow-md: 0 4px 12px rgba(0,0,0,0.4);
  --shadow-lg: 0 8px 24px rgba(0,0,0,0.5);
  --glow-accent: 0 0 12px var(--accent-glow);

  /* Typography */
  --font-sans: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, sans-serif;
  --font-mono: "JetBrains Mono", "Fira Code", Consolas, monospace;
  --font-vcr: "VCR OSD Mono", "VT323", monospace;

  /* Spacing */
  --space-xs: 2px;
  --space-sm: 4px;
  --space-md: 8px;
  --space-lg: 12px;
  --space-xl: 16px;
  --space-2xl: 24px;

  /* Radius */
  --radius-sm: 3px;
  --radius-md: 6px;
  --radius-lg: 10px;
  --radius-full: 9999px;

  /* Transitions */
  --transition-fast: 80ms ease;
  --transition-normal: 160ms ease;
  --transition-slow: 240ms ease;

  /* Z-index */
  --z-dropdown: 100;
  --z-modal: 200;
  --z-toast: 300;
  --z-tooltip: 400;
}

/* Brand Mark — "th" in VCR OSD */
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

### Adding a Custom Theme
1. Create `themes/my-theme.css` with your `:root` overrides
2. Add to `index.html`:
   ```html
   <link rel="stylesheet" id="theme-stylesheet" href="themes/my-theme.css">
   ```
3. Switch via Settings → Appearance → Theme

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
|----------|--------|
| `Ctrl+T` | New tab |
| `Ctrl+W` | Close tab |
| `Ctrl+Shift+T` | Reopen closed tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / Previous tab |
| `Ctrl+1-9` | Switch to tab 1-9 |
| `Ctrl+L` | Focus address bar |
| `Ctrl+K` | Open command bar |
| `Ctrl+Shift+B` | Toggle sidebar |
| `Ctrl+H` | Open history panel |
| `Ctrl+J` | Open downloads panel |
| `Ctrl+Shift+X` | **Panic Lock** (Phase 3) |
| `F5` / `Ctrl+R` | Reload |
| `Ctrl+Shift+I` | DevTools |

---

## 🔧 Development

### Project Structure (Key Files)
```
oxide-webview/
├── index.html           # Main HTML structure
├── app.js               # App entry point, state, initialization
├── ipc.js               # IPC bridge (window.__oxide_invoke)
├── tabs.js              # Tab strip management
├── navigation.js        # Address bar, navigation
├── sidebar.js           # Sidebar panels
├── themes.js            # Theme switching
├── shortcuts.js         # Keyboard shortcuts
├── styles/
│   ├── main.css         # Core styles (CSS variables)
│   └── components.css   # Component styles
└── themes/
    ├── autumn.css       # Default warm dark theme
    └── ...
```

### IPC Protocol (WebView ↔ Rust)
```javascript
// WebView → Rust (invoke)
await window.oxide.invoke('TabCreate', { window_id, config });
await window.oxide.invoke('Navigate', { window_id, tab_id, url: 'https://example.com' });

// Rust → WebView (events)
window.__oxide_on('TabCreated', (data) => { ... });
window.__oxide_on('NavigationComplete', (data) => { ... });
```

### Adding a New IPC Command
1. **Define** in `oxide-core/src/ipc.rs` → `IpcCommand` enum
2. **Handle** in `oxide-shell/src/ipc_handler.rs` → `handle_command`
3. **Expose** in `oxide-webview/ipc.js` → `window.oxide.<command>`
4. **Call** from UI: `await window.oxide.invoke('CommandName', { ... })`

---

## 🧪 Testing

```bash
# Unit tests
cargo test --workspace

# Integration tests (requires running browser)
cargo test --test integration -- --nocapture

# Lint
cargo clippy --workspace -- -D warnings

# Format
cargo fmt --all --check
```

---

## 📦 Release

### Windows (MSI Installer)
```bash
cargo install cargo-wix
cargo wix --bin oxide
```

### Portable ZIP
```bash
cargo build --release --bin oxide
# Package target/release/oxide.exe with oxide-webview/ assets
```

---

## 🤝 Contributing

1. Fork the repository
2. Create a feature branch: `git checkout -b feature/amazing-feature`
3. Commit changes: `git commit -m 'feat: add amazing feature'`
4. Push: `git push origin feature/amazing-feature`
5. Open a Pull Request

### Commit Convention (Conventional Commits)
```
feat:     New feature
fix:      Bug fix
docs:     Documentation only
style:    Formatting, missing semicolons, etc.
refactor: Code change that neither fixes a bug nor adds a feature
perf:     Performance improvement
test:     Adding missing tests
chore:    Maintenance tasks
```

Example: `git commit -m 'feat(privacy): implement ad blocker request interception'`

---

## 📄 License

Dual-licensed under **MIT OR Apache-2.0** at your option.

See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).

---

## 🙏 Acknowledgments

- [wry](https://github.com/tauri-apps/wry) — WebView abstraction
- [tao](https://github.com/tauri-apps/tao) — Window event loop
- [CEF](https://bitbucket.org/chromiumembedded/cef) — Chromium Embedded Framework
- [VCR OSD Mono](https://www.dafont.com/vcr-osd-mono.font) — Brand font
- [Phosphor Icons](https://phosphoricons.com/) — Icon inspiration

---

<div align="center">
  <span class="brand-mark">th</span>
  <br>
  <sub>Built with ❤️ in Rust</sub>
</div>
/*!
 * Oxide Browser — chrome UI logic
 * ---------------------------------------------------------------------------
 * IPC contract — matches src/ipc.rs exactly (Rust side is authoritative).
 *
 * Chrome -> Rust: window.ipc.postMessage(JSON.stringify(msg)); msg is a FLAT object with a
 *   "cmd" field (deny_unknown_fields on the Rust side, so no extra keys are sent):
 *   {cmd:"UiReady"}                          sent once on load; Rust replies with Init + state
 *   {cmd:"NewTab", url?}                     {cmd:"CloseTab", id?}      {cmd:"ReopenClosedTab"}
 *   {cmd:"CloseTabsDirection", id, direction:"before"|"after"}
 *   {cmd:"SelectTab", id}                    {cmd:"ReorderTab", id, to_index}
 *   {cmd:"Navigate", input, tab_id?}         address bar / new-tab search / opening links
 *   {cmd:"Back"} {cmd:"Forward"} {cmd:"Reload"} {cmd:"Stop"}
 *   {cmd:"Zoom", direction:"in"|"out"|"reset"}
 *   {cmd:"FindInPage", query, forward, close}
 *   {cmd:"ToggleBookmark"}                   {cmd:"GetBookmarks"}  {cmd:"DeleteBookmark", id}
 *   {cmd:"GetHistory", limit?, offset?}      {cmd:"SearchHistory", query}
 *   {cmd:"ClearBrowsingData", history, cookies, cache}
 *   {cmd:"GetSettings"}                      {cmd:"UpdateSettings", settings:{partial Config}}
 *   {cmd:"ToggleAdblockMaster", enabled?}    {cmd:"ToggleAdblockSite", host?, enabled?}
 *   {cmd:"GetAdblockStats"}                  {cmd:"GetDownloads"}
 *   {cmd:"NewPrivateWindow"}                 {cmd:"GetNewTabData"}
 *   {cmd:"SaveShortcuts", shortcuts:[{title,url}]}
 *   {cmd:"OpenInternalPage", page:"newtab"|"settings"|"history"|"bookmarks"|"downloads"}
 *   {cmd:"SetChromeOverlay", open, height?, full?}  popover/menu/modal/palette open; full hides the page
 *   {cmd:"ShowChromePopup", x, y, width, height, payload}  float a toolbar popover over the live page
 *   {cmd:"HideChromePopup"}  hide the floating popup
 *   {cmd:"SetChromeLayout", top_height}      tab strip + toolbar (+ bookmarks bar), CSS px
 *   {cmd:"GetThemes"} {cmd:"ApplyTheme", id} {cmd:"SaveTheme", theme} {cmd:"DeleteTheme", id}
 *   {cmd:"DuplicateTheme", id} {cmd:"ExportTheme", id} {cmd:"ImportTheme", contents}
 *
 * Rust -> Chrome: Rust evaluates window.__OXIDE_EVENT__(event) and also fires the "oxide"
 *   CustomEvent on window. event is a FLAT object with an "event" field:
 *   Init {brand:{name,wordmark,tag,tag_font,logo,version}, private, platform}
 *   TabsChanged {tabs:[Tab], groups:[TabGroup], active}
 *   ActiveTabChanged {state:{id,url,title,loading,can_go_back,can_go_forward,secure,zoom,bookmarked,internal,blocked_count}}
 *   Settings {settings:Config}   Bookmarks {bookmarks:[Bookmark]}   BookmarkState {bookmarked}
 *   History {entries:[HistoryEntry], query}   Downloads {downloads:[...]}
 *   AdblockStats {enabled, site_enabled, host, page_blocked, blocked_today, request_blocking_supported}
 *   NewTabData {shortcuts:[{title,url}], most_visited}
 *   Shortcut {action}   FindResult {query, ...optional counts}   Toast {message}   Error {message}
 *   Themes {catalog:{themes,active,private,can_edit}}   ThemeExported {path}
 *   window.__oxide.dispatch(event) is also provided and accepts the {event:...} shape as well
 *   as the generic {type, payload} shape.
 *
 */
(function () {
  "use strict";

  // Oxide's own UI never shows the engine's stock right-click menu (Edge's on
  // Windows). Text fields keep it so Cut/Copy/Paste stay available there.
  document.addEventListener("contextmenu", (e) => {
    const t = e.target;
    const editable = t && t.closest && t.closest("input, textarea, [contenteditable=''], [contenteditable='true']");
    if (!editable) e.preventDefault();
  }, true);


  // ======================================================================
  // Utilities
  // ======================================================================
  const $ = (sel, root) => (root || document).querySelector(sel);
  const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
  const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  const uid = (p) => (p || "id") + "-" + Math.random().toString(36).slice(2, 9);
  const clone = (o) => JSON.parse(JSON.stringify(o));
  const isMac = /Mac|iPhone|iPad/.test(navigator.platform || "");

  const ACCENTS = [
    { id: "burnt-orange", name: "Burnt orange", color: "#EE8434" },
    { id: "amber-gold", name: "Amber gold", color: "#D4A24C" },
    { id: "autumn-olive", name: "Autumn olive", color: "#8FA84B" },
    { id: "crimson-maple", name: "Crimson maple", color: "#C94A38" },
    { id: "copper-rose", name: "Copper rose", color: "#C86D51" },
  ];
  const TILE_COLORS = ["#EE8434", "#D4A24C", "#8FA84B", "#C94A38", "#C86D51", "#B07A4F", "#A3B86C", "#D98E5A"];
  const DEFAULT_SHORTCUTS = [
    { title: "DuckDuckGo", url: "https://duckduckgo.com/" },
    { title: "Wikipedia", url: "https://www.wikipedia.org/" },
    { title: "GitHub", url: "https://github.com/" },
    { title: "Rust Docs", url: "https://doc.rust-lang.org/" },
    { title: "MDN", url: "https://developer.mozilla.org/" },
    { title: "crates.io", url: "https://crates.io/" },
  ];
  const GROUP_COLORS = ["#EE8434", "#D4A24C", "#8FA84B", "#C94A38", "#C86D51", "#BFA98F"];
  const SEARCH_ENGINES = {
    duckduckgo: { name: "DuckDuckGo", url: "https://duckduckgo.com/?q=%s" },
    google: { name: "Google", url: "https://www.google.com/search?q=%s" },
    brave: { name: "Brave Search", url: "https://search.brave.com/search?q=%s" },
    bing: { name: "Bing", url: "https://www.bing.com/search?q=%s" },
  };
  const INTERNAL_PAGES = {
    "newtab": "New Tab", "settings": "Settings", "bookmarks": "Bookmarks",
    "history": "History", "downloads": "Downloads", "passwords": "Passwords",
  };
  const SHORTCUTS_REF = [
    ["New tab", ["Ctrl", "T"]],
    ["Close tab", ["Ctrl", "W"]],
    ["Reopen closed tab", ["Ctrl", "Shift", "T"]],
    ["Focus address bar", ["Ctrl", "L"]],
    ["Reload page", ["Ctrl", "R"]],
    ["Reload (ignore cache)", ["Ctrl", "Shift", "R"]],
    ["Find in page", ["Ctrl", "F"]],
    ["Show / hide bookmarks bar", ["Ctrl", "Shift", "B"]],
    ["Bookmark this page", ["Ctrl", "D"]],
    ["Bookmarks", ["Ctrl", "Shift", "O"]],
    ["History", ["Ctrl", "H"]],
    ["Downloads", ["Ctrl", "J"]],
    ["Settings", ["Ctrl", ","]],
    ["Switch to tab 1–8", ["Ctrl", "1…8"]],
    ["Switch to last tab", ["Ctrl", "9"]],
    ["Next / previous tab", ["Ctrl", "Tab"]],
    ["Back / forward", ["Alt", "←  /  →"]],
    ["Stop loading / close popup", ["Esc"]],
    ["Toggle vertical tabs", ["Ctrl", "Shift", "V"]],
    ["Toggle split view", ["Ctrl", "Shift", "S"]],
    ["Reader view", ["Ctrl", "Alt", "R"]],
    ["Passwords", ["Ctrl", "Shift", "P"]],
    ["Command Palette", ["Ctrl", "K"]],
  ];

  function internalPageOf(url) {
    if (!url) return "newtab";
    const s = String(url).trim();
    let m = /^oxide:(?:\/\/)?([a-z-]*)\/?(?:[?#].*)?$/i.exec(s);
    if (!m) {
      // Windows/Android rewrite oxide:// to http(s)://oxide.localhost/... only.
      m = /^https?:\/\/oxide\.localhost(?::\d+)?(?:\/([a-z-]*))?\/?(?:[?#].*)?$/i.exec(s);
    }
    if (!m) return null;
    const p = ((m[1] != null ? m[1] : "newtab") || "newtab").toLowerCase();
    return INTERNAL_PAGES[p] ? p : "newtab";
  }
  function isInternal(url) { return internalPageOf(url) !== null; }

  function hostOf(url) {
    try {
      const u = new URL(url);
      const h = (u.hostname || "").toLowerCase();
      return h.replace(/^www\./, "");
    } catch (e) { return ""; }
  }
  function safeFavicon(src) {
    // Only allow inline/local sources so the chrome never reaches the network.
    if (!src || typeof src !== "string") return "";
    if (/^(data:image\/|blob:|file:|asset:|oxide:|tauri:|\.\.?\/|\/)/i.test(src)) return src;
    if (/^https?:\/\/(localhost|127\.0\.0\.1|asset\.localhost|oxide\.localhost)[:/]/i.test(src)) return src;
    return "";
  }
  function letterFor(title, url) {
    const h = hostOf(url).replace(/^www\./, "");
    const s = (h || title || "?").trim();
    return (s[0] || "?").toUpperCase();
  }
  function colorFor(str) {
    let h = 0; const s = String(str || "");
    for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0;
    return TILE_COLORS[h % TILE_COLORS.length];
  }
  function faviconHtml(item, cls) {
    const src = safeFavicon(item && item.favicon);
    if (src) return '<img src="' + esc(src) + '" alt="" draggable="false">';
    const page = internalPageOf(item && item.url);
    if (page) return '<svg><use href="#i-leaf"/></svg>';
    const host = hostOf(item && item.url);
    if (!host && !(item && item.title)) return '<svg><use href="#i-globe"/></svg>';
    return '<span class="letter" style="background:' + colorFor(host || item.title) + '">' + esc(letterFor(item.title, item.url)) + "</span>";
  }
  function formatBytes(n) {
    if (n == null || isNaN(n)) return "";
    n = Number(n);
    if (n < 1024) return n + " B";
    const units = ["KB", "MB", "GB", "TB"]; let i = -1;
    do { n /= 1024; i++; } while (n >= 1024 && i < units.length - 1);
    return (n >= 100 ? n.toFixed(0) : n.toFixed(1)) + " " + units[i];
  }
  function fmtTime(ms) {
    const d = new Date(ms);
    return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  }
  function fmtDate(ms) {
    const d = new Date(ms);
    return d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
  }
  function dayKey(ms) { const d = new Date(ms); return d.getFullYear() + "-" + d.getMonth() + "-" + d.getDate(); }
  function dayLabel(ms) {
    const now = new Date(); const d = new Date(ms);
    const y = new Date(now); y.setDate(now.getDate() - 1);
    if (dayKey(ms) === dayKey(now.getTime())) return "Today";
    if (dayKey(ms) === dayKey(y.getTime())) return "Yesterday";
    return fmtDate(ms);
  }

  /** Turn address-bar text into a URL (used by demo mode + shortcut normalization). */
  function resolveInput(input) {
    const s = String(input || "").trim();
    if (!s) return "";
    if (/^oxide:/i.test(s)) { const p = internalPageOf(s); return "oxide://" + (p || "newtab"); }
    if (/^[a-z][a-z0-9+.-]*:\/\//i.test(s) || /^(about|data|file|mailto):/i.test(s)) return s;
    const looksLikeHost = !/\s/.test(s) && (/^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(\/.*)?$/i.test(s) || /^[^\s/]+\.[^\s/.]{2,}(:\d+)?(\/.*)?$/.test(s));
    if (looksLikeHost) return (/^(localhost|127\.)/i.test(s) ? "http://" : "https://") + s;
    const st = state.settings;
    let tpl = st.searchEngine === "custom" && st.customSearchUrl ? st.customSearchUrl : (SEARCH_ENGINES[st.searchEngine] || SEARCH_ENGINES.duckduckgo).url;
    if (!tpl || tpl.indexOf("%s") === -1) tpl = (tpl || SEARCH_ENGINES.duckduckgo.url) + (tpl ? "" : "") ;
    if (tpl.indexOf("%s") === -1) tpl += "%s";
    return tpl.replace("%s", encodeURIComponent(s));
  }

  // ======================================================================
  // IPC
  // ======================================================================
  const hasNativeIpc = () => !!(window.ipc && typeof window.ipc.postMessage === "function");
  let demoMode = !hasNativeIpc();
  const ipcLog = [];

  /**
   * Send one flat command to Rust: { cmd, ...fields }.
   * Returns true when delivered to native IPC, false in standalone demo mode.
   */
  function sendCmd(cmd, fields) {
    const msg = Object.assign({ cmd }, fields || {});
    ipcLog.push(msg); if (ipcLog.length > 200) ipcLog.shift();
    if (hasNativeIpc()) {
      demoMode = false;
      try { window.ipc.postMessage(JSON.stringify(msg)); } catch (e) { console.error("[oxide] ipc failed", e); }
      return true;
    }
    return false;
  }

  const SETTINGS_TO_RUST = {
    accent: (v) => ["accent_preset", v],
    bookmarksBarVisible: (v) => ["show_bookmarks_bar", !!v],
    searchEngine: (v) => ["search_engine", v],
    startup: (v) => ["startup_behavior", v === "restore" ? "Continue" : "NewTab"],
    adblockEnabled: (v) => ["adblock_enabled", !!v],
    httpsOnly: (v) => ["https_only", !!v],
    defaultZoom: (v) => ["default_zoom", v],
    tabLayout: (v) => ["tab_layout", v],
    verticalSidebarCollapsed: (v) => ["vertical_sidebar_collapsed", !!v],
    vaultAutoLockMinutes: (v) => ["vault_auto_lock_minutes", Number(v)],
    activeTheme: (v) => ["active_theme", v],
    autoCheckUpdates: (v) => ["auto_check_updates", !!v],
    updateChannel: (v) => ["update_channel", v === "stable" ? "stable" : "beta"],
  };

  function saveShortcutsNative() {
    state.shortcutsInitialized = true;
    sendCmd("SaveShortcuts", { shortcuts: state.shortcuts.slice(0, 64).map((x) => ({ title: String(x.title || ""), url: String(x.url || "") })) });
  }

  /**
   * Internal action -> Rust command translation. Keeps the UI code readable while the
   * wire format stays exactly what src/ipc.rs accepts. Actions with no Rust command yet
   * are listed in UNSUPPORTED and simply not sent (see ui/IPC.md).
   */
  const UNSUPPORTED = new Set();
  function sendIpc(type, p) {
    p = p || {};
    switch (type) {
      case "chrome.ready": return sendCmd("UiReady");
      case "chrome.layout": return sendCmd("SetChromeLayout", { top_height: p.height, sidebar_width: p.sidebarWidth || 0, dpr: window.devicePixelRatio || 1 });
      case "chrome.overlay": {
        const msg = { open: !!p.open };
        if (p.open && p.page_menu_token != null) msg.page_menu_token = p.page_menu_token;
        if (p.open && p.full) msg.full = true;
        else if (p.open) {
          msg.full = false;
        }
        return sendCmd("SetChromeOverlay", msg);
      }
      case "chrome.popup": return sendCmd("ShowChromePopup", p);
      case "chrome.popupHide": return sendCmd("HideChromePopup");
      case "tab.new": return p.url ? sendCmd("NewTab", { url: p.url }) : sendCmd("NewTab");
      case "tab.close": return p.id != null ? sendCmd("CloseTab", { id: p.id }) : sendCmd("CloseTab");
      case "tab.closeDirection": return sendCmd("CloseTabsDirection", { id: Number(p.id), direction: p.direction });
      case "tab.reopen": return sendCmd("ReopenClosedTab");
      case "tab.activate": return sendCmd("SelectTab", { id: p.id });
      case "tab.reorder": return sendCmd("ReorderTab", { id: p.id, to_index: p.to });
      case "nav.back": return sendCmd("Back");
      case "nav.forward": return sendCmd("Forward");
      case "nav.reload": return sendCmd("Reload");
      case "nav.stop": return sendCmd("Stop");
      case "nav.go": return p.tabId != null ? sendCmd("Navigate", { input: p.input, tab_id: p.tabId }) : sendCmd("Navigate", { input: p.input });
      case "bookmark.toggle": return sendCmd("ToggleBookmark");
      case "bookmark.remove": return sendCmd("DeleteBookmark", { id: Number(p.id) });
      case "bookmark.add": return sendCmd("AddBookmark", { url: p.url, title: p.title || "", in_bar: p.in_bar !== false && p.folder !== "Other bookmarks" });
      case "bookmark.update": return sendCmd("UpdateBookmark", { id: Number(p.id), url: p.url, title: p.title || "", in_bar: p.in_bar !== false && p.folder !== "Other bookmarks" });
      case "bookmarks.get": return sendCmd("GetBookmarks");
      case "history.get": return sendCmd("GetHistory");
      case "history.search": return sendCmd("SearchHistory", { query: p.query || "" });
      case "history.remove": return sendCmd("DeleteHistoryEntry", { id: Number(p.id) });
      case "history.clear": return sendCmd("ClearBrowsingData", { history: true, cookies: false, cache: false });
      case "data.clear": return sendCmd("ClearBrowsingData", { history: !!p.history, cookies: !!p.cookies, cache: !!p.cache });
      case "download.open": return sendCmd("OpenDownload", { id: Number(p.id) });
      case "download.showInFolder": return sendCmd("ShowDownloadInFolder", { id: Number(p.id) });
      case "download.cancel": return sendCmd("CancelDownload", { id: Number(p.id) });
      case "download.remove": return sendCmd("RemoveDownload", { id: Number(p.id) });
      case "download.clear": return sendCmd("ClearDownloads");
      case "download.retry": return sendCmd("RetryDownload", { id: Number(p.id) });
      case "settings.get": return sendCmd("GetSettings");
      case "settings.update": {
        const out = {};
        Object.keys(p).forEach((k) => { const f = SETTINGS_TO_RUST[k]; if (f) { const [rk, rv] = f(p[k]); out[rk] = rv; } });
        if (!Object.keys(out).length) return false;
        return sendCmd("UpdateSettings", { settings: out });
      }
      case "adblock.setEnabled": return sendCmd("ToggleAdblockMaster", { enabled: !!p.enabled });
      case "adblock.setSiteEnabled": return p.host ? sendCmd("ToggleAdblockSite", { host: p.host, enabled: !!p.enabled }) : sendCmd("ToggleAdblockSite", { enabled: !!p.enabled });
      case "adblock.get": return sendCmd("GetAdblockStats");
      case "downloads.get": return sendCmd("GetDownloads");
      case "newtab.get": return sendCmd("GetNewTabData");
      case "shortcuts.save": saveShortcutsNative(); return true;
      case "internal.open": return sendCmd("OpenInternalPage", { page: p.page });
      case "window.private": return sendCmd("NewPrivateWindow");
      case "themes.get": return sendCmd("GetThemes");
      case "themes.apply": return sendCmd("ApplyTheme", { id: p.id });
      case "themes.save": return sendCmd("SaveTheme", { theme: p.theme });
      case "themes.delete": return sendCmd("DeleteTheme", { id: p.id });
      case "themes.duplicate": return sendCmd("DuplicateTheme", { id: p.id });
      case "themes.export": return sendCmd("ExportTheme", { id: p.id });
      case "themes.import": return sendCmd("ImportTheme", { contents: p.contents || "" });
      case "zoom": return sendCmd("Zoom", { direction: p.direction });
      case "find.query": return sendCmd("FindInPage", { query: p.query || "", forward: true, close: false });
      case "find.next": return sendCmd("FindInPage", { query: ui.findQuery || "", forward: true, close: false });
      case "find.previous": return sendCmd("FindInPage", { query: ui.findQuery || "", forward: false, close: false });
      case "find.close": return sendCmd("FindInPage", { query: "", forward: true, close: true });
      case "find.open": return sendCmd("FindInPage", { query: ui.findQuery || "", forward: true, close: false });
      case "layout.toggle": return sendCmd("ToggleTabLayout");
      case "layout.set": return sendCmd("SetTabLayout", { layout: p.layout });
      case "sidebar.toggle": return sendCmd("ToggleVerticalSidebar");
      case "split.toggle": return sendCmd("ToggleSplitView");
      case "split.swap": return sendCmd("SwapSplitPanes");
      case "split.close": return sendCmd("CloseSplitView");
      case "split.ratio": return sendCmd("SetSplitRatio", { ratio: Number(p.ratio) });
      case "split.focus": return sendCmd("FocusSplitPane", { pane: p.pane });
      case "update.check": return sendCmd("UpdateCheck");
      case "update.download": return sendCmd("UpdateDownload");
      case "update.install": return sendCmd("UpdateInstall");
      case "update.dismiss": return sendCmd("UpdateDismiss");
      case "update.notes": return sendCmd("UpdateOpenReleaseNotes");
      case "reader.toggle": return sendCmd("ToggleReaderView");
      case "reader.exit": return sendCmd("ExitReaderView");
      case "reader.prefs": return sendCmd("SetReaderPrefs", p);
      case "group.update":
        if (p.create) return sendCmd("CreateTabGroup", { name: p.name || "Group", color: p.color || "#D4A24C", tab_id: p.tabId != null ? Number(p.tabId) : undefined });
        return sendCmd("UpdateTabGroup", { id: Number(p.id), name: p.name, color: p.color, collapsed: p.collapsed });
      case "group.remove": return sendCmd("RemoveTabGroup", { id: Number(p.id) });
      case "group.toggleCollapsed": return sendCmd("ToggleTabGroupCollapsed", { id: Number(p.id), collapsed: p.collapsed });
      case "group.closeTabs": return sendCmd("CloseTabGroup", { id: Number(p.id) });
      case "tab.setGroup": return sendCmd("SetTabGroup", { id: Number(p.id), group: p.groupId == null ? null : Number(p.groupId) });
      case "vault.state": return sendCmd("GetVaultState");
      case "vault.setup": return sendCmd("VaultSetup", { password: p.password });
      case "vault.unlock": return sendCmd("VaultUnlock", { password: p.password });
      case "vault.lock": return sendCmd("VaultLock");
      case "vault.change": return sendCmd("VaultChangePassword", { current: p.current, new_password: p.new_password });
      case "vault.list": return p.query ? sendCmd("ListVaultEntries", { query: p.query }) : sendCmd("ListVaultEntries");
      case "vault.reveal": return sendCmd("RevealVaultEntry", { id: Number(p.id) });
      case "vault.add": return sendCmd("AddVaultEntry", { url: p.url, username: p.username || "", password: p.password, name: p.name || "", notes: p.notes || "" });
      case "vault.update": return sendCmd("UpdateVaultEntry", { id: Number(p.id), url: p.url, username: p.username || "", password: p.password || null, name: p.name || "", notes: p.notes == null ? null : p.notes });
      case "vault.delete": return sendCmd("DeleteVaultEntry", { id: Number(p.id) });
      case "vault.lookup": return sendCmd("LookupVaultOrigin");
      case "vault.generate": return sendCmd("GeneratePassword", { length: Number(p.length) || 20, uppercase: p.uppercase !== false, lowercase: p.lowercase !== false, digits: p.digits !== false, symbols: p.symbols !== false, avoid_ambiguous: p.avoid_ambiguous !== false });
      case "vault.import": return sendCmd("ImportVaultCsv", { csv: p.csv || "" });
      case "vault.export": return sendCmd("ExportVaultCsv");
      case "vault.fill": return sendCmd("FillVaultEntry", { id: Number(p.id) });
      case "vault.saveLogin": return sendCmd("SaveVaultLogin", { url: p.url, username: p.username || "", password: p.password });
      case "open": {
        const page = internalPageOf(p.url);
        if (p.target === "new") return sendCmd("NewTab", { url: p.url });
        if (page) return sendCmd("OpenInternalPage", { page });
        return sendCmd("Navigate", { input: p.url });
      }
      default:
        UNSUPPORTED.add(type);
        return false;
    }
  }

  // ======================================================================
  // State
  // ======================================================================
  const DEFAULT_SETTINGS = {
    accent: "burnt-orange",
    bookmarksBarVisible: true,
    searchEngine: "duckduckgo",
    customSearchUrl: "",
    homepage: "oxide://newtab",
    startup: "restore",
    downloadsDir: "~/Downloads",
    askDownloadLocation: false,
    adblockEnabled: true,
    blockTrackers: true,
    httpsOnly: false,
    clearOnExit: false,
    tabLayout: "horizontal",
    verticalSidebarCollapsed: false,
    autoCheckUpdates: true,
    updateChannel: "beta",
    vaultAutoLockMinutes: 15,
    activeTheme: "warm-autumn",
  };

  const state = {
    tabs: [],
    activeTabId: null,
    groups: [],
    bookmarks: [],
    history: [],
    downloads: [],
    shortcuts: [],
    settings: clone(DEFAULT_SETTINGS),
    adblock: { enabled: true, blockedToday: 0, sites: {}, requestBlockingSupported: true },
    historyCount: 0,
    split: false,
    splitPrimary: null,
    splitSecondary: null,
    splitRatio: 0.5,
    activePane: "primary",
    reader: { active: false, article: null, prefs: { font: "sans", font_size: 18, width: "medium" } },
    readers: {},
    vault: { state: "uninitialized", private: false, available: true, autoLockMinutes: 15, entries: [], matches: [], origin: null, revealed: {}, generated: null },
    themes: [],
    themeCanEdit: true,
    extensions: [],
    update: { status: "idle", current_version: "", channel: "beta", auto_check: true, install_kind: "portable", can_self_update: true, available_version: null, release_notes: null, release_url: null, downloaded_bytes: 0, total_bytes: null, error: null, dismissed: false, last_checked: null },
    extensionsCanInstall: true,
  };

  const ui = {
    settingsSection: "general",
    addressEditing: false,
    findOpen: false,
    findQuery: "",
    findActive: 0,
    findTotal: 0,
    bmFilter: "all",
    bmSearch: "",
    histSearch: "",
    dlSearch: "",
    lastChromeHeight: -1,
    paletteOpen: false,
    paletteQuery: "",
    paletteIndex: 0,
    paletteItems: [],
    themeEditorOpen: false,
    themePreview: null,
    themeSavePending: false,
    themeEditorCreatingNew: false,
    accentExplicit: false,
  };

  function activeTab() { return state.tabs.find((t) => t.id === state.activeTabId) || state.tabs[0] || null; }
  function tabById(id) { return state.tabs.find((t) => String(t.id) === String(id)); }
  function groupById(id) { return state.groups.find((g) => String(g.id) === String(id)); }

  function normalizeTab(t) {
    const tab = Object.assign({ title: "", url: "", loading: false, canGoBack: false, canGoForward: false, groupId: null }, t);
    // Rust (src/tabs.rs) field names -> UI field names
    if ("can_go_back" in t) tab.canGoBack = !!t.can_go_back;
    if ("can_go_forward" in t) tab.canGoForward = !!t.can_go_forward;
    if ("group" in t) tab.groupId = t.group == null ? null : t.group;
    if ("blocked_count" in t) tab.blockedCount = Number(t.blocked_count) || 0;
    if (t.internal) tab.url = "oxide://" + String(t.internal).toLowerCase();
    else if (!tab.url && !("internal" in t)) tab.url = "oxide://newtab";
    if (tab.id == null) tab.id = uid("tab");
    if (!tab.title) tab.title = titleForUrl(tab.url);
    if (tab.favicon == null) tab.favicon = undefined;
    return tab;
  }
  function normalizeBookmark(b) {
    const o = Object.assign({}, b);
    if (o.createdAt == null && o.created_at != null) o.createdAt = Number(o.created_at) * 1000;
    if (o.inBar == null) o.inBar = o.in_bar !== false;
    if (!o.folder) o.folder = o.inBar ? "Bookmarks bar" : "Other bookmarks";
    return o;
  }
  function normalizeHistory(h) {
    const o = Object.assign({}, h);
    if (o.visitedAt == null) {
      const v = o.last_visited ?? o.visited_at ?? 0;
      o.visitedAt = Number(v) * (Number(v) < 1e11 ? 1000 : 1);
    }
    return o;
  }
  function normalizeDownload(d, i) {
    const o = Object.assign({}, d);
    if (o.id == null) o.id = "dl-" + i;
    o.filename = o.filename || o.file_name || o.name || (o.path ? String(o.path).split(/[\\/]/).pop() : "") || o.url || "Download";
    if (o.received == null) o.received = o.received_bytes ?? o.bytes_received ?? o.downloaded ?? 0;
    if (o.total == null) o.total = o.total_bytes ?? o.size ?? 0;
    let rawStatus = o.status ?? o.state ?? "completed";
    if (rawStatus && typeof rawStatus === "object") { o.error = Object.values(rawStatus)[0]; rawStatus = Object.keys(rawStatus)[0] || "failed"; }
    let st = String(rawStatus).toLowerCase().replace(/[^a-z]/g, "");
    const map = { inprogress: "in_progress", downloading: "in_progress", started: "in_progress", progress: "in_progress", complete: "completed", completed: "completed", done: "completed", finished: "completed", failed: "failed", error: "failed", interrupted: "failed", canceled: "canceled", cancelled: "canceled", paused: "paused" };
    o.status = map[st] || "completed";
    if (o.startedAt == null && (o.started_at ?? o.created_at) != null) { const v = Number(o.started_at ?? o.created_at); o.startedAt = v * (v < 1e11 ? 1000 : 1); }
    return o;
  }
  function asArray(v, key) {
    if (Array.isArray(v)) return v;
    if (v && typeof v === "object") { if (Array.isArray(v[key])) return v[key]; for (const k of Object.keys(v)) if (Array.isArray(v[k])) return v[k]; }
    return [];
  }
  const shortcutColors = {};
  function normalizeShortcuts(list) {
    return (list || []).map((x, i) => {
      const o = typeof x === "string" ? { title: x, url: x } : Object.assign({}, x);
      if (o.id == null) o.id = "sc-" + i + "-" + String(o.url || "").length;
      if (!o.color) o.color = shortcutColors[o.url] || colorFor(o.title || o.url);
      return o;
    });
  }
  function settingsFromRust(c) {
    if (!c || typeof c !== "object") return {};
    const o = {};
    if (c.accent_preset != null) o.accent = String(c.accent_preset);
    if (c.accent != null) o.accent = String(c.accent);
    if (c.show_bookmarks_bar != null) o.bookmarksBarVisible = !!c.show_bookmarks_bar;
    if (c.bookmarksBarVisible != null) o.bookmarksBarVisible = !!c.bookmarksBarVisible;
    if (c.search_engine != null) o.searchEngine = String(c.search_engine).toLowerCase().replace(/\s+/g, "");
    if (c.searchEngine != null) o.searchEngine = c.searchEngine;
    if (c.startup_behavior != null) o.startup = String(c.startup_behavior).toLowerCase() === "continue" ? "restore" : "newtab";
    if (c.startup != null) o.startup = c.startup;
    if (c.adblock_enabled != null) o.adblockEnabled = !!c.adblock_enabled;
    if (c.adblockEnabled != null) o.adblockEnabled = !!c.adblockEnabled;
    if (c.https_only != null) o.httpsOnly = !!c.https_only;
    if (c.httpsOnly != null) o.httpsOnly = !!c.httpsOnly;
    if (c.default_zoom != null) o.defaultZoom = Number(c.default_zoom);
    if (Array.isArray(c.adblock_allowlist)) o.adblockAllowlist = c.adblock_allowlist.slice();
    if (c.tab_layout != null) o.tabLayout = String(c.tab_layout).toLowerCase();
    if (c.tabLayout != null) o.tabLayout = String(c.tabLayout).toLowerCase();
    if (c.vertical_sidebar_collapsed != null) o.verticalSidebarCollapsed = !!c.vertical_sidebar_collapsed;
    if (c.verticalSidebarCollapsed != null) o.verticalSidebarCollapsed = !!c.verticalSidebarCollapsed;
    if (c.vault_auto_lock_minutes != null) o.vaultAutoLockMinutes = Number(c.vault_auto_lock_minutes);
    if (c.vaultAutoLockMinutes != null) o.vaultAutoLockMinutes = Number(c.vaultAutoLockMinutes);
    if (c.active_theme != null) o.activeTheme = String(c.active_theme);
    if (c.activeTheme != null) o.activeTheme = String(c.activeTheme);
    if (c.auto_check_updates != null) o.autoCheckUpdates = !!c.auto_check_updates;
    if (c.autoCheckUpdates != null) o.autoCheckUpdates = !!c.autoCheckUpdates;
    if (c.update_channel != null) o.updateChannel = String(c.update_channel).toLowerCase();
    if (c.updateChannel != null) o.updateChannel = String(c.updateChannel).toLowerCase();
    return o;
  }
  function titleForUrl(url) {
    const p = internalPageOf(url);
    if (p) return INTERNAL_PAGES[p];
    return hostOf(url).replace(/^www\./, "") || url || "New Tab";
  }

  // ======================================================================
  // Demo data (standalone preview only)
  // ======================================================================
  const DEMO_KEY = "oxide.demo.state.v1";
  function demoSeed() {
    const now = Date.now(), H = 3600e3, D = 24 * H;
    state.groups = [
      { id: "g1", name: "Work", color: "#D4A24C", collapsed: false },
      { id: "g2", name: "Reading", color: "#8FA84B", collapsed: false },
    ];
    state.tabs = [
      normalizeTab({ id: 1, url: "oxide://newtab" }),
      normalizeTab({ id: 2, url: "https://www.rust-lang.org/", title: "Rust Programming Language", canGoBack: true, groupId: "g1" }),
      normalizeTab({ id: 3, url: "https://docs.rs/wry/latest/wry/", title: "wry - Rust docs", groupId: "g1" }),
      normalizeTab({ id: 4, url: "https://developer.mozilla.org/", title: "MDN Web Docs", groupId: "g2" }),
      normalizeTab({ id: 5, url: "oxide://settings" }),
    ];
    state.activeTabId = 1;
    state.shortcuts = [
      { id: "s1", title: "Rust", url: "https://www.rust-lang.org/", color: "#EE8434" },
      { id: "s2", title: "MDN", url: "https://developer.mozilla.org/", color: "#D4A24C" },
      { id: "s3", title: "GitHub", url: "https://github.com/", color: "#BFA98F" },
      { id: "s4", title: "Wikipedia", url: "https://en.wikipedia.org/", color: "#8FA84B" },
      { id: "s5", title: "Hacker News", url: "https://news.ycombinator.com/", color: "#C86D51" },
      { id: "s6", title: "Docs.rs", url: "https://docs.rs/", color: "#C94A38" },
    ];
    state.bookmarks = [
      { id: "b1", title: "Rust", url: "https://www.rust-lang.org/", folder: "Dev", createdAt: now - 9 * D },
      { id: "b2", title: "The Rust Book", url: "https://doc.rust-lang.org/book/", folder: "Dev", createdAt: now - 8 * D },
      { id: "b3", title: "MDN Web Docs", url: "https://developer.mozilla.org/", folder: "Dev", createdAt: now - 5 * D },
      { id: "b4", title: "Hacker News", url: "https://news.ycombinator.com/", folder: "Reading", createdAt: now - 3 * D },
      { id: "b5", title: "Wikipedia", url: "https://en.wikipedia.org/", folder: "Reading", createdAt: now - 2 * D },
      { id: "b6", title: "Oxide notes", url: "oxide://settings", folder: "Bookmarks bar", createdAt: now - D },
    ];
    state.history = [
      { id: "h1", title: "Rust Programming Language", url: "https://www.rust-lang.org/", visitedAt: now - 0.3 * H },
      { id: "h2", title: "wry - Rust docs", url: "https://docs.rs/wry/latest/wry/", visitedAt: now - 1.1 * H },
      { id: "h3", title: "MDN Web Docs", url: "https://developer.mozilla.org/", visitedAt: now - 2.4 * H },
      { id: "h4", title: "Hacker News", url: "https://news.ycombinator.com/", visitedAt: now - 26 * H },
      { id: "h5", title: "Wikipedia — Autumn leaf colour", url: "https://en.wikipedia.org/wiki/Autumn_leaf_color", visitedAt: now - 30 * H },
      { id: "h6", title: "Startpage", url: "https://www.startpage.com/", visitedAt: now - 3 * D },
      { id: "h7", title: "Crates.io", url: "https://crates.io/", visitedAt: now - 5 * D },
    ];
    state.downloads = [
      { id: "d1", filename: "rust-1.92.0-x86_64-unknown-linux-gnu.tar.xz", url: "https://static.rust-lang.org/dist/rust.tar.xz", received: 112 * 1024 * 1024, total: 190 * 1024 * 1024, status: "in_progress", startedAt: now - 60e3 },
      { id: "d2", filename: "oxide-wallpaper.png", url: "https://example.com/oxide-wallpaper.png", received: 2.4 * 1024 * 1024, total: 2.4 * 1024 * 1024, status: "completed", startedAt: now - 2 * H },
      { id: "d3", filename: "report.pdf", url: "https://example.com/report.pdf", received: 0, total: 840 * 1024, status: "failed", startedAt: now - 5 * H },
      { id: "d4", filename: "archive.zip", url: "https://example.com/archive.zip", received: 12 * 1024 * 1024, total: 80 * 1024 * 1024, status: "canceled", startedAt: now - 27 * H },
    ];
    state.adblock = {
      enabled: true, blockedToday: 1284,
      sites: { "www.rust-lang.org": { enabled: true, blocked: 3 }, "docs.rs": { enabled: true, blocked: 0 }, "developer.mozilla.org": { enabled: true, blocked: 2 }, "news.ycombinator.com": { enabled: false, blocked: 0 } },
    };
  }
  function demoSave() {
    if (!demoMode) return;
    try { localStorage.setItem(DEMO_KEY, JSON.stringify({ tabs: state.tabs, activeTabId: state.activeTabId, groups: state.groups, bookmarks: state.bookmarks, history: state.history, downloads: state.downloads, shortcuts: state.shortcuts, settings: state.settings, adblock: state.adblock })); } catch (e) {}
  }
  function demoLoad() {
    try {
      const raw = localStorage.getItem(DEMO_KEY);
      if (!raw) return false;
      const d = JSON.parse(raw);
      if (!d || !Array.isArray(d.tabs) || !d.tabs.length) return false;
      applySnapshot(d);
      return true;
    } catch (e) { return false; }
  }

  // ======================================================================
  // Inbound dispatch
  // ======================================================================
  function applySnapshot(p) {
    if (!p || typeof p !== "object") return;
    if (Array.isArray(p.tabs)) state.tabs = p.tabs.map(normalizeTab);
    if (p.activeTabId !== undefined) state.activeTabId = p.activeTabId;
    if (Array.isArray(p.groups)) state.groups = p.groups.map((g) => Object.assign({ name: "", color: GROUP_COLORS[0], collapsed: false }, g));
    if (Array.isArray(p.bookmarks)) state.bookmarks = p.bookmarks.map(normalizeBookmark);
    if (Array.isArray(p.history)) state.history = p.history.map(normalizeHistory);
    if (Array.isArray(p.downloads)) state.downloads = p.downloads.map(normalizeDownload);
    if (Array.isArray(p.shortcuts)) state.shortcuts = normalizeShortcuts(p.shortcuts);
    if (p.settings && typeof p.settings === "object") state.settings = Object.assign({}, state.settings, settingsFromRust(p.settings), demoMode ? p.settings : {});
    if (p.adblock && typeof p.adblock === "object") applyAdblock(p.adblock);
    if (p.find && typeof p.find === "object") applyFindResults(p.find);
    ensureActive();
  }
  function ensureActive() {
    if (!state.tabs.length) {
      if (demoMode) { state.tabs.push(normalizeTab({ id: uid("tab"), url: "oxide://newtab" })); }
      else return;
    }
    if (!tabById(state.activeTabId)) state.activeTabId = state.tabs[0].id;
  }
  function applyAdblock(p) {
    const a = state.adblock;
    if (p.enabled !== undefined) a.enabled = !!p.enabled;
    if (p.blockedToday !== undefined) a.blockedToday = Number(p.blockedToday) || 0;
    if (p.totalBlockedToday !== undefined) a.blockedToday = Number(p.totalBlockedToday) || 0;
    if (p.sites && typeof p.sites === "object") a.sites = Object.assign({}, a.sites, p.sites);
    if (p.host) {
      const s = a.sites[p.host] || { enabled: true, blocked: 0 };
      if (p.siteEnabled !== undefined) s.enabled = !!p.siteEnabled;
      if (p.blockedOnPage !== undefined) s.blocked = Number(p.blockedOnPage) || 0;
      a.sites[p.host] = s;
    }
  }
  function applyFindResults(p) {
    if (!p) return;
    if (p.tabId != null && String(p.tabId) !== String(state.activeTabId)) return;
    if (p.query !== undefined && p.query !== ui.findQuery && document.activeElement !== $("#find-input")) {
      ui.findQuery = p.query; $("#find-input").value = p.query;
    }
    const active = p.active ?? p.activeMatch ?? p.current ?? p.activeMatchOrdinal ?? 0;
    const total = p.total ?? p.matchCount ?? p.count ?? p.matches ?? 0;
    ui.findActive = Number(active) || 0;
    ui.findTotal = Number(total) || 0;
    renderFind();
  }

  function handleRustEvent(ev) {
    demoMode = false;
    const name = ev.event;
    switch (name) {
      case "Init": {
        const b = ev.brand || {};
        state.brand = b;
        if (b.name) document.title = b.name;
        if (b.wordmark) $$(".wordmark").forEach((w) => (w.textContent = b.wordmark));
        if (b.tag) { $$(".strip-brand .vcr, .nt-th, .settings-version").forEach((el) => { el.textContent = el.classList.contains("settings-version") ? b.tag + " · " + (b.name || "").toLowerCase() + " " + (b.version || "") : b.tag; }); }
        if (b.logo) $$('img[src$="logo.svg"]').forEach((img) => (img.src = b.logo));
        document.documentElement.classList.toggle("private", !!ev.private);
        state.private = !!ev.private;
        const badge = $("#private-badge");
        if (badge) badge.hidden = !ev.private;
        const badgeV = $("#private-badge-vertical");
        if (badgeV) badgeV.hidden = !ev.private;
        break;
      }
      case "TabsChanged": {
        if (Array.isArray(ev.tabs)) state.tabs = ev.tabs.map(normalizeTab);
        if (Array.isArray(ev.groups)) state.groups = ev.groups.map((g) => Object.assign({ name: "", color: GROUP_COLORS[0], collapsed: false }, g));
        if (ev.active !== undefined && ev.active !== null) state.activeTabId = ev.active;
        state.split = !!ev.split;
        state.splitPrimary = ev.split_primary ?? null;
        state.splitSecondary = ev.split_secondary ?? null;
        state.splitRatio = Number(ev.split_ratio) || 0.5;
        state.activePane = ev.active_pane || "primary";
        ensureActive();
        ui.addressEditing = false;
        ui.lastChromeHeight = -1;
        break;
      }
      case "ActiveTabChanged": {
        const a = ev.state || {};
        let t = tabById(a.id);
        if (!t && a.id != null) { t = normalizeTab({ id: a.id }); state.tabs.push(t); }
        if (t) {
          state.activeTabId = t.id;
          if (a.internal) t.url = "oxide://" + String(a.internal).toLowerCase();
          else if (a.url !== undefined) t.url = a.url;
          t.internal = a.internal ?? null;
          ["title", "loading", "zoom", "favicon"].forEach((k) => { if (a[k] !== undefined) t[k] = a[k]; });
          if (a.can_go_back !== undefined) t.canGoBack = !!a.can_go_back;
          if (a.can_go_forward !== undefined) t.canGoForward = !!a.can_go_forward;
          if (a.security) t.security = String(a.security).toLowerCase();
          else if (a.secure !== undefined) t.security = a.secure ? "secure" : (/^http:/i.test(t.url) ? "insecure" : t.security);
          if (a.blocked_count !== undefined) t.blockedCount = Number(a.blocked_count) || 0;
          if (a.bookmarked !== undefined) t.bookmarked = !!a.bookmarked;
          if (a.reader_available !== undefined) t.readerAvailable = !!a.reader_available;
          if (a.reader_active !== undefined) t.readerActive = !!a.reader_active;
          if (!t.title) t.title = titleForUrl(t.url);
        }
        ui.addressEditing = false;
        break;
      }
      case "Settings":
        state.settings = Object.assign({}, state.settings, settingsFromRust(ev.settings));
        if (ev.settings && ev.settings.adblock_enabled != null) state.adblock.enabled = !!ev.settings.adblock_enabled;
        if (ev.history_count != null) state.historyCount = Number(ev.history_count) || 0;
        break;
      case "Bookmarks": state.bookmarks = asArray(ev.bookmarks, "bookmarks").map(normalizeBookmark); break;
      case "BookmarkState": { const t = activeTab(); if (t) t.bookmarked = !!ev.bookmarked; break; }
      case "History": state.history = asArray(ev.entries, "entries").map(normalizeHistory); break;
      case "Downloads": state.downloads = asArray(ev.downloads, "downloads").map(normalizeDownload); break;
      case "AdblockStats": {
        const a = state.adblock;
        if (ev.enabled !== undefined) a.enabled = !!ev.enabled;
        if (ev.blocked_today !== undefined) a.blockedToday = Number(ev.blocked_today) || 0;
        a.requestBlockingSupported = ev.request_blocking_supported !== false;
        const t = activeTab();
        const host = hostOf(ev.host ? ("https://" + ev.host) : "") || (t && !isInternal(t.url) ? hostOf(t.url) : "");
        if (host) {
          const s0 = a.sites[host] || { enabled: true, blocked: 0 };
          if (ev.site_enabled !== undefined) s0.enabled = !!ev.site_enabled;
          if (ev.page_blocked !== undefined) s0.blocked = Number(ev.page_blocked) || 0;
          a.sites[host] = s0;
        }
        if (t && ev.page_blocked !== undefined) t.blockedCount = Number(ev.page_blocked) || 0;
        break;
      }
      case "NewTabData":
        if (Array.isArray(ev.shortcuts)) state.shortcuts = normalizeShortcuts(ev.shortcuts);
        state.mostVisited = asArray(ev.most_visited, "most_visited");
        break;
      case "Shortcut": handleShortcutAction(String(ev.action || "")); return;
      case "FindResult": applyFindResults(ev); return;
      case "ReaderChanged": {
        const rec = {
          active: !!ev.active,
          article: ev.article || null,
          prefs: Object.assign({ font: "sans", font_size: 18, width: "medium" }, ev.prefs || {}),
        };
        if (ev.tab != null) state.readers[String(ev.tab)] = rec;
        if (String(ev.tab) === String(state.activeTabId) || ev.tab == null) state.reader = rec;
        break;
      }
      case "VaultState":
        state.vault.state = ev.state || "locked";
        state.vault.private = !!ev.private;
        state.vault.available = ev.available !== false && !ev.private;
        if (ev.auto_lock_minutes != null) state.vault.autoLockMinutes = Number(ev.auto_lock_minutes);
        if (state.vault.state !== "unlocked") { state.vault.entries = []; state.vault.revealed = {}; state.vault.generated = null; }
        else if (!demoMode) sendCmd("ListVaultEntries");
        break;
      case "VaultEntries":
        state.vault.entries = Array.isArray(ev.entries) ? ev.entries : [];
        if (internalPageOf((activeTab() || {}).url) === "passwords" && $("#pw-list")) {
          renderPasswordList();
          return;
        }
        break;
      case "VaultEntryRevealed":
        // Rust delivers each event twice (`__OXIDE_EVENT__` and the `oxide` CustomEvent).
        // Copy-only reveals must ignore both deliveries so the row never caches plaintext.
        if (ui.pwCopyAfterReveal && String(ui.pwCopyAfterReveal) === String(ev.id)) {
          if (!ui.pwCopyDidCopy) {
            copyPasswordSecret(ev.password || "");
            ui.pwCopyDidCopy = true;
          }
          return;
        }
        if (ev.id != null) state.vault.revealed[String(ev.id)] = { password: ev.password || "", notes: ev.notes || "", username: ev.username || "" };
        if (ui.pwEditPending && String(ui.pwEditPending) === String(ev.id)) {
          const pw = $("#pw-form-password");
          const notes = $("#pw-form-notes");
          if (pw) { pw.value = ev.password || ""; pw.placeholder = ""; pw.disabled = false; }
          if (notes) { notes.value = ev.notes || ""; notes.disabled = false; }
          ui.pwEditPending = null;
          ui.pwEditReady = true;
        }
        break;
      case "VaultOriginMatches":
        state.vault.matches = Array.isArray(ev.entries) ? ev.entries : [];
        state.vault.origin = ev.origin || null;
        if (ev.state) state.vault.state = ev.state;
        if (ev.available === false) state.vault.available = false;
        if ($("#password-pop") && !$("#password-pop").hidden) renderPasswordPopover();
        break;
      case "GeneratedPassword":
        state.vault.generated = { password: ev.password || "", entropy_bits: Number(ev.entropy_bits) || 0, strength: ev.strength || "" };
        if (ui.pwFillGenerated) {
          const field = $("#pw-form-password");
          if (field) field.value = ev.password || "";
          ui.pwFillGenerated = false;
        }
        break;
      case "VaultExported": toast("Exported passwords to " + (ev.path || "Downloads")); return;
      case "VaultFilled": break;
      case "Themes":
        applyThemeCatalog(ev.catalog || ev);
        break;
      case "ThemeExported": toast("Exported theme to " + (ev.path || "Downloads")); return;
      case "ThemeSaved":
        ui.themeSavePending = false;
        ui.themeEditorCreatingNew = false;
        if (ui.themeEditorOpen) closeThemeEditor(false);
        break;
      case "ThemeDuplicated":
        if (ev.theme) openThemeEditor(ev.theme);
        break;
      case "PageContextMenu":
        showPageContextMenu(ev);
        return;
      case "UpdateState":
        if (ev.update && typeof ev.update === "object") {
          state.update = Object.assign({}, state.update, ev.update);
          renderUpdateUi();
        }
        return;
      case "OverlayClosed":
        closeChromeOverlays(false);
        presentFloatingPopup();
        return;
      case "PopupUi":
        handlePopupUi(ev.payload || ev);
        return;
      case "Extensions":
        state.extensions = Array.isArray(ev.extensions) ? ev.extensions : [];
        state.extensionsCanInstall = ev.can_install !== false && !state.private;
        renderExtensionsUi();
        break;
      case "ExtensionInstallReview":
        clearInstallResultTimer();
        ui.storeInstallBusy = false;
        renderStoreInstallPill();
        installCheckingOpen = false;
        showExtensionInstallReview(ev);
        return;
      case "ExtensionInstallChecking":
        clearInstallResultTimer();
        showInstallChecking(ev.store || "", Number(ev.generation) || 0);
        return;
      case "ExtensionInstallCheckingDone": {
        const checking = modalOpen() && modalOnClose && modalOnClose.installChecking;
        installCheckingOpen = false;
        if (checking) {
          modalOnClose.finished = true;
          closeModal();
          clearInstallResultTimer();
          installResultTimer = setTimeout(() => {
            installResultTimer = null;
            installErrorToast("Could not install the extension: the check ended without a review or a result. Try again.");
          }, 500);
        }
        return;
      }
      case "ExtensionInstallSuperseded": {
        const checking = modalOpen() && modalOnClose && modalOnClose.installChecking;
        if (checking) {
          modalOnClose.finished = true;
          closeModal();
          installErrorToast("Could not install the extension: a newer install started in another window.");
        }
        return;
      }
      case "ExtensionInstallError":
        installErrorToast(ev.message);
        return;
      case "ChromeToastFallback":
        toastFloatingUnavailable = true;
        if (!$("#toast").hidden && $("#toast").classList.contains("toast-error") && !modalOpen()) {
          const message = $("#toast").textContent;
          hideToast();
          openModal({
            title: "Could not install the extension",
            body: "<p>" + esc(message) + "</p>",
            actions: [{ label: "Close", kind: "primary" }]
          });
        } else {
          presentFloatingPopup();
        }
        return;
      case "ChromeToastDismissed":
        clearTimeout(toastTimer);
        $("#toast").hidden = true;
        lastPopupKey = "hidden";
        return;
      case "ChromeToastRefresh":
        lastPopupKey = null;
        presentFloatingPopup();
        return;
      case "Toast":
        if (ev.message === "Extension installed") clearInstallResultTimer();
        if (ui.storeInstallBusy && !/^Downloading from /.test(ev.message || "") && ev.message !== "An install is already in progress") { ui.storeInstallBusy = false; renderStoreInstallPill(); }
        toast(ev.message || "");
        return;
      case "Error":
        clearInstallResultTimer();
        ui.themeSavePending = false;
        if (ui.storeInstallBusy) { ui.storeInstallBusy = false; renderStoreInstallPill(); }
        toast(ev.message || "Something went wrong", true);
        return;
      default: console.warn("[oxide] unknown event", name); return;
    }
    renderAll();
  }

  function handleShortcutAction(action) {
    const a = action.toLowerCase().replace(/[^a-z]/g, "");
    const t = activeTab();
    if (["focusaddress", "address", "focusaddressbar", "focusurl", "openlocation"].includes(a)) { closeAllPopovers(); focusAddress(); }
    else if (["find", "findinpage"].includes(a)) openFind();
    else if (["newtab"].includes(a)) newTab();
    else if (["closetab"].includes(a)) { if (t) closeTab(t.id); }
    else if (["reopenclosedtab", "reopentab"].includes(a)) reopenClosedTab();
    else if (["reload"].includes(a)) navAction("reload");
    else if (["bookmarks"].includes(a)) openUrl("oxide://bookmarks", "current");
    else if (["history"].includes(a)) openUrl("oxide://history", "current");
    else if (["downloads"].includes(a)) openUrl("oxide://downloads", "current");
    else if (["settings"].includes(a)) openUrl("oxide://settings", "current");
    else if (["passwords", "password"].includes(a)) openUrl("oxide://passwords", "current");
    else if (["togglebookmarksbar", "bookmarksbar"].includes(a)) toggleBookmarksBar();
    else if (["bookmark", "togglebookmark", "bookmarkpage"].includes(a)) toggleBookmark();
    else if (["menu"].includes(a)) togglePopover($("#menu-pop"), $("#menu-btn"));
    else if (["closeoverlays", "overlayclosed"].includes(a)) closeChromeOverlays(false);
    else if (["commandpalette", "palette", "commands"].includes(a)) openPalette();
    else console.warn("[oxide] unknown shortcut action", action);
  }

  function dispatch(event) {
    if (typeof event === "string") { try { event = JSON.parse(event); } catch (e) { return; } }
    if (!event || typeof event !== "object") return;
    if (typeof event.event === "string") { handleRustEvent(event); return; }
    const type = event.type;
    let p = event.payload;
    if (p === undefined) { p = Object.assign({}, event); delete p.type; }
    demoMode = false;
    switch (type) {
      case "state.sync": case "state": applySnapshot(p); break;
      case "tabs.update": case "tabs":
        if (Array.isArray(p)) p = { tabs: p };
        if (Array.isArray(p.tabs)) state.tabs = p.tabs.map(normalizeTab);
        if (p.activeTabId !== undefined) state.activeTabId = p.activeTabId;
        if (Array.isArray(p.groups)) state.groups = p.groups;
        ensureActive();
        break;
      case "tab.update": {
        const t = tabById(p.id);
        if (t) Object.assign(t, p);
        else if (p.id != null) state.tabs.push(normalizeTab(p));
        break;
      }
      case "nav.update": {
        const t = p.tabId != null ? tabById(p.tabId) : activeTab();
        if (t) {
          ["url", "title", "canGoBack", "canGoForward", "loading", "security", "favicon"].forEach((k) => { if (p[k] !== undefined) t[k] = p[k]; });
          if (p.title === "" && t.url) t.title = titleForUrl(t.url);
        }
        break;
      }
      case "groups.update": state.groups = Array.isArray(p) ? p : (p.groups || []); break;
      case "bookmarks.update": state.bookmarks = Array.isArray(p) ? p : (p.bookmarks || []); break;
      case "history.update": state.history = Array.isArray(p) ? p : (p.history || []); break;
      case "downloads.update": state.downloads = Array.isArray(p) ? p : (p.downloads || []); break;
      case "shortcuts.update": state.shortcuts = Array.isArray(p) ? p : (p.shortcuts || []); break;
      case "settings.update": state.settings = Object.assign({}, state.settings, p.settings || p); break;
      case "adblock.update": applyAdblock(p); break;
      case "find.results": applyFindResults(p); return;
      case "find.open": openFind(); return;
      case "find.close": closeFind(false); return;
      case "focus.address": focusAddress(); return;
      case "toast": toast(p.message || ""); return;
      default: console.warn("[oxide] unknown event", type); return;
    }
    renderAll();
  }

  // ======================================================================
  // Layout / chrome height
  // ======================================================================
  function bookmarksBarVisible() {
    if (!state.settings.bookmarksBarVisible) return false;
    const t = activeTab();
    if (state.settings.showBookmarksBarOnNewTab && t && internalPageOf(t.url) === "newtab") return true;
    return true;
  }
  function verticalTabs() { return String(state.settings.tabLayout || "horizontal") === "vertical"; }
  function sidebarWidth() {
    if (!verticalTabs()) return 0;
    return state.settings.verticalSidebarCollapsed ? 52 : 232;
  }
  function chromeHeight() {
    const strip = verticalTabs() ? 0 : 44;
    const split = state.split ? 30 : 0;
    const reader = state.reader && state.reader.active ? 40 : 0;
    return strip + 48 + (bookmarksBarVisible() ? 32 : 0) + (ui.findOpen ? 42 : 0) + split + reader;
  }
  function updateLayout(force) {
    const h = chromeHeight();
    const sw = sidebarWidth();
    document.documentElement.style.setProperty("--chrome-h", h + "px");
    document.documentElement.style.setProperty("--sidebar-w", sw + "px");
    document.documentElement.classList.toggle("vertical-tabs", verticalTabs());
    document.documentElement.classList.toggle("sidebar-collapsed", verticalTabs() && !!state.settings.verticalSidebarCollapsed);
    const side = $("#vtab-sidebar");
    if (side) side.hidden = !verticalTabs();
    const t = activeTab();
    const internal = !t || isInternal(t.url);
    const readerOn = !!(state.reader && state.reader.active);
    if (force || h !== ui.lastChromeHeight || internal !== ui.lastInternal || sw !== ui.lastSidebarWidth) {
      ui.lastChromeHeight = h; ui.lastInternal = internal; ui.lastSidebarWidth = sw;
      sendIpc("chrome.layout", { height: h, tabStripHeight: verticalTabs() ? 0 : 44, toolbarHeight: 48, bookmarksBarHeight: bookmarksBarVisible() ? 32 : 0, bookmarksBarVisible: bookmarksBarVisible(), findOpen: ui.findOpen, internal, sidebarWidth: sw, readerOn });
    }
  }

  // ======================================================================
  // Rendering: tabs
  // ======================================================================
  const CLOSE_SVG = '<svg viewBox="0 0 24 24"><path d="M6 6l12 12M18 6L6 18"/></svg>';

  function buildTabNodes() {
    const frag = document.createDocumentFragment();
    let prevGroup = null;
    state.tabs.forEach((tab, idx) => {
      const g = tab.groupId != null ? groupById(tab.groupId) : null;
      const gid = g ? String(g.id) : null;
      if (g && gid !== prevGroup) {
        const chip = document.createElement("button");
        chip.className = "group-chip" + (g.collapsed ? " collapsed" : "");
        chip.style.setProperty("--group-color", g.color || GROUP_COLORS[0]);
        chip.dataset.groupId = g.id;
        chip.title = (g.name || "Group") + (g.collapsed ? " (collapsed)" : "") + " — click to " + (g.collapsed ? "expand" : "collapse") + ", right-click to manage";
        const count = state.tabs.filter((t) => String(t.groupId) === gid).length;
        chip.innerHTML = '<span>' + esc(g.name || "Group") + "</span>" + (g.collapsed ? '<span class="chip-count">' + count + "</span>" : "") + '<svg class="chip-caret" viewBox="0 0 24 24"><path d="M6 9.5l6 6 6-6"/></svg>';
        frag.appendChild(chip);
      }
      prevGroup = gid;
      if (g && g.collapsed && String(tab.id) !== String(state.activeTabId)) return;

      const el = document.createElement("div");
      const active = String(tab.id) === String(state.activeTabId);
      const secondary = state.split && String(tab.id) === String(state.splitSecondary);
      el.className = "tab" + (active ? " active" : "") + (g ? " grouped" : "") + (tab.loading ? " loading" : "") + (secondary ? " split-secondary" : "");
      el.dataset.id = tab.id;
      el.dataset.index = idx;
      el.setAttribute("role", "tab");
      el.setAttribute("aria-selected", active ? "true" : "false");
      el.title = (tab.title || "") + (tab.url ? "\n" + tab.url : "");
      if (g) el.style.setProperty("--group-color", g.color || GROUP_COLORS[0]);
      el.innerHTML =
        '<span class="tab-favicon">' + faviconHtml(tab) + "</span>" +
        '<span class="tab-title">' + esc(tab.title || titleForUrl(tab.url)) + "</span>" +
        '<button class="tab-close" title="Close tab" aria-label="Close tab" tabindex="-1">' + CLOSE_SVG + "</button>";
      frag.appendChild(el);
    });
    return frag;
  }
  function renderTabs() {
    const strip = $("#tabstrip");
    if (strip && !verticalTabs()) {
      strip.hidden = false;
      strip.style.display = "";
      strip.style.height = "";
      strip.style.visibility = "visible";
    }
    $("#tabs").replaceChildren(buildTabNodes());
    const vtabs = $("#vtab-tabs");
    if (vtabs) vtabs.replaceChildren(buildTabNodes());
    const collapse = $("#vtab-collapse use");
    if (collapse) collapse.setAttribute("href", state.settings.verticalSidebarCollapsed ? "#i-expand" : "#i-collapse");
  }
  function repaintChrome() {
    renderTabs();
    updateLayout(true);
    const strip = $("#tabstrip");
    if (strip && !verticalTabs()) {
      strip.hidden = false;
      void strip.offsetHeight;
    }
  }

  // ======================================================================
  // Rendering: toolbar
  // ======================================================================
  function displayUrl(url) {
    if (!url) return "";
    const p = internalPageOf(url);
    if (p === "newtab") return "";
    if (p) return "oxide://" + p;
    return url;
  }
  function securityOf(tab) {
    if (!tab) return "search";
    if (isInternal(tab.url)) return "internal";
    if (tab.security) return tab.security;
    if (/^https:/i.test(tab.url)) return "secure";
    if (/^http:/i.test(tab.url)) return "insecure";
    if (/^(file|about):/i.test(tab.url)) return "local";
    return "search";
  }
  function isBookmarked(url) {
    if (!url) return false;
    const norm = (u) => String(u || "").replace(/\/+$/, "");
    return state.bookmarks.some((b) => norm(b.url) === norm(url));
  }

  // ======================================================================
  // Direct store installs (Chrome Web Store / Firefox Add-ons)
  // ======================================================================
  // Mirrors the Rust-side validation in src/extensions/store.rs closely enough
  // to decide when to show the pill; Rust re-validates every request.
  function storeExtensionUrl(url) {
    let u;
    try { u = new URL(String(url || "")); } catch (e) { return null; }
    if (u.protocol !== "https:" || u.username || u.password || (u.port && u.port !== "443")) return null;
    const host = u.hostname.toLowerCase();
    const segs = u.pathname.split("/").filter(Boolean);
    const isId = (x) => /^[a-p]{32}$/.test(x || "");
    if (host === "chromewebstore.google.com") {
      return segs[0] === "detail" && segs.slice(1).some(isId) ? u.href : null;
    }
    if (host === "chrome.google.com") {
      return segs[0] === "webstore" && segs[1] === "detail" && segs.slice(2).some(isId) ? u.href : null;
    }
    if (host === "addons.mozilla.org") {
      const i = segs.indexOf("addon");
      if (i < 0 || i + 1 >= segs.length) return null;
      let slug = segs[i + 1];
      try { slug = decodeURIComponent(slug); } catch (e) { return null; }
      return slug.length <= 128 && !slug.includes("..") && /^[A-Za-z0-9._-]+$/.test(slug) ? u.href : null;
    }
    return null;
  }

  function renderStoreInstallPill() {
    const btn = $("#store-install-btn");
    if (!btn) return;
    const t = activeTab();
    const target = !state.private && t && !isInternal(t.url) ? storeExtensionUrl(t.url) : null;
    btn.hidden = !target;
    btn.dataset.url = target || "";
    const busy = !!ui.storeInstallBusy;
    btn.disabled = busy;
    const label = $("#store-install-label");
    if (label) label.textContent = busy ? "Downloading…" : "Install in Oxide";
  }

  function requestStoreInstall(url) {
    url = String(url || "").trim();
    if (!url) { toast("Paste a Chrome Web Store or Firefox Add-ons URL"); return; }
    if (state.private || !state.extensionsCanInstall) { toast("Extensions cannot be installed from a private window"); return; }
    if (ui.storeInstallBusy) { toast("An install is already in progress"); return; }
    ui.storeInstallBusy = true;
    renderStoreInstallPill();
    sendCmd("InstallExtensionFromStore", { url: url });
  }

  function submitStoreUrlInput() {
    const input = $("#ext-store-url");
    if (!input || input.disabled) return;
    const url = input.value.trim();
    if (!url) { toast("Paste a Chrome Web Store or Firefox Add-ons URL"); return; }
    ui.storeUrlDraft = "";
    input.value = "";
    requestStoreInstall(url);
  }

  function renderToolbar() {
    const t = activeTab();
    $("#back-btn").disabled = !(t && t.canGoBack);
    $("#forward-btn").disabled = !(t && t.canGoForward);
    const reload = $("#reload-btn");
    const loading = !!(t && t.loading);
    reload.innerHTML = '<svg class="icon"><use href="#' + (loading ? "i-stop" : "i-reload") + '"/></svg>';
    reload.title = loading ? "Stop" : "Reload (Ctrl+R)";
    reload.setAttribute("aria-label", loading ? "Stop" : "Reload");
    $("#address-loading").hidden = !loading;

    const input = $("#address-input");
    if (!ui.addressEditing && document.activeElement !== input) input.value = t ? displayUrl(t.url) : "";

    const sec = securityOf(t);
    const icon = $("#address-icon");
    const map = { secure: ["i-lock", "Connection is secure"], insecure: ["i-unlock", "Not secure"], local: ["i-unlock", "Local page"], internal: ["i-leaf", "Oxide internal page"], search: ["i-search", ""] };
    const [sym, title] = map[sec] || map.search;
    icon.className = "address-icon " + sec;
    icon.title = title;
    icon.innerHTML = '<svg class="icon"><use href="#' + sym + '"/></svg>';

    const zoomPill = $("#zoom-pill");
    if (zoomPill) {
      const z = t && t.zoom != null ? Number(t.zoom) : 1;
      const pct = Math.round(z * 100);
      zoomPill.hidden = !t || isInternal(t.url) || pct === 100;
      zoomPill.textContent = pct + "%";
    }

    const star = $("#star-btn");
    const bm = !!(t && (t.bookmarked !== undefined && !demoMode ? t.bookmarked : isBookmarked(t.url)));
    star.classList.toggle("bookmarked", bm);
    star.setAttribute("aria-pressed", bm ? "true" : "false");
    star.title = bm ? "Remove bookmark (Ctrl+D)" : "Bookmark this page (Ctrl+D)";
    star.disabled = !t || isInternal(t.url);

    const readerBtn = $("#reader-btn");
    if (readerBtn) {
      const avail = !!(t && (t.readerAvailable || /^https?:/i.test(t.url || "")));
      readerBtn.hidden = !avail;
      readerBtn.classList.toggle("active", !!(state.reader && state.reader.active));
    }
    const pwBtn = $("#password-btn");
    if (pwBtn) {
      const show = !state.private && t && /^https?:/i.test(t.url || "") && !isInternal(t.url);
      pwBtn.hidden = !show;
    }
    renderStoreInstallPill();
    const splitBtn = $("#split-btn");
    if (splitBtn) splitBtn.classList.toggle("open", !!state.split);
    const layoutBtn = $("#layout-btn");
    if (layoutBtn) layoutBtn.classList.toggle("open", verticalTabs());
    const menuLayout = $("#menu-layout-label");
    if (menuLayout) menuLayout.textContent = verticalTabs() ? "Horizontal Tabs" : "Vertical Tabs";

    renderShield();
  }

  function siteInfo() {
    const t = activeTab();
    const host = t && !isInternal(t.url) ? hostOf(t.url) : "";
    const s = host ? state.adblock.sites[host] : null;
    return { host, enabled: s ? s.enabled !== false : true, blocked: s ? Number(s.blocked) || 0 : 0 };
  }
  function renderShield() {
    const info = siteInfo();
    const master = !!state.adblock.enabled && !!state.settings.adblockEnabled;
    const on = master && info.enabled;
    const btn = $("#shield-btn");
    btn.classList.toggle("off", !on);
    const use = btn.querySelector("use");
    if (use) use.setAttribute("href", "#" + (on ? "i-shield" : "i-shield-off"));
    let badge = $("#shield-badge");
    if (!badge) {
      badge = document.createElement("span");
      badge.className = "badge";
      badge.id = "shield-badge";
      btn.appendChild(badge);
    }
    const cosmeticOnly = state.adblock.requestBlockingSupported === false;
    badge.hidden = !(on && info.blocked > 0 && !cosmeticOnly);
    badge.textContent = info.blocked > 99 ? "99+" : String(info.blocked);
    $("#shield-master").setAttribute("aria-checked", master ? "true" : "false");
    const site = $("#shield-site");
    site.setAttribute("aria-checked", info.enabled ? "true" : "false");
    site.disabled = !master || !info.host;
    site.closest(".switch-row").classList.toggle("disabled", !master || !info.host);
    $("#shield-host").textContent = info.host || "Oxide page";
    $("#shield-site-label").textContent = info.host ? "Enabled on " + info.host : "Enabled on this site";
    const note = $("#shield-note");
    if (note) {
      note.hidden = !cosmeticOnly;
      note.textContent = cosmeticOnly ? "Cosmetic filtering only on this OS" : "";
    }
    $("#shield-page-count").textContent = cosmeticOnly ? "—" : String(info.blocked);
    $("#shield-today-count").textContent = cosmeticOnly ? "—" : Number(state.adblock.blockedToday || 0).toLocaleString();
  }

  function renderBookmarksBar() {
    const bar = $("#bookmarks-bar");
    const vis = bookmarksBarVisible();
    bar.hidden = !vis;
    if (vis) {
      const items = $("#bookmarks-items");
      if (!state.bookmarks.length) items.innerHTML = '<span class="bm-empty">No bookmarks yet — click the star to add this page</span>';
      else if (!state.bookmarks.some((b) => b.inBar !== false)) items.innerHTML = '<span class="bm-empty">No bookmarks on the bookmarks bar</span>';
      else items.innerHTML = state.bookmarks.filter((b) => b.inBar !== false).map((b) =>
        '<button class="bm-item" data-id="' + esc(b.id) + '" data-url="' + esc(b.url) + '" title="' + esc(b.title) + "\n" + esc(b.url) + '"><span class="fav">' + faviconHtml(b) + '</span><span class="t">' + esc(b.title || b.url) + "</span></button>"
      ).join("");
    }
    $("#menu-bm-label").textContent = state.settings.bookmarksBarVisible ? "Hide Bookmarks Bar" : "Show Bookmarks Bar";
  }

  // ======================================================================
  // Rendering: content / internal pages
  // ======================================================================
  function renderSplitChrome() {
    const bar = $("#splitbar");
    const inds = $("#pane-indicators");
    const div = $("#split-divider");
    const on = !!state.split;
    if (bar) bar.hidden = !on;
    if (inds) inds.hidden = !on;
    if (div) div.hidden = !on;
    if (!on) { positionSplitSurfaces(0.5); renderSplitIdlePane(); return; }
    const ratio = Math.min(0.75, Math.max(0.25, Number(state.splitRatio) || 0.5));
    const primary = $("#pane-ind-primary");
    const secondary = $("#pane-ind-secondary");
    if (primary) { primary.style.flex = String(ratio); primary.classList.toggle("active", state.activePane !== "secondary"); }
    if (secondary) { secondary.style.flex = String(1 - ratio); secondary.classList.toggle("active", state.activePane === "secondary"); }
    if (div) {
      const sw = sidebarWidth();
      const contentW = Math.max(1, window.innerWidth - sw);
      const usable = Math.max(2, contentW - 6);
      div.style.left = (sw + usable * ratio) + "px";
    }
    positionSplitSurfaces(ratio);
  }

  function positionSplitSurfaces(ratio) {
    const content = $("#content");
    const reader = $("#reader-view");
    const demo = $("#demo-web");
    const idle = $("#split-idle-pane");
    const reset = (el) => { if (!el) return; el.style.left = ""; el.style.right = ""; el.style.width = ""; };
    if (!state.split) { reset(content); reset(reader); reset($("#reader-view-b")); reset(demo); reset(idle); return; }
    const sw = sidebarWidth();
    const contentW = Math.max(1, window.innerWidth - sw);
    const usable = Math.max(2, contentW - 6);
    const primaryW = usable * ratio;
    const secondary = state.activePane === "secondary";
    const left = secondary ? (sw + primaryW + 6) : sw;
    const width = secondary ? (usable - primaryW) : primaryW;
    [content, reader, demo].forEach((el) => {
      if (!el) return;
      el.style.left = left + "px";
      el.style.width = width + "px";
      el.style.right = "auto";
    });
    const readerB = $("#reader-view-b");
    if (readerB) {
      const otherSecondary = !secondary;
      const otherLeft = otherSecondary ? (sw + primaryW + 6) : sw;
      const otherWidth = otherSecondary ? (usable - primaryW) : primaryW;
      readerB.style.left = otherLeft + "px";
      readerB.style.width = otherWidth + "px";
      readerB.style.right = "auto";
    }
    renderSplitIdlePane();
  }

  function paneTab(which) {
    const id = which === "secondary" ? state.splitSecondary : (state.splitPrimary || state.activeTabId);
    return tabById(id);
  }
  function renderSplitIdlePane() {
    const idle = $("#split-idle-pane");
    if (!idle) return;
    if (!state.split) { idle.hidden = true; return; }
    const activeSecondary = state.activePane === "secondary";
    const idleTab = paneTab(activeSecondary ? "primary" : "secondary");
    const idleReader = idleTab && state.readers[String(idleTab.id)] && state.readers[String(idleTab.id)].active;
    const idleInternal = !idleTab || isInternal(idleTab.url);
    if (!idleInternal || idleReader) { idle.hidden = true; return; }
    idle.hidden = false;
    const sw = sidebarWidth();
    const ratio = Math.min(0.75, Math.max(0.25, Number(state.splitRatio) || 0.5));
    const contentW = Math.max(1, window.innerWidth - sw);
    const usable = Math.max(2, contentW - 6);
    const primaryW = usable * ratio;
    if (activeSecondary) {
      idle.style.left = sw + "px";
      idle.style.width = primaryW + "px";
    } else {
      idle.style.left = (sw + primaryW + 6) + "px";
      idle.style.width = (usable - primaryW) + "px";
    }
    idle.style.right = "auto";
    const title = $("#split-idle-title");
    if (title) title.textContent = (idleTab && (idleTab.title || titleForUrl(idleTab.url))) || "New Tab";
  }

  function fillReaderView(prefix, rec) {
    const art = (rec && rec.article) || {};
    const prefs = (rec && rec.prefs) || {};
    const title = $("#reader-title" + prefix);
    if (title) title.textContent = art.title || "Untitled";
    const by = $("#reader-byline" + prefix);
    if (by) by.textContent = art.byline || "";
    const time = $("#reader-time" + prefix);
    if (time) time.textContent = (art.minutes ? art.minutes + " min read" : "");
    const body = $("#reader-body" + prefix);
    if (body) body.innerHTML = art.html || "<p>Extracting article…</p>";
    const inner = $("#reader-inner" + prefix);
    if (inner) {
      inner.className = "reader-inner font-" + (prefs.font || "sans") + " width-" + (prefs.width || "medium");
      inner.style.fontSize = (Number(prefs.font_size) || 18) + "px";
    }
  }
  function readerForTab(id) {
    if (id == null) return null;
    return state.readers[String(id)] || (String(id) === String(state.activeTabId) ? state.reader : null);
  }
  function renderReader() {
    const bar = $("#readerbar");
    const view = $("#reader-view");
    const viewB = $("#reader-view-b");
    const on = !!(state.reader && state.reader.active);
    if (bar) bar.hidden = !on;
    if (view) view.hidden = !on;
    if (on) {
      fillReaderView("", state.reader);
      const prefs = state.reader.prefs || {};
      $$("#reader-font button").forEach((b) => b.classList.toggle("active", b.dataset.font === (prefs.font || "sans")));
      $$("#reader-width button").forEach((b) => b.classList.toggle("active", b.dataset.width === (prefs.width || "medium")));
    }
    if (viewB) {
      let otherOn = false;
      if (state.split) {
        const otherId = state.activePane === "secondary" ? (state.splitPrimary || null) : state.splitSecondary;
        const rec = readerForTab(otherId);
        otherOn = !!(rec && rec.active);
        if (otherOn) fillReaderView("-b", rec);
      }
      viewB.hidden = !otherOn;
    }
  }

  function renderContent() {
    const t = activeTab();
    const page = t ? internalPageOf(t.url) : "newtab";
    const content = $("#content");
    const demoWeb = $("#demo-web");
    const readerOn = !!(state.reader && state.reader.active);
    const otherReader = state.split && (() => {
      const otherId = state.activePane === "secondary" ? state.splitPrimary : state.splitSecondary;
      const rec = readerForTab(otherId);
      return !!(rec && rec.active);
    })();
    document.documentElement.classList.toggle("web-page", !page && !readerOn);
    document.documentElement.classList.toggle("internal-page", !!page || readerOn || otherReader);
    renderSplitChrome();
    renderReader();
    if (readerOn) {
      content.hidden = true;
      $$(".view").forEach((v) => (v.hidden = true));
      demoWeb.hidden = true;
      return;
    }
    if (!page) {
      content.hidden = true;
      $$(".view").forEach((v) => (v.hidden = true));
      demoWeb.hidden = !demoMode;
      if (demoMode) {
        $("#demo-web-title").textContent = t.title || titleForUrl(t.url);
        $("#demo-web-url").textContent = t.url;
      }
      return;
    }
    demoWeb.hidden = true;
    content.hidden = false;
    $$(".view").forEach((v) => (v.hidden = v.id !== "view-" + page));
    requestPageData(page);
    if (page === "newtab") renderNewTab();
    else if (page === "settings") renderSettings();
    else if (page === "bookmarks") renderBookmarks();
    else if (page === "history") renderHistory();
    else if (page === "downloads") renderDownloads();
    else if (page === "passwords") renderPasswords();
  }

  let lastRequestedPage = null;
  function requestPageData(page) {
    if (demoMode || page === lastRequestedPage) return;
    lastRequestedPage = page;
    if (page === "bookmarks") sendCmd("GetBookmarks");
    else if (page === "history") sendCmd("GetHistory");
    else if (page === "downloads") sendCmd("GetDownloads");
    else if (page === "settings") { sendCmd("GetSettings"); sendCmd("GetHistory"); sendCmd("GetThemes"); sendCmd("GetExtensions"); }
    else if (page === "newtab") sendCmd("GetNewTabData");
    else if (page === "passwords") sendCmd("GetVaultState");
  }

  // Tell Rust when a popover / menu / modal is open. Toolbar popovers float in a
  // native popup window so the live page never shifts; Command Palette, Theme Editor,
  // and modals request a full overlay that hides tab webviews.
  let lastOverlayKey = null;
  let lastPopupKey = null;
  const POPUP_SHADOW_PAD = 48;
  function nativePopupEnabled() { return hasNativeIpc(); }
  function popoverOpen() {
    return ["#shield-pop", "#menu-pop", "#ctx-menu", "#ctx-submenu", "#password-pop", "#extensions-pop", "#update-pop"].some((s) => {
      const el = $(s);
      return !!(el && !el.hidden);
    });
  }
  function overlayPayload() {
    const full = modalOpen() || ui.paletteOpen || ui.themeEditorOpen;
    const pop = popoverOpen();
    const open = full || pop;
    const pageMenu = $("#ctx-menu");
    if (!full && pageMenu && !pageMenu.hidden && pageMenu.classList.contains("page-ctx")) {
      return { open, full, height: 0, page_menu_token: pageMenuToken };
    }
    return { open, full, height: 0 };
  }
  function unionRect(a, b) {
    const x = Math.min(a.x, b.x), y = Math.min(a.y, b.y);
    return { x, y, width: Math.max(a.x + a.width, b.x + b.width) - x, height: Math.max(a.y + a.height, b.y + b.height) - y };
  }
  // Extension icons are embedded images and can be much larger than the
  // floating popup's IPC limit. Only the mirrored popup uses these thumbnails;
  // Settings keeps the original icons.
  const POPUP_PAYLOAD_BUDGET = 88 * 1024;
  const popupIconThumbnails = new Map();
  const popupIconPending = new Map();
  let popupIconRefreshTimer = null;

  function popupPayloadFits(payload) {
    const outer = JSON.stringify({ cmd: "ShowChromePopup", x: -10000, y: -10000, width: 4000, height: 4000, payload });
    return new TextEncoder().encode(payload).length <= POPUP_PAYLOAD_BUDGET &&
      new TextEncoder().encode(outer).length <= 240 * 1024;
  }

  function drawPopupIconThumbnail(img) {
    try {
      if (!img || !img.complete || !img.naturalWidth || !img.naturalHeight) return null;
      const canvas = document.createElement("canvas");
      canvas.width = 40;
      canvas.height = 40;
      const ctx = canvas.getContext("2d");
      if (!ctx) return null;
      const scale = Math.min(40 / img.naturalWidth, 40 / img.naturalHeight);
      const w = img.naturalWidth * scale, h = img.naturalHeight * scale;
      ctx.drawImage(img, (40 - w) / 2, (40 - h) / 2, w, h);
      const png = canvas.toDataURL("image/png");
      if (png.length <= 3500) return png;
      const webp = canvas.toDataURL("image/webp", 0.85);
      return webp.startsWith("data:image/webp") && webp.length < png.length ? webp : png;
    } catch (e) {
      return null;
    }
  }

  function popupIconThumbnail(img) {
    const src = img.getAttribute("src") || "";
    if (!src) return null;
    if (popupIconThumbnails.has(src)) return popupIconThumbnails.get(src);
    const ready = drawPopupIconThumbnail(img);
    if (ready) {
      popupIconThumbnails.set(src, ready);
      return ready;
    }
    if (!popupIconPending.has(src)) {
      const loader = new Image();
      popupIconPending.set(src, loader);
      const finish = () => {
        popupIconPending.delete(src);
        popupIconThumbnails.set(src, drawPopupIconThumbnail(loader));
        if (!popupIconRefreshTimer) {
          popupIconRefreshTimer = setTimeout(() => {
            popupIconRefreshTimer = null;
            const pop = $("#extensions-pop");
            if (pop && !pop.hidden) presentFloatingPopup();
          }, 0);
        }
      };
      loader.onload = finish;
      loader.onerror = finish;
      loader.src = src;
    }
    return null;
  }

  function useFallbackPopupIcon(img) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("class", "icon extension-icon-fallback");
    svg.setAttribute("width", "20");
    svg.setAttribute("height", "20");
    const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
    use.setAttribute("href", "#i-puzzle");
    svg.appendChild(use);
    img.replaceWith(svg);
  }

  function compactExtensionsPopup(data) {
    const panel = data.panels.find((p) => p.id === "extensions-pop");
    const original = JSON.stringify(data);
    if (!panel || popupPayloadFits(original)) return original;
    // Drop cached images from uninstalled or reloaded extensions lazily.
    const source = $("#extensions-pop");
    const sourceImages = source ? Array.from(source.querySelectorAll("img.extension-icon-img")) : [];
    const active = new Set(sourceImages.map((img) => img.getAttribute("src") || ""));
    popupIconThumbnails.forEach((_, src) => { if (!active.has(src)) popupIconThumbnails.delete(src); });

    const copy = document.createElement("div");
    copy.innerHTML = panel.html;
    const images = Array.from(copy.querySelectorAll("img.extension-icon-img"));
    images.forEach((img, i) => {
      const src = img.getAttribute("src") || "";
      if (src.length <= 3500) return;
      const thumb = popupIconThumbnail(sourceImages[i] && sourceImages[i].getAttribute("src") === src ? sourceImages[i] : img);
      if (thumb && thumb.length < src.length) img.setAttribute("src", thumb);
      else useFallbackPopupIcon(img);
    });
    panel.html = copy.innerHTML;
    let payload = JSON.stringify(data);
    if (!popupPayloadFits(payload)) {
      // Keep every extension row and its actions even if thumbnails still
      // exceed the limit. Replace the largest icons first.
      const remaining = Array.from(copy.querySelectorAll("img.extension-icon-img"))
        .sort((a, b) => (b.getAttribute("src") || "").length - (a.getAttribute("src") || "").length);
      for (const img of remaining) {
        useFallbackPopupIcon(img);
        panel.html = copy.innerHTML;
        payload = JSON.stringify(data);
        if (popupPayloadFits(payload)) break;
      }
    }
    return payload;
  }

  function floatingPopupSnapshot() {
    const nodes = ["#shield-pop", "#menu-pop", "#password-pop", "#extensions-pop", "#update-pop", "#ctx-menu", "#ctx-submenu"]
      .map((s) => $(s))
      .filter((el) => el && !el.hidden);
    if (!nodes.length) return null;
    let union = null;
    nodes.forEach((el) => {
      const r = el.getBoundingClientRect();
      const rect = { x: r.left, y: r.top, width: r.width, height: r.height };
      union = union ? unionRect(union, rect) : rect;
    });
    const x = union.x - POPUP_SHADOW_PAD;
    const y = union.y - POPUP_SHADOW_PAD;
    const width = Math.max(32, union.width + POPUP_SHADOW_PAD * 2);
    const height = Math.max(32, union.height + POPUP_SHADOW_PAD * 2);
    const panels = [];
    const inputs = [];
    nodes.forEach((el) => {
      const r = el.getBoundingClientRect();
      panels.push({
        id: el.id,
        className: el.className,
        html: el.innerHTML,
        left: r.left - x,
        top: r.top - y,
        width: r.width,
        role: el.getAttribute("role") || "menu"
      });
      el.querySelectorAll("input").forEach((inp) => {
        if (inp.id) inputs.push({ id: inp.id, value: inp.value || "" });
      });
    });
    const theme = currentTheme();
    const data = Object.assign(
      { theme: theme, panels: panels, inputs: inputs, dpr: window.devicePixelRatio || 1 },
      nodes.some((el) => el.id === "ctx-menu" && el.classList.contains("page-ctx"))
        ? { page_menu_token: pageMenuToken } : {}
    );
    return {
      x, y, width, height,
      payload: compactExtensionsPopup(data)
    };
  }
  let toastFloatingUnavailable = false;
  function floatingToastSnapshot() {
    const t = $("#toast");
    if (!t || t.hidden) return null;
    // Measure independently of the chrome toast's centered position.
    const measure = document.createElement("div");
    measure.className = "toast";
    measure.style.cssText = "position:fixed;left:0;top:0;bottom:auto;transform:none;visibility:hidden;pointer-events:none;animation:none;width:auto;max-width:none;white-space:nowrap;";
    measure.textContent = t.textContent;
    document.body.appendChild(measure);
    const natural = Math.ceil(measure.getBoundingClientRect().width) + 2;
    const width = Math.max(32, Math.min(natural, 560, window.innerWidth - 40));
    measure.style.width = width + "px";
    measure.style.whiteSpace = "normal";
    const height = Math.max(32, Math.ceil(measure.getBoundingClientRect().height) + 2);
    measure.remove();
    const pad = 0;
    const left = sidebarWidth();
    const available = Math.max(0, window.innerWidth - left);
    return {
      x: left + Math.max(8, (available - width) / 2) - pad,
      y: chromeHeight() + 12 - pad,
      width: width + pad * 2,
      height: height + pad * 2,
      payload: JSON.stringify({
        toast: true,
        theme: currentTheme(),
        dpr: window.devicePixelRatio || 1,
        panels: [{
          id: "toast",
          className: "toast floating-toast" + (t.classList.contains("toast-error") ? " toast-error" : ""),
          html: esc(t.textContent),
          left: pad,
          top: pad,
          width: width,
          role: "status"
        }],
        inputs: []
      })
    };
  }
  function presentFloatingPopup() {
    if (!nativePopupEnabled()) {
      document.documentElement.classList.remove("popup-proxy");
      return;
    }
    const full = modalOpen() || ui.paletteOpen || ui.themeEditorOpen;
    const t = $("#toast");
    const tab = activeTab();
    const overWeb = !!(state.split || (tab && !isInternal(tab.url) && !(state.reader && state.reader.active)));
    const toastOpen = !!(t && !t.hidden);
    const menu = popoverOpen();
    if (t) {
      const inToolbar = toastOpen && !full && overWeb && (menu || toastFloatingUnavailable);
      t.classList.remove("toast-toolbar");
      if (inToolbar) t.classList.add("toast-toolbar");
    }
    if (full || !menu) {
      document.documentElement.classList.remove("popup-proxy");
      if (!full && toastOpen && overWeb && !toastFloatingUnavailable) {
        const snap = floatingToastSnapshot();
        const key = snap.x + ":" + snap.y + ":" + snap.width + ":" + snap.height + ":" + snap.payload;
        if (key !== lastPopupKey) {
          lastPopupKey = key;
          sendIpc("chrome.popup", snap);
        }
        return;
      }
      if (lastPopupKey !== "hidden") {
        lastPopupKey = "hidden";
        sendIpc("chrome.popupHide", {});
      }
      return;
    }
    document.documentElement.classList.add("popup-proxy");
    const snap = floatingPopupSnapshot();
    if (!snap) return;
    const key = snap.x + ":" + snap.y + ":" + snap.width + ":" + snap.height + ":" + snap.payload;
    if (key === lastPopupKey) return;
    lastPopupKey = key;
    sendIpc("chrome.popup", snap);
  }
  function syncOverlay() {
    const payload = overlayPayload();
    document.documentElement.classList.toggle("overlay-open", payload.open);
    const key = payload.open + ":" + payload.full;
    if (key !== lastOverlayKey) {
      lastOverlayKey = key;
      sendIpc("chrome.overlay", payload);
    }
    presentFloatingPopup();
    if (payload.open && !payload.full) {
      requestAnimationFrame(() => { presentFloatingPopup(); });
    }
  }
  function cssEscape(value) {
    if (window.CSS && CSS.escape) return CSS.escape(String(value));
    return String(value).replace(/["\\]/g, "\\$&");
  }
  function popoverRoots() {
    return ["#shield-pop", "#menu-pop", "#password-pop", "#extensions-pop", "#ctx-menu", "#ctx-submenu"].map((s) => $(s)).filter(Boolean);
  }
  function findInPopovers(id) {
    if (!id) return null;
    const roots = popoverRoots();
    for (let i = 0; i < roots.length; i++) {
      const root = roots[i];
      if (root.id === id) return root;
      const el = root.querySelector("#" + cssEscape(id));
      if (el) return el;
    }
    return null;
  }
  function findPopupTarget(p) {
    if (p.id) {
      const byId = findInPopovers(p.id);
      if (byId) return byId;
    }
    const roots = popoverRoots();
    for (let i = 0; i < roots.length; i++) {
      const root = roots[i];
      if (p.data_fill) {
        const fill = root.querySelector('[data-fill="' + cssEscape(p.data_fill) + '"]');
        if (fill) return fill;
      }
      if (p.data_ctx) {
        let sel = '[data-ctx="' + cssEscape(p.data_ctx) + '"]';
        if (p.data_id) sel += '[data-id="' + cssEscape(p.data_id) + '"]';
        if (p.data_group) sel += '[data-group="' + cssEscape(p.data_group) + '"]';
        if (p.data_color) sel += '[data-color="' + cssEscape(p.data_color) + '"]';
        // Page context menu items share data-ctx and the menu token in data-id;
        // data-action tells them apart.
        if (p.data_ctx === "page-action" && p.data_action) sel += '[data-action="' + cssEscape(p.data_action) + '"]';
        const ctx = root.querySelector(sel);
        if (ctx) return ctx;
      }
      if (p.data_bm) {
        let sel = '[data-bm="' + cssEscape(p.data_bm) + '"]';
        if (p.data_id) sel += '[data-id="' + cssEscape(p.data_id) + '"]';
        const bm = root.querySelector(sel);
        if (bm) return bm;
      }
      if (p.data_action) {
        let sel = '[data-action="' + cssEscape(p.data_action) + '"]';
        if (p.data_id) sel += '[data-id="' + cssEscape(p.data_id) + '"]';
        if (p.data_group) sel += '[data-group="' + cssEscape(p.data_group) + '"]';
        if (p.data_color) sel += '[data-color="' + cssEscape(p.data_color) + '"]';
        if (p.data_fill) sel += '[data-fill="' + cssEscape(p.data_fill) + '"]';
        if (p.data_ctx) sel += '[data-ctx="' + cssEscape(p.data_ctx) + '"]';
        if (p.data_bm) sel += '[data-bm="' + cssEscape(p.data_bm) + '"]';
        const act = root.querySelector(sel);
        if (act) return act;
      }
    }
    return null;
  }
  let lastPopupUiKey = "";
  let lastPopupUiAt = 0;
  const toggleWasOpen = { shield: false, menu: false, password: false, extensions: false, update: false };
  function popupUiCacheKey(p) {
    if (!p || typeof p !== "object") return "";
    return JSON.stringify(p);
  }
  function clearPasswordPopoverSecrets() {
    ["pw-pop-unlock", "pw-pop-user", "pw-pop-pass"].forEach((id) => {
      const el = findInPopovers(id);
      if (el && "value" in el) el.value = "";
    });
  }
  function handlePopupUi(p) {
    if (!p || typeof p !== "object") return;
    const cmd = p.cmd || p.kind;
    if (cmd === "PopupInput") {
      const inp = p.id ? findInPopovers(p.id) : null;
      const next = p.value || "";
      if (inp && "value" in inp && inp.value !== next) inp.value = next;
      return;
    }
    // Rust delivers each chrome event twice (`__OXIDE_EVENT__` and the `oxide` CustomEvent).
    const stamp = popupUiCacheKey(p);
    const now = Date.now();
    if (stamp === lastPopupUiKey && now - lastPopupUiAt < 80) return;
    lastPopupUiKey = stamp;
    lastPopupUiAt = now;
    if (cmd === "PopupHover") {
      const parent = $("#ctx-menu [data-ctx='tab-delete-multiple']");
      if (p.target === "delete-multiple" && parent) {
        showDeleteMultipleSubmenu(parent);
        parent.setAttribute("aria-expanded", "true");
      } else if (p.target === "submenu") {
        cancelHideCtxSubmenu();
      } else if (p.target === "hide-submenu") {
        scheduleHideCtxSubmenu();
      }
      return;
    }
    if (cmd === "PopupKey") {
      if (p.key === "Escape") { closePopovers(); return; }
      if (p.key === "ArrowLeft") {
        hideCtxSubmenu();
        syncOverlay();
        return;
      }
      if (p.key === "Enter") {
        const passwordOpen = $("#password-pop") && !$("#password-pop").hidden;
        if (passwordOpen && (p.id === "pw-pop-unlock" || p.id === "pw-pop-unlock-go")) {
          const unlock = findInPopovers("pw-pop-unlock-go");
          if (unlock) unlock.click();
          return;
        }
        if (passwordOpen && (p.id === "pw-pop-save" || p.id === "pw-pop-user" || p.id === "pw-pop-pass")) {
          const save = findInPopovers("pw-pop-save");
          if (save) save.click();
          return;
        }
        const focused = p.id ? findInPopovers(p.id) : null;
        if (focused && !focused.disabled && typeof focused.click === "function") focused.click();
      }
      if (p.key === "ArrowRight") {
        const parent = $("#ctx-menu [data-ctx='tab-delete-multiple']");
        if (parent) showDeleteMultipleSubmenu(parent);
      }
      return;
    }
    if (cmd === "PopupClick") {
      const el = findPopupTarget(p);
      if (el && !el.disabled) el.click();
    }
  }

  function downloadText(name, text) {
    try {
      const blob = new Blob([text], { type: "text/csv;charset=utf-8" });
      const a = document.createElement("a");
      a.href = URL.createObjectURL(blob);
      a.download = name;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 1000);
    } catch (e) { toast("Could not export CSV"); }
  }

  function copyText(value, label) {
    const text = String(value || "");
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(() => toast(label + " copied")).catch(() => toast("Could not copy"));
    } else toast("Could not copy");
  }
  function copyPasswordSecret(value) {
    copyText(value, "Password");
    clearTimeout(ui.pwClipTimer);
    ui.pwClipTimer = setTimeout(() => {
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText("").catch(() => {});
    }, 30000);
  }
  function masterLen(pw) { return Array.from(String(pw || "")).length; }

  function masterStrength(pw) {
    const s = String(pw || "");
    let score = 0;
    if (s.length >= 8) score++;
    if (s.length >= 12) score++;
    if (/[a-z]/.test(s) && /[A-Z]/.test(s)) score++;
    if (/\d/.test(s)) score++;
    if (/[^A-Za-z0-9]/.test(s)) score++;
    const labels = ["weak", "weak", "fair", "fair", "strong", "excellent"];
    return { score, label: labels[score] || "weak", pct: Math.min(100, score * 20) };
  }

  function renderPasswords() {
    const root = $("#pw-root");
    if (!root) return;
    if (state.private || state.vault.available === false) {
      root.innerHTML = '<div class="pw-unavailable"><svg class="icon"><use href="#i-key"/></svg><h2>Passwords unavailable</h2><p>Private windows never unlock, read, save, or autofill from the password vault.</p></div>';
      return;
    }
    const st = state.vault.state || "uninitialized";
    if (st === "uninitialized") {
      root.innerHTML = '<div class="card pw-hero"><h2>Set up passwords</h2><p>Create a master password. Oxide stores logins locally with Argon2id and AES-256-GCM. Nothing is synced and there is no telemetry.</p>' +
        '<div class="pw-stack"><label>Master password<input class="text-field" id="pw-setup-pass" type="password" autocomplete="new-password"></label>' +
        '<div class="pw-meter" id="pw-setup-meter"><i></i></div><div class="setting-desc" id="pw-setup-strength">Use at least 8 characters.</div>' +
        '<label>Confirm master password<input class="text-field" id="pw-setup-confirm" type="password" autocomplete="new-password"></label>' +
        '<button class="btn primary" id="pw-setup-go">Create vault</button></div></div>';
      return;
    }
    if (st === "locked") {
      root.innerHTML = '<div class="card pw-hero"><h2>Unlock passwords</h2><p>Enter your master password to open the local vault.</p>' +
        '<div class="pw-stack"><label>Master password<input class="text-field" id="pw-unlock-pass" type="password" autocomplete="current-password"></label>' +
        '<button class="btn primary" id="pw-unlock-go">Unlock</button></div></div>';
      return;
    }
    const search = $("#pw-search");
    if (search && $("#pw-list") && document.activeElement === search) {
      renderPasswordList();
      return;
    }
    const gen = state.vault.generated || {};
    let html = '<div class="page-head"><h2><svg class="icon"><use href="#i-key"/></svg>Passwords</h2>' +
      '<div class="page-search"><svg class="icon"><use href="#i-search"/></svg><input id="pw-search" type="text" placeholder="Search site or username" value="' + esc(ui.pwSearch || "") + '"></div>' +
      '<button class="btn" id="pw-lock">Lock</button><button class="btn primary" id="pw-add">Add login</button></div>';
    html += '<div class="pw-toolbar"><button class="btn small" id="pw-import">Import CSV</button><button class="btn small" id="pw-export">Export CSV</button>' +
      '<button class="btn small" id="pw-change">Change master password</button><input id="pw-import-file" type="file" accept=".csv,text/csv" hidden></div>';
    html += '<div class="pw-grid"><div class="list" id="pw-list"></div><div class="card"><h3>Password generator</h3><p class="card-desc">Generated locally with a CSPRNG in Rust.</p><div class="pw-stack">' +
      '<label>Length <input class="text-field" id="pw-gen-length" type="number" min="8" max="64" value="' + esc(ui.pwGenLength || 20) + '"></label>' +
      '<label class="pw-check"><input type="checkbox" id="pw-gen-upper"' + (ui.pwGenUpper !== false ? " checked" : "") + "> Uppercase</label>" +
      '<label class="pw-check"><input type="checkbox" id="pw-gen-lower"' + (ui.pwGenLower !== false ? " checked" : "") + "> Lowercase</label>" +
      '<label class="pw-check"><input type="checkbox" id="pw-gen-digits"' + (ui.pwGenDigits !== false ? " checked" : "") + "> Digits</label>" +
      '<label class="pw-check"><input type="checkbox" id="pw-gen-symbols"' + (ui.pwGenSymbols !== false ? " checked" : "") + "> Symbols</label>" +
      '<label class="pw-check"><input type="checkbox" id="pw-gen-ambig"' + (ui.pwGenAmbig !== false ? " checked" : "") + "> Avoid ambiguous</label>" +
      '<button class="btn primary" id="pw-gen-go">Generate</button>' +
      (gen.password ? '<div class="text-field pw-secret" id="pw-gen-out">' + esc(gen.password) + '</div><div class="setting-desc">' + esc(Math.round(gen.entropy_bits || 0)) + " bits · " + esc(gen.strength || "") + '</div><button class="btn small" id="pw-gen-copy">Copy password</button>' : "") +
      "</div></div></div>";
    root.innerHTML = html;
    renderPasswordList();
  }

  function renderPasswordList() {
    const list = $("#pw-list");
    if (!list) return;
    const q = (ui.pwSearch || "").toLowerCase();
    const items = (state.vault.entries || []).filter((e) => !q || [e.name, e.origin, e.url, e.username].join(" ").toLowerCase().includes(q));
    if (!items.length) {
      list.innerHTML = '<div class="empty"><svg class="icon"><use href="#i-key"/></svg><div>' + ((state.vault.entries || []).length ? "No logins match your search." : "No saved logins yet.") + "</div></div>";
      return;
    }
    list.innerHTML = items.map((e) => {
      const rev = state.vault.revealed[String(e.id)];
      const secret = rev ? rev.password : "••••••••";
      return '<div class="list-row" data-id="' + esc(e.id) + '"><div class="row-main"><div class="row-title">' + esc(e.name || e.origin) + '</div><div class="row-sub">' + esc(e.username || "(no username)") + " · " + esc(e.origin) + '</div><div class="row-sub pw-secret">' + esc(secret) + "</div></div>" +
        '<div class="pw-row-actions">' +
        '<button class="btn small" data-act="reveal">' + (rev ? "Hide" : "Reveal") + "</button>" +
        '<button class="btn small" data-act="copy-user">Copy username</button>' +
        '<button class="btn small" data-act="copy-pass">Copy password</button>' +
        '<button class="icon-btn" data-act="edit" title="Edit"><svg class="icon"><use href="#i-edit"/></svg></button>' +
        '<button class="icon-btn danger" data-act="delete" title="Delete"><svg class="icon"><use href="#i-trash"/></svg></button>' +
        "</div></div>";
    }).join("");
  }

  function passwordForm(existing) {
    const e = existing || { name: "", url: "", username: "", notes: "" };
    openModal({
      title: existing ? "Edit login" : "Add login",
      body: '<div class="pw-stack">' +
        '<label>Name<input class="text-field" id="pw-form-name" value="' + esc(e.name || "") + '"></label>' +
        '<label>Origin / URL<input class="text-field" id="pw-form-url" value="' + esc(e.url || "") + '" placeholder="https://example.com/"></label>' +
        '<label>Username<input class="text-field" id="pw-form-user" value="' + esc(e.username || "") + '"></label>' +
        '<label>Password<div class="row"><input class="text-field" id="pw-form-password" type="password" value="' + esc((existing && state.vault.revealed[String(existing.id)] && state.vault.revealed[String(existing.id)].password) || "") + '" placeholder="' + (existing ? "Loading…" : "") + '"' + (existing && !state.vault.revealed[String(existing.id)] ? " disabled" : "") + '><button class="btn small" type="button" id="pw-form-gen">Generate</button></div></label>' +
        '<label>Notes<textarea class="text-field" id="pw-form-notes" rows="3"' + (existing && !state.vault.revealed[String(existing.id)] ? " disabled" : "") + ">" + esc((existing && state.vault.revealed[String(existing.id)] && state.vault.revealed[String(existing.id)].notes) || "") + "</textarea></label></div>",
      actions: [
        { label: "Cancel" },
        { label: "Save", kind: "primary", onClick: () => {
          if (existing && ui.pwEditPending) { toast("Still loading login"); return false; }
          const payload = {
            name: $("#pw-form-name").value.trim(),
            url: $("#pw-form-url").value.trim(),
            username: $("#pw-form-user").value,
            password: $("#pw-form-password").value,
            notes: $("#pw-form-notes").value,
          };
          if (!payload.url) { toast("URL is required"); return false; }
          if (!existing && !payload.password) { toast("URL and password are required"); return false; }
          if (existing) sendIpc("vault.update", { id: existing.id, url: payload.url, username: payload.username, password: payload.password || null, name: payload.name, notes: payload.notes });
          else sendIpc("vault.add", payload);
          const pwField = $("#pw-form-password"); if (pwField) pwField.value = "";
          if (demoMode) demoVaultSave(existing, payload);
          return true;
        } },
      ],
    });
    if (existing && !state.vault.revealed[String(existing.id)]) {
      ui.pwEditPending = existing.id;
      ui.pwEditReady = false;
      sendIpc("vault.reveal", { id: existing.id });
    }
    const genBtn = $("#pw-form-gen");
    if (genBtn) genBtn.addEventListener("click", () => { ui.pwFillGenerated = true; requestGeneratedPassword(); });
  }

  function requestGeneratedPassword() {
    sendIpc("vault.generate", {
      length: Number(ui.pwGenLength) || 20,
      uppercase: ui.pwGenUpper !== false,
      lowercase: ui.pwGenLower !== false,
      digits: ui.pwGenDigits !== false,
      symbols: ui.pwGenSymbols !== false,
      avoid_ambiguous: ui.pwGenAmbig !== false,
    });
    if (demoMode) {
      const chars = "ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%^&*";
      let pw = "";
      for (let i = 0; i < (Number(ui.pwGenLength) || 20); i++) pw += chars[Math.floor(Math.random() * chars.length)];
      state.vault.generated = { password: pw, entropy_bits: pw.length * 5.5, strength: "strong" };
      if (ui.pwFillGenerated) { const field = $("#pw-form-password"); if (field) field.value = pw; ui.pwFillGenerated = false; }
      renderAll();
    }
  }

  function demoVaultSave(existing, payload) {
    if (!demoMode) return;
    if (existing) {
      state.vault.entries = state.vault.entries.map((e) => String(e.id) === String(existing.id) ? Object.assign({}, e, payload, { origin: payload.url }) : e);
      state.vault.revealed[String(existing.id)] = { password: payload.password, notes: payload.notes, username: payload.username };
    } else {
      const id = Date.now();
      state.vault.entries.push({ id, name: payload.name, url: payload.url, origin: payload.url, username: payload.username, updated_at: Math.floor(Date.now() / 1000) });
      state.vault.revealed[String(id)] = { password: payload.password, notes: payload.notes, username: payload.username };
    }
  }

  function renderPasswordPopover() {
    const body = $("#password-pop-body");
    const originEl = $("#password-pop-origin");
    if (!body) return;
    const t = activeTab();
    if (originEl) originEl.textContent = state.vault.origin || (t && t.url) || "—";
    if (state.private || state.vault.available === false) {
      body.innerHTML = '<p class="pop-note">Passwords are unavailable in private windows.</p>';
      return;
    }
    if (state.vault.state === "uninitialized") {
      body.innerHTML = '<p class="pop-note">Set up the password vault to save logins.</p><button class="btn primary" id="pw-pop-open">Open Passwords</button>';
      return;
    }
    if (state.vault.state !== "unlocked") {
      body.innerHTML = '<div class="pw-stack"><input class="text-field" id="pw-pop-unlock" type="password" placeholder="Master password"><button class="btn primary" id="pw-pop-unlock-go">Unlock</button></div>';
      return;
    }
    const matches = state.vault.matches || [];
    let html = "";
    if (t && /^http:/i.test(t.url || "")) html += '<p class="pop-note">Insecure HTTP site. Only fill if you trust this connection.</p>';
    html += matches.map((e) => '<div class="pw-pop-item" data-id="' + esc(e.id) + '"><div class="row-main"><div class="row-title">' + esc(e.username || e.name) + '</div><div class="row-sub">' + esc(e.origin) + '</div></div><button class="btn small primary" data-fill="' + esc(e.id) + '">Fill</button></div>').join("");
    if (!matches.length) html += '<p class="pop-note">No saved logins for this exact origin.</p>';
    html += '<div class="pw-stack" style="margin-top:8px"><input class="text-field" id="pw-pop-user" placeholder="Username"><input class="text-field" id="pw-pop-pass" type="password" placeholder="Password"><button class="btn" id="pw-pop-save">Save login for this site</button></div>';
    body.innerHTML = html;
  }

  function wirePasswords() {
    const root = $("#pw-root");
    if (root) {
      root.addEventListener("input", (e) => {
        if (e.target.id === "pw-setup-pass") {
          const m = masterStrength(e.target.value);
          const meter = $("#pw-setup-meter");
          if (meter) { meter.className = "pw-meter " + m.label; meter.firstElementChild.style.width = m.pct + "%"; }
          const lab = $("#pw-setup-strength");
          if (lab) lab.textContent = e.target.value ? ("Strength: " + m.label) : "Use at least 8 characters.";
        }
        if (e.target.id === "pw-search") {
          ui.pwSearch = e.target.value;
          renderPasswordList();
        }
      });
      root.addEventListener("click", (e) => {
        if (e.target.id === "pw-setup-go") {
          const a = $("#pw-setup-pass").value, b = $("#pw-setup-confirm").value;
          if (masterLen(a) < 8) { toast("Master password must be at least 8 characters"); return; }
          if (a !== b) { toast("Master passwords do not match"); return; }
          sendIpc("vault.setup", { password: a });
          $("#pw-setup-pass").value = ""; $("#pw-setup-confirm").value = "";
          if (demoMode) { state.vault.state = "unlocked"; renderAll(); }
          return;
        }
        if (e.target.id === "pw-unlock-go") {
          sendIpc("vault.unlock", { password: $("#pw-unlock-pass").value });
          $("#pw-unlock-pass").value = "";
          if (demoMode) { state.vault.state = "unlocked"; renderAll(); }
          return;
        }
        if (e.target.id === "pw-lock") { sendIpc("vault.lock", {}); if (demoMode) { state.vault.state = "locked"; state.vault.revealed = {}; renderAll(); } return; }
        if (e.target.id === "pw-add") { passwordForm(null); return; }
        if (e.target.id === "pw-export") { sendIpc("vault.export", {}); return; }
        if (e.target.id === "pw-import") { $("#pw-import-file").click(); return; }
        if (e.target.id === "pw-change") {
          openModal({
            title: "Change master password",
            body: '<div class="pw-stack"><label>Current<input class="text-field" id="pw-cur" type="password"></label><label>New<input class="text-field" id="pw-new" type="password"></label><label>Confirm<input class="text-field" id="pw-new2" type="password"></label></div>',
            actions: [{ label: "Cancel" }, { label: "Change", kind: "primary", onClick: () => {
              if ($("#pw-new").value !== $("#pw-new2").value) { toast("New passwords do not match"); return false; }
              sendIpc("vault.change", { current: $("#pw-cur").value, new_password: $("#pw-new").value });
              return true;
            } }],
          });
          return;
        }
        if (e.target.id === "pw-gen-go") {
          ui.pwGenLength = Number($("#pw-gen-length").value) || 20;
          ui.pwGenUpper = $("#pw-gen-upper").checked;
          ui.pwGenLower = $("#pw-gen-lower").checked;
          ui.pwGenDigits = $("#pw-gen-digits").checked;
          ui.pwGenSymbols = $("#pw-gen-symbols").checked;
          ui.pwGenAmbig = $("#pw-gen-ambig").checked;
          requestGeneratedPassword();
          return;
        }
        if (e.target.id === "pw-gen-copy" && state.vault.generated) { copyPasswordSecret(state.vault.generated.password); return; }
        const row = e.target.closest(".list-row");
        const act = e.target.closest("[data-act]");
        if (!row || !act) return;
        const entry = (state.vault.entries || []).find((x) => String(x.id) === String(row.dataset.id));
        if (!entry) return;
        if (act.dataset.act === "reveal") {
          ui.pwCopyAfterReveal = null;
          ui.pwCopyDidCopy = false;
          if (state.vault.revealed[String(entry.id)]) { delete state.vault.revealed[String(entry.id)]; renderPasswords(); }
          else { sendIpc("vault.reveal", { id: entry.id }); if (demoMode) renderPasswords(); }
        } else if (act.dataset.act === "copy-user") copyText(entry.username, "Username");
        else if (act.dataset.act === "copy-pass") {
          const rev = state.vault.revealed[String(entry.id)];
          if (rev) copyPasswordSecret(rev.password);
          else {
            ui.pwCopyAfterReveal = String(entry.id);
            ui.pwCopyDidCopy = false;
            sendIpc("vault.reveal", { id: entry.id });
          }
        } else if (act.dataset.act === "edit") {
          ui.pwCopyAfterReveal = null;
          ui.pwCopyDidCopy = false;
          passwordForm(entry);
        } else if (act.dataset.act === "delete") {
          sendIpc("vault.delete", { id: entry.id });
          if (demoMode) { state.vault.entries = state.vault.entries.filter((x) => String(x.id) !== String(entry.id)); renderAll(); }
        }
      });
      root.addEventListener("change", (e) => {
        if (e.target.id === "pw-import-file" && e.target.files && e.target.files[0]) {
          const reader = new FileReader();
          reader.onload = () => sendIpc("vault.import", { csv: String(reader.result || "") });
          reader.readAsText(e.target.files[0]);
        }
      });
      root.addEventListener("keydown", (e) => {
        if (e.key !== "Enter") return;
        if (e.target.id === "pw-setup-pass" || e.target.id === "pw-setup-confirm") { e.preventDefault(); const b = $("#pw-setup-go"); if (b) b.click(); }
        if (e.target.id === "pw-unlock-pass") { e.preventDefault(); const b = $("#pw-unlock-go"); if (b) b.click(); }
      });
    }
    bindToolbarToggle($("#password-btn"), $("#password-pop"), "password");
    const pop = $("#password-pop");
    if (pop) pop.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target.id === "pw-pop-unlock") { e.preventDefault(); const b = $("#pw-pop-unlock-go"); if (b) b.click(); }
    });
    if (pop) pop.addEventListener("click", (e) => {
      if (e.target.id === "pw-pop-open") { closePopovers(); openUrl("oxide://passwords", "current"); return; }
      if (e.target.id === "pw-pop-unlock-go") { sendIpc("vault.unlock", { password: $("#pw-pop-unlock").value }); $("#pw-pop-unlock").value = ""; return; }
      const fill = e.target.closest("[data-fill]");
      if (fill) { sendIpc("vault.fill", { id: fill.dataset.fill }); closePopovers(); return; }
      if (e.target.id === "pw-pop-save") {
        const t = activeTab();
        sendIpc("vault.saveLogin", { url: t ? t.url : "", username: $("#pw-pop-user").value, password: $("#pw-pop-pass").value });
        if ($("#pw-pop-user")) $("#pw-pop-user").value = "";
        if ($("#pw-pop-pass")) $("#pw-pop-pass").value = "";
      }
    });
  }

  function extById(id) { return (state.extensions || []).find((x) => String(x.id) === String(id)); }
  function extIconHtml(ext, size) {
    size = size || 20;
    const src = ext && ((ext.icon_sources && ext.icon_sources[String(size)]) || ext.icon);
    const dims = ' width="' + size + '" height="' + size + '"';
    if (src) return '<img class="extension-icon-img" src="' + esc(src) + '"' + dims + ' alt="" draggable="false">';
    return '<svg class="icon extension-icon-fallback"' + dims + '><use href="#i-puzzle"/></svg>';
  }
  function renderExtensionsUi() {
    renderPinnedExtensions();
    renderExtensionsPopover();
    if (ui.settingsSection === "extensions" && $("#view-settings") && !$("#view-settings").hidden) renderSettings();
  }
  function extensionVisibleInWindow(e) {
    if (!e || !e.enabled) return false;
    if (state.private && !e.allow_private) return false;
    return true;
  }
  function renderPinnedExtensions() {
    const host = $("#ext-pinned");
    if (!host) return;
    const pinned = (state.extensions || []).filter((e) => extensionVisibleInWindow(e) && e.pinned).slice(0, 6);
    host.innerHTML = pinned.map((e) => {
      const badge = e.badge_text ? '<span class="badge" data-badge-color="' + esc(e.badge_color || "") + '">' + esc(e.badge_text) + "</span>" : "";
      return '<button class="tool-btn ext-icon" data-ext-open="' + esc(e.id) + '" title="' + esc(e.name) + '" aria-label="' + esc(e.name) + '">' + extIconHtml(e, 18) + badge + "</button>";
    }).join("");
    host.querySelectorAll("[data-badge-color]").forEach((el) => {
      const color = el.getAttribute("data-badge-color");
      if (color) el.style.backgroundColor = color;
    });
  }
  function renderExtensionsPopover() {
    const body = $("#extensions-pop-body");
    if (!body) return;
    const list = (state.extensions || []).filter((e) => extensionVisibleInWindow(e));
    if (!list.length) {
      body.innerHTML = '<p class="pop-note">No enabled extensions. Open Manage extensions to install one.</p>';
      return;
    }
    const html = list.map((e) =>
      '<div class="ext-pop-row">' +
        '<button class="tool-btn" data-action="ext-open" data-id="' + esc(e.id) + '" title="' + esc(e.name) + '">' + extIconHtml(e, 20) + "</button>" +
        '<button class="ext-name" data-action="ext-open" data-id="' + esc(e.id) + '">' + esc(e.name) + "</button>" +
        '<button class="icon-btn" data-action="ext-pin" data-id="' + esc(e.id) + '" title="' + (e.pinned ? "Unpin" : "Pin") + '"><svg class="icon"><use href="#i-pin"/></svg></button>' +
      "</div>"
    ).join("");
    // Preserve loaded icons and the scroll position when unrelated events
    // re-render the browser chrome.
    if (body._extensionsHtml !== html || !body.querySelector(".ext-pop-row")) {
      const scroll = body.scrollTop;
      body.innerHTML = html;
      body._extensionsHtml = html;
      body.scrollTop = scroll;
    }
  }
  function renderExtensionsSettings() {
    const canInstall = !!state.extensionsCanInstall && !state.private;
    let html = "<h2>Extensions</h2>";
    html += '<div class="card"><h3>Install</h3><p class="card-desc">Chrome <code>.crx</code> / unpacked MV2 &amp; MV3 and Firefox <code>.xpi</code> / unpacked WebExtensions. Content scripts run on http(s) pages. Action popups open in an isolated window.</p>';
    html += '<div class="ext-card-actions">';
    html += '<button class="btn primary" data-ext-install="file"' + (canInstall ? "" : " disabled") + ">Install .crx / .xpi</button>";
    html += '<button class="btn" data-ext-install="unpacked"' + (canInstall ? "" : " disabled") + ">Load unpacked</button>";
    html += "</div>";
    html += '<div class="ext-store-url">';
    html += '<input type="text" id="ext-store-url" placeholder="Paste Chrome Web Store or Firefox Add-ons URL..." aria-label="Chrome Web Store or Firefox Add-ons URL" spellcheck="false" autocomplete="off" value="' + esc(ui.storeUrlDraft || "") + '"' + (canInstall ? "" : " disabled") + ">";
    html += '<button class="btn" type="button" id="ext-store-install"' + (canInstall ? "" : " disabled") + ">Install from URL</button>";
    html += "</div>";
    if (!canInstall) html += '<p class="ext-warn">Private windows cannot install or remove extensions.</p>';
    html += "</div>";
    const list = state.extensions || [];
    if (!list.length) html += '<div class="card"><p class="card-desc">No extensions installed.</p></div>';
    list.forEach((e) => {
      html += '<div class="card ext-card" data-ext-id="' + esc(e.id) + '">';
      html += '<div class="ext-card-head"><div class="ext-card-icon">' + extIconHtml(e, 32) + "</div><div>";
      html += '<div class="ext-card-title">' + esc(e.name) + '</div><div class="ext-card-meta">Version ' + esc(e.version || "") + "</div>";
      html += '<div class="ext-chips"><span class="ext-chip">' + esc(e.source_label || e.source) + '</span><span class="ext-chip">MV' + esc(e.manifest_version) + "</span></div>";
      html += "</div></div>";
      html += row("Enabled", "Turn this extension on or off.", '<button class="switch" role="switch" data-ext-enable="' + esc(e.id) + '" aria-checked="' + (e.enabled ? "true" : "false") + '"></button>');
      html += row("Allow in Private Windows", "Off by default. Private windows never write extension storage to disk.", '<button class="switch" role="switch" data-ext-private="' + esc(e.id) + '" aria-checked="' + (e.allow_private ? "true" : "false") + '"' + (state.private ? " disabled" : "") + "></button>");
      html += "<details><summary>Permissions</summary><ul>";
      (e.permissions || []).forEach((p) => { html += "<li>" + esc(permissionEnglish(p)) + "</li>"; });
      (e.host_permissions || []).forEach((p) => { html += "<li>Can read and change data on " + esc(p) + "</li>"; });
      if (!(e.permissions || []).length && !(e.host_permissions || []).length) html += "<li>No extra permissions requested.</li>";
      html += "</ul>";
      if ((e.unsupported_permissions || []).length) {
        html += '<p class="ext-warn">Ignored unsupported APIs: ' + esc((e.unsupported_permissions || []).join(", ")) + ". Background workers, webRequest, and declarativeNetRequest are out of scope.</p>";
      }
      html += "</details>";
      html += '<div class="ext-card-actions">';
      html += '<button class="btn small" data-ext-pin="' + esc(e.id) + '">' + (e.pinned ? "Unpin" : "Pin") + "</button>";
      if (e.source === "unpacked") html += '<button class="btn small" data-ext-reload="' + esc(e.id) + '">Reload</button>';
      html += '<button class="btn small danger" data-ext-remove="' + esc(e.id) + '"' + (state.private ? " disabled" : "") + ">Remove</button>";
      html += "</div></div>";
    });
    return html;
  }
  function permissionEnglish(p) {
    if (p === "storage") return "Store data on this device";
    if (p === "tabs") return "See open tabs";
    if (p === "activeTab") return "Access the current tab when you click the extension";
    if (p === "scripting") return "Run declared content scripts";
    return p;
  }
  function openExtensionPopup(id, anchor) {
    const ext = extById(id);
    if (!ext || !ext.has_popup) { toast(ext ? "This extension has no popup" : "Unknown extension"); return; }
    const r = (anchor || $("#extensions-btn")).getBoundingClientRect();
    sendCmd("ExtensionOpenPopup", { id: id, x: r.left, y: r.bottom + 6 });
  }
  function handleExtensionSettingsClick(e) {
    const storeBtn = e.target.closest("#ext-store-install");
    if (storeBtn) {
      if (!storeBtn.disabled) submitStoreUrlInput();
      return true;
    }
    const install = e.target.closest("[data-ext-install]");
    if (install) {
      if (install.disabled) return true;
      sendCmd(install.dataset.extInstall === "unpacked" ? "ExtensionInstallUnpacked" : "ExtensionInstallFile", {});
      return true;
    }
    const en = e.target.closest("[data-ext-enable]");
    if (en) { sendCmd("ExtensionSetEnabled", { id: en.dataset.extEnable, enabled: en.getAttribute("aria-checked") !== "true" }); return true; }
    const pr = e.target.closest("[data-ext-private]");
    if (pr && !pr.disabled) { sendCmd("ExtensionSetAllowPrivate", { id: pr.dataset.extPrivate, allow: pr.getAttribute("aria-checked") !== "true" }); return true; }
    const pin = e.target.closest("[data-ext-pin]");
    if (pin) { const ext = extById(pin.dataset.extPin); sendCmd("ExtensionSetPinned", { id: pin.dataset.extPin, pinned: !(ext && ext.pinned) }); return true; }
    const rel = e.target.closest("[data-ext-reload]");
    if (rel) { sendCmd("ExtensionReload", { id: rel.dataset.extReload }); return true; }
    const rm = e.target.closest("[data-ext-remove]");
    if (rm && !rm.disabled) {
      e.preventDefault();
      e.stopPropagation();
      const id = rm.getAttribute("data-ext-remove") || rm.dataset.extRemove;
      const ext = extById(id);
      confirmModal("Remove extension", "Remove " + ((ext && ext.name) || "this extension") + "?", "Remove", () => {
        sendCmd("ExtensionRemove", { id: id });
        state.extensions = (state.extensions || []).filter((x) => String(x.id) !== String(id));
        renderExtensionsUi();
      });
      return true;
    }
    return false;
  }

  function renderAll() {
    applyAppearance();
    renderTabs();
    renderToolbar();
    renderBookmarksBar();
    renderContent();
    renderFind();
    renderExtensionsUi();
    if (ui.paletteOpen) renderPaletteResults();
    updateLayout(false);
    syncOverlay();
    demoSave();
  }

  function applyAppearance() {
    const theme = ui.themePreview || currentTheme();
    applyThemeTokens(theme);
    const preset = ACCENTS.find((x) => x.id === state.settings.accent);
    const nonDefault = !!(preset && preset.id !== "burnt-orange");
    if (!ui.themePreview && preset && (ui.accentExplicit || nonDefault)) {
      document.documentElement.setAttribute("data-accent", preset.id);
      document.documentElement.style.setProperty("--accent", preset.color);
    } else {
      document.documentElement.removeAttribute("data-accent");
    }
  }

  // ---------------------------- New tab ----------------------------
  function renderNewTab() {
    const tiles = $("#tiles");
    // Rust sends no saved tiles until the user saves some; fall back to most-visited sites.
    let list = state.shortcuts.slice(0, 7);
    if (!list.length && !state.shortcutsInitialized && Array.isArray(state.mostVisited) && state.mostVisited.length) {
      list = state.mostVisited.filter((m) => m && m.url && !isInternal(m.url)).slice(0, 7)
        .map((m, i) => ({ id: "mv-" + i, title: m.title || m.host || hostOf(m.url), url: m.url, color: colorFor(m.host || m.url), mostVisited: true }));
    }
    if (!list.length && !state.shortcutsInitialized) {
      list = DEFAULT_SHORTCUTS.map((s, i) => ({ id: "def-" + i, title: s.title, url: s.url, color: colorFor(s.title) }));
    }
    let html = list.map((s, i) => {
      const color = s.color || colorFor(s.title || s.url);
      const fav = safeFavicon(s.favicon);
      return '<div class="tile" draggable="true" data-id="' + esc(s.id) + '" data-index="' + i + '" data-url="' + esc(s.url) + '" tabindex="0" role="link" title="' + esc(s.url) + '">' +
        '<div class="tile-icon" style="--tile-color:' + esc(color) + '">' + (fav ? '<img src="' + esc(fav) + '" alt="">' : esc(letterFor(s.title, s.url))) + "</div>" +
        '<div class="tile-label">' + esc(s.title || hostOf(s.url) || s.url) + "</div>" +
        '<div class="tile-actions">' +
        '<button data-act="edit" title="Edit shortcut" aria-label="Edit shortcut"><svg class="icon"><use href="#i-edit"/></svg></button>' +
        '<button class="remove" data-act="remove" title="Remove shortcut" aria-label="Remove shortcut"><svg class="icon"><use href="#i-close"/></svg></button>' +
        "</div></div>";
    }).join("");
    if (state.shortcuts.length < 7) {
      html += '<button class="tile add" id="tile-add" title="Add shortcut"><div class="tile-icon"><svg class="icon"><use href="#i-plus"/></svg></div><div class="tile-label">Add</div></button>';
    }
    tiles.innerHTML = html;
  }

  // ---------------------------- Settings ----------------------------
  function switchHtml(id, on, disabled) {
    return '<button class="switch" role="switch" data-setting-switch="' + esc(id) + '" aria-checked="' + (on ? "true" : "false") + '" aria-label="' + esc(id) + '"' + (disabled ? " disabled" : "") + "></button>";
  }
  function row(label, desc, control) {
    return '<div class="setting-row"><div class="setting-text"><div class="setting-label">' + label + "</div>" + (desc ? '<div class="setting-desc">' + desc + "</div>" : "") + '</div><div class="setting-control">' + control + "</div></div>";
  }
  function segmented(key, options, current) {
    return '<div class="segmented" data-setting-seg="' + esc(key) + '">' + options.map(([v, l]) => '<button data-value="' + esc(v) + '" class="' + (String(current) === String(v) ? "active" : "") + '">' + esc(l) + "</button>").join("") + "</div>";
  }

  function formatUpdateBytes(n) {
    const v = Number(n) || 0;
    if (v >= 1024 * 1024) return (v / (1024 * 1024)).toFixed(1) + " MB";
    if (v >= 1024) return Math.round(v / 1024) + " KB";
    return v + " B";
  }
  function updateInstallKindLabel(kind) {
    if (kind === "msi") return "Windows installer (MSI)";
    if (kind === "appimage") return "AppImage";
    if (kind === "system_package") return "System package";
    return "Portable";
  }
  function updateProgressPercent(u) {
    if (!u || !u.total_bytes || u.total_bytes <= 0) return null;
    return Math.max(0, Math.min(100, Math.round((u.downloaded_bytes / u.total_bytes) * 100)));
  }
  function renderUpdatePopover() {
    const body = $("#update-pop-body");
    const title = $("#update-pop-title");
    const sub = $("#update-pop-sub");
    if (!body || !title || !sub) return;
    const u = state.update || {};
    const ver = u.available_version ? "v" + u.available_version : "";
    const cur = u.current_version || ("v" + (state.brand.version || "0.1.5"));
    sub.textContent = cur + (ver ? " -> " + ver : "");
    let html = "";
    if (u.status === "ready") {
      title.textContent = "Update ready";
      html += '<p class="update-meta">Oxide ' + esc(ver) + ' is downloaded and verified. Restart to apply the update and restore your tabs.</p>';
      html += '<div class="update-actions">' +
        '<button type="button" class="btn primary" data-update-action="install">Restart to update</button>' +
        '<button type="button" class="btn" data-update-action="notes">Release notes</button>' +
        '<button type="button" class="btn quiet" data-update-action="dismiss">Later</button>' +
        "</div>";
    } else if (u.status === "downloading" || u.status === "verifying") {
      const pct = updateProgressPercent(u);
      title.textContent = u.status === "verifying" ? "Verifying update" : "Downloading update";
      const info = u.status === "verifying"
        ? "Checking Ed25519 signature and SHA-256 checksum..."
        : (formatUpdateBytes(u.downloaded_bytes) + (u.total_bytes ? " / " + formatUpdateBytes(u.total_bytes) + (pct != null ? " (" + pct + "%)" : "") : ""));
      html += '<p class="update-meta">' + esc(info) + "</p>";
      html += '<div class="update-progress"><div class="update-progress-bar" style="width:' + (u.status === "verifying" ? 100 : (pct != null ? pct : 35)) + '%"></div></div>';
      html += '<div class="update-actions"><button type="button" class="btn" data-update-action="notes">Release notes</button></div>';
    } else if (u.status === "available") {
      title.textContent = "Update available: " + ver;
      if (u.release_notes) {
        const snippet = String(u.release_notes).slice(0, 500);
        html += '<pre class="update-notes">' + esc(snippet) + "</pre>";
      }
      if (u.can_self_update) {
        html += '<div class="update-actions">' +
          '<button type="button" class="btn primary" data-update-action="download">Download</button>' +
          '<button type="button" class="btn" data-update-action="notes">Release notes</button>' +
          '<button type="button" class="btn quiet" data-update-action="dismiss">Dismiss</button>' +
          "</div>";
      } else {
        html += '<p class="update-meta">Oxide was installed via a system package. Download the new package from the Releases page to update.</p>';
        html += '<div class="update-actions">' +
          '<button type="button" class="btn primary" data-update-action="notes">Open releases</button>' +
          '<button type="button" class="btn quiet" data-update-action="dismiss">Dismiss</button>' +
          "</div>";
      }
    } else if (u.status === "error") {
      title.textContent = "Update error";
      html += '<p class="update-error">' + esc(u.error || "Could not complete update.") + "</p>";
      html += '<div class="update-actions">' +
        '<button type="button" class="btn primary" data-update-action="check">Try again</button>' +
        '<button type="button" class="btn" data-update-action="notes">Release notes</button>' +
        "</div>";
    } else {
      title.textContent = "Oxide updates";
      html += '<p class="update-meta">Oxide is up to date.</p>';
    }
    body.innerHTML = html;
  }
  function renderUpdatePill() {
    const btn = $("#update-pill");
    const label = $("#update-pill-label");
    if (!btn || !label) return;
    const u = state.update || {};
    const show = !u.dismissed && (u.status === "available" || u.status === "downloading" || u.status === "verifying" || u.status === "ready");
    btn.hidden = !show;
    btn.classList.toggle("ready", u.status === "ready");
    if (!show) {
      const pop = $("#update-pop");
      if (pop && !pop.hidden) closePopovers();
      return;
    }
    const ver = u.available_version ? "v" + u.available_version : "";
    if (u.status === "ready") {
      label.textContent = "Restart to update" + (ver ? " (" + ver + ")" : "");
    } else if (u.status === "downloading") {
      const pct = updateProgressPercent(u);
      label.textContent = "Downloading" + (pct != null ? " " + pct + "%" : "...");
    } else if (u.status === "verifying") {
      label.textContent = "Verifying update...";
    } else {
      label.textContent = "Update available: " + ver;
    }
    renderUpdatePopover();
    const pop = $("#update-pop");
    if (pop && !pop.hidden) presentFloatingPopup();
  }
  function renderUpdateSettingsCard() {
    const s = state.settings;
    const u = state.update || {};
    const curVer = u.current_version || ("v" + (state.brand.version || "0.1.5") + ((s.updateChannel || "beta") === "beta" ? "-beta" : ""));
    const kindLabel = updateInstallKindLabel(u.install_kind);
    let badgeClass = "";
    let statusText = "Not checked yet";
    if (u.status === "checking") statusText = "Checking for updates...";
    else if (u.status === "up_to_date") statusText = "Up to date";
    else if (u.status === "available") { badgeClass = "available"; statusText = "Update available: v" + (u.available_version || ""); }
    else if (u.status === "downloading") {
      badgeClass = "available";
      const pct = updateProgressPercent(u);
      statusText = "Downloading (" + formatUpdateBytes(u.downloaded_bytes) + (u.total_bytes ? " / " + formatUpdateBytes(u.total_bytes) : "") + (pct != null ? ", " + pct + "%" : "") + ")";
    } else if (u.status === "verifying") { badgeClass = "available"; statusText = "Verifying Ed25519 signature and SHA-256..."; }
    else if (u.status === "ready") { badgeClass = "ready"; statusText = "Ready to restart (v" + (u.available_version || "") + ")"; }
    else if (u.status === "error") { badgeClass = "error"; statusText = "Check failed"; }

    let actions = '<button type="button" class="btn" data-update-action="check"' + (u.status === "checking" || u.status === "downloading" || u.status === "verifying" ? " disabled" : "") + ">Check for updates</button>";
    if (u.status === "available") {
      if (u.can_self_update) {
        actions += ' <button type="button" class="btn primary" data-update-action="download">Download update</button>';
      } else {
        actions += ' <button type="button" class="btn primary" data-update-action="notes">Open releases</button>';
      }
      actions += ' <button type="button" class="btn" data-update-action="notes">Release notes</button>';
    } else if (u.status === "ready") {
      actions += ' <button type="button" class="btn primary" data-update-action="install">Restart to update</button>';
      actions += ' <button type="button" class="btn" data-update-action="notes">Release notes</button>';
    }

    let extra = "";
    if (u.status === "downloading" || u.status === "verifying") {
      const pct = updateProgressPercent(u);
      extra += '<div class="update-progress" style="margin-top:10px"><div class="update-progress-bar" style="width:' + (u.status === "verifying" ? 100 : (pct != null ? pct : 35)) + '%"></div></div>';
    }
    if (u.status === "error" && u.error) {
      extra += '<p class="update-error" style="margin-top:8px">' + esc(u.error) + "</p>";
    }
    if (u.status === "available" && !u.can_self_update) {
      extra += '<p class="update-disclosure">Oxide is installed as a system package. Use your package manager or download the updated package from the Releases page.</p>';
    }
    const lastChecked = u.last_checked ? " · Last checked " + esc(u.last_checked) : "";

    return '<div class="card"><h3>Updates</h3>' +
      '<p class="card-desc">Current version: <strong>' + esc(curVer) + "</strong> · " + esc(kindLabel) + lastChecked + "</p>" +
      '<div class="setting-row"><div class="setting-label"><span class="update-status-pill ' + badgeClass + '">' + esc(statusText) + '</span></div><div class="update-actions">' + actions + "</div></div>" +
      extra +
      row("Automatically check for updates", "Check on startup and every 6 hours.", switchHtml("autoCheckUpdates", s.autoCheckUpdates !== false)) +
      row("Update channel", "Beta includes prerelease builds while Oxide is in beta.",
        '<select class="select-field" data-setting-select="updateChannel">' +
        '<option value="beta"' + ((s.updateChannel || "beta") === "beta" ? " selected" : "") + ">Beta (includes prereleases)</option>" +
        '<option value="stable"' + (s.updateChannel === "stable" ? " selected" : "") + ">Stable</option>" +
        "</select>") +
      '<p class="update-disclosure">Privacy note: the only network request made by the updater is to GitHub&#39;s public releases endpoint (the-homemade/oxide) with a plain Oxide/&lt;version&gt; User-Agent and no identifiers or telemetry. Every update is verified against an embedded Ed25519 public key and SHA-256 checksum before installing.</p>' +
      "</div>";
  }
  function renderUpdateUi() {
    renderUpdatePill();
    if (ui.settingsSection === "general" && $("#view-settings") && !$("#view-settings").hidden) {
      renderSettings();
    }
  }
  function handleUpdateAction(action) {
    if (action === "check") sendIpc("update.check", {});
    else if (action === "download") sendIpc("update.download", {});
    else if (action === "install") { closePopovers(); sendIpc("update.install", {}); }
    else if (action === "notes") { closePopovers(); sendIpc("update.notes", {}); }
    else if (action === "dismiss") { closePopovers(); sendIpc("update.dismiss", {}); }
  }

  function renderSettings() {
    $$(".settings-nav-item").forEach((b) => b.classList.toggle("active", b.dataset.section === ui.settingsSection));
    const s = state.settings;
    const c = $("#settings-content");
    // Preserve focus/caret when re-rendering while typing in a field
    const ae = document.activeElement;
    const focusKey = ae && ae.dataset ? ae.dataset.settingInput : null;
    const caret = focusKey && ae.selectionStart != null ? [ae.selectionStart, ae.selectionEnd] : null;
    let html = "";
    if (ui.settingsSection === "general") {
      html += "<h2>General</h2>";
      html += '<div class="card"><h3>Startup</h3><p class="card-desc">Choose what Oxide shows when it launches.</p>' +
        row("On startup", "", segmented("startup", [["newtab", "New Tab"], ["restore", "Continue where you left off"]], s.startup)) +
        "</div>";
      html += '<div class="card"><h3>Search</h3><p class="card-desc">Search engine used by the address bar and New Tab search.</p>' +
        row("Default search engine", "", '<select class="select-field" data-setting-select="searchEngine">' + Object.keys(SEARCH_ENGINES).map((k) => '<option value="' + k + '"' + (s.searchEngine === k ? " selected" : "") + ">" + SEARCH_ENGINES[k].name + "</option>").join("") + "</select>") +
        
        "</div>";
      html += '<div class="card"><h3>Downloads</h3>' +
        row("Download location", "Files are saved to your system Downloads folder.", '<input class="text-field" value="' + esc(s.downloadsDir) + '" readonly spellcheck="false">') +
        "</div>";
      html += renderUpdateSettingsCard();
    } else if (ui.settingsSection === "appearance") {
      html += "<h2>Appearance</h2>";
      html += renderThemeGallery();
      html += '<div class="card"><h3>Toolbar</h3>' +
        row("Show bookmarks bar", "Toggle anytime with Ctrl+Shift+B.", switchHtml("bookmarksBarVisible", s.bookmarksBarVisible)) +
        "</div>";
      html += '<div class="card"><h3>Tab layout</h3><p class="card-desc">Show tabs across the top or in a left sidebar. Ctrl+Shift+V toggles quickly.</p>' +
        row("Tab layout", "", segmented("tabLayout", [["horizontal", "Horizontal"], ["vertical", "Vertical"]], s.tabLayout || "horizontal")) +
        "</div>";
      const zoomPct = Math.round((Number(s.defaultZoom) || 1) * 100);
      html += '<div class="card"><h3>Zoom</h3>' +
        row("Default zoom", "Applied to new tabs. Ctrl+0 resets the current page to 100%.",
          '<select class="select-field" data-setting-select="defaultZoom">' +
          [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200].map((p) => '<option value="' + (p / 100) + '"' + (zoomPct === p ? " selected" : "") + ">" + p + "%</option>").join("") +
          "</select>") +
        "</div>";
    } else if (ui.settingsSection === "privacy") {
      html += "<h2>Privacy</h2>";
      html += '<div class="card"><h3>Blocking</h3><p class="card-desc">Built-in protection against ads and trackers.</p>' +
        row("Ad blocker", "Block ads and unwanted pop-ups.", switchHtml("adblockEnabled", s.adblockEnabled)) +
        row("HTTPS-only mode", "Upgrade connections to HTTPS when possible.", switchHtml("httpsOnly", s.httpsOnly)) +
        "</div>";
      if (!state.private) {
        html += '<div class="card"><h3>Passwords</h3><p class="card-desc">The local vault locks after idle time. 0 disables auto-lock.</p>' +
          row("Auto-lock timeout", "Minutes of inactivity before the password vault locks.",
            '<select class="select-field" data-setting-select="vaultAutoLockMinutes">' +
            [0, 1, 5, 15, 30, 60].map((m) => '<option value="' + m + '"' + (Number(s.vaultAutoLockMinutes) === m ? " selected" : "") + ">" + (m === 0 ? "Never" : m + " min") + "</option>").join("") +
            "</select>") +
          "</div>";
      }
      const histN = state.historyCount || state.history.length;
      html += '<div class="card"><h3>Browsing data</h3>' +
        row("Browsing history", histN + " entries", '<button class="btn danger small" data-action="clear-history">Clear history</button>') +
        row("Cookies and cache", "Clears cookies and cached files for this profile.", '<button class="btn danger small" data-action="clear-cookies">Clear cookies &amp; cache</button>') +
        row("All browsing data", "History, cookies, and cache.", '<button class="btn danger small" data-action="clear-all-data">Clear browsing data</button>') +
        "</div>";
    } else if (ui.settingsSection === "extensions") {
      html += renderExtensionsSettings();
    } else if (ui.settingsSection === "shortcuts") {
      html += "<h2>Keyboard shortcuts</h2>";
      html += '<div class="card"><h3>Reference</h3><p class="card-desc">Shortcuts are read-only in this version.' + (isMac ? " On macOS, ⌘ works in place of Ctrl." : "") + "</p>" +
        '<div class="kbd-list">' + SHORTCUTS_REF.map(([label, keys]) => '<div class="kbd-row"><span>' + esc(label) + '</span><span class="keys">' + keys.map((k) => "<kbd>" + esc(isMac && k === "Ctrl" ? "⌘" : k) + "</kbd>").join('<span class="plus">+</span>') + "</span></div>").join("") + "</div></div>";
    }
    c.innerHTML = html;
    if (focusKey) {
      const el = c.querySelector('[data-setting-input="' + focusKey + '"]');
      if (el) { el.focus(); if (caret) try { el.setSelectionRange(caret[0], caret[1]); } catch (e) {} }
    }
  }

  // ---------------------------- Bookmarks page ----------------------------
  function renderBookmarks() {
    const folders = ["all"].concat(Array.from(new Set(state.bookmarks.map((b) => b.folder).filter(Boolean))));
    if (!folders.includes(ui.bmFilter)) ui.bmFilter = "all";
    $("#bm-folders").innerHTML = folders.map((f) => {
      const n = f === "all" ? state.bookmarks.length : state.bookmarks.filter((b) => b.folder === f).length;
      return '<button class="chip' + (ui.bmFilter === f ? " active" : "") + '" data-folder="' + esc(f) + '">' + (f === "all" ? "All" : esc(f)) + ' <span class="n">' + n + "</span></button>";
    }).join("");
    const q = ui.bmSearch.toLowerCase();
    const items = state.bookmarks.filter((b) => (ui.bmFilter === "all" || b.folder === ui.bmFilter) && (!q || (b.title || "").toLowerCase().includes(q) || (b.url || "").toLowerCase().includes(q)));
    const list = $("#bm-list");
    if (!items.length) { list.innerHTML = '<div class="empty"><svg class="icon"><use href="#i-bookmark"/></svg><div>' + (state.bookmarks.length ? "No bookmarks match your search." : "No bookmarks yet.") + "</div></div>"; return; }
    list.innerHTML = items.map((b) =>
      '<div class="list-row" data-id="' + esc(b.id) + '" data-url="' + esc(b.url) + '">' +
      '<span class="fav">' + faviconHtml(b) + "</span>" +
      '<div class="row-main" data-open="current" title="' + esc(b.url) + '"><div class="row-title">' + esc(b.title || b.url) + '</div><div class="row-sub">' + esc(b.url) + "</div></div>" +
      (b.folder ? '<span class="tag">' + esc(b.folder) + "</span>" : "") +
      '<div class="row-actions">' +
      '<button class="icon-btn" data-act="new" title="Open in new tab"><svg class="icon"><use href="#i-external"/></svg></button>' +
      '<button class="icon-btn" data-act="edit" title="Edit"><svg class="icon"><use href="#i-edit"/></svg></button>' +
      '<button class="icon-btn danger" data-act="delete" title="Delete"><svg class="icon"><use href="#i-trash"/></svg></button>' +
      "</div></div>").join("");
  }

  // ---------------------------- History page ----------------------------
  function renderHistory() {
    const q = ui.histSearch.toLowerCase();
    const items = state.history.filter((h) => !q || (h.title || "").toLowerCase().includes(q) || (h.url || "").toLowerCase().includes(q))
      .slice().sort((a, b) => (b.visitedAt || 0) - (a.visitedAt || 0));
    const root = $("#hist-list");
    if (!items.length) { root.innerHTML = '<div class="list"><div class="empty"><svg class="icon"><use href="#i-history"/></svg><div>' + (state.history.length ? "No history matches your search." : "Your history is empty.") + "</div></div></div>"; return; }
    const groups = [];
    items.forEach((h) => {
      const label = dayLabel(h.visitedAt || 0);
      let g = groups[groups.length - 1];
      if (!g || g.label !== label) { g = { label, items: [] }; groups.push(g); }
      g.items.push(h);
    });
    root.innerHTML = groups.map((g) =>
      '<div class="day-group"><div class="day-label">' + esc(g.label) + '</div><div class="list">' +
      g.items.map((h) =>
        '<div class="list-row" data-id="' + esc(h.id) + '" data-url="' + esc(h.url) + '">' +
        '<span class="row-meta" style="text-align:left;min-width:64px">' + esc(fmtTime(h.visitedAt || 0)) + "</span>" +
        '<span class="fav">' + faviconHtml(h) + "</span>" +
        '<div class="row-main" data-open="current" title="' + esc(h.url) + '"><div class="row-title">' + esc(h.title || h.url) + '</div><div class="row-sub">' + esc(h.url) + "</div></div>" +
        '<div class="row-actions">' +
        '<button class="icon-btn" data-act="new" title="Open in new tab"><svg class="icon"><use href="#i-external"/></svg></button>' +
        '<button class="icon-btn danger" data-act="delete" title="Remove from history"><svg class="icon"><use href="#i-close"/></svg></button>' +
        "</div></div>").join("") + "</div></div>").join("");
  }

  // ---------------------------- Downloads page ----------------------------
  const DL_STATUS = { in_progress: "In progress", completed: "Completed", failed: "Failed", canceled: "Canceled", paused: "Paused" };
  function renderDownloads() {
    const q = ui.dlSearch.toLowerCase();
    const items = state.downloads.filter((d) => !q || (d.filename || "").toLowerCase().includes(q) || (d.url || "").toLowerCase().includes(q));
    const list = $("#dl-list");
    if (!items.length) { list.innerHTML = '<div class="empty"><svg class="icon"><use href="#i-download"/></svg><div>' + (state.downloads.length ? "No downloads match your search." : "No downloads yet.") + "</div></div>"; return; }
    list.innerHTML = items.map((d) => {
      const st = d.status || "completed";
      const total = Number(d.total) || 0, rec = Number(d.received) || 0;
      const pct = total ? Math.min(100, Math.round((rec / total) * 100)) : 0;
      let size = "";
      if (st === "in_progress" || st === "paused") size = formatBytes(rec) + (total ? " / " + formatBytes(total) + " · " + pct + "%" : "");
      else size = formatBytes(total || rec);
      const showProg = st === "in_progress" || st === "paused";
      let actions = "";
      if (st === "in_progress" || st === "paused") actions += '<button class="icon-btn" data-act="cancel" title="Cancel"><svg class="icon"><use href="#i-stop"/></svg></button>';
      if (st === "failed" || st === "canceled") actions += '<button class="icon-btn" data-act="retry" title="Retry"><svg class="icon"><use href="#i-reload"/></svg></button>';
      if (st === "completed") {
        actions += '<button class="icon-btn" data-act="open" title="Open"><svg class="icon"><use href="#i-external"/></svg></button>';
        actions += '<button class="icon-btn" data-act="folder" title="Show in folder"><svg class="icon"><use href="#i-folder"/></svg></button>';
      }
      actions += '<button class="icon-btn danger" data-act="remove" title="Remove from list"><svg class="icon"><use href="#i-trash"/></svg></button>';
      return '<div class="list-row" data-id="' + esc(d.id) + '">' +
        '<span class="fav"><svg><use href="#i-file"/></svg></span>' +
        '<div class="row-main"' + (st === "completed" ? ' data-open="file"' : "") + '><div class="row-title">' + esc(d.filename || d.url) + '</div><div class="row-sub">' + esc(d.url || "") + "</div>" +
        (showProg ? '<div class="dl-progress' + (!total ? " indeterminate" : "") + (st === "paused" ? " paused" : "") + '"><i style="width:' + pct + '%"></i></div>' : "") +
        "</div>" +
        '<div style="text-align:right;flex:none"><div class="row-meta status-' + esc(st) + '">' + esc(DL_STATUS[st] || st) + '</div><div class="row-sub">' + esc(size) + (d.startedAt ? " · " + esc(dayLabel(d.startedAt) === "Today" ? fmtTime(d.startedAt) : fmtDate(d.startedAt)) : "") + "</div></div>" +
        '<div class="row-actions" style="opacity:1">' + actions + "</div></div>";
    }).join("");
  }

  // ======================================================================
  // Actions (each updates demo state locally when no native IPC)
  // ======================================================================
  function demoNavigate(tab, input) {
    const url = resolveInput(input);
    if (!url) return;
    tab.url = url; tab.title = titleForUrl(url); tab.loading = false;
    tab.canGoBack = true;
    if (!isInternal(url)) state.history.unshift({ id: uid("h"), title: tab.title, url, visitedAt: Date.now() });
  }
  function openUrl(url, target, background) {
    if (!url) return;
    sendIpc("open", { url, target: target || "current", background: !!background });
    if (demoMode) {
      if (target === "new") {
        const t = normalizeTab({ id: uid("tab"), url });
        state.tabs.push(t);
        if (!background) state.activeTabId = t.id;
      } else {
        const t = activeTab(); if (t) demoNavigate(t, url);
      }
    }
    ui.addressEditing = false;
    renderAll();
  }
  function navigateInput(input) {
    const s = String(input || "").trim();
    if (!s) return;
    const t = activeTab();
    sendIpc("nav.go", { tabId: t ? t.id : null, input: s });
    if (demoMode && t) demoNavigate(t, s);
    ui.addressEditing = false;
    $("#address-input").blur();
    renderAll();
  }
  function newTab(url) {
    closeAllPopovers();
    sendIpc("tab.new", url ? { url } : {});
    if (demoMode) { const t = normalizeTab({ id: uid("tab"), url: url || "oxide://newtab" }); state.tabs.push(t); state.activeTabId = t.id; }
    renderAll();
    const t = activeTab();
    if (t && internalPageOf(t.url) === "newtab") setTimeout(() => $("#nt-search-input").focus(), 0);
  }
  const closedTabs = [];
  function closeTab(id) {
    const t = tabById(id); if (!t) return;
    closeAllPopovers();
    sendIpc("tab.close", { id: t.id });
    if (demoMode) {
      closedTabs.push(clone(t));
      const idx = state.tabs.indexOf(t);
      state.tabs.splice(idx, 1);
      if (String(state.activeTabId) === String(t.id)) {
        const next = state.tabs[Math.min(idx, state.tabs.length - 1)];
        state.activeTabId = next ? next.id : null;
      }
      if (!state.tabs.length) { const nt = normalizeTab({ id: uid("tab"), url: "oxide://newtab" }); state.tabs.push(nt); state.activeTabId = nt.id; }
      pruneGroups();
    }
    renderAll();
  }
  function closeTabsDirection(id, direction) {
    const t = tabById(id); if (!t) return;
    const idx = state.tabs.findIndex((x) => String(x.id) === String(t.id));
    if (idx < 0) return;
    const closing = direction === "before" ? state.tabs.slice(0, idx) : state.tabs.slice(idx + 1);
    if (!closing.length) return;
    sendIpc("tab.closeDirection", { id: t.id, direction: direction === "after" ? "after" : "before" });
    if (demoMode) {
      const closedIds = {};
      closing.forEach((c) => { closedIds[String(c.id)] = true; closedTabs.push(clone(c)); });
      const activeClosed = !!closedIds[String(state.activeTabId)];
      state.tabs = state.tabs.filter((x) => !closedIds[String(x.id)]);
      if (state.split) {
        const primaryGone = state.splitPrimary != null && !tabById(state.splitPrimary);
        const secondaryGone = state.splitSecondary != null && !tabById(state.splitSecondary);
        if (primaryGone || secondaryGone) {
          state.split = false;
          state.splitPrimary = null;
          state.splitSecondary = null;
        }
      }
      if (activeClosed || !tabById(state.activeTabId)) state.activeTabId = t.id;
      pruneGroups();
    }
    renderAll();
  }
  function reopenClosedTab() {
    sendIpc("tab.reopen", {});
    if (demoMode) { const c = closedTabs.pop(); if (c) { state.tabs.push(normalizeTab(c)); state.activeTabId = c.id; } }
    renderAll();
  }
  function pruneGroups() {
    state.groups = state.groups.filter((g) => state.tabs.some((t) => String(t.groupId) === String(g.id)));
  }
  function activateTab(id) {
    closeAllPopovers();
    const t = tabById(id); if (!t) return;
    if (String(state.activeTabId) !== String(t.id)) {
      sendIpc("tab.activate", { id: t.id });
      state.activeTabId = t.id;
      ui.addressEditing = false;
      if (ui.findOpen) { ui.findActive = 0; ui.findTotal = 0; }
    }
    renderAll();
  }
  function reorderTab(id, to) {
    const from = state.tabs.findIndex((t) => String(t.id) === String(id));
    if (from < 0) return;
    to = Math.max(0, Math.min(state.tabs.length - 1, to));
    if (from === to) return;
    const arr = state.tabs.slice();
    const [m] = arr.splice(from, 1);
    arr.splice(to, 0, m);
    // keep groups contiguous locally: adopt neighbour's group if dropped inside a group
    {
      const prev = arr[to - 1], next = arr[to + 1];
      if (prev && next && prev.groupId != null && String(prev.groupId) === String(next.groupId)) m.groupId = prev.groupId;
      else if (m.groupId != null && !(prev && String(prev.groupId) === String(m.groupId)) && !(next && String(next.groupId) === String(m.groupId))) m.groupId = null;
      state.tabs = arr;
      pruneGroups();
    }
    if (!demoMode) { state.tabs = arr; pruneGroups(); }
    sendIpc("tab.reorder", { id: m.id, from, to, order: arr.map((t) => t.id) });
    renderAll();
  }
  function toggleGroup(id) {
    const g = groupById(id); if (!g) return;
    const collapsed = !g.collapsed;
    sendIpc("group.toggleCollapsed", { id: g.id, collapsed });
    g.collapsed = collapsed;
    if (collapsed) {
      const a = activeTab();
      if (a && String(a.groupId) === String(g.id)) {
        // keep active tab visible; nothing else needed
      }
    }
    renderAll();
  }

  function navAction(kind) {
    const t = activeTab(); if (!t) return;
    if (kind === "back" && !t.canGoBack) return;
    if (kind === "forward" && !t.canGoForward) return;
    if (kind === "reload" && t.loading) kind = "stop";
    sendIpc("nav." + kind, { tabId: t.id });
    if (demoMode) {
      if (kind === "stop") t.loading = false;
      if (kind === "back") { t.canGoBack = false; t.canGoForward = true; }
      if (kind === "forward") { t.canGoForward = false; t.canGoBack = true; }
      if (kind === "reload") { t.loading = true; renderAll(); setTimeout(() => { t.loading = false; renderAll(); }, 600); return; }
    }
    renderAll();
  }

  function toggleBookmark() {
    const t = activeTab(); if (!t || isInternal(t.url)) return;
    const had = isBookmarked(t.url);
    sendIpc("bookmark.toggle", { tabId: t.id, url: t.url, title: t.title });
    if (demoMode) {
      if (had) state.bookmarks = state.bookmarks.filter((b) => b.url.replace(/\/+$/, "") !== t.url.replace(/\/+$/, ""));
      else state.bookmarks.push({ id: uid("b"), title: t.title || t.url, url: t.url, folder: "Bookmarks bar", createdAt: Date.now(), favicon: t.favicon });
    }
    toast(had ? "Bookmark removed" : "Bookmark added");
    renderAll();
  }

  function setSetting(key, value) {
    if (state.settings[key] === value) return;
    state.settings[key] = value;
    const payload = {}; payload[key] = value;
    sendIpc("settings.update", payload);
    if (key === "adblockEnabled") state.adblock.enabled = !!value;
    renderAll();
  }
  function toggleBookmarksBar() { setSetting("bookmarksBarVisible", !state.settings.bookmarksBarVisible); }

  // ---------------------------- Find ----------------------------
  function renderFind() {
    const bar = $("#findbar");
    bar.hidden = !ui.findOpen;
    const c = $("#find-count");
    c.textContent = ui.findTotal ? ui.findActive + "/" + ui.findTotal : "0/0";
    c.classList.toggle("none", !!ui.findQuery && !ui.findTotal);
    const canStep = ui.findTotal > 0;
    $("#find-prev").disabled = !canStep;
    $("#find-next").disabled = !canStep;
  }
  function openFind() {
    ui.findOpen = true;
    renderFind();
    updateLayout(true);
    const inp = $("#find-input");
    inp.focus(); inp.select();
    sendIpc("find.open", {});
    syncOverlay();
  }
  function closeFind(notify) {
    if (!ui.findOpen) return;
    ui.findOpen = false;
    renderFind();
    const t = activeTab();
    if (notify !== false) sendIpc("find.close", { tabId: t ? t.id : null });
    updateLayout(true);
    syncOverlay();
  }
  function findQueryChanged() {
    ui.findQuery = $("#find-input").value;
    ui.findActive = 0;
    ui.findTotal = 0;
    const t = activeTab();
    sendIpc("find.query", { tabId: t ? t.id : null, query: ui.findQuery });
    if (demoMode) {
      // Fake match counts for the preview.
      ui.findTotal = ui.findQuery ? (ui.findQuery.length * 3) % 9 + 1 : 0;
      ui.findActive = ui.findTotal ? 1 : 0;
    }
    renderFind();
  }
  function findStep(dir) {
    const t = activeTab();
    sendIpc(dir > 0 ? "find.next" : "find.previous", { tabId: t ? t.id : null });
    if (demoMode && ui.findTotal) {
      ui.findActive = ((ui.findActive - 1 + dir + ui.findTotal) % ui.findTotal) + 1;
    }
    renderFind();
  }

  function focusAddress() {
    closeAllPopovers();
    const inp = $("#address-input");
    inp.focus();
    inp.select();
  }

  // ======================================================================
  // Popovers / menus
  // ======================================================================
  let openPop = null;
  let ctxSubmenuHideTimer = null;
  function hideCtxSubmenu() {
    clearTimeout(ctxSubmenuHideTimer);
    ctxSubmenuHideTimer = null;
    const sub = $("#ctx-submenu");
    if (sub) { sub.hidden = true; sub.innerHTML = ""; sub.classList.remove("flip-left"); }
    if (sub) delete sub.dataset.tabId;
    const parent = $("#ctx-menu .menu-item.has-submenu");
    if (parent) {
      parent.classList.remove("open");
      parent.setAttribute("aria-expanded", "false");
    }
  }
  function scheduleHideCtxSubmenu() {
    clearTimeout(ctxSubmenuHideTimer);
    ctxSubmenuHideTimer = setTimeout(() => { hideCtxSubmenu(); syncOverlay(); }, 180);
  }
  function cancelHideCtxSubmenu() {
    clearTimeout(ctxSubmenuHideTimer);
    ctxSubmenuHideTimer = null;
  }
  function closePopovers(sync = true) {
    hideCtxSubmenu();
    clearPasswordPopoverSecrets();
    ["#shield-pop", "#menu-pop", "#ctx-menu", "#password-pop", "#extensions-pop", "#update-pop"].forEach((s) => { const el = $(s); if (el) el.hidden = true; });
    const updBtn = $("#update-pill"); if (updBtn) updBtn.classList.remove("open");
    $("#shield-btn").classList.remove("open");
    $("#menu-btn").classList.remove("open");
    const extBtn = $("#extensions-btn"); if (extBtn) extBtn.classList.remove("open");
    const pwBtn = $("#password-btn"); if (pwBtn) pwBtn.classList.remove("open");
    openPop = null;
    lastPopupUiKey = "";
    if (sync) syncOverlay();
  }
  function closeAllPopovers() {
    closePopovers();
  }
  function placePopover(pop, anchor, align) {
    pop.hidden = false;
    const r = anchor.getBoundingClientRect();
    const pw = pop.offsetWidth, ph = pop.offsetHeight;
    let left = align === "left" ? r.left : r.right - pw;
    left = Math.max(8, Math.min(window.innerWidth - pw - 8, left));
    let top = r.bottom + 6;
    if (top + ph > window.innerHeight - 8) top = Math.max(8, r.top - ph - 6);
    pop.style.left = left + "px";
    pop.style.top = top + "px";
  }
  function togglePopover(pop, anchor, align) {
    const wasOpen = !pop.hidden;
    if (wasOpen) {
      closePopovers();
      return;
    }
    // Switch directly to the new popover. Closing the native overlay first
    // briefly returns focus to the page, which can dismiss the new popover.
    closePopovers(false);
    placePopover(pop, anchor, align);
    anchor.classList.add("open");
    openPop = pop;
    syncOverlay();
  }
  function bindToolbarToggle(btn, pop, key, align) {
    if (!btn) return;
    btn.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      toggleWasOpen[key] = !!(pop && !pop.hidden);
    });
    ["pointercancel", "pointerleave"].forEach((type) => {
      btn.addEventListener(type, () => { toggleWasOpen[key] = false; });
    });
    btn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      // Keyboard activation has no preceding pointerdown.
      const wasOpen = e.detail === 0 ? !!(pop && !pop.hidden) : !!toggleWasOpen[key];
      toggleWasOpen[key] = false;
      if (wasOpen) {
        closePopovers();
        return;
      }
      if (key === "shield") {
        sendIpc("adblock.get", {});
        renderShield();
      } else if (key === "extensions") {
        sendCmd("GetExtensions");
        renderExtensionsPopover();
      } else if (key === "password") {
        sendIpc("vault.lookup", {});
        renderPasswordPopover();
      }
      togglePopover(pop, btn, align);
    });
  }
  // Custom Oxide right-click menu for tab pages. Rust builds the item list and
  // sends it here; the menu is painted by the floating popup over the live page.
  let pageMenuToken = null;
  let lastPageMenuKey = "";
  let lastPageMenuAt = 0;
  const PAGE_MENU_ICONS = {
    "back": "i-back", "forward": "i-forward", "reload": "i-reload",
    "open-link-new-tab": "i-external", "copy-link": "i-copy",
    "open-image-new-tab": "i-external", "copy-image": "i-copy",
    "cut": "i-edit", "copy": "i-copy", "paste": "i-copy", "select-all": "i-file",
    "search-selection": "i-search", "save-page": "i-download", "print": "i-file",
    "view-source": "i-globe", "inspect": "i-settings"
  };
  function showPageContextMenu(ev) {
    const token = Number(ev && ev.token);
    if (!Number.isFinite(token)) return;
    // Rust delivers each chrome event twice (`__OXIDE_EVENT__` and the `oxide` CustomEvent).
    const now = Date.now();
    if (String(token) === lastPageMenuKey && now - lastPageMenuAt < 250) return;
    lastPageMenuKey = String(token);
    lastPageMenuAt = now;
    closePopovers();
    const m = $("#ctx-menu");
    m.textContent = "";
    m.classList.add("page-ctx");
    m.setAttribute("aria-label", "Page menu");
    const items = Array.isArray(ev.items) ? ev.items : [];
    items.forEach((it) => {
      if (!it || typeof it !== "object") return;
      if (it.kind === "separator") {
        const sep = document.createElement("div");
        sep.className = "menu-sep";
        sep.setAttribute("role", "separator");
        m.appendChild(sep);
        return;
      }
      if (it.kind !== "item" || typeof it.action !== "string") return;
      const b = document.createElement("button");
      b.type = "button";
      b.className = "menu-item";
      b.setAttribute("role", "menuitem");
      b.dataset.ctx = "page-action";
      b.dataset.action = it.action;
      b.dataset.id = String(token);
      const icon = PAGE_MENU_ICONS[it.action];
      if (icon) {
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("class", "icon");
        const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
        use.setAttribute("href", "#" + icon);
        svg.appendChild(use);
        b.appendChild(svg);
      }
      const label = document.createElement("span");
      // Untrusted page text (e.g. the selection) is only ever set as text.
      label.textContent = typeof it.label === "string" ? it.label : "";
      b.appendChild(label);
      if (typeof it.shortcut === "string" && it.shortcut) {
        const kbd = document.createElement("kbd");
        kbd.textContent = it.shortcut;
        b.appendChild(kbd);
      }
      if (it.disabled) {
        b.disabled = true;
        b.setAttribute("aria-disabled", "true");
      }
      m.appendChild(b);
    });
    // Drop leading/trailing/doubled separators.
    Array.from(m.children).forEach((el, i, all) => {
      if (!el.classList.contains("menu-sep")) return;
      const prev = el.previousElementSibling;
      if (i === 0 || i === all.length - 1 || !prev || prev.classList.contains("menu-sep")) el.remove();
    });
    pageMenuToken = token;
    m.hidden = false;
    const pw = m.offsetWidth, ph = m.offsetHeight;
    const x = Number(ev.x) || 0, y = Number(ev.y) || 0;
    m.style.left = Math.max(8, Math.min(x, window.innerWidth - pw - 8)) + "px";
    m.style.top = Math.max(8, Math.min(y, window.innerHeight - ph - 8)) + "px";
    openPop = m;
    syncOverlay();
  }

  function showContextMenu(x, y, html) {
    closePopovers();
    const cm = $("#ctx-menu");
    if (cm) cm.classList.remove("page-ctx");
    pageMenuToken = null;
    const m = $("#ctx-menu");
    m.innerHTML = html;
    m.hidden = false;
    const pw = m.offsetWidth, ph = m.offsetHeight;
    m.style.left = Math.max(8, Math.min(x, window.innerWidth - pw - 8)) + "px";
    m.style.top = Math.max(8, Math.min(y, window.innerHeight - ph - 8)) + "px";
    openPop = m;
    syncOverlay();
  }
  function tabIndexById(id) {
    return state.tabs.findIndex((t) => String(t.id) === String(id));
  }
  function deleteMultipleTabsLabels() {
    return verticalTabs()
      ? { before: "Close tabs above you", after: "Close tabs below you" }
      : { before: "Close tabs to the left", after: "Close tabs to the right" };
  }
  function placeCtxSubmenu(anchor) {
    const sub = $("#ctx-submenu");
    if (!sub || !anchor) return;
    sub.hidden = false;
    const r = anchor.getBoundingClientRect();
    const sw = sub.offsetWidth, sh = sub.offsetHeight;
    let left = r.right - 4;
    let flipLeft = false;
    if (left + sw > window.innerWidth - 8) {
      left = r.left - sw + 4;
      flipLeft = true;
    }
    left = Math.max(8, Math.min(window.innerWidth - sw - 8, left));
    let top = r.top;
    if (top + sh > window.innerHeight - 8) top = Math.max(8, window.innerHeight - sh - 8);
    if (top < 8) top = 8;
    sub.classList.toggle("flip-left", flipLeft);
    sub.style.left = left + "px";
    sub.style.top = top + "px";
  }
  function showDeleteMultipleSubmenu(anchor) {
    if (!anchor) return;
    cancelHideCtxSubmenu();
    const id = anchor.dataset.id;
    const idx = tabIndexById(id);
    if (idx < 0) return;
    const labels = deleteMultipleTabsLabels();
    const beforeDisabled = idx <= 0;
    const afterDisabled = idx >= state.tabs.length - 1;
    const sub = $("#ctx-submenu");
    if (!sub) return;
    if (!sub.hidden && String(sub.dataset.tabId) === String(id)) {
      placeCtxSubmenu(anchor);
      $$("#ctx-menu .menu-item.has-submenu").forEach((el) => el.classList.toggle("open", el === anchor));
      syncOverlay();
      return;
    }
    sub.dataset.tabId = String(id);
    sub.innerHTML =
      '<button class="menu-item' + (beforeDisabled ? " disabled" : "") + '" role="menuitem" data-ctx="tab-close-before" data-id="' + esc(id) + '"' + (beforeDisabled ? " disabled" : "") + '><span>' + esc(labels.before) + "</span></button>" +
      '<button class="menu-item' + (afterDisabled ? " disabled" : "") + '" role="menuitem" data-ctx="tab-close-after" data-id="' + esc(id) + '"' + (afterDisabled ? " disabled" : "") + '><span>' + esc(labels.after) + "</span></button>";
    $$("#ctx-menu .menu-item.has-submenu").forEach((el) => el.classList.toggle("open", el === anchor));
    placeCtxSubmenu(anchor);
    openPop = $("#ctx-menu");
    syncOverlay();
  }

  // ======================================================================
  // Modal
  // ======================================================================
  let modalOnClose = null;
  function openModal(opts) {
    closePopovers();
    $("#modal-title").textContent = opts.title || "";
    $("#modal-body").innerHTML = opts.body || "";
    const actions = $("#modal-actions");
    actions.innerHTML = (opts.actions || []).map((a, i) => '<button class="btn ' + (a.kind || "") + '" data-modal-action="' + i + '">' + esc(a.label) + "</button>").join("");
    if (opts.leftAction) actions.insertAdjacentHTML("afterbegin", '<button class="btn ' + (opts.leftAction.kind || "danger") + '" data-modal-left="1">' + esc(opts.leftAction.label) + '</button><span class="spacer"></span>');
    $("#modal-backdrop").hidden = false;
    syncOverlay();
    const previous = modalOnClose;
    modalOnClose = opts;
    installCheckingOpen = !!opts.installChecking;
    if (previous && previous.installChecking) {
      // Replacing this modal with another dialog does not cancel the install.
      const unfinished = !previous.finished;
      previous.finished = true;
      if (unfinished && !opts.installChecking && !opts.installReview) {
        setTimeout(() => toast("The extension check dialog was replaced by another dialog. The extension is still being checked.", true), 0);
      }
    }
    const first = $("#modal-body input, #modal-body select");
    if (first) { first.focus(); if (first.select) first.select(); }
    $$("[data-modal-action]", actions).forEach((b) => b.addEventListener("click", () => {
      const a = opts.actions[Number(b.dataset.modalAction)];
      if (!a.onClick || a.onClick() !== false) closeModal();
    }));
    const left = $("[data-modal-left]", actions);
    if (left) left.addEventListener("click", () => { if (!opts.leftAction.onClick || opts.leftAction.onClick() !== false) closeModal(); });
  }
  function closeModal() {
    $("#modal-backdrop").hidden = true;
    const closing = modalOnClose;
    modalOnClose = null;
    installCheckingOpen = false;
    if (closing && typeof closing.onClose === "function") closing.onClose();
    ui.pwEditPending = null;
    ui.pwEditReady = false;
    syncOverlay();
  }
  // Only an explicit Cancel, Esc or backdrop click cancels a checking install.
  function dismissModalByUser() {
    if (modalOpen() && modalOnClose && modalOnClose.installChecking && !modalOnClose.finished) {
      modalOnClose.cancelInstall();
    }
    closeModal();
  }
  function modalOpen() { return !$("#modal-backdrop").hidden; }

  // Pre-install security review (Clean installs from Settings or the toolbar
  // pill skip this modal; installs started by a store page's own install
  // button always show it, Clean included).
  let installReviewToken = null;
  function cancelExtensionInstallReview() {
    if (installReviewToken) {
      sendCmd("ExtensionInstallConfirm", { token: installReviewToken, accept: false });
      installReviewToken = null;
    }
  }
  // Identifies the review currently on screen. Rust delivers every chrome event
  // twice (__OXIDE_EVENT__ and the "oxide" CustomEvent), so the second delivery
  // of the same review must be ignored instead of cancelling the pending install.
  let pendingInstallReviewId = null;
  let installCheckingOpen = false;
  function showInstallChecking(store, generation) {
    if (pendingInstallReviewId && modalOpen()) return;
    // The same event is delivered twice; keep the modal that is already open.
    if (modalOpen() && modalOnClose && modalOnClose.installChecking && modalOnClose.generation === generation) {
      installCheckingOpen = true;
      return;
    }
    const opts = {
      title: "Checking extension…",
      body: '<div class="ext-scan"><p class="ext-scan-summary">Downloading and scanning the extension' + (store ? " from " + esc(store) : "") + "…</p></div>",
      actions: [{ label: "Cancel", kind: "primary", onClick: () => { opts.cancelInstall(); } }],
      installChecking: true,
      generation: generation,
      cancelInstall: () => {
        if (!opts.finished) {
          opts.finished = true;
          if (generation > 0) sendCmd("ExtensionInstallCancel", { generation: generation });
        }
      },
      onClose: () => {
        const unfinished = !opts.finished;
        opts.finished = true;
        if (!modalOnClose || !modalOnClose.installChecking) installCheckingOpen = false;
        if (unfinished) {
          // Overlay dismissal hides the dialog but the download may still finish.
          setTimeout(() => toast("The extension check dialog was closed. The extension is still being checked; its result will still be shown.", true), 0);
        }
      },
      enterSafe: true,
    };
    openModal(opts);
    installCheckingOpen = true;
  }
  function extensionInstallReviewId(ev) {
    if (typeof ev.token === "string" && ev.token) return "token:" + ev.token;
    // Blocked reviews carry no token; key them by their content.
    return "blocked:" + JSON.stringify([ev.name || "", ev.verdict || "", ev.findings || [], ev.more || 0]);
  }
  function showExtensionInstallReview(ev) {
    const reviewId = extensionInstallReviewId(ev);
    if (pendingInstallReviewId && pendingInstallReviewId === reviewId && modalOpen()) return;
    if (pendingInstallReviewId && pendingInstallReviewId !== reviewId) cancelExtensionInstallReview();
    pendingInstallReviewId = reviewId;
    const blocked = ev.verdict === "blocked";
    const clean = ev.verdict === "clean";
    const store = typeof ev.store === "string" ? ev.store : "";
    const token = typeof ev.token === "string" ? ev.token : "";
    const name = ev.name || "extension";
    const findings = Array.isArray(ev.findings) ? ev.findings : [];
    let body = '<div class="ext-scan">';
    body += '<div class="ext-scan-head"><span class="ext-scan-badge ' + (blocked ? "blocked" : clean ? "clean" : "warning") + '">' +
      (blocked ? "Blocked" : clean ? "Clean" : "Warning") + '</span><span class="ext-scan-name">' + esc(name) + "</span></div>";
    if (store) body += '<p class="ext-scan-store">From ' + esc(store) + "</p>";
    body += '<p class="ext-scan-summary">' + (blocked
      ? "Security scan: Blocked. This extension cannot be installed."
      : clean
        ? "Security scan: Clean. Install “" + esc(name) + "”" + (store ? " from " + esc(store) : "") + "? Only install extensions you trust."
        : "Security scan: Warning. Review these findings before installing. Only install extensions you trust.") + "</p>";
    if (findings.length) {
      body += '<ul class="ext-scan-findings">' + findings.map((f) =>
        '<li><span class="ext-scan-file">' + esc(f.file || "") + "</span> \u2014 " + esc(f.rule || "") +
        (f.detail ? '<span class="ext-scan-detail">' + esc(f.detail) + "</span>" : "") + "</li>"
      ).join("") + "</ul>";
    }
    if (ev.more > 0) body += '<p class="ext-scan-more">+' + Number(ev.more) + " more</p>";
    body += '<p class="ext-scan-meta">Scanned ' + Number(ev.files_scanned || 0) + " files.</p></div>";
    let actions;
    if (blocked || !token) {
      actions = [{ label: "Close", kind: "primary" }];
    } else {
      installReviewToken = token;
      actions = [
        { label: "Cancel", kind: "primary", onClick: () => { cancelExtensionInstallReview(); } },
        { label: clean ? "Install" : "Install anyway", kind: "quiet", onClick: () => {
          installReviewToken = null;
          sendCmd("ExtensionInstallConfirm", { token: token, accept: true });
        } },
      ];
    }
    openModal({ installReview: true, title: blocked ? "Extension blocked" : clean ? "Install extension?" : "Review extension install", body: body, actions: actions, onClose: () => { pendingInstallReviewId = null; cancelExtensionInstallReview(); }, enterSafe: true });
    const cancelBtn = $('#modal-actions [data-modal-action="0"]');
    if (cancelBtn) cancelBtn.focus();
  }

  function confirmModal(title, message, okLabel, onOk) {
    openModal({
      title, body: '<p style="margin:0 0 8px;color:var(--muted)">' + esc(message) + "</p>",
      actions: [{ label: "Cancel" }, { label: okLabel || "OK", kind: "primary", onClick: onOk }],
    });
  }

  function fieldHtml(name, label, value, placeholder) {
    return '<div class="field"><label for="mf-' + name + '">' + esc(label) + '</label><input class="text-field" id="mf-' + name + '" data-field="' + name + '" value="' + esc(value || "") + '" placeholder="' + esc(placeholder || "") + '" spellcheck="false"></div>';
  }

  // Shortcut add/edit
  function shortcutModal(existing) {
    materializeShortcuts();
    if (existing) existing = state.shortcuts.find((x) => String(x.id) === String(existing.id)) || existing;
    const s = existing || { title: "", url: "", color: TILE_COLORS[state.shortcuts.length % TILE_COLORS.length] };
    openModal({
      title: existing ? "Edit shortcut" : "Add shortcut",
      body: fieldHtml("title", "Name", s.title, "My site") + fieldHtml("url", "URL", s.url, "example.com") +
        '<div class="field"><label>Color</label><div class="color-picks">' + TILE_COLORS.map((c) => '<button class="color-dot' + (c === s.color ? " active" : "") + '" data-color="' + c + '" style="--sw:' + c + '" aria-label="' + c + '"></button>').join("") + '</div></div><div class="modal-error" id="mf-error"></div>',
      leftAction: existing ? { label: "Remove", onClick: () => removeShortcut(existing.id) } : null,
      actions: [{ label: "Cancel" }, { label: existing ? "Save" : "Add", kind: "primary", onClick: () => {
        const title = $('[data-field="title"]').value.trim();
        let url = $('[data-field="url"]').value.trim();
        if (!url) { $("#mf-error").textContent = "Please enter a URL."; return false; }
        if (!/^oxide:/i.test(url)) url = resolveInput(url).startsWith("http") || /^[a-z]+:\/\//i.test(url) ? (/^[a-z]+:\/\//i.test(url) ? url : "https://" + url) : url;
        const color = ($(".color-dot.active") || {}).dataset ? $(".color-dot.active").dataset.color : s.color;
        const finalTitle = title || hostOf(url).replace(/^www\./, "") || url;
        if (existing) {
          Object.assign(existing, { title: finalTitle, url, color });
          shortcutColors[url] = color;
          sendIpc("shortcuts.save", {});
        } else {
          if (state.shortcuts.length >= 7) { $("#mf-error").textContent = "You can have up to 7 shortcuts."; return false; }
          state.shortcuts.push({ id: uid("s"), title: finalTitle, url, color });
          shortcutColors[url] = color;
          sendIpc("shortcuts.save", {});
        }
        renderAll();
      } }],
    });
    $$(".color-dot", $("#modal-body")).forEach((d) => d.addEventListener("click", () => { $$(".color-dot", $("#modal-body")).forEach((x) => x.classList.remove("active")); d.classList.add("active"); }));
  }
  function materializeShortcuts() {
    if (!state.shortcuts.length && !state.shortcutsInitialized && Array.isArray(state.mostVisited) && state.mostVisited.length) {
      state.shortcuts = state.mostVisited.filter((m) => m && m.url && !isInternal(m.url)).slice(0, 7)
        .map((m, i) => ({ id: "mv-" + i, title: m.title || m.host || hostOf(m.url), url: m.url, color: colorFor(m.host || m.url) }));
    }
    if (!state.shortcuts.length && !state.shortcutsInitialized) {
      state.shortcuts = DEFAULT_SHORTCUTS.map((s, i) => ({ id: "def-" + i, title: s.title, url: s.url, color: colorFor(s.title) }));
    }
    state.shortcutsInitialized = true;
  }
  function removeShortcut(id) {
    materializeShortcuts();
    state.shortcuts = state.shortcuts.filter((s) => String(s.id) !== String(id));
    sendIpc("shortcuts.save", {});
    renderAll();
  }

  // Bookmark add/edit
  function bookmarkModal(existing, preset) {
    const b = existing || preset || { title: "", url: "", folder: "Bookmarks bar" };
    const folders = Array.from(new Set(state.bookmarks.map((x) => x.folder).filter(Boolean)));
    openModal({
      title: existing ? "Edit bookmark" : "Add bookmark",
      body: fieldHtml("title", "Name", b.title) + fieldHtml("url", "URL", b.url, "https://") +
        '<div class="field"><label for="mf-folder">Folder</label><input class="text-field" id="mf-folder" data-field="folder" list="mf-folders" value="' + esc(b.folder || "") + '"><datalist id="mf-folders">' + folders.map((f) => '<option value="' + esc(f) + '">').join("") + "</datalist></div>" +
        '<div class="modal-error" id="mf-error"></div>',
      leftAction: existing ? { label: "Delete", onClick: () => { sendIpc("bookmark.remove", { id: existing.id }); state.bookmarks = state.bookmarks.filter((x) => x.id !== existing.id); renderAll(); } } : null,
      actions: [{ label: "Cancel" }, { label: "Save", kind: "primary", onClick: () => {
        const title = $('[data-field="title"]').value.trim();
        let url = $('[data-field="url"]').value.trim();
        const folder = $('[data-field="folder"]').value.trim();
        if (!url) { $("#mf-error").textContent = "Please enter a URL."; return false; }
        if (!/^[a-z]+:/i.test(url)) url = "https://" + url;
        const finalTitle = title || hostOf(url) || url;
        if (existing) {
          sendIpc("bookmark.update", { id: existing.id, title: finalTitle, url, folder });
          if (demoMode) Object.assign(existing, { title: finalTitle, url, folder });
        } else {
          sendIpc("bookmark.add", { title: finalTitle, url, folder });
          if (demoMode) state.bookmarks.push({ id: uid("b"), title: finalTitle, url, folder, createdAt: Date.now() });
        }
        renderAll();
      } }],
    });
  }

  let toastTimer = null;
  let installResultTimer = null;
  function clearInstallResultTimer() {
    clearTimeout(installResultTimer);
    installResultTimer = null;
  }
  function hideToast() {
    clearTimeout(toastTimer);
    $("#toast").hidden = true;
    presentFloatingPopup();
  }
  function toast(msg, isError) {
    if (!msg) return;
    const t = $("#toast");
    t.textContent = msg; t.hidden = false;
    t.classList.toggle("toast-error", !!isError);
    t.setAttribute("role", isError ? "alert" : "status");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(hideToast, isError ? 7000 : 1800);
    presentFloatingPopup();
  }
  function installErrorToast(msg) {
    clearInstallResultTimer();
    ui.storeInstallBusy = false;
    renderStoreInstallPill();
    toast(msg || "Could not install the extension: an unknown error occurred.", true);
  }

  // ======================================================================
  // Event wiring
  // ======================================================================
  function wireTabs() {
    wireTabRoot($("#tabs"));
    wireTabRoot($("#vtab-tabs"));
  }
  function wireTabRoot(tabsEl) {
    if (!tabsEl) return;
    let drag = null;

    tabsEl.addEventListener("pointerdown", (e) => {
      if (e.button === 1) { const tab = e.target.closest(".tab"); if (tab) { e.preventDefault(); closeTab(tab.dataset.id); } return; }
      if (e.button !== 0) return;
      const close = e.target.closest(".tab-close");
      const tab = e.target.closest(".tab");
      if (!tab || close) return;
      drag = { id: tab.dataset.id, startX: e.clientX, startY: e.clientY, moved: false, el: tab, pointerId: e.pointerId };
    });
    tabsEl.addEventListener("pointermove", (e) => {
      if (!drag) return;
      const dist = verticalTabs() ? Math.abs(e.clientY - drag.startY) : Math.abs(e.clientX - drag.startX);
      if (!drag.moved && dist < 5) return;
      if (!drag.moved) { drag.moved = true; try { tabsEl.setPointerCapture(drag.pointerId); } catch (err) {} drag.el.classList.add("dragging"); }
      const els = $$(".tab", tabsEl);
      els.forEach((t) => t.classList.remove("drop-before", "drop-after"));
      let target = null, after = false;
      for (const t of els) {
        const r = t.getBoundingClientRect();
        const mid = verticalTabs() ? (r.top + r.height / 2) : (r.left + r.width / 2);
        const pos = verticalTabs() ? e.clientY : e.clientX;
        if (pos < mid) { target = t; after = false; break; }
        target = t; after = true;
      }
      if (target) { target.classList.add(after ? "drop-after" : "drop-before"); drag.target = target; drag.after = after; }
    });
    const endDrag = (e) => {
      if (!drag) return;
      const d = drag; drag = null;
      $$(".tab", tabsEl).forEach((t) => t.classList.remove("drop-before", "drop-after", "dragging"));
      try { tabsEl.releasePointerCapture(d.pointerId); } catch (err) {}
      if (!d.moved) { activateTab(d.id); return; }
      if (!d.target) return;
      const from = state.tabs.findIndex((t) => String(t.id) === String(d.id));
      let to = state.tabs.findIndex((t) => String(t.id) === String(d.target.dataset.id));
      if (to < 0 || from < 0) return;
      if (d.after) to = to + (from < to ? 0 : 1);
      else to = to - (from < to ? 1 : 0);
      reorderTab(d.id, to);
    };
    tabsEl.addEventListener("pointerup", endDrag);
    tabsEl.addEventListener("pointercancel", () => { if (drag) { $$(".tab", tabsEl).forEach((t) => t.classList.remove("drop-before", "drop-after", "dragging")); drag = null; } });

    tabsEl.addEventListener("click", (e) => {
      const close = e.target.closest(".tab-close");
      if (close) { e.stopPropagation(); closeTab(close.closest(".tab").dataset.id); return; }
      const chip = e.target.closest(".group-chip");
      if (chip) { toggleGroup(chip.dataset.groupId); }
    });

    tabsEl.addEventListener("contextmenu", (e) => {
      const chip = e.target.closest(".group-chip");
      const tab = e.target.closest(".tab");
      if (chip) {
        e.preventDefault();
        const g = groupById(chip.dataset.groupId); if (!g) return;
        showContextMenu(e.clientX, e.clientY,
          '<div class="menu-label">Group “' + esc(g.name || "Group") + '”</div>' +
          '<div class="color-row">' + GROUP_COLORS.map((c) => '<button class="color-dot' + (c === g.color ? " active" : "") + '" data-ctx="group-color" data-group="' + esc(g.id) + '" data-color="' + c + '" style="--sw:' + c + '"></button>').join("") + "</div>" +
          '<button class="menu-item" data-ctx="group-rename" data-group="' + esc(g.id) + '"><svg class="icon"><use href="#i-edit"/></svg><span>Rename group…</span></button>' +
          '<button class="menu-item" data-ctx="group-toggle" data-group="' + esc(g.id) + '"><svg class="icon"><use href="#i-' + (g.collapsed ? "down" : "up") + '"/></svg><span>' + (g.collapsed ? "Expand group" : "Collapse group") + "</span></button>" +
          '<div class="menu-sep"></div>' +
          '<button class="menu-item" data-ctx="group-ungroup" data-group="' + esc(g.id) + '"><svg class="icon"><use href="#i-tab"/></svg><span>Ungroup</span></button>' +
          '<button class="menu-item danger" data-ctx="group-close" data-group="' + esc(g.id) + '"><svg class="icon"><use href="#i-close"/></svg><span>Close group</span></button>');
        return;
      }
      if (tab) {
        e.preventDefault();
        const t = tabById(tab.dataset.id); if (!t) return;
        const inGroup = t.groupId != null && groupById(t.groupId);
        showContextMenu(e.clientX, e.clientY,
          '<button class="menu-item" data-ctx="tab-new"><svg class="icon"><use href="#i-plus"/></svg><span>New tab</span></button>' +
          '<button class="menu-item" data-ctx="tab-duplicate" data-id="' + esc(t.id) + '"><svg class="icon"><use href="#i-tab"/></svg><span>Duplicate tab</span></button>' +
          '<button class="menu-item" data-ctx="tab-reload" data-id="' + esc(t.id) + '"><svg class="icon"><use href="#i-reload"/></svg><span>Reload</span></button>' +
          '<div class="menu-sep"></div>' +
          (inGroup
            ? '<button class="menu-item" data-ctx="tab-ungroup" data-id="' + esc(t.id) + '"><svg class="icon"><use href="#i-leaf"/></svg><span>Remove from group</span></button>'
            : '<button class="menu-item" data-ctx="tab-group" data-id="' + esc(t.id) + '"><svg class="icon"><use href="#i-leaf"/></svg><span>Add to new group</span></button>') +
          state.groups.filter((g) => String(g.id) !== String(t.groupId)).map((g) => '<button class="menu-item" data-ctx="tab-to-group" data-id="' + esc(t.id) + '" data-group="' + esc(g.id) + '"><span class="color-dot" style="--sw:' + esc(g.color) + ';width:12px;height:12px"></span><span>Move to “' + esc(g.name || "Group") + '”</span></button>').join("") +
          '<div class="menu-sep"></div>' +
          '<button class="menu-item has-submenu" data-ctx="tab-delete-multiple" data-id="' + esc(t.id) + '" aria-haspopup="true" aria-expanded="false"><svg class="icon"><use href="#i-trash"/></svg><span>Delete Multiple Tabs</span><svg class="icon menu-chevron"><use href="#i-expand"/></svg></button>' +
          '<button class="menu-item danger" data-ctx="tab-close" data-id="' + esc(t.id) + '"><svg class="icon"><use href="#i-close"/></svg><span>Close tab</span></button>');
      }
    });

    $("#ctx-menu").addEventListener("click", (e) => {
      const b = e.target.closest("[data-ctx]"); if (!b) return;
      const act = b.dataset.ctx, id = b.dataset.id, gid = b.dataset.group;
      const t = id != null ? tabById(id) : null;
      if (act === "page-action") {
        if (b.disabled || b.getAttribute("aria-disabled") === "true") return;
        closePopovers();
        pageMenuToken = null;
        sendCmd("PageContextMenuAction", { token: Number(id), action: String(b.dataset.action || "") });
        return;
      }
      if (act === "tab-delete-multiple") {
        showDeleteMultipleSubmenu(b);
        b.setAttribute("aria-expanded", "true");
        return;
      }
      closePopovers();
      switch (act) {
        case "tab-new": newTab(); break;
        case "tab-close": closeTab(id); break;
        case "tab-reload": activateTab(id); navAction("reload"); break;
        case "tab-duplicate":
          sendIpc("tab.duplicate", { id });
          if (demoMode && t) { const c = normalizeTab(Object.assign(clone(t), { id: uid("tab") })); state.tabs.splice(state.tabs.indexOf(t) + 1, 0, c); state.activeTabId = c.id; }
          renderAll(); break;
        case "tab-group": {
          if (!t) break;
          const g = { id: uid("g"), name: "Group", color: GROUP_COLORS[state.groups.length % GROUP_COLORS.length], collapsed: false };
          sendIpc("group.update", { id: g.id, name: g.name, color: g.color, create: true, tabId: t.id });
          if (demoMode) { state.groups.push(g); t.groupId = g.id; sendIpc("tab.setGroup", { id: t.id, groupId: g.id }); }
          renderAll(); if (demoMode) renameGroup(g.id); break;
        }
        case "tab-to-group": {
          if (!t) break;
          sendIpc("tab.setGroup", { id: t.id, groupId: gid });
          if (demoMode) { t.groupId = gid; moveTabIntoGroup(t, gid); pruneGroups(); }
          renderAll(); break;
        }
        case "tab-ungroup":
          if (!t) break;
          sendIpc("tab.setGroup", { id: t.id, groupId: null });
          if (demoMode) { t.groupId = null; pruneGroups(); }
          renderAll(); break;
        case "group-color": {
          const g = groupById(gid); if (!g) break;
          sendIpc("group.update", { id: g.id, color: b.dataset.color });
          g.color = b.dataset.color; renderAll(); break;
        }
        case "group-rename": renameGroup(gid); break;
        case "group-toggle": toggleGroup(gid); break;
        case "group-ungroup": {
          sendIpc("group.remove", { id: gid });
          if (demoMode) { state.tabs.forEach((x) => { if (String(x.groupId) === String(gid)) x.groupId = null; }); state.groups = state.groups.filter((g) => String(g.id) !== String(gid)); }
          renderAll(); break;
        }
        case "group-close": {
          sendIpc("group.closeTabs", { id: gid });
          if (demoMode) {
            const wasActive = activeTab() && String(activeTab().groupId) === String(gid);
            state.tabs = state.tabs.filter((x) => String(x.groupId) !== String(gid));
            state.groups = state.groups.filter((g) => String(g.id) !== String(gid));
            if (!state.tabs.length) state.tabs.push(normalizeTab({ id: uid("tab"), url: "oxide://newtab" }));
            if (wasActive || !tabById(state.activeTabId)) state.activeTabId = state.tabs[0].id;
          }
          renderAll(); break;
        }
      }
    });
  }
  function moveTabIntoGroup(t, gid) {
    const idx = state.tabs.indexOf(t);
    state.tabs.splice(idx, 1);
    let last = -1;
    state.tabs.forEach((x, i) => { if (String(x.groupId) === String(gid)) last = i; });
    state.tabs.splice(last + 1, 0, t);
  }
  function renameGroup(gid) {
    const g = groupById(gid);
    openModal({
      title: "Rename group",
      body: fieldHtml("name", "Group name", g ? g.name : ""),
      actions: [{ label: "Cancel" }, { label: "Save", kind: "primary", onClick: () => {
        const name = $('[data-field="name"]').value.trim() || "Group";
        sendIpc("group.update", { id: gid, name });
        const gg = groupById(gid); if (gg) gg.name = name;
        renderAll();
      } }],
    });
  }

  function wireToolbar() {
    const storeBtn = $("#store-install-btn");
    if (storeBtn) storeBtn.addEventListener("click", () => { if (storeBtn.dataset.url) requestStoreInstall(storeBtn.dataset.url); });
    $("#new-tab-btn").addEventListener("click", () => newTab());
    const vnew = $("#vtab-new-btn");
    if (vnew) vnew.addEventListener("click", () => newTab());
    const vcol = $("#vtab-collapse");
    if (vcol) vcol.addEventListener("click", () => sendIpc("sidebar.toggle"));
    const layoutBtn = $("#layout-btn");
    if (layoutBtn) layoutBtn.addEventListener("click", () => sendIpc("layout.toggle"));
    const splitBtn = $("#split-btn");
    if (splitBtn) splitBtn.addEventListener("click", () => sendIpc("split.toggle"));
    const readerBtn = $("#reader-btn");
    if (readerBtn) readerBtn.addEventListener("click", () => sendIpc("reader.toggle"));
    const splitSwap = $("#split-swap");
    if (splitSwap) splitSwap.addEventListener("click", () => sendIpc("split.swap"));
    const splitClose = $("#split-close");
    if (splitClose) splitClose.addEventListener("click", () => {
      sendIpc("split.close");
      state.split = false;
      renderAll();
      requestAnimationFrame(() => repaintChrome());
    });
    $("#back-btn").addEventListener("click", () => navAction("back"));
    $("#forward-btn").addEventListener("click", () => navAction("forward"));
    $("#reload-btn").addEventListener("click", () => navAction("reload"));

    const addr = $("#address-input");
    addr.addEventListener("focus", () => { ui.addressEditing = true; setTimeout(() => addr.select(), 0); });
    addr.addEventListener("mouseup", (e) => { if (addr.dataset.justFocused) { e.preventDefault(); delete addr.dataset.justFocused; } });
    addr.addEventListener("mousedown", () => { if (document.activeElement !== addr) addr.dataset.justFocused = "1"; });
    addr.addEventListener("input", () => { ui.addressEditing = true; });
    addr.addEventListener("blur", () => { ui.addressEditing = false; renderToolbar(); });
    $("#address-form").addEventListener("submit", (e) => { e.preventDefault(); navigateInput(addr.value); });
    addr.addEventListener("keydown", (e) => {
      if (e.key === "Escape") { e.preventDefault(); ui.addressEditing = false; addr.blur(); renderToolbar(); }
    });

    $("#star-btn").addEventListener("click", toggleBookmark);
    bindToolbarToggle($("#shield-btn"), $("#shield-pop"), "shield");
    bindToolbarToggle($("#menu-btn"), $("#menu-pop"), "menu");
    bindToolbarToggle($("#extensions-btn"), $("#extensions-pop"), "extensions");
    bindToolbarToggle($("#update-pill"), $("#update-pop"), "update");
    const updatePop = $("#update-pop");
    if (updatePop) updatePop.addEventListener("click", (e) => {
      const b = e.target.closest("[data-update-action]");
      if (b) { e.preventDefault(); handleUpdateAction(b.dataset.updateAction); }
    });

    $("#shield-master").addEventListener("click", () => {
      const on = !(state.adblock.enabled && state.settings.adblockEnabled);
      sendIpc("adblock.setEnabled", { enabled: on });
      state.adblock.enabled = on; state.settings.adblockEnabled = on;
      renderAll();
    });
    $("#shield-site").addEventListener("click", () => {
      const info = siteInfo(); if (!info.host) return;
      const on = !info.enabled;
      sendIpc("adblock.setSiteEnabled", { host: info.host, enabled: on });
      const s = state.adblock.sites[info.host] || { blocked: 0 };
      s.enabled = on; state.adblock.sites[info.host] = s;
      renderAll();
    });

    $("#menu-pop").addEventListener("click", (e) => {
      const b = e.target.closest(".menu-item"); if (!b) return;
      closePopovers();
      switch (b.dataset.action) {
        case "new-tab": newTab(); break;
        case "command-palette": openPalette(); break;
        case "bookmarks": openUrl("oxide://bookmarks", "current"); break;
        case "history": openUrl("oxide://history", "current"); break;
        case "downloads": openUrl("oxide://downloads", "current"); break;
        case "passwords": openUrl("oxide://passwords", "current"); break;
        case "settings": openUrl("oxide://settings", "current"); break;
        case "find": openFind(); break;
        case "toggle-bookmarks-bar": toggleBookmarksBar(); break;
        case "toggle-tab-layout": sendIpc("layout.toggle"); break;
        case "toggle-split": sendIpc("split.toggle"); break;
        case "toggle-reader": sendIpc("reader.toggle"); break;
      }
    });

    // bookmarks bar
    $("#bookmarks-items").addEventListener("click", (e) => {
      const b = e.target.closest(".bm-item"); if (!b) return;
      openUrl(b.dataset.url, e.ctrlKey || e.metaKey ? "new" : "current", false);
    });
    $("#bookmarks-items").addEventListener("auxclick", (e) => {
      const b = e.target.closest(".bm-item"); if (b && e.button === 1) { e.preventDefault(); openUrl(b.dataset.url, "new", true); }
    });
    $("#bookmarks-bar").addEventListener("contextmenu", (e) => {
      const b = e.target.closest(".bm-item");
      e.preventDefault();
      if (b) {
        showContextMenu(e.clientX, e.clientY,
          '<button class="menu-item" data-bm="open" data-url="' + esc(b.dataset.url) + '"><span>Open</span></button>' +
          '<button class="menu-item" data-bm="new" data-url="' + esc(b.dataset.url) + '"><span>Open in new tab</span></button>' +
          '<button class="menu-item" data-bm="edit" data-id="' + esc(b.dataset.id) + '"><span>Edit…</span></button>' +
          '<div class="menu-sep"></div>' +
          '<button class="menu-item danger" data-bm="delete" data-id="' + esc(b.dataset.id) + '"><span>Delete</span></button>');
      } else {
        showContextMenu(e.clientX, e.clientY, '<button class="menu-item" data-bm="hide"><span>Hide bookmarks bar</span></button><button class="menu-item" data-bm="manage"><span>Manage bookmarks</span></button>');
      }
    });
    $("#ctx-menu").addEventListener("click", (e) => {
      const b = e.target.closest("[data-bm]"); if (!b) return;
      closePopovers();
      const bm = state.bookmarks.find((x) => String(x.id) === String(b.dataset.id));
      switch (b.dataset.bm) {
        case "open": openUrl(b.dataset.url, "current"); break;
        case "new": openUrl(b.dataset.url, "new"); break;
        case "edit": if (bm) bookmarkModal(bm); break;
        case "delete": sendIpc("bookmark.remove", { id: b.dataset.id }); state.bookmarks = state.bookmarks.filter((x) => String(x.id) !== String(b.dataset.id)); renderAll(); break;
        case "hide": toggleBookmarksBar(); break;
        case "manage": openUrl("oxide://bookmarks", "current"); break;
      }
    });
  }

  function wireNewTab() {
    $("#nt-search-form").addEventListener("submit", (e) => { e.preventDefault(); const v = $("#nt-search-input").value; $("#nt-search-input").value = ""; navigateInput(v); });
    const tiles = $("#tiles");
    tiles.addEventListener("click", (e) => {
      if (tiles.dataset.dragged) { delete tiles.dataset.dragged; return; }
      const act = e.target.closest("[data-act]");
      const tile = e.target.closest(".tile");
      if (!tile) return;
      if (tile.id === "tile-add") { shortcutModal(null); return; }
      if (tile.dataset.id && String(tile.dataset.id).startsWith("mv-")) materializeShortcuts();
      const s = state.shortcuts.find((x) => String(x.id) === String(tile.dataset.id));
      if (!s) return;
      if (act) {
        e.stopPropagation();
        if (act.dataset.act === "edit") shortcutModal(s);
        else if (act.dataset.act === "remove") removeShortcut(s.id);
        return;
      }
      openUrl(s.url, e.ctrlKey || e.metaKey ? "new" : "current");
    });
    tiles.addEventListener("auxclick", (e) => { const tile = e.target.closest(".tile[data-url]"); if (tile && e.button === 1) { e.preventDefault(); openUrl(tile.dataset.url, "new", true); } });
    tiles.addEventListener("keydown", (e) => { const tile = e.target.closest(".tile[data-url]"); if (tile && (e.key === "Enter" || e.key === " ")) { e.preventDefault(); openUrl(tile.dataset.url, "current"); } });

    let dragId = null;
    tiles.addEventListener("dragstart", (e) => {
      const tile = e.target.closest(".tile[data-id]"); if (!tile) { e.preventDefault(); return; }
      dragId = tile.dataset.id; tile.classList.add("dragging");
      try { e.dataTransfer.setData("text/plain", dragId); e.dataTransfer.effectAllowed = "move"; } catch (err) {}
    });
    tiles.addEventListener("dragover", (e) => {
      const tile = e.target.closest(".tile[data-id]"); if (!dragId || !tile) return;
      e.preventDefault();
      $$(".tile", tiles).forEach((t) => t.classList.toggle("drop-target", t === tile && t.dataset.id !== dragId));
    });
    tiles.addEventListener("dragleave", (e) => { const tile = e.target.closest(".tile"); if (tile) tile.classList.remove("drop-target"); });
    tiles.addEventListener("drop", (e) => {
      e.preventDefault();
      const tile = e.target.closest(".tile[data-id]");
      $$(".tile", tiles).forEach((t) => t.classList.remove("drop-target"));
      if (!dragId || !tile || tile.dataset.id === dragId) return;
      materializeShortcuts();
      const from = state.shortcuts.findIndex((s) => String(s.id) === String(dragId));
      const to = state.shortcuts.findIndex((s) => String(s.id) === String(tile.dataset.id));
      if (from < 0 || to < 0) return;
      const arr = state.shortcuts.slice();
      const [m] = arr.splice(from, 1); arr.splice(to, 0, m);
      state.shortcuts = arr;
      sendIpc("shortcuts.save", {});
      tiles.dataset.dragged = "1";
      renderAll();
    });
    tiles.addEventListener("dragend", () => { $$(".tile", tiles).forEach((t) => t.classList.remove("dragging", "drop-target")); dragId = null; setTimeout(() => delete tiles.dataset.dragged, 0); });
  }

  function wireSettings() {
    $(".settings-nav").addEventListener("click", (e) => {
      const b = e.target.closest(".settings-nav-item"); if (!b) return;
      ui.settingsSection = b.dataset.section; renderSettings();
    });
    const c = $("#settings-content");
    c.addEventListener("input", (e) => {
      if (e.target && e.target.id === "ext-store-url") ui.storeUrlDraft = e.target.value;
    });
    c.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target && e.target.id === "ext-store-url") { e.preventDefault(); submitStoreUrlInput(); }
    });
    c.addEventListener("click", (e) => {
      const sw = e.target.closest("[data-setting-switch]");
      if (sw) { const k = sw.dataset.settingSwitch; setSetting(k, !state.settings[k]); return; }
      const seg = e.target.closest(".segmented button");
      if (seg) { const key = seg.parentElement.dataset.settingSeg; if (key !== "theme") setSetting(key, seg.dataset.value); return; }
      const acc = e.target.closest("[data-accent-pick]");
      if (acc) {
        ui.accentExplicit = true;
        setSetting("accent", acc.dataset.accentPick);
        applyAppearance();
        return;
      }
      if (handleThemeSettingsClick(e)) return;
      if (handleExtensionSettingsClick(e)) return;
      const updAct = e.target.closest("[data-update-action]");
      if (updAct) { e.preventDefault(); handleUpdateAction(updAct.dataset.updateAction); return; }
      const act = e.target.closest("[data-action]");
      if (act && act.dataset.action === "clear-history") clearHistoryConfirm();
      if (act && act.dataset.action === "clear-cookies") {
        confirmModal("Clear cookies and cache", "This removes cookies and cached files for this profile.", "Clear", () => {
          sendIpc("data.clear", { history: false, cookies: true, cache: true });
          renderAll();
        });
      }
      if (act && act.dataset.action === "clear-all-data") {
        confirmModal("Clear browsing data", "This removes history, cookies, and cache. This cannot be undone.", "Clear data", () => {
          sendIpc("data.clear", { history: true, cookies: true, cache: true });
          state.history = [];
          state.historyCount = 0;
          renderAll();
        });
      }
    });
    c.addEventListener("change", (e) => {
      const sel = e.target.closest("[data-setting-select]");
      if (sel) {
        const key = sel.dataset.settingSelect;
        setSetting(key, key === "defaultZoom" || key === "vaultAutoLockMinutes" ? Number(sel.value) : sel.value);
      }
      const inp = e.target.closest("[data-setting-input]");
      if (inp) setSetting(inp.dataset.settingInput, inp.value.trim());
    });
    c.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.target.matches("[data-setting-input]")) { e.preventDefault(); e.target.blur(); }
    });
  }

  function clearHistoryConfirm() {
    confirmModal("Clear history", "This removes all browsing history. This cannot be undone.", "Clear history", () => {
      sendIpc("history.clear", { range: "all" });
      if (demoMode) state.history = [];
      renderAll();
    });
  }

  function wirePages() {
    $("#bm-search").addEventListener("input", (e) => { ui.bmSearch = e.target.value; renderBookmarks(); });
    $("#bm-folders").addEventListener("click", (e) => { const c = e.target.closest(".chip"); if (c) { ui.bmFilter = c.dataset.folder; renderBookmarks(); } });
    $("#bm-add").addEventListener("click", () => {
      const t = activeTab();
      bookmarkModal(null, { title: "", url: "", folder: ui.bmFilter !== "all" ? ui.bmFilter : "Bookmarks bar" });
    });
    $("#bm-list").addEventListener("click", (e) => {
      const rowEl = e.target.closest(".list-row"); if (!rowEl) return;
      const bm = state.bookmarks.find((x) => String(x.id) === String(rowEl.dataset.id));
      const act = e.target.closest("[data-act]");
      if (act) {
        if (act.dataset.act === "new") openUrl(rowEl.dataset.url, "new");
        else if (act.dataset.act === "edit" && bm) bookmarkModal(bm);
        else if (act.dataset.act === "delete") { sendIpc("bookmark.remove", { id: rowEl.dataset.id }); state.bookmarks = state.bookmarks.filter((x) => String(x.id) !== String(rowEl.dataset.id)); renderAll(); }
        return;
      }
      if (e.target.closest("[data-open]")) openUrl(rowEl.dataset.url, e.ctrlKey || e.metaKey ? "new" : "current");
    });

    let histSearchTimer = null;
    $("#hist-search").addEventListener("input", (e) => {
      ui.histSearch = e.target.value;
      renderHistory();
      if (!demoMode) {
        clearTimeout(histSearchTimer);
        const q = ui.histSearch.trim();
        histSearchTimer = setTimeout(() => sendIpc(q ? "history.search" : "history.get", { query: q }), 150);
      }
    });
    $("#hist-clear").addEventListener("click", clearHistoryConfirm);
    $("#hist-list").addEventListener("click", (e) => {
      const rowEl = e.target.closest(".list-row"); if (!rowEl) return;
      const act = e.target.closest("[data-act]");
      if (act) {
        if (act.dataset.act === "new") openUrl(rowEl.dataset.url, "new");
        else if (act.dataset.act === "delete") { sendIpc("history.remove", { id: rowEl.dataset.id }); if (demoMode) state.history = state.history.filter((x) => String(x.id) !== String(rowEl.dataset.id)); renderAll(); }
        return;
      }
      if (e.target.closest("[data-open]")) openUrl(rowEl.dataset.url, e.ctrlKey || e.metaKey ? "new" : "current");
    });

    $("#dl-search").addEventListener("input", (e) => { ui.dlSearch = e.target.value; renderDownloads(); });
    $("#dl-clear").addEventListener("click", () => {
      sendIpc("download.clear", {});
      if (demoMode) state.downloads = state.downloads.filter((d) => d.status === "in_progress");
      renderAll();
    });
    $("#dl-list").addEventListener("click", (e) => {
      const rowEl = e.target.closest(".list-row"); if (!rowEl) return;
      const id = rowEl.dataset.id;
      const d = state.downloads.find((x) => String(x.id) === String(id));
      const act = e.target.closest("[data-act]");
      if (act) {
        const a = act.dataset.act;
        if (a === "open") { sendIpc("download.open", { id }); if (demoMode) toast("Open " + d.filename); }
        if (a === "folder") { sendIpc("download.showInFolder", { id }); if (demoMode) toast("Show in folder"); }
        if (a === "cancel") { sendIpc("download.cancel", { id }); if (demoMode && d) d.status = "canceled"; }
        if (a === "retry") { sendIpc("download.retry", { id }); if (demoMode && d) { d.status = "in_progress"; d.received = 0; } }
        if (a === "remove") { sendIpc("download.remove", { id }); if (demoMode) state.downloads = state.downloads.filter((x) => String(x.id) !== String(id)); }
        renderAll(); return;
      }
      if (e.target.closest('[data-open="file"]')) { sendIpc("download.open", { id }); if (demoMode && d) toast("Open " + d.filename); }
    });
  }

  function wireFind() {
    const inp = $("#find-input");
    inp.addEventListener("input", findQueryChanged);
    inp.addEventListener("keydown", (e) => {
      if (e.key === "Enter") { e.preventDefault(); findStep(e.shiftKey ? -1 : 1); }
      if (e.key === "Escape") { e.preventDefault(); closeFind(); }
    });
    $("#find-next").addEventListener("click", () => findStep(1));
    $("#find-prev").addEventListener("click", () => findStep(-1));
    $("#find-close").addEventListener("click", () => closeFind());
    const zoomPill = $("#zoom-pill");
    if (zoomPill) zoomPill.addEventListener("click", () => sendIpc("zoom", { direction: "reset" }));
  }

  function wireGlobal() {
    document.addEventListener("pointerdown", (e) => {
      if (openPop && !e.target.closest(".popover") && !e.target.closest("#ctx-submenu") && !e.target.closest("#shield-btn") && !e.target.closest("#menu-btn") && !e.target.closest("#password-btn") && !e.target.closest("#extensions-btn") && !e.target.closest("#ext-pinned")) closePopovers();
    }, true);
    $("#modal-backdrop").addEventListener("pointerdown", (e) => { if (e.target === $("#modal-backdrop")) dismissModalByUser(); });
    $("#modal-body").addEventListener("keydown", (e) => {
      if (e.key === "Enter" && modalOnClose) {
        e.preventDefault();
        const btns = $$("[data-modal-action]", $("#modal-actions"));
        // Extension install review: Enter activates the safe first button (Cancel / Close), never "Install anyway".
        const target = modalOnClose.enterSafe ? btns[0] : btns[btns.length - 1];
        if (target) target.click();
      }
    });
    window.addEventListener("resize", () => { closePopovers(); renderSplitChrome(); });
    window.addEventListener("blur", () => {});

    const ctxMenu = $("#ctx-menu");
    const ctxSub = $("#ctx-submenu");
    if (ctxMenu) {
      ctxMenu.addEventListener("mouseover", (e) => {
        const parent = e.target.closest("[data-ctx='tab-delete-multiple']");
        if (parent) { showDeleteMultipleSubmenu(parent); parent.setAttribute("aria-expanded", "true"); return; }
        if (e.target.closest(".menu-item") || e.target.closest(".menu-sep") || e.target.closest(".menu-label")) scheduleHideCtxSubmenu();
      });
      ctxMenu.addEventListener("focusin", (e) => {
        const parent = e.target.closest("[data-ctx='tab-delete-multiple']");
        if (parent) { showDeleteMultipleSubmenu(parent); parent.setAttribute("aria-expanded", "true"); return; }
        hideCtxSubmenu();
        syncOverlay();
      });
      ctxMenu.addEventListener("mouseleave", (e) => {
        if (ctxSub && e.relatedTarget && ctxSub.contains(e.relatedTarget)) return;
        scheduleHideCtxSubmenu();
      });
      ctxMenu.addEventListener("keydown", (e) => {
        const parent = e.target.closest("[data-ctx='tab-delete-multiple']");
        if (!parent) return;
        if (e.key === "ArrowRight" || e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          showDeleteMultipleSubmenu(parent);
          parent.setAttribute("aria-expanded", "true");
          const first = ctxSub && ctxSub.querySelector(".menu-item:not(:disabled)");
          if (first) first.focus();
        }
      });
    }
    if (ctxSub) {
      ctxSub.addEventListener("mouseenter", cancelHideCtxSubmenu);
      ctxSub.addEventListener("mouseleave", (e) => {
        if (ctxMenu && e.relatedTarget && ctxMenu.contains(e.relatedTarget)) return;
        scheduleHideCtxSubmenu();
      });
      ctxSub.addEventListener("click", (e) => {
        const b = e.target.closest("[data-ctx]"); if (!b || b.disabled) return;
        const act = b.dataset.ctx, id = b.dataset.id;
        closePopovers();
        if (act === "tab-close-before") closeTabsDirection(id, "before");
        else if (act === "tab-close-after") closeTabsDirection(id, "after");
      });
      ctxSub.addEventListener("keydown", (e) => {
        if (e.key === "ArrowLeft" || e.key === "Escape") {
          e.preventDefault();
          const parent = $("#ctx-menu [data-ctx='tab-delete-multiple']");
          hideCtxSubmenu();
          syncOverlay();
          if (parent) { parent.setAttribute("aria-expanded", "false"); parent.focus(); }
          if (e.key === "Escape") closePopovers();
        }
      });
    }

    document.addEventListener("keydown", (e) => {
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key;
      if (key === "Escape") {
        if (ui.paletteOpen) { closePalette(); return; }
        if (ui.themeEditorOpen) { closeThemeEditor(true); return; }
        if (modalOpen()) { dismissModalByUser(); return; }
        if (openPop) { closePopovers(); return; }
        if (ui.findOpen) { closeFind(); return; }
        const t = activeTab();
        if (t && t.loading) navAction("stop");
        return;
      }
      if (!mod) {
        if (e.altKey && key === "ArrowLeft") { e.preventDefault(); closeChromeOverlays(true); navAction("back"); }
        if (e.altKey && key === "ArrowRight") { e.preventDefault(); closeChromeOverlays(true); navAction("forward"); }
        if (key === "F5") { e.preventDefault(); closeChromeOverlays(true); navAction("reload"); }
        if (key === "F3") { e.preventDefault(); if (!ui.findOpen) openFind(); else findStep(e.shiftKey ? -1 : 1); }
        return;
      }
      const k = key.toLowerCase();
      if (k === "k" && !e.shiftKey && !e.altKey) { e.preventDefault(); closeAllPopovers(); if (ui.paletteOpen) closePalette(); else openPalette(); return; }
      closeChromeOverlays(true);
      closeAllPopovers();
      if (k === "t" && e.shiftKey) { e.preventDefault(); reopenClosedTab(); return; }
      if (k === "t") { e.preventDefault(); newTab(); return; }
      if (k === "w") { e.preventDefault(); const t = activeTab(); if (t) closeTab(t.id); return; }
      if (k === "l") { e.preventDefault(); focusAddress(); return; }
      if (k === "f") { e.preventDefault(); openFind(); return; }
      if (k === "r" && e.altKey) { e.preventDefault(); sendIpc("reader.toggle"); return; }
      if (k === "r" && !e.altKey) { e.preventDefault(); navAction("reload"); return; }
      if (k === "b" && e.shiftKey) { e.preventDefault(); toggleBookmarksBar(); return; }
      if (k === "v" && e.shiftKey) { e.preventDefault(); sendIpc("layout.toggle"); if (demoMode) { state.settings.tabLayout = verticalTabs() ? "horizontal" : "vertical"; renderAll(); } return; }
      if (k === "s" && e.shiftKey) { e.preventDefault(); sendIpc("split.toggle"); if (demoMode) { state.split = !state.split; renderAll(); } return; }
      if (k === "o" && e.shiftKey) { e.preventDefault(); openUrl("oxide://bookmarks", "current"); return; }
      if (k === "p" && e.shiftKey) { e.preventDefault(); openUrl("oxide://passwords", "current"); return; }
      if (key === ",") { e.preventDefault(); openUrl("oxide://settings", "current"); return; }
      if (k === "h" && !e.shiftKey) { e.preventDefault(); openUrl("oxide://history", "current"); return; }
      if (k === "j") { e.preventDefault(); openUrl("oxide://downloads", "current"); return; }
      if (k === "d") { e.preventDefault(); toggleBookmark(); return; }
      if (k === "0") { e.preventDefault(); sendIpc("zoom", { direction: "reset" }); return; }
      if (k === "=" || k === "+") { e.preventDefault(); sendIpc("zoom", { direction: "in" }); return; }
      if (k === "-" || k === "_") { e.preventDefault(); sendIpc("zoom", { direction: "out" }); return; }
      if (k === "tab") {
        e.preventDefault();
        const i = state.tabs.findIndex((t) => String(t.id) === String(state.activeTabId));
        const n = state.tabs.length;
        const j = e.shiftKey ? (i - 1 + n) % n : (i + 1) % n;
        activateTab(state.tabs[j].id); return;
      }
      if (/^[1-9]$/.test(key) && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        const n = Number(key);
        const t = n === 9 ? state.tabs[state.tabs.length - 1] : state.tabs[n - 1];
        if (t) activateTab(t.id);
      }
    });
  }

  // ======================================================================
  // Public API
  // ======================================================================
  window.__OXIDE_EVENT__ = dispatch;
  window.addEventListener("oxide", (e) => { if (e && e.detail) dispatch(e.detail); });

  window.__oxide = {
    dispatch,
    getState: () => clone(Object.assign({}, state, { ui: { findOpen: ui.findOpen, chromeHeight: chromeHeight() } })),
    getChromeHeight: chromeHeight,
    repaintChrome,
    isInternalPage: () => { const t = activeTab(); return !t || isInternal(t.url); },
    sendIpc,
    sendCmd,
    unsupportedActions: UNSUPPORTED,
    isDemoMode: () => demoMode,
    ipcLog,
    version: "0.1.0",
  };

  function wirePowerUser() {
    const font = $("#reader-font");
    if (font) font.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-font]"); if (!b) return;
      sendIpc("reader.prefs", { font: b.dataset.font });
      if (demoMode) { state.reader.prefs.font = b.dataset.font; renderAll(); }
    });
    const width = $("#reader-width");
    if (width) width.addEventListener("click", (e) => {
      const b = e.target.closest("button[data-width]"); if (!b) return;
      sendIpc("reader.prefs", { width: b.dataset.width });
      if (demoMode) { state.reader.prefs.width = b.dataset.width; renderAll(); }
    });
    const smaller = $("#reader-smaller");
    if (smaller) smaller.addEventListener("click", () => sendIpc("reader.prefs", { delta: -1 }));
    const larger = $("#reader-larger");
    if (larger) larger.addEventListener("click", () => sendIpc("reader.prefs", { delta: 1 }));
    const exit = $("#reader-exit");
    if (exit) exit.addEventListener("click", () => sendIpc("reader.exit"));

    const div = $("#split-divider");
    if (div) {
      let dragging = false;
      const applyRatio = (clientX) => {
        const sw = sidebarWidth();
        const contentW = Math.max(1, window.innerWidth - sw);
        const ratio = Math.min(0.75, Math.max(0.25, (clientX - sw) / contentW));
        state.splitRatio = ratio;
        sendIpc("split.ratio", { ratio });
        renderSplitChrome();
      };
      div.addEventListener("pointerdown", (e) => {
        dragging = true; div.classList.add("dragging");
        try { div.setPointerCapture(e.pointerId); } catch (err) {}
      });
      div.addEventListener("pointermove", (e) => { if (dragging) applyRatio(e.clientX); });
      div.addEventListener("pointerup", () => { dragging = false; div.classList.remove("dragging"); });
      div.addEventListener("dblclick", () => { state.splitRatio = 0.5; sendIpc("split.ratio", { ratio: 0.5 }); renderSplitChrome(); });
    }
    const primaryInd = $("#pane-ind-primary");
    const secondaryInd = $("#pane-ind-secondary");
    if (primaryInd) primaryInd.addEventListener("click", () => sendIpc("split.focus", { pane: "primary" }));
    if (secondaryInd) secondaryInd.addEventListener("click", () => sendIpc("split.focus", { pane: "secondary" }));
    const idle = $("#split-idle-pane");
    if (idle) idle.addEventListener("click", () => {
      const pane = state.activePane === "secondary" ? "primary" : "secondary";
      sendIpc("split.focus", { pane });
    });
    const readerClick = (e) => {
      const a = e.target.closest("a[href]");
      if (!a) return;
      e.preventDefault();
      const href = a.getAttribute("href") || "";
      if (!href) return;
      const bodyEl = e.currentTarget;
      let tabId = state.activeTabId;
      if (bodyEl && bodyEl.id === "reader-body-b" && state.split) {
        tabId = state.activePane === "secondary" ? state.splitPrimary : state.splitSecondary;
        const pane = String(tabId) === String(state.splitSecondary) ? "secondary" : "primary";
        sendCmd("FocusSplitPane", { pane });
      }
      if (e.button === 1 || e.ctrlKey || e.metaKey) sendCmd("NewTab", { url: href });
      else if (tabId != null) sendCmd("Navigate", { input: href, tab_id: Number(tabId) });
      else sendCmd("Navigate", { input: href });
    };
    const body = $("#reader-body");
    if (body) {
      body.addEventListener("click", readerClick);
      body.addEventListener("auxclick", (e) => { if (e.button === 1) readerClick(e); });
    }
    const bodyB = $("#reader-body-b");
    if (bodyB) {
      bodyB.addEventListener("click", readerClick);
      bodyB.addEventListener("auxclick", (e) => { if (e.button === 1) readerClick(e); });
    }
  }

  // ======================================================================
  // Themes
  // ======================================================================
  const THEME_TOKENS = [
    ["bg", "--bg", "Background"],
    ["surface", "--surface", "Surface"],
    ["surface_2", "--surface-2", "Surface 2"],
    ["deep", "--deep", "Deep"],
    ["border", "--border", "Border"],
    ["text", "--text", "Text"],
    ["muted", "--muted", "Muted"],
    ["accent", "--accent", "Accent"],
    ["accent_2", "--accent-2", "Accent 2"],
    ["olive", "--olive", "Olive"],
  ];
  const BUILTIN_THEMES = [
    { format: "oxide-theme", version: 1, id: "warm-autumn", name: "Warm Autumn", author: "Oxide", description: "Default dark warm autumn palette.", builtin: true, colors: { bg: "#1E1510", surface: "#2A1D14", surface_2: "#3A2A1D", deep: "#150E0A", border: "#54402E", text: "#F4E8D8", muted: "#BFA98F", accent: "#EE8434", accent_2: "#D4A24C", olive: "#8FA84B" } },
    { format: "oxide-theme", version: 1, id: "midnight-slate", name: "Midnight Slate", author: "Oxide", description: "Cool blue-gray dark theme with high-contrast text.", builtin: true, colors: { bg: "#12161C", surface: "#1B222C", surface_2: "#273140", deep: "#0C1015", border: "#3A4658", text: "#E8EEF6", muted: "#9AABBE", accent: "#6EA8D8", accent_2: "#8BB8C9", olive: "#7BA38A" } },
    { format: "oxide-theme", version: 1, id: "forest-moss", name: "Forest Moss", author: "Oxide", description: "Deep woodland greens with a moss accent.", builtin: true, colors: { bg: "#12180F", surface: "#1C2618", surface_2: "#2A3822", deep: "#0C100A", border: "#3E5234", text: "#E8F0DC", muted: "#A8B894", accent: "#8FBF5A", accent_2: "#C4B06A", olive: "#6F9A4A" } },
    { format: "oxide-theme", version: 1, id: "ember-rose", name: "Ember Rose", author: "Oxide", description: "Warm dusk reds with a rose-gold highlight.", builtin: true, colors: { bg: "#1A1214", surface: "#2A1A1E", surface_2: "#3A242A", deep: "#120C0E", border: "#5A3840", text: "#F6E6E4", muted: "#C4A09A", accent: "#E06A6A", accent_2: "#D4A07A", olive: "#A3A86A" } },
    { format: "oxide-theme", version: 1, id: "nordic-dusk", name: "Nordic Dusk", author: "Oxide", description: "Muted violet dusk with readable cool text.", builtin: true, colors: { bg: "#16141C", surface: "#221F2C", surface_2: "#2E2A3C", deep: "#0E0C14", border: "#45405A", text: "#EDE8F4", muted: "#B0A8C0", accent: "#9B8AD4", accent_2: "#C4A0D4", olive: "#7A9E9A" } },
    { format: "oxide-theme", version: 1, id: "parchment-light", name: "Parchment Light", author: "Oxide", description: "Warm paper light theme with dark ink text.", builtin: true, colors: { bg: "#F4EDE0", surface: "#EBE1D0", surface_2: "#DFD2BC", deep: "#E4D8C4", border: "#C4B49A", text: "#2A2118", muted: "#6E5E4C", accent: "#C45C26", accent_2: "#8A6A28", olive: "#5A7A32" } },
  ];

  function normalizeHex(input) {
    const s = String(input || "").trim();
    const m = /^#([0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/.exec(s);
    if (!m) return "";
    let hex = m[1];
    if (hex.length === 3) hex = hex[0] + hex[0] + hex[1] + hex[1] + hex[2] + hex[2];
    return "#" + hex.toUpperCase();
  }
  function hexLuminance(hex) {
    const n = normalizeHex(hex);
    if (!n) return 0;
    const r = parseInt(n.slice(1, 3), 16) / 255;
    const g = parseInt(n.slice(3, 5), 16) / 255;
    const b = parseInt(n.slice(5, 7), 16) / 255;
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  }
  function applyThemeTokens(theme) {
    if (!theme || !theme.colors) return;
    THEME_TOKENS.forEach(([key, cssVar]) => {
      const hex = normalizeHex(theme.colors[key]);
      if (hex) document.documentElement.style.setProperty(cssVar, hex);
    });
    const light = hexLuminance(theme.colors.bg) > 0.55;
    document.documentElement.style.colorScheme = light ? "light" : "dark";
    document.documentElement.classList.toggle("theme-light", light);
  }
  function currentTheme() {
    const id = state.settings.activeTheme || "warm-autumn";
    return (state.themes || []).find((t) => t.id === id) || BUILTIN_THEMES.find((t) => t.id === id) || BUILTIN_THEMES[0];
  }
  function applyThemeCatalog(catalog) {
    const themes = Array.isArray(catalog.themes) ? catalog.themes : BUILTIN_THEMES;
    state.themes = themes.map((t) => Object.assign({ builtin: false, author: "", description: "" }, t, { colors: Object.assign({}, t.colors || {}) }));
    if (catalog.active) state.settings.activeTheme = String(catalog.active);
    state.themeCanEdit = catalog.can_edit !== false && !state.private;
    applyAppearance();
  }
  function themeById(id) {
    return (state.themes || []).find((t) => String(t.id) === String(id)) || null;
  }
  function canEditThemes() {
    return !state.private && state.themeCanEdit !== false;
  }
  function renderThemeGallery() {
    const themes = (state.themes && state.themes.length) ? state.themes : BUILTIN_THEMES;
    const active = state.settings.activeTheme || "warm-autumn";
    const edit = canEditThemes();
    let html = '<div class="card"><h3>Themes</h3><p class="card-desc">Apply a built-in palette or a custom <code>.tob</code> theme. Colors are applied as CSS tokens only.</p>';
    if (edit) {
      html += '<div class="theme-toolbar">';
      html += '<button class="btn small" data-theme-act="import">Import .tob</button>';
      html += '<button class="btn small" data-theme-act="export-current">Export current .tob</button>';
      html += '<button class="btn small" data-theme-act="new">New custom theme</button>';
      html += "</div>";
    }
    if (state.private) html += '<p class="card-desc">Private windows can switch themes for this session. Saving, importing, exporting, and deleting custom themes is disabled.</p>';
    html += '<div class="theme-grid">';
    html += themes.map((t) => {
      const c = t.colors || {};
      const sw = ["bg", "surface", "accent", "accent_2", "olive", "text"].map((k) => '<span style="background:' + esc(normalizeHex(c[k]) || "#000000") + '"></span>').join("");
      const isActive = t.id === active;
      return '<article class="theme-card' + (isActive ? " active" : "") + '" data-theme-id="' + esc(t.id) + '">' +
        '<div class="theme-swatches">' + sw + "</div>" +
        "<h4>" + esc(t.name || t.id) + "</h4>" +
        '<div class="theme-meta">' + esc(t.author || "Unknown") + (t.description ? " · " + esc(t.description) : "") + "</div>" +
        '<div class="theme-badges"><span class="theme-badge">' + (t.builtin ? "Built-in" : "Custom") + "</span>" +
        (isActive ? '<span class="theme-badge active">Active</span>' : "") + "</div>" +
        '<div class="theme-actions">' +
        '<button class="btn small" data-theme-act="apply">Apply</button>' +
        (edit ? '<button class="btn small" data-theme-act="duplicate">Duplicate &amp; Customize</button>' : "") +
        (edit && !t.builtin ? '<button class="btn small" data-theme-act="edit">Edit</button>' : "") +
        (edit && !t.builtin ? '<button class="btn small" data-theme-act="delete">Delete</button>' : "") +
        (edit ? '<button class="btn small" data-theme-act="export">Export .tob</button>' : "") +
        "</div></article>";
    }).join("");
    html += "</div></div>";
    html += '<div class="card"><h3>Accent color</h3><p class="card-desc">Optional accent override on top of the active theme.</p>' +
      '<div class="swatches">' + ACCENTS.map((a) => '<button class="swatch' + ((ui.accentExplicit || state.settings.accent !== "burnt-orange") && state.settings.accent === a.id ? " active" : "") + '" data-accent-pick="' + a.id + '" style="--sw:' + a.color + '" title="' + a.name + '" aria-label="' + a.name + '"></button>').join("") + "</div></div>";
    return html;
  }
  function handleThemeSettingsClick(e) {
    const toolbar = e.target.closest("[data-theme-act]");
    if (!toolbar) return false;
    const act = toolbar.dataset.themeAct;
    const card = toolbar.closest("[data-theme-id]");
    const id = card ? card.dataset.themeId : (state.settings.activeTheme || "warm-autumn");
    if (act === "import") { const inp = $("#theme-import-input"); if (inp) inp.click(); return true; }
    if (act === "export-current") { exportTheme(state.settings.activeTheme || "warm-autumn"); return true; }
    if (act === "new") { openThemeEditor(null, true); return true; }
    if (act === "apply") { applyThemeId(id); return true; }
    if (act === "duplicate") { duplicateTheme(id); return true; }
    if (act === "edit") { openThemeEditor(themeById(id)); return true; }
    if (act === "delete") { deleteTheme(id); return true; }
    if (act === "export") { exportTheme(id); return true; }
    return true;
  }
  function applyThemeId(id) {
    ui.themePreview = null;
    ui.accentExplicit = false;
    if (state.settings.accent !== "burnt-orange") setSetting("accent", "burnt-orange");
    state.settings.activeTheme = id;
    sendIpc("themes.apply", { id });
    if (demoMode) applyThemeCatalog({ themes: state.themes.length ? state.themes : BUILTIN_THEMES, active: id, private: !!state.private, can_edit: canEditThemes() });
    renderAll();
  }
  function exportTheme(id) {
    if (state.private) { toast("Themes cannot be exported from a private window"); return; }
    sendIpc("themes.export", { id });
    if (demoMode) toast("Export writes a .tob file from the native app");
  }
  function duplicateTheme(id) {
    if (!canEditThemes()) { toast("Custom themes cannot be changed in a private window"); return; }
    sendIpc("themes.duplicate", { id });
    if (demoMode) {
      const src = themeById(id) || currentTheme();
      const copy = clone(src);
      copy.builtin = false;
      copy.id = (src.id || "theme") + "-copy";
      copy.name = (src.name || "Theme") + " Copy";
      state.themes = (state.themes || []).concat([copy]);
      openThemeEditor(copy, false);
    }
  }
  function deleteTheme(id) {
    if (!canEditThemes()) { toast("Custom themes cannot be changed in a private window"); return; }
    const theme = themeById(id);
    if (!theme || theme.builtin) return;
    confirmModal("Delete theme", "Delete “" + theme.name + "”? This cannot be undone.", "Delete", () => {
      sendIpc("themes.delete", { id });
      if (demoMode) {
        state.themes = state.themes.filter((t) => t.id !== id);
        if (state.settings.activeTheme === id) state.settings.activeTheme = "warm-autumn";
        renderAll();
      }
    });
  }
  function openThemeEditor(theme, creatingNew) {
    if (!canEditThemes() && theme && !theme.builtin) { toast("Custom themes cannot be changed in a private window"); return; }
    if (!canEditThemes() && (!theme || creatingNew)) { toast("Custom themes cannot be created in a private window"); return; }
    const isNew = !!creatingNew || !theme;
    const base = theme ? clone(theme) : clone(currentTheme());
    if (isNew) {
      base.id = "";
      base.name = theme && theme.name ? theme.name : "Custom Theme";
      if (!theme) {
        base.author = "";
        base.description = "";
      }
      base.builtin = false;
    }
    ui.themeEditorOpen = true;
    ui.themeEditorCreatingNew = isNew;
    ui.themeSavePending = false;
    ui.themeEditorDraft = base;
    ui.themeEditorOriginal = clone(base);
    ui.themePreview = clone(base);
    renderThemeEditor();
    applyAppearance();
    syncOverlay();
  }
  function renderThemeEditor() {
    const d = ui.themeEditorDraft;
    if (!d) return;
    const body = $("#theme-editor-body");
    const actions = $("#theme-editor-actions");
    $("#theme-editor-title").textContent = d.id ? "Edit theme" : "New custom theme";
    let html = '<p class="theme-preview-note">Live preview updates the chrome as you edit. Save writes a custom <code>.tob</code> theme.</p>';
    html += fieldHtml("theme-name", "Name", d.name, "Theme name");
    html += fieldHtml("theme-author", "Author", d.author, "Author");
    html += fieldHtml("theme-desc", "Description", d.description, "Short description");
    html += '<div class="theme-token-grid">';
    THEME_TOKENS.forEach(([key, , label]) => {
      const hex = normalizeHex(d.colors[key]) || "#000000";
      html += '<label class="theme-token"><input type="color" data-theme-color="' + key + '" value="' + esc(hex) + '"><span>' + esc(label) + '</span><input class="text-field" data-theme-hex="' + key + '" value="' + esc(hex) + '" spellcheck="false"></label>';
    });
    html += "</div>";
    body.innerHTML = html;
    actions.innerHTML = '<button class="btn" data-theme-ed="reset">Reset</button><span class="spacer"></span><button class="btn" data-theme-ed="cancel">Cancel</button><button class="btn primary" data-theme-ed="save">Save as Custom Theme</button>';
    $("#theme-editor-backdrop").hidden = false;
  }
  function closeThemeEditor(restore) {
    ui.themeEditorOpen = false;
    ui.themePreview = null;
    $("#theme-editor-backdrop").hidden = true;
    if (restore) applyAppearance();
    syncOverlay();
  }
  function readThemeEditorDraft() {
    const d = ui.themeEditorDraft;
    if (!d) return null;
    const name = $("#mf-theme-name");
    const author = $("#mf-theme-author");
    const desc = $("#mf-theme-desc");
    if (name) d.name = name.value;
    if (author) d.author = author.value;
    if (desc) d.description = desc.value;
    return d;
  }
  function saveThemeEditor() {
    if (!canEditThemes()) { toast("Custom themes cannot be changed in a private window"); return; }
    const d = readThemeEditorDraft();
    if (!d) return;
    const colors = {};
    for (const [key] of THEME_TOKENS) {
      const hex = normalizeHex(d.colors[key]);
      if (!hex) { toast("Every color must be #RRGGBB"); return; }
      colors[key] = hex;
    }
    if (!String(d.name || "").trim()) { toast("Theme name is required"); return; }
    const theme = {
      id: (ui.themeEditorCreatingNew || d.builtin) ? undefined : (d.id || undefined),
      name: String(d.name).trim(),
      author: String(d.author || "").trim(),
      description: String(d.description || "").trim(),
      colors,
    };
    ui.themeSavePending = true;
    sendIpc("themes.save", { theme });
    if (demoMode) {
      const saved = Object.assign({ format: "oxide-theme", version: 1, builtin: false, id: theme.id || ("custom-" + Date.now()) }, theme);
      state.themes = (state.themes || []).filter((t) => t.id !== saved.id).concat([saved]);
      state.settings.activeTheme = saved.id;
      ui.themeSavePending = false;
      ui.themeEditorCreatingNew = false;
      closeThemeEditor(false);
      renderAll();
    }
  }
  function wireThemes() {
    const backdrop = $("#theme-editor-backdrop");
    if (backdrop) backdrop.addEventListener("pointerdown", (e) => { if (e.target === backdrop) closeThemeEditor(true); });
    const body = $("#theme-editor-body");
    if (body) {
      body.addEventListener("input", (e) => {
        const d = ui.themeEditorDraft; if (!d) return;
        const color = e.target.closest("[data-theme-color]");
        const hex = e.target.closest("[data-theme-hex]");
        if (color) {
          const key = color.dataset.themeColor;
          const n = normalizeHex(color.value);
          if (n) { d.colors[key] = n; const field = body.querySelector('[data-theme-hex="' + key + '"]'); if (field) field.value = n; }
        } else if (hex) {
          const key = hex.dataset.themeHex;
          const n = normalizeHex(hex.value);
          if (n) { d.colors[key] = n; const picker = body.querySelector('[data-theme-color="' + key + '"]'); if (picker) picker.value = n; }
        }
        readThemeEditorDraft();
        ui.themePreview = clone(d);
        applyAppearance();
      });
    }
    const actions = $("#theme-editor-actions");
    if (actions) actions.addEventListener("click", (e) => {
      const b = e.target.closest("[data-theme-ed]"); if (!b) return;
      if (b.dataset.themeEd === "cancel") closeThemeEditor(true);
      if (b.dataset.themeEd === "reset" && ui.themeEditorOriginal) {
        ui.themeEditorDraft.colors = clone((themeById(ui.themeEditorDraft.id) || ui.themeEditorOriginal).colors);
        ui.themePreview = clone(ui.themeEditorDraft);
        renderThemeEditor();
        applyAppearance();
      }
      if (b.dataset.themeEd === "save") saveThemeEditor();
    });
    const inp = $("#theme-import-input");
    if (inp) inp.addEventListener("change", () => {
      const file = inp.files && inp.files[0];
      inp.value = "";
      if (!file) return;
      if (!canEditThemes()) { toast("Custom themes cannot be imported in a private window"); return; }
      if (file.size > 32 * 1024) { toast("Theme file is too large"); return; }
      const reader = new FileReader();
      reader.onload = () => {
        sendIpc("themes.import", { contents: String(reader.result || "") });
        if (demoMode) toast("Import is validated by the native app");
      };
      reader.readAsText(file);
    });
  }

  // ======================================================================
  // Command Palette
  // ======================================================================
  function paletteScore(query, text) {
    const q = String(query || "").trim().toLowerCase();
    if (!q) return 0;
    const t = String(text || "").toLowerCase();
    if (!t) return null;
    if (t === q) return 1000;
    if (t.startsWith(q)) return 800 - Math.min(t.length, 200);
    const idx = t.indexOf(q);
    if (idx >= 0) return 600 - Math.min(idx, 200) - Math.floor(t.length / 8);
    const qq = q.replace(/\s+/g, "");
    let qi = 0, first = -1, last = 0, run = 0, best = 0;
    for (let i = 0; i < t.length && qi < qq.length; i++) {
      if (t[i] === qq[qi]) {
        if (first < 0) first = i;
        if (qi > 0 && i === last + 1) { run++; best = Math.max(best, run); } else run = 0;
        last = i; qi++;
      }
    }
    if (qi !== qq.length) return null;
    return 300 - Math.min(first, 80) - Math.max(0, last - first + 1 - qq.length) + best * 4;
  }
  function paletteItemScore(query, item) {
    const bias = { tab: 40, action: 30, theme: 20, bookmark: 10, history: 0, fallback: -20 }[item.kind] || 0;
    const a = paletteScore(query, item.title);
    const b = paletteScore(query, item.subtitle);
    if (a == null && b == null) return String(query || "").trim() ? null : bias;
    return Math.max(a == null ? -999 : a, b == null ? -999 : b - 40) + bias;
  }
  function looksLikeUrl(query) {
    const s = String(query || "").trim();
    if (!s || /\s/.test(s)) return false;
    if (s.indexOf("://") >= 0) return true;
    if (/^localhost(:\d+)?$/i.test(s) || /^(oxide|about|file):/i.test(s)) return true;
    return s.indexOf(".") > 0 && !s.endsWith(".");
  }
  function paletteActions() {
    return [
      { id: "new-tab", title: "New Tab", subtitle: "Ctrl+T", run: () => newTab() },
      { id: "new-private", title: "New Private Window", subtitle: "Ctrl+Shift+N", run: () => sendIpc("window.private") },
      { id: "close-tab", title: "Close Tab", subtitle: "Ctrl+W", run: () => { const t = activeTab(); if (t) closeTab(t.id); } },
      { id: "reopen-tab", title: "Reopen Closed Tab", subtitle: "Ctrl+Shift+T", run: () => reopenClosedTab() },
      { id: "toggle-vertical", title: "Toggle Vertical Tabs", subtitle: "Ctrl+Shift+V", run: () => sendIpc("layout.toggle") },
      { id: "toggle-split", title: "Toggle Split View", subtitle: "Ctrl+Shift+S", run: () => sendIpc("split.toggle") },
      { id: "swap-split", title: "Swap Split Panes", subtitle: "Split View", run: () => sendIpc("split.swap") },
      { id: "toggle-reader", title: "Toggle Reader View", subtitle: "Ctrl+Alt+R", run: () => sendIpc("reader.toggle") },
      { id: "toggle-bmbar", title: "Toggle Bookmarks Bar", subtitle: "Ctrl+Shift+B", run: () => toggleBookmarksBar() },
      { id: "settings", title: "Open Settings", subtitle: "Ctrl+,", run: () => openUrl("oxide://settings", "current") },
      { id: "bookmarks", title: "Bookmarks", subtitle: "Ctrl+Shift+O", run: () => openUrl("oxide://bookmarks", "current") },
      { id: "history", title: "History", subtitle: "Ctrl+H", run: () => openUrl("oxide://history", "current") },
      { id: "downloads", title: "Downloads", subtitle: "Ctrl+J", run: () => openUrl("oxide://downloads", "current") },
      { id: "passwords", title: "Passwords", subtitle: "Ctrl+Shift+P", run: () => openUrl("oxide://passwords", "current") },
      { id: "lock-vault", title: "Lock Vault", subtitle: "Passwords", run: () => sendIpc("vault.lock") },
      { id: "theme-editor", title: "Switch Theme / Open Theme Editor", subtitle: "Appearance", run: () => { ui.settingsSection = "appearance"; openUrl("oxide://settings", "current"); } },
      { id: "export-theme", title: "Export Current Theme as .tob", subtitle: currentTheme().name, run: () => exportTheme(state.settings.activeTheme || "warm-autumn") },
      { id: "import-theme", title: "Import .tob Theme", subtitle: "Appearance", run: () => { const inp = $("#theme-import-input"); if (inp) inp.click(); } },
    ].filter((a) => {
      if (!state.private) return true;
      return ["passwords", "lock-vault", "export-theme", "import-theme"].indexOf(a.id) < 0;
    });
  }
  function buildPaletteItems(query) {
    const items = [];
    (state.tabs || []).forEach((t) => {
      items.push({ kind: "tab", id: "tab-" + t.id, title: t.title || titleForUrl(t.url), subtitle: t.url, run: () => activateTab(t.id) });
    });
    paletteActions().forEach((a) => items.push({ kind: "action", id: "act-" + a.id, title: a.title, subtitle: a.subtitle, run: a.run }));
    (state.bookmarks || []).forEach((b) => {
      items.push({ kind: "bookmark", id: "bm-" + b.id, title: b.title || b.url, subtitle: b.url, run: (ev) => openUrl(b.url, ev && (ev.ctrlKey || ev.metaKey) ? "new" : "current") });
      items.push({ kind: "bookmark", id: "bmn-" + b.id, title: "Open bookmark in new tab: " + (b.title || b.url), subtitle: b.url, run: () => openUrl(b.url, "new") });
    });
    (state.history || []).slice(0, 80).forEach((h) => {
      items.push({ kind: "history", id: "hist-" + h.id, title: h.title || h.url, subtitle: h.url, run: (ev) => openUrl(h.url, ev && (ev.ctrlKey || ev.metaKey) ? "new" : "current") });
    });
    ((state.themes && state.themes.length) ? state.themes : BUILTIN_THEMES).forEach((th) => {
      items.push({ kind: "theme", id: "theme-" + th.id, title: "Theme: " + th.name, subtitle: (th.builtin ? "Built-in" : "Custom") + " · " + (th.author || ""), run: () => applyThemeId(th.id) });
    });
    const q = String(query || "").trim();
    if (q) {
      if (looksLikeUrl(q)) items.push({ kind: "fallback", id: "goto", title: "Go to " + q, subtitle: resolveInput(q), run: () => navigateInput(q) });
      const engine = (SEARCH_ENGINES[state.settings.searchEngine] || SEARCH_ENGINES.duckduckgo).name;
      items.push({ kind: "fallback", id: "search", title: "Search " + engine + " for " + q, subtitle: q, run: () => navigateInput(q) });
    }
    const ranked = items.map((item) => ({ item, score: paletteItemScore(q, item) })).filter((x) => x.score != null);
    ranked.sort((a, b) => b.score - a.score || a.item.title.localeCompare(b.item.title));
    return ranked.map((x) => x.item).slice(0, 40);
  }
  function openPalette() {
    closePopovers();
    ui.paletteOpen = true;
    ui.paletteQuery = "";
    ui.paletteIndex = 0;
    const backdrop = $("#palette-backdrop");
    const input = $("#palette-input");
    if (backdrop) backdrop.hidden = false;
    if (input) { input.value = ""; }
    if (!demoMode) { sendCmd("GetBookmarks"); sendCmd("GetHistory"); sendCmd("GetThemes"); }
    renderPaletteResults();
    syncOverlay();
    setTimeout(() => { const el = $("#palette-input"); if (el) { el.focus(); el.select(); } }, 0);
  }
  function closePalette() {
    ui.paletteOpen = false;
    const backdrop = $("#palette-backdrop");
    if (backdrop) backdrop.hidden = true;
    syncOverlay();
  }
  function closeChromeOverlays(notify) {
    hideCtxSubmenu();
    clearPasswordPopoverSecrets();
    lastPopupUiKey = "";
    ["#shield-pop", "#menu-pop", "#ctx-menu", "#password-pop", "#extensions-pop"].forEach((s) => { const el = $(s); if (el) el.hidden = true; });
    const shieldBtn = $("#shield-btn"); if (shieldBtn) shieldBtn.classList.remove("open");
    const menuBtn = $("#menu-btn"); if (menuBtn) menuBtn.classList.remove("open");
    const extBtnClose = $("#extensions-btn"); if (extBtnClose) extBtnClose.classList.remove("open");
    const pwBtn = $("#password-btn"); if (pwBtn) pwBtn.classList.remove("open");
    openPop = null;
    if (modalOpen()) {
      // Run the modal's close hook (e.g. cancel a pending extension install
      // review so its staged files are discarded) instead of just hiding it.
      closeModal();
    }
    if (ui.paletteOpen) {
      ui.paletteOpen = false;
      const backdrop = $("#palette-backdrop");
      if (backdrop) backdrop.hidden = true;
    }
    if (ui.themeEditorOpen) {
      ui.themeEditorOpen = false;
      ui.themePreview = null;
      const editor = $("#theme-editor-backdrop");
      if (editor) editor.hidden = true;
      applyAppearance();
    }
    if (notify !== false) syncOverlay();
    else {
      lastOverlayKey = "false:false";
      lastPopupKey = "hidden";
      document.documentElement.classList.remove("popup-proxy");
    }
  }
  function renderPaletteResults() {
    const list = $("#palette-list");
    if (!list || !ui.paletteOpen) return;
    const input = $("#palette-input");
    const query = input ? input.value : ui.paletteQuery;
    ui.paletteQuery = query;
    ui.paletteItems = buildPaletteItems(query);
    if (ui.paletteIndex >= ui.paletteItems.length) ui.paletteIndex = Math.max(0, ui.paletteItems.length - 1);
    if (!ui.paletteItems.length) {
      list.innerHTML = '<div class="palette-empty">No matching commands</div>';
      return;
    }
    list.innerHTML = ui.paletteItems.map((item, i) => {
      return '<button type="button" class="palette-item' + (i === ui.paletteIndex ? " active" : "") + '" role="option" data-palette-index="' + i + '" aria-selected="' + (i === ui.paletteIndex ? "true" : "false") + '">' +
        '<span class="kind">' + esc(item.kind) + "</span>" +
        '<span><div class="title">' + esc(item.title) + '</div><div class="sub">' + esc(item.subtitle || "") + "</div></span>" +
        "<span></span></button>";
    }).join("");
    const active = list.querySelector(".palette-item.active");
    if (active && active.scrollIntoView) active.scrollIntoView({ block: "nearest" });
    if (input && document.activeElement !== input) input.focus();
  }
  function movePalette(delta) {
    const n = ui.paletteItems.length;
    if (!n) return;
    ui.paletteIndex = (ui.paletteIndex + delta + n) % n;
    renderPaletteResults();
  }
  function runPaletteItem(index, ev) {
    const item = ui.paletteItems[index];
    if (!item) return;
    closePalette();
    try { item.run(ev); } catch (err) { console.error(err); }
  }
  function wireExtensions() {
    const pop = $("#extensions-pop");
    if (pop) {
      pop.addEventListener("click", (e) => {
        const manage = e.target.closest("[data-action='ext-manage']");
        if (manage) {
          closePopovers();
          ui.settingsSection = "extensions";
          openUrl("oxide://settings", "current");
          return;
        }
        const pin = e.target.closest("[data-action='ext-pin']");
        if (pin) {
          const ext = extById(pin.dataset.id);
          sendCmd("ExtensionSetPinned", { id: pin.dataset.id, pinned: !(ext && ext.pinned) });
          return;
        }
        const open = e.target.closest("[data-action='ext-open']");
        if (open) {
          closePopovers();
          openExtensionPopup(open.dataset.id, $("#extensions-btn"));
        }
      });
    }
    const pinned = $("#ext-pinned");
    if (pinned) {
      pinned.addEventListener("click", (e) => {
        const btn = e.target.closest("[data-ext-open]");
        if (!btn) return;
        openExtensionPopup(btn.dataset.extOpen, btn);
      });
    }
  }
  function wirePalette() {
    const backdrop = $("#palette-backdrop");
    const input = $("#palette-input");
    const list = $("#palette-list");
    if (backdrop) backdrop.addEventListener("pointerdown", (e) => { if (e.target === backdrop) closePalette(); });
    if (input) {
      input.addEventListener("input", () => { ui.paletteIndex = 0; renderPaletteResults(); });
      input.addEventListener("keydown", (e) => {
        if (e.key === "ArrowDown") { e.preventDefault(); movePalette(1); }
        else if (e.key === "ArrowUp") { e.preventDefault(); movePalette(-1); }
        else if (e.key === "Enter") { e.preventDefault(); runPaletteItem(ui.paletteIndex, e); }
        else if (e.key === "Escape") { e.preventDefault(); closePalette(); }
      });
    }
    if (list) list.addEventListener("click", (e) => {
      const row = e.target.closest("[data-palette-index]");
      if (row) runPaletteItem(Number(row.dataset.paletteIndex), e);
    });
    if (list) list.addEventListener("mousemove", (e) => {
      const row = e.target.closest("[data-palette-index]");
      if (!row) return;
      const idx = Number(row.dataset.paletteIndex);
      if (idx !== ui.paletteIndex) { ui.paletteIndex = idx; renderPaletteResults(); }
    });
  }

  function init() {
    if (demoMode) { if (!demoLoad()) demoSeed(); }
    ensureActive();
    // apply ?accent= for quick previews
    try { const a = new URLSearchParams(location.search).get("accent"); if (a) state.settings.accent = a; } catch (e) {}
    wireTabs(); wireToolbar(); wireNewTab(); wireSettings(); wirePages(); wireFind(); wireGlobal(); wirePowerUser(); wirePasswords(); wirePalette(); wireThemes(); wireExtensions();
    if (demoMode && (!state.themes || !state.themes.length)) applyThemeCatalog({ themes: BUILTIN_THEMES, active: state.settings.activeTheme || "warm-autumn", private: false, can_edit: true });
    sendIpc("chrome.ready", {});
    renderAll();
    updateLayout(true);
    if (!demoMode) { sendCmd("GetSettings"); sendCmd("GetBookmarks"); sendCmd("GetHistory"); sendCmd("GetNewTabData"); sendCmd("GetAdblockStats"); sendCmd("GetVaultState"); sendCmd("LookupVaultOrigin"); sendCmd("GetThemes"); sendCmd("GetExtensions"); }
    const t = activeTab();
    if (demoMode && t && internalPageOf(t.url) === "newtab") setTimeout(() => $("#nt-search-input").focus(), 50);
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();

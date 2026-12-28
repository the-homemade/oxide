# Oxide chrome UI ↔ Rust IPC

The UI follows `src/ipc.rs`. Messages are JSON strings.

## Chrome → Rust (`window.ipc.postMessage`)

Flat objects tagged with `"cmd"`. Rust uses `deny_unknown_fields`, so the UI never adds extra keys.

| cmd | fields | sent when |
|---|---|---|
| `UiReady` | – | UI loaded (first message) |
| `SetChromeLayout` | `top_height`, `sidebar_width?` | chrome height changes: 92, or 124 with the bookmarks bar; sidebar width is 232 / 52 when vertical tabs are on |
| `ToggleTabLayout` / `SetTabLayout` | `layout?` | Horizontal / Vertical tabs (`Ctrl+Shift+V`) |
| `ToggleVerticalSidebar` | – | collapse or expand the vertical tab rail |
| `ToggleSplitView` / `SwapSplitPanes` / `CloseSplitView` | – | split view (`Ctrl+Shift+S`) |
| `SetSplitRatio` | `ratio` | divider drag; clamped to 0.25–0.75 |
| `FocusSplitPane` | `pane` (`primary`/`secondary`) | click or focus a split pane |
| `ToggleReaderView` / `ExitReaderView` | – | Reader View (`Ctrl+Alt+R`) |
| `SetReaderPrefs` | `font?`, `font_size?`, `width?`, `delta?` | Reader toolbar |
| `CreateTabGroup` | `name?`, `color?`, `tab_id?` | create a group and optionally assign a tab |
| `UpdateTabGroup` | `id`, `name?`, `color?`, `collapsed?` | rename / recolor / collapse |
| `RemoveTabGroup` | `id` | ungroup tabs and drop the group |
| `ToggleTabGroupCollapsed` | `id`, `collapsed?` | collapse or expand a group |
| `CloseTabGroup` | `id` | close every tab in the group |
| `SetTabGroup` | `id`, `group?` | assign a tab to a group (`null` ungroups) |
| `SetChromeOverlay` | `open`, `height?`, `full?` | a popover, menu, context menu (including the Delete Multiple Tabs flyout), modal, palette, or theme editor opens/closes. Toolbar popovers send `full: false` and float in a native popup window so the live page stays visible and stationary. Command Palette, Theme Editor, and modals send `full: true` so tab webviews hide and cannot paint over chrome. |
| `ShowChromePopup` | `x`, `y`, `width`, `height`, `payload` | show or refresh the floating popup. Coordinates are CSS px from the parent window inner origin. `payload` is JSON describing the menu panels and theme tokens. |
| `HideChromePopup` | – | hide the floating popup |
| `NewTab` | `url?` | + button, Ctrl+T, menu, "open in new tab" |
| `CloseTab` | `id?` | tab × / middle click / Ctrl+W |
| `CloseTabsDirection` | `id`, `direction` (`before`/`after`) | tab context menu → Delete Multiple Tabs; keeps `id` open |
| `ReopenClosedTab` | – | Ctrl+Shift+T |
| `SelectTab` | `id` | tab click, Ctrl+1..9, Ctrl+Tab |
| `ReorderTab` | `id`, `to_index` | drag-to-reorder |
| `Navigate` | `input`, `tab_id?` | Enter in the address bar or New Tab search; opening a link in the current tab |
| `Back` `Forward` `Reload` `Stop` | – | toolbar buttons (reload turns into stop while loading) |
| `FindInPage` | `query`, `forward`, `close` | find bar typing / next / previous / close |
| `ToggleBookmark` | – | star button, Ctrl+D |
| `GetBookmarks` | – | Bookmarks page shown |
| `DeleteBookmark` | `id` | delete on Bookmarks page / bar context menu |
| `AddBookmark` | `url`, `title?`, `in_bar?` | Add bookmark on the Bookmarks page |
| `UpdateBookmark` | `id`, `url`, `title?`, `in_bar?` | Edit bookmark |
| `GetHistory` | – | History page shown, search cleared |
| `SearchHistory` | `query` | History search box |
| `DeleteHistoryEntry` | `id` | Remove one history entry |
| `ClearBrowsingData` | `history`, `cookies`, `cache` | Clear history / cookies / cache |
| `GetSettings` | – | startup, Settings shown |
| `UpdateSettings` | `settings` (partial Config: `accent_preset`, `show_bookmarks_bar`, `search_engine`, `startup_behavior`, `adblock_enabled`, `https_only`, `tab_layout`, `vertical_sidebar_collapsed`, `vault_auto_lock_minutes`, `active_theme`) | settings controls, Ctrl+Shift+B |
| `ToggleAdblockMaster` | `enabled` | shield popover master switch |
| `ToggleAdblockSite` | `host`, `enabled` | shield popover per-site switch |
| `GetAdblockStats` | – | startup |
| `GetDownloads` | – | Downloads page shown |
| `OpenDownload` | `id` | Open a completed download |
| `ShowDownloadInFolder` | `id` | Reveal a download in the file manager |
| `CancelDownload` | `id` | Cancel an in-progress download |
| `RemoveDownload` | `id` | Remove a finished download from the list |
| `ClearDownloads` | – | Clear finished downloads from the list |
| `RetryDownload` | `id` | Retry a failed or cancelled download |
| `GetNewTabData` | – | New Tab shown |
| `SaveShortcuts` | `shortcuts:[{title,url}]` | tile add / edit / remove / reorder (full list) |
| `OpenInternalPage` | `page` (`newtab`/`settings`/`bookmarks`/`history`/`downloads`/`passwords`) | menu items, Ctrl+, / Ctrl+H / Ctrl+J / Ctrl+Shift+O / Ctrl+Shift+P |
| `GetVaultState` | – | Passwords page, startup |
| `VaultSetup` | `password` | create the local vault |
| `VaultUnlock` | `password` | unlock with the master password |
| `VaultLock` | – | lock and zeroize the vault key |
| `VaultChangePassword` | `current`, `new_password` | re-encrypt every login under a new master password |
| `ListVaultEntries` | `query?` | list logins without plaintext passwords |
| `RevealVaultEntry` | `id` | decrypt one login on demand |
| `AddVaultEntry` | `url`, `username`, `password`, `name?`, `notes?` | save a login |
| `UpdateVaultEntry` | `id`, `url`, `username`, `password?`, `name?`, `notes?` | edit a login |
| `DeleteVaultEntry` | `id` | delete a login |
| `LookupVaultOrigin` | – | matching logins for the active tab's exact origin |
| `GeneratePassword` | `length`, `uppercase`, `lowercase`, `digits`, `symbols`, `avoid_ambiguous` | CSPRNG password |
| `ImportVaultCsv` | `csv` | import `name,url,username,password,note` |
| `ExportVaultCsv` | – | export the vault as CSV |
| `FillVaultEntry` | `id` | user-initiated autofill into the active tab |
| `SaveVaultLogin` | `url`, `username`, `password` | save a login for the current origin |
| `GetThemes` | – | load built-in + custom themes |
| `ApplyTheme` | `id` | switch the active theme |
| `SaveTheme` | `theme` (`id?`, `name`, `author`, `description`, `colors`) | create or update a custom theme |
| `DeleteTheme` | `id` | delete a custom theme |
| `DuplicateTheme` | `id` | copy any theme as a new custom theme |
| `ExportTheme` | `id` | write a collision-free `.tob` file to Downloads from Rust |
| `ImportTheme` | `contents` | validate a `.tob` document and save it as a custom theme |
| `GetExtensions` | – | list installed extensions |
| `ExtensionInstallFile` | `path?` | install a `.crx` / `.xpi`; native picker when `path` is omitted |
| `ExtensionInstallUnpacked` | `path?` | load an unpacked folder; native picker when `path` is omitted |
| `ExtensionInstallConfirm` | `token`, `accept` | confirm (Install anyway) or cancel a pending extension install review |
| `ExtensionSetEnabled` | `id`, `enabled` | enable or disable an extension |
| `ExtensionSetPinned` | `id`, `pinned` | pin or unpin (max 6) |
| `ExtensionSetAllowPrivate` | `id`, `allow` | allow the extension in private windows |
| `ExtensionReload` | `id` | reload an unpacked extension |
| `ExtensionRemove` | `id` | uninstall an extension |
| `ExtensionOpenPopup` | `id`, `x?`, `y?` | open the isolated action popup |
| `ExtensionClosePopup` | – | close the extension popup |

## Rust → Chrome

Rust calls `window.__OXIDE_EVENT__(event)` and also fires `new CustomEvent("oxide", {detail: event})`. The UI handles both, plus `window.__oxide.dispatch(event)`. Events are flat objects tagged with `"event"`:

`Init`, `TabsChanged {tabs, groups, active, split, split_primary, split_secondary, split_ratio, active_pane}`, `ActiveTabChanged {state}` (`state.security` is `secure` / `insecure` / `internal` / `local` from Rust; `reader_available` / `reader_active` report Reader View), `ReaderChanged {tab, active, article, prefs}`, `Settings {settings}`, `Bookmarks {bookmarks}`, `BookmarkState {bookmarked}`, `History {entries, query}`, `Downloads {downloads}`, `AdblockStats {...}`, `NewTabData {shortcuts, most_visited}`, `Shortcut {action}` (`"find"`, `"focusaddress"`, `"commandpalette"`), `FindResult {query}`, `Toast {message}`, `Error {message}`, `VaultState {state, private, auto_lock_minutes, available}`, `VaultEntries {entries}`, `VaultEntryRevealed {id, username, password, notes, url, origin, name}`, `VaultOriginMatches {origin, entries, state, available, page_url}`, `GeneratedPassword {password, entropy_bits, strength}`, `VaultExported {path}`, `VaultFilled {ok}`, `Themes {catalog:{themes, active, private, can_edit}}`, `ThemeExported {path}`, `ThemeSaved {theme}`, `ThemeDuplicated {theme}`, `OverlayClosed`, `PopupUi {payload}`, `Extensions {extensions, private, can_install}`, `ExtensionInstallReview {token, name, verdict, findings, more, files_scanned}`. `verdict` is `warning` (Cancel + Install anyway) or `blocked` (Close only); `findings` are `{file, rule, detail}` lines and `more` is the count of hidden extra findings; a blocked review has an empty `token`. Sent instead of the former `ExtensionInstallPrompt`. Cancel or dismiss sends `ExtensionInstallConfirm {token, accept: false}`.

Private windows receive `VaultState.available = false` and every vault command is rejected. Tab webviews still have no IPC handler; Fill injects a JSON-escaped script from Rust only after the user clicks Fill.

Private windows receive `Themes.can_edit = false`. They may apply a theme for the session, but `SaveTheme`, `DeleteTheme`, `DuplicateTheme`, `ImportTheme`, and `ExportTheme` are rejected and nothing is written to `themes/` or `config.toml`. Launching with `--private` does not create `<config>/themes`.

The Command Palette is a full chrome overlay. Opening it sends `SetChromeOverlay {open:true, full:true}` so native tab webviews hide and cannot paint over the palette. Closing it with Esc or a backdrop click restores tab webview visibility and bounds. Toolbar popovers (Ad Blocker, `...` menu, password popover, context menus, and the Delete Multiple Tabs flyout) send `full: false` and `ShowChromePopup` so a pre-warmed owned popup window paints the menu on top of the live page with zero tab-webview shift. If a shortcut such as `Ctrl+T` or `Ctrl+Tab` runs while the palette or theme editor is open, chrome closes those overlays first and Rust emits `OverlayClosed` so `overlay` and `ui.paletteOpen` cannot diverge. Clicking the live page while a toolbar popover is open focuses the tab webview; Rust then dismisses the popover. Popup UI events (`PopupClick`, `PopupHover`, `PopupInput`, `PopupKey`) are forwarded to chrome as `PopupUi`.

`ThemeSaved` closes the theme editor only after Rust accepts the save. `ThemeDuplicated` opens the editor for the new custom theme.

`.tob` colors are applied in `ui/chrome.js` with `document.documentElement.style.setProperty('--…', hex)` after `#RRGGBB` validation. Theme names are escaped with `esc()`. Export never uses `<a download href="blob:…">`.

Field names are mapped from the Rust structs: `can_go_back`, `can_go_forward`, `group`, `internal`, `blocked_count`, `in_bar`, `created_at`/`last_visited`/`started_at` (unix seconds), download `received_bytes`/`total_bytes` and `status` (`"InProgress"`, `"Completed"`, `{"Failed": "…"}`, `"Cancelled"`).

Helpers: `window.__oxide.getState()`, `getChromeHeight()`, `isInternalPage()`, `ipcLog`, `isDemoMode()`.

## UI features with no Rust command yet (local-only in native mode)

- Shortcut tile colors are not persisted (`ShortcutTile` is `{title,url}`).
- `SetChromeLayout.sidebar_width` is accepted and logged; native layout still uses the persisted tab-layout settings.

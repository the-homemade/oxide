# Oxide chrome UI ↔ Rust IPC

The UI follows `src/ipc.rs`. Messages are JSON strings.

## Chrome → Rust (`window.ipc.postMessage`)

Flat objects tagged with `"cmd"`. Rust uses `deny_unknown_fields`, so the UI never adds extra keys.

| cmd | fields | sent when |
|---|---|---|
| `UiReady` | – | UI loaded (first message) |
| `SetChromeLayout` | `top_height` | chrome height changes: 92, or 124 with the bookmarks bar |
| `SetChromeOverlay` | `open` | a popover, menu, context menu, modal or the find bar opens/closes |
| `NewTab` | `url?` | + button, Ctrl+T, menu, "open in new tab" |
| `CloseTab` | `id?` | tab × / middle click / Ctrl+W |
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
| `UpdateSettings` | `settings` (partial Config: `accent_preset`, `show_bookmarks_bar`, `search_engine`, `startup_behavior`, `adblock_enabled`, `https_only`) | settings controls, Ctrl+Shift+B |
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
| `OpenInternalPage` | `page` (`newtab`/`settings`/`bookmarks`/`history`/`downloads`) | menu items, Ctrl+, / Ctrl+H / Ctrl+J / Ctrl+Shift+O |

## Rust → Chrome

Rust calls `window.__OXIDE_EVENT__(event)` and also fires `new CustomEvent("oxide", {detail: event})`. The UI handles both, plus `window.__oxide.dispatch(event)`. Events are flat objects tagged with `"event"`:

`Init`, `TabsChanged {tabs, groups, active}`, `ActiveTabChanged {state}` (`state.security` is `secure` / `insecure` / `internal` / `local` from Rust), `Settings {settings}`, `Bookmarks {bookmarks}`, `BookmarkState {bookmarked}`, `History {entries, query}`, `Downloads {downloads}`, `AdblockStats {...}`, `NewTabData {shortcuts, most_visited}`, `Shortcut {action}` (`"find"`, `"focusaddress"`), `FindResult {query}`, `Toast {message}`, `Error {message}`.

Field names are mapped from the Rust structs: `can_go_back`, `can_go_forward`, `group`, `internal`, `blocked_count`, `in_bar`, `created_at`/`last_visited`/`started_at` (unix seconds), download `received_bytes`/`total_bytes` and `status` (`"InProgress"`, `"Completed"`, `{"Failed": "…"}`, `"Cancelled"`).

Helpers: `window.__oxide.getState()`, `getChromeHeight()`, `isInternalPage()`, `ipcLog`, `isDemoMode()`.

## UI features with no Rust command yet (local-only in native mode)

- Tab groups: collapse/expand, rename, recolor, ungroup, close group, add tab to group. `TabsChanged` carries groups, but there is no command to change them.
- Shortcut tile colors are not persisted (`ShortcutTile` is `{title,url}`).
- Tab groups still have no IPC commands.

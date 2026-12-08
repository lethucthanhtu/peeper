# ADR-0058: Providers in the rail and a card view for the camera list

- Status: accepted
- Date: 2026-12-08
- Relates to: ADR-0033 (Hearth redesign), ADR-0041 (Hearth shell parity), ADR-0056 (preset thumbnails), ADR-0005 (decode path and RAM goal G1)

## Context

Version 0.5.14 listed the connected bridges as rows below the cameras in the sidebar, "like the accounts in Beeper". Two problems showed up in use:

1. The rows sat in the list footer, under a long list of cameras. With many cameras they scrolled out of view, and a row did nothing useful beyond opening Settings.
2. In Beeper the accounts live in the left rail, and clicking one filters the chat list. Peeper had the same rail (64 px, ADR-0041) but kept the providers out of it.

The camera list also had only one shape: a one-line row per camera. With many cameras, a name and a dot do not tell you which camera is which. A picture does. The preset thumbnails from ADR-0056 showed that Peeper already holds stills it can reuse.

Constraints that shape the answer:

- The Idle Rule: if nothing changes, nothing repaints. Card view needs one bounded exception (decision 5).
- RAM goal G1 (ADR-0005): a preview must never open a stream or decode in the background.
- Not Colour Alone: a status needs colour plus a shape or a word.
- The bridge protocol stays as it is. This is a UI change.

## Decision

### 1. One rail icon per provider

The rail shows one button per provider, between the "All cameras" button and the footer buttons:

- LAN / ONVIF first, when at least one LAN camera exists.
- Then every enabled bridge, in config order.

Each button is a 44 px hit target with a 26 px mark: a video icon for LAN, or the first letter of the bridge name on a soft square (Peeper ships no vendor logos). Each button carries:

- A status badge at the bottom-right of the mark. It uses colour plus shape, from the same `LinkStatus` to `StatusTone` to `StatusShape` mapping as the rest of the app: Connected is a dot, Connecting a ring, Error and Not installed an alert mark, Signed out, Disabled and Not playing a dash.
- An alert badge (a count pill at the top-right) when the provider has unread alarms.
- A tooltip with the name, the status and the camera count.
- A 3 px accent bar on the left edge while the provider is the active filter.

Bridge rows are removed from the camera list. When the providers do not fit the rail, the last slot becomes a "+N" button. Its menu lists the hidden providers with their status words, and picking one sets the filter.

### 2. Click filters the camera list

Clicking a provider filters the camera list to that provider's cameras, and opens a folded sidebar so the list shows. Clicking it again, or clicking the "All cameras" rail button, clears the filter. While a filter is on, the list shows a "Showing <name>" line with a show-all action.

The filter is view state. It is not saved to config. If the provider disappears (the bridge is removed or disabled, or the last LAN camera goes), the filter is pruned so the list never goes empty because of a stale filter.

The filter narrows the list only. It does not change which cameras are in the grid.

### 3. Right-click menu on a provider

A right-click, Shift+F10 or the context-menu key on a focused provider button opens a menu:

- Reconnect. For a bridge it restarts the bridge. For LAN / ONVIF it retries each camera that failed or went offline. It never reopens a tile you closed or paused.
- Open settings: the bridge's own card in Settings > Accounts & bridges, or the page itself for LAN / ONVIF.
- Sign out, for a bridge with a signed-in account only. The menu then turns into "Yes, sign out of <name>" and Cancel, so one stray click never drops an account.

The menu reuses the shared menu helpers, so it follows the same keyboard and AccessKit rules as the other context menus.

### 4. List and Card display modes

The camera list has two display modes:

- **List**: the one-line row from before.
- **Card**: a 16:9 preview, then a caption with the name, a status dot and word, and a source chip on the preview. The card is as wide as the sidebar and `width * 9 / 16 + 40` px high.

Two icon toggle buttons in the list header switch the mode. They are named "List view" and "Card view" for AccessKit and reachable by keyboard. Groups, search, selection and the right-click menu work the same in both modes. The collapsed sidebar is unchanged.

The mode is saved in config as `[ui] list_mode = "list" | "cards"`. An unknown value reads as `list`.

### 5. Where a card preview comes from

A card never opens a stream. It uses, in order:

1. The newest frame of a tile that is already decoding.
2. A still Peeper already holds: the latest ready alarm thumbnail, else the latest preset thumbnail.
3. A placeholder (a camera icon on a dark ground).

Stills go through a bounded cache of 64 textures, least recently checked first out. A card rechecks its still at most every 3 seconds, and only while it is on screen. A card that is off screen does no work.

This keeps RAM goal G1: no stream opens, no decode starts, and texture memory has a hard cap. It makes one deliberate exception to the Idle Rule. While the card list is drawn, the shell asks for one repaint every 3 seconds, so a new alarm or preset picture shows up without input. List view, a folded sidebar and a hidden list ask for none, and the repaint is a single timer, not an animation.

### 6. No protocol change

The providers, statuses, camera counts and alert counts come from state the app already has. The bridge protocol, the provider contracts and the config schema (apart from `[ui] list_mode`) are unchanged. Sign out and Reconnect send the same messages as the Accounts & bridges page.

## Alternatives considered

1. **Keep bridge rows in the list footer and make them sticky.** This fixes the scrolling, but a pinned footer takes list height from the cameras, and it still does not filter. Rejected.
2. **A provider dropdown or tab strip above the list.** It works, but it adds a second control for something the rail already shows in the Beeper model. It also hides the status badges behind a click. Rejected.
3. **Live mini-streams in the cards.** They look best, but each card would open a stream. With many cameras this breaks G1 and the Idle Rule. Rejected.
4. **Fetch a fresh snapshot for each card from the camera.** This gives fresh pictures, but it wakes every camera and bridge on a timer, and cloud cameras bill or rate-limit it. Rejected. Reusing stills Peeper already holds costs nothing extra.
5. **Save the provider filter in config.** A filter that survives a restart can make a user think cameras are gone. Rejected; it is view state.
6. **Replace List with Card.** Many users like the dense list, and the collapsed sidebar and small windows need it. Rejected; both modes stay.

## Consequences

Positive:

- Providers sit where the Beeper model puts them, always visible, with status at a glance.
- One click narrows a long camera list to one account.
- Card view makes cameras recognisable on sight, at no new network, decode or RAM cost.
- No protocol or schema break. Old configs read as `list`.

Trade-offs:

- A card only shows a picture if the camera has a decoding tile, an alarm thumbnail or a preset thumbnail. A camera with none of these shows the placeholder.
- A still can be old. The card shows no timestamp.
- The rail gets busier with many bridges. The "+N" overflow handles this, but the hidden providers then need one more click.
- Card view is the one list mode that wakes the UI by itself: one repaint every 3 seconds while the cards are on screen. The cost is a short, cheap pass over the visible cards. List view keeps the strict Idle Rule.
- The 64-texture cap means a very long card list reloads some stills as the user scrolls. The 3 second recheck keeps that cheap.

Supersedes in part: the 0.5.14 bridge rows in the camera list (user guide and `docs/design/ui-dna.md` section 3.2.1), and the camera list shape in ADR-0033 and ADR-0041.

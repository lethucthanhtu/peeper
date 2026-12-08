# ADR-0041: UI shell parity with the Hearth mockup

- Status: accepted
- Date: 2026-12-04
- Builds on: ADR-0033 (Hearth redesign), ADR-0034 (Eco mode)
- Superseded in part by: ADR-0058 (rail and list)

## Context

ADR-0033 moved the main window to the Hearth look (`docs/design/redesign/a-hearth.html`) and
listed what it left open: the Ctrl+K hint in the list, the refresh and fullscreen icons in the
content header, list groups and the alarm outline. An audit of the running app against the
mockup in light and dark, Vietnamese and English (`audit.md` next to the screenshots, outside
the repo) found a few more gaps: no house mark at the top of the rail, no list title, the
Add camera action hidden among the footer links, plain text for the waking, connecting and
failed tiles where the mockup draws a state circle and, for waking, a progress bar, and a
fullscreen that only grew the tile where the mockup has its own view. The owner also asked for
a one-click Eco switch in the header, and then asked for the rule "the output must look like
the mockup" for the rest.

## Decision

1. **Content header.** After the 1/4/9/16 switch come three 30 px icon buttons:
   - **Eco leaf**: outlined when Eco is off, filled on a tinted square when on, so the state
     does not rest on colour alone. It flips the saved `[performance] eco` value, the same one
     Settings -> Advanced and the title-bar badge use. Screen readers hear a check box named
     "Eco mode", checked or not; the tooltip says what a click does.
   - **Refresh** reconnects the cameras on the current page whose tile offers Retry (failed or
     closed). With none it is disabled and leaves the Tab order.
   - **Fullscreen** opens the selected camera's tile (or the first filled one) and closes
     fullscreen when it is open.
2. **Shortcuts.** Ctrl+E flips Eco and Ctrl+K opens the camera list and puts the focus in its
   search. Both are quiet while a dialog is open or a text field has the keyboard, so typing
   stays typing. The gamepad gets no Eco binding. The right stick press was never bound to
   anything and stays unbound, so a stray press while zooming cannot change the stream quality.
   (Commit ae819ba says it removed a right-stick Eco binding; no such binding ever existed.)
3. **Rail and list.** The rail opens with a 34 px house mark (radius 9), which is decoration and
   not a Tab stop. The list has a "Your home" title, a `Ctrl K` key cap in the search and a
   full-width **Add camera** button under a line at the bottom, as in the mockup's `.sf` footer.
   That button is the mockup's cream secondary button (`.btn.sec`), not the accent.
   *(Update: ADR-0058 adds provider buttons to the rail, a provider filter above the list and a
   Card view for the camera rows. The 0.5.14 bridge rows under the cameras are gone.)*
4. **Camera groups.** Each camera has an optional `group` in `config.toml` (an empty value is
   not written). The list shows ungrouped cameras first, then one header per group in name
   order, in capitals with the count right after the name, as in the mockup's "TRONG NHÀ 4". A
   header is one Tab stop that folds and opens with a click, Enter or Space and announces
   "Group {name}, {n} cameras, expanded/collapsed". A search opens every group and counts only
   the matches. A row's right-click menu, or Shift+F10 on a focused row, offers **Set group…**:
   a small dialog with a text field, the existing groups to pick from, and a note that an empty
   name removes the group. With no groups at all the list stays flat, as before.
   Rows carry no LAN/Cloud chip, as in the mockup; the source is in the row's tooltip. A row's
   state comes from the same place as its tile (the live session first, then the last known
   view), so the list never says offline while the tile says connecting.
5. **Icon and label buttons.** `theme::icon_label_button` draws an icon before a label in two
   tones: **Cream** (the panel's raised fill, a hairline, body text; hover darkens) and
   **OnDark** (white on dark glass, for buttons over video). It is a new function beside
   `button_with_palette`, so the dialogs' text buttons do not change.
6. **Tile states.** Failed, offline and waking tiles show a state circle of 40 px with a 22 px
   icon (26/15 px on small tiles). States with a danger tone (failed) use the danger fill; the
   others use a dark glass fill. Connecting and reconnecting tiles keep a bare spinner, as the
   mockup's connecting tile does. A waking camera shows a moon and an **indeterminate** bar
   (60 % wide, at most 200 px, 4 px high, a 1.6 s sweep). The state card has a slot for the
   reconnect attempt ("Lần thử {n}") under the detail, hidden on small tiles; it is empty today
   (see below).
7. **Selection and alarm.** The alarm border is 3 px, inside the tile, coloured by event kind,
   with the tile's radius 12 as in the mockup. When a selected tile also has an alarm, the 2 px
   selection ring moves 3 px inward so both stay visible. A selected tile alone keeps its 3 px
   ring.
8. **Fullscreen view** (mockup `#screen=full`). Fullscreen hides the rail, the camera list and
   the page header and drops the content margin, so the view fills the window under the title
   bar. It splits that area in three: a 52 px top bar (Back to grid, the camera's name, state and REC chips, a clock and the
   exit button), the tile, and a bottom strip with a tool bar (snapshot, record, talk, speaker,
   playback, preset schedule, each only when the camera supports it) on the left and a
   filmstrip of the page's other cameras (128×72, name and state dot) on the right, centred in
   the strip like the tool bar. A thumbnail
   click switches the fullscreen camera. The bars fade out after 3 s without pointer movement
   or key presses and come back with them; Esc, Back to grid and the exit button return to the
   grid; they keep their space while hidden, so the picture
   does not change size and the stream choice stays put. `layout.toml` remembers the open
   fullscreen slot as `fullscreen = [page, tile]`.

## Where the code does not follow the mockup

- **Hover actions stay at the top right.** The mockup puts them on a strip at the bottom of the
  tile. That strip would cover the PTZ pad and the push-to-talk button, which ADR-0033 keeps
  reachable for PTZ safety (a stop must always be one click away). The fullscreen tile keeps its
  own hover actions and PTZ pad too. Unchanged from ADR-0033.
- **No battery percentage, attempt count or real waking progress.** The bridges and providers
  report none of these today, so the list rows show no battery, the waking bar is
  indeterminate and the attempt slot stays empty. Inventing numbers would mislead. When a
  provider reports them, the tile and list only need the value filled in.
- **The filmstrip shows each camera's last decoded frame,** not a live thumbnail stream, and a
  video icon when there is none yet. Opening a second stream per thumbnail would cost bandwidth
  and CPU on every camera on the page, against Eco mode (ADR-0034).
- **No fps chip.** The top bar shows the state, resolution and REC chips; the stream does not
  report a steady frame rate to show.
- **Retry on the failed card stays a text button** in this lane. `icon_label_button` exists for
  it; switching the card's Retry belongs to the streams lane, which owns that action.
- **Grid gap stays 12 px** (ADR-0033).

## Consequences

- The ADR-0033 gaps for the Ctrl+K hint, the header refresh and fullscreen icons, list groups
  and the alarm outline are closed.
- Eco can be flipped from the header leaf, Ctrl+E, the title-bar badge and Settings. They all
  write the same setting, so they cannot disagree. No gamepad button is bound to it.
- `config.toml` gains an optional `group` per camera and `layout.toml` an optional
  `fullscreen`. Older files without them load as before (no groups, grid view).
- Battery, attempt count and waking progress wait on the providers; their slots are in place.
- Headless tests pin the Tab order of the header (layouts, Eco, refresh when useful,
  fullscreen), the shortcuts, the refresh targets, the footer layout, the list group order,
  folding and search, the group dialog, the cream and on-dark button colours, the attempt slot,
  the outline rules and the fullscreen bars, filmstrip and hide timer.

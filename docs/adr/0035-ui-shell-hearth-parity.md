# ADR-0035: UI shell parity with the Hearth mockup

- Status: accepted
- Date: 2026-12-04
- Builds on: ADR-0033 (Hearth redesign), ADR-0034 (Eco mode)

## Context

ADR-0033 moved the main window to the Hearth look (`docs/design/redesign/a-hearth.html`) and
listed what it left open: the Ctrl+K hint in the list, the refresh and fullscreen icons in the
content header, list groups and the alarm outline. An audit of the running app against the
mockup in light and dark, Vietnamese and English (`audit.md` next to the screenshots, outside
the repo) found a few more gaps: no house mark at the top of the rail, no list title, the
Add camera action hidden among the footer links, and plain text for the waking, connecting and
failed tiles where the mockup draws a state circle and, for waking, a progress bar. The owner
also asked for a one-click Eco switch in the header.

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
   search. Both are quiet while a dialog is open. On a gamepad, pressing the right stick is
   bound to Eco by default (it can be remapped like every other button).
3. **Rail and list.** The rail opens with a 34 px house mark (radius 9), which is decoration and
   not a Tab stop. The list has a "Your home" title, a `Ctrl K` key cap in the search and a
   full-width **Add camera** button under a line at the bottom, as in the mockup's `.sf` footer.
4. **Tile states.** Failed, offline and waking tiles show a state circle of 40 px with a 22 px
   icon (26/15 px on small tiles). States with a danger tone (failed) use the danger fill; the
   others use a dark glass fill. Connecting and reconnecting tiles keep a bare spinner, as the
   mockup's connecting tile does. A waking camera shows a moon and an **indeterminate** bar
   (60 % wide, at most 200 px, 4 px high, a 1.6 s sweep).
5. **Selection and alarm.** The alarm border stays where it is drawn today
   (`detect_overlay::paint_alarm`: 3 px, inside the tile, radius 4, coloured by event kind). When a
   selected tile also has an alarm, the 2 px selection ring moves 3 px inward so both stay
   visible. A selected tile alone keeps its 3 px ring.

## Where the code does not follow the mockup

- **Hover actions stay at the top right.** The mockup puts them on a strip at the bottom of the
  tile. That strip would cover the PTZ pad and the push-to-talk button, which ADR-0033 keeps
  reachable for PTZ safety (a stop must always be one click away). Unchanged from ADR-0033.
- **No battery percentage, attempt counter or real waking progress.** The providers report
  none of these, so the waking bar is indeterminate and the failed card shows no "attempt 3
  of 5". Inventing numbers would mislead.
- **No list groups.** Cameras have no room or group field. Adding one is a data model change,
  not a shell change.
- **Retry stays a text button.** `theme::button_with_palette` draws text only; an icon variant
  would touch every dialog's buttons, which this lane does not own.
- **The alarm border keeps radius 4, not the tile's 12.** It is drawn by the detection overlay,
  which this lane does not own, and it already meets the 3 px width.
- **Grid gap stays 12 px** (ADR-0033).

## Consequences

- The ADR-0033 gaps for the Ctrl+K hint, the header refresh and fullscreen icons, and the
  selection ring against the alarm outline are closed. List groups remain open and need a data
  model decision from the owner.
- There are now three ways to flip Eco (header leaf, Ctrl+E, gamepad right stick), plus the
  title-bar badge and Settings. They all write the same setting, so they cannot disagree.
- The right stick press was unbound before; owners who want it for something else can remap it.
- Headless tests pin the Tab order of the header (layouts, Eco, refresh when useful,
  fullscreen), the shortcuts, the refresh targets, the footer layout and the outline rules.

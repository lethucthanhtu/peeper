# ADR-0033: Hearth Redesign of the Main Screen (Slice 1)

- **Status:** Accepted
- **Date:** 2026-12-04
- **Superseded in part by:** ADR-0058 (rail providers and the camera list)

## Context

The owner approved direction "A. Hearth" from the three mockups in `docs/design/redesign/`
(`a-hearth.html` with its screenshots; `b-control-room.html` and `c-porch.html` were not
chosen). Hearth is warm and rounded: a narrow icon rail, a camera list, a content header above
a grid of 12 px tiles with state chips, and actions that appear on hover. The redesign is too
large for one change, so it ships in slices that each leave a working app. ADR-0031 (accent
colour) already moved every colour into theme tokens, which this slice builds on.

Constraints that stay: idle repaint is zero, Tab order equals visual order, every string goes
through the typed i18n catalogue (ADR-0014, Vietnamese first), text and state colours meet WCAG
AA in both themes, and `ui/*.rs` outside `theme.rs` has no colour literals.

## Decision

Slice 1 restyles and re-lays out the main screen only. Dialogs and Settings keep their layout.

1. **Tokens.** `theme.rs` gets the Hearth surfaces, the state colours (live, connecting, waking,
   failed, alarm, offline, paused), the soft accent fill and the 12 px tile radius, for light
   and dark. Tests pin the values to the mockup and check contrast of text and state colours on
   the app and tile surfaces in both palettes.
2. **Shell.** New `ui/shell.rs` draws the left rail (grid, notifications, schedule, add camera,
   then settings and about at the bottom), the camera list (search, one row per camera, quiet
   footer actions) and the content header (title, grid summary, page buttons, the 1/4/9/16
   layout switch). `draw()` in `ui/mod.rs` only wires the panels together.
   *(Update: ADR-0058 puts one button per provider in the rail, adds a provider filter to the
   list and gives the list a Card view next to the row view.)*
3. **Moved controls.** The layout switch and the page buttons moved from the title bar to the
   content header. Import, Bridges and the defence-mode toggle moved from the title bar to the
   list footer. Snapshot, record and playback stay in the title bar and act on the selected
   camera. The rail grid button means "back to the grid" (it closes playback or leaves
   fullscreen); the rail calendar opens the preset schedule of the playback, selected or first
   camera and is not a Tab stop when there is no camera.
4. **Tiles.** A tile has a rounded picture, a header with chips (REC with elapsed time,
   resolution, source, state), a 3 px accent ring when selected and an extra line when focused.
   The state is never colour only: dot, icon and word, and on a narrow tile the word moves to
   the tooltip. The action buttons sit on a pill at the top right, fade in over 120 ms on hover
   or focus while the chips fade out, stay while focus is inside them or the More menu is open,
   and are laid out left to right so Tab follows the picture. The fade is driven by the grid
   frame and requests repaints only while it moves.
5. **Not touched.** Detection boxes belong to the detection work (`detect/*` and
   `ui/detect_overlay.rs`); the alarm outline and badge stay as that code draws them.

## Later slices

Each of these keeps working on the old layout until its slice lands:

- Notification centre as cards with a lightbox for the alarm picture.
- Settings as sections with a side list instead of one long page.
- Add camera as big cards (LAN, cloud account) instead of the current dialog.
- Preset schedule editor in the Hearth style.
- Update dialog.
- Playback timeline.

## Consequences

- Where the mockup and the code disagree the code won: the grid gap is 12 px (the brief), not 6
  px (`a.css`); hover actions stay at the top right because the mockup's bottom footer would
  cover the PTZ pad and the push-to-talk button.
- Not done yet: group headers and the Ctrl+K hint in the list (there is no group data), the
  refresh and fullscreen icons in the content header, and the alarm outline at 3 px with radius
  4 (owned by the detection code).
- The state chip can show Alarm whenever detection is on and a recent alarm exists, because the
  detection mode of a camera is private to the detection code.
- Add camera is reachable from both the rail and the list.
- The headless tests drive real Tab, Enter and pointer events through the shell widgets, so a
  change in widget order or an unexpected repaint request fails a test.

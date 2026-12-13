---
name: Peeper
description: Beeper for cameras. A calm, lightweight, video-first desktop camera viewer built with egui.
colors:
  bg-app: "#141517"
  bg-panel: "#1C1E21"
  bg-raised: "#25282C"
  bg-card: "#2A2D32"
  bg-tile: "#090A0C"
  bg-hover: "#2E3238"
  bg-active: "#383D44"
  border: "#2F3338"
  border-strong: "#7E8590"
  text: "#ECEAE6"
  text-muted: "#B4B1AA"
  text-faint: "#9C998F"
  accent: "#5B9BFF"
  accent-fill: "#2868D6"
  accent-soft: "#263245"
  success: "#3DD68C"
  eco: "#3DD68C"
  eco-soft: "#213B32"
  warning: "#F5B544"
  danger: "#F27B7B"
  danger-fill: "#B82A2E"
  info: "#5B9BFF"
  light-bg-app: "#F6F3EE"
  light-bg-panel: "#FFFFFF"
  light-text: "#1F1D1A"
  light-accent: "#1A5FCC"
  light-success: "#0E6844"
  light-eco: "#0E6844"
  light-eco-soft: "#E2EDE9"
  light-warning: "#865000"
  light-danger: "#AE2A2A"
typography:
  family: "Segoe UI"
  display: { size: 26, line: 32, weight: 600 }
  heading: { size: 20, line: 26, weight: 600 }
  title: { size: 16, line: 22, weight: 600 }
  body: { size: 14, line: 20, weight: 400 }
  body-sm: { size: 12.5, line: 18, weight: 400 }
  caption: { size: 11.5, line: 16, weight: 400 }
  mono: { size: 12, line: 16 }
rounded:
  md: 6
  control: 10
  tile: 12
  card: 16
  popup: 16
  toast: 16
  pill: 9999
spacing:
  xxs: 2
  xs: 4
  s6: 6
  sm: 8
  s10: 10
  md: 12
  s14: 14
  lg: 16
  s20: 20
  xl: 24
components:
  button: { height: 34, min-width: 76, radius: 10, padding-x: 14, weight: 600, primary-fill: "accent-fill" }
  icon-button: { size: 30, tile-size: 26, radius: 6, glyph-stroke: 1.5, hover: "bg-hover" }
  tile-action-bar: { button: 26, gap: 2, inset: 3, corner-inset: 8, radius: 10, fill: "black/176", fade: "120ms" }
  tile-caption: { height: 30, name-halo: "black/200", hover-fade: "black/140 to 0", strip: "none" }
  menu: { radius: 16, padding: 10, width: 264, item-height: 32, item-icon: 16, item-inset: 8, item-radius: 6, fill: "bg-raised" }
  toast: { width: 360, min-height: 44, radius: 16, padding: "12 10", glyph: 16, align: "center" }
  settings-group: { radius: 16, fill: "bg-card", padding: "16 6", row-min-height: 30, gap: 12 }
  toggle: { width: 40, height: 22, knob: 16, inset: 3, motion: "120ms" }
  dialog: { header: 52, footer: 58, max-height: "85%", radius: 16 }
  rail-provider: { button: 44, mark: 26, mark-radius: 6, radius: 10, active-fill: "accent-soft", active-bar: "3x22 accent", badge-ring: 6, alert-pill: "danger-fill" }
  view-toggle: { size: 26, glyph: 16, gap: 2, radius: 10, active-fill: "accent-soft" }
  camera-card: { preview: "16:9", caption: 40, radius: 6, selected: "accent-soft + 1.5 accent stroke", preview-fill: "bg-tile", chip-fill: "scrim-soft" }
---

# Peeper design system

The full guideline, with light-mode values, every token, component specs, do/don't tables, the
reviewer checklist and the open inconsistencies, is in
**[docs/design/ui-dna.md](docs/design/ui-dna.md)**. Values come from
`src/camdeck-app/src/ui/theme.rs`, and when the two disagree, the code wins.

## Overview

Peeper is "Beeper for cameras": a sidebar, a 44 px toolbar and a grid of live tiles. It is
**lightweight** (zero idle repaint, no looping animation), **video first** (near-black tiles in
both themes, chrome only on hover), **calm** (muted neutrals, one accent, no capitals or
exclamation marks), and **Beeper-like** (soft 16 px cards and popups, pill chips).

**The Idle Rule.** If nothing changes, nothing repaints. The only motion is a 0.12 s fade.
The one exception is the camera list in Card view. While the cards are on screen it asks for one
repaint every 3 s, so a newer alarm or preset picture can show up. It starts no stream and has
no animation. List view and a folded sidebar stay idle.

## Colors

Dark is the default. Light mode is warm cream paper (`#F6F3EE`), not cool grey. There is one
user-selectable accent: Blue by default, or one of 7 other presets, each derived with WCAG
guarantees. The status colours are `success`, `warning`, `danger` and `info`. Green `success` is
the one semantic green: live, saved and **eco**. The palette fields `eco` (equal to `success`)
and `eco_soft` (the tint behind the Eco leaf) name it, and a custom accent never changes them.
Detection colours (person, vehicle, animal, motion) and brand Porch Amber never stand for status.

**The Not-Colour-Alone Rule.** Every status pairs its colour with an icon or a word.

**The Contrast Rule.** Text is at least 4.5:1 and UI parts at least 3:1, and tests in
`theme.rs` enforce it. Never use `accent_fill` as a text colour.

## Typography

Segoe UI only, at six sizes: 26, 20, 16, 14, 12.5 and 11.5, plus 12 mono. Weights are regular
and Semibold 600. No uppercase and no letter spacing. Single-line text truncates with an ellipsis
and shows the full text in a tooltip.

## Layout

Spacing uses a 2/4/6/8/10/12/14/16/20/24 scale. The toolbar is 44 high, the sidebar 232 wide
and the settings navigation 216 wide. The rail is 64 wide with 44 px buttons. Tiles are 6 px apart. Dialogs have a 52 px header, a
scrolling body and a 58 px sticky footer, and are capped at 85% of the viewport height.

## Elevation & Depth

Cards and panels are flat and separated by 1 px hairlines. Menus and toasts get E1 (offset 0,6,
blur 18). Dialogs are OS windows with the OS shadow, and the main window behind a modal gets a
translucent scrim while video keeps playing.

## Shapes

Radii are 6 (items, icon buttons, keycaps), 10 (buttons, inputs, the tile action pill), 12
(tiles), 16 (cards, menus, toasts, windows) and pill (chips, toggles). An inner corner uses the
outer radius minus the inset.

**The Inset Rule.** Controls on video sit on a dark scrim pill with inset padding, never flush.

## Components

- **Camera tile:** the picture is clipped to the 12 px rounded tile. There is no caption strip:
  the name sits on the raw picture with a 1 px black halo, and a soft top fade appears on hover
  only. A live tile shows a green dot by the name; other states show a chip with an icon and a
  word.
  - Hover bar: 26 px buttons, 2 px gap, 3 px inset, on a black α176 pill with radius 10, set
    8 px in from the top right corner. Its order is Snapshot, Record, Playback, Mic (when the
    camera supports it), pinned actions, More, Fullscreen, Close.
  - Pins use the same 26 px button, 2 px gap and 3 px inset as fixed buttons. When a tile is too
    small, pins drop first and remain in **More**; fixed buttons never drop. Right-click a pinned
    button to unpin it. A pinned quick control is filled when on and exposes that as a toggle
    state. Only the pinned speaker takes the scroll wheel (volume); the rest of the bar and pinch
    still zoom. The focus view's hover bar leaves out the speaker and preset schedule pins, which
    its tool bar already has.
  - Focus and selection rings are drawn inside the tile.
  - Zoom pill and Sharp chip: a zoomed tile shows its zoom level (for example 2.0x) on a scrim
    pill at the top right. Click the pill to reset the zoom; right-click it for **Reset zoom** and
    a **Sharper zoom** check item. With Sharper zoom on Auto a 20 px `scrim-soft` chip sits
    `space::XS` under the pill, right-aligned to it: a 6 px dot (`accent` while sharpening,
    `warning` on a fallback) and a caption word ("Sharp", "Sharp: decode only" or "Sharp
    unavailable"). The chip is a button; a click turns Sharper zoom off. The tile's name keeps
    clear of the pill and the chip.
- **Rail provider button:** one 44 px button per camera source (LAN / ONVIF, then each enabled
  bridge), under **All cameras**. A 26 px mark on a `bg-hover` square holds a video icon or the
  bridge's first letter. A status badge sits on the mark's bottom-right corner on a 6 px rail
  ring. Its colour and shape both say the status: dot (connected), ring (connecting), "!" disc
  (error, not installed) or dash disc (signed out, disabled, not playing). An unread-alarm count
  pill (`danger-fill`) sits at the top right. The active filter shows an `accent-soft` fill and a
  3x22 `accent` bar on the left edge. Click filters the camera list; right-click opens Reconnect,
  Open settings and Sign out (which asks first).
- **View toggles and camera card:** two 26 px icon buttons in the list header switch between List
  and Card view. A card is as wide as the list and `width * 9 / 16 + 40` high, with a 6 px
  radius. It has a 16:9 preview on the dark `bg-tile` in both themes, a source chip on the
  preview's top left (`scrim-soft`, light text), then a status dot, the name and the state word.
  A selected card has an `accent-soft` fill and a 1.5 px `accent` outline; hover uses `bg-hover`.
  The preview is a playing tile's newest frame, else a still Peeper already holds, else a camera
  icon. It never opens a stream.
- **Menu:** container with radius 16 and padding 10 (radius minus the 6 px row radius). Actions
  are full-width 32 px rows (`menu::action`: 16 px glyph 8 px in + label + hover fill), split by
  separators with 8 px around them, never shaped like text inputs. Headings, switches and
  sliders sit 8 px in (`menu::inset`) so they line up with the action icons. The **Pin to the
  hover bar** rows are full-width menu rows with a trailing pin icon: filled and text-coloured
  when pinned, muted when not.
- **Toast:** bottom centre, 360 wide, radius 16.
  - The 16 px glyph is centred on the text, one line or two.
  - Warnings and errors stay until dismissed and carry a 4 px strip.
- **Settings:** 16 px radius cards, label on the left and control on the right, divided rows,
  40×22 toggles.
  - **Decoding:** a segmented `Auto | GPU | CPU`, a GPU picker row only with two or more GPUs and
    not in CPU mode, and a small muted status line under it ("Now: GPU (...) on all 4 cameras").
    The line turns `warning` only when GPU was chosen and a camera fell back, and says why.
- **Remap:** keycaps (`kbd_cap`) are display only. A shortcut row swaps its keycaps for a dashed
  accent capture cell ("Press a key...") while it listens. A key already in use opens an inline
  conflict row: a warning glyph, colour and word, what the other action becomes, a Primary "Use
  {key} here" and Cancel. Esc cancels it and never closes the dialog. Reset all asks in place.
  Gamepad binding still swaps actions, so no button ever has two.
- **Dialog:** one Primary, on the right in the sticky footer. Enter runs it and Esc closes the
  dialog.
- **Preset picker views:** both the tile **Presets** popup and the **Preset schedule** row picker
  share the 26 px `view-toggle` header pattern to switch between **Preset cards** (default),
  **Preset list**, and **Preset table** (with horizontal scroll in narrow popups and AccessKit grid
  semantics). See [ui-dna.md §3.11](docs/design/ui-dna.md#311-ptz-preset-picker-views-uiptzrs-uipreset_schedulers-adr-0056--adr-0059).
- **Map screen:** one screen, always reachable from the sidebar **Map** button and **Settings >
  Areas**: one canvas with the zone strip, the **Build map from cameras** panel before a build and
  the built map with areas as named zones after it. Each placed camera carries a facing arrow in the accent colour:
  solid when known, dashed and faded when guessed, a "?" with a grey cone when unknown. See
  [ui-dna.md §3.10](docs/design/ui-dna.md#310-map-screen-uimap-adr-0060-addendum-adr-0070).
- **Camera moves by itself (panorama scan):** an entry row in the Presets popup (disabled with a
  hint while another camera is busy), an approve-before-start modal whose Primary stays off until
  the session is approved, and a top-centre in-tile banner with **Stop scan** that is a polite live
  region and shows even with the controls hidden. See
  [ui-dna.md §3.12](docs/design/ui-dna.md#312-ptz-panorama-scan-uiptzscanrs-uiptzscan_dialogrs-adr-0046).

**The Focus Rule.** Every focusable widget shows a 2 px accent ring inside its own shape, and Tab
order follows the visual order.

## Do's and Don'ts

- **Do** take every value from `theme.rs` tokens. **Don't** add colour or size literals.
- **Do** test dark, light and a non-blue accent. **Don't** hard-code the blue.
- **Do** give every widget an AccessKit role and name, and give icon buttons a tooltip.
  **Don't** ship an icon button without a tooltip.
- **Do** keep chrome off the video until hover or focus. **Don't** animate REC or add
  spinners.
- **Do** record any new code-versus-docs gap under "Open inconsistencies" in ui-dna.md.

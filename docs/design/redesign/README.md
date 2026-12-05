# Peeper redesign: three directions

Decision material. Open `index.html` (side-by-side previews) or any direction file directly. The owner picks one, then it gets built in egui.

| File | Direction | Default theme / accent |
|---|---|---|
| `a-hearth.html` | A. Hearth: calm, neutral, Beeper-like, one accent | light / blue |
| `b-control-room.html` | B. Control Room: dark-first, dense, operator tooling | dark / teal |
| `c-porch.html` | C. Porch: bold, friendly, photo-first, no permanent sidebar | light / coral |

Each file is standalone (inline CSS and SVG, no network, placeholder scenes only, never real camera images). Controls on the top bar: 13 screens, Light/Dark, VI/EN, six accents. The state lives in the URL hash, for example `a-hearth.html#screen=schedule&theme=dark&accent=violet&lang=en`.

Screens in every file: main grid, hover controls + PTZ, tile states (live, connecting, waking, failed, detection boxes, alarm), fullscreen, Notification Center (picture cards), picture lightbox, playback timeline, add camera (3 steps), settings (Appearance with accent picker, Storage, Notifications, Gamepad, Local detection, Start-up and updates, Advanced), preset schedule editor (new), About, Update (with download state), mobile (grid, single camera, notifications).

Product context was inferred from the brief and the repo docs (`docs/design/*`). `PRODUCT.md` and `DESIGN.md` do not exist and there was no way to ask, so no init was run.

## What changes for every direction (the shared UX decisions)

1. Accent colour. Today there is none; every direction has one accent with six choices (blue, teal, violet, coral, amber, rose). Accent marks: the selected tile, the primary button, switches, active tab, focus ring, timeline fill. Never video chrome, never status.
2. State is never colour only. Live, connecting, waking, failed and alarm each have an icon, a word and a dot. This matters most for amber (looks like the warning colour) and coral (looks like the danger red).
3. Notification pictures. The picture opens the lightbox, the rest of the card opens playback (two buttons also exist for keyboard and gamepad). Lightbox: Esc closes, arrows go to the previous or next picture.
4. Waking is a first-class tile state for battery cameras (moon icon, progress bar, "5 to 10 s", battery percent), so a slow wake no longer looks like a failure.
5. Preset schedule (new): per camera, rows of time, preset and weekdays, a row enable switch, a 24 h strip showing which preset the camera holds, an overlap warning, "run now" per row. A manual PTZ move holds the camera where the user put it until its next scheduled transition (stated in the editor; owner decision 2026-12-05).
6. Update dialog: release notes first, one primary action, SHA-256 verification notice, a progress state.
7. Vietnamese first. All strings were laid out in Vietnamese with diacritics and checked in English. Rows wrap or ellipsise; nothing relies on short labels.

## Accent contrast (WCAG 2.2 AA, `node build/contrast-check.js --table`)

492 pairs checked (every accent in both themes, on every neutral surface of the three directions, fill, text, on-colour, soft tint), 0 failed.

| accent | light fill | on | ratio | light text | dark fill+text | on | ratio |
|---|---|---|---|---|---|---|---|
| blue | #3570DE | #FFFFFF | 4.64 | #1D52B4 | #9AB8EF | #0B0D10 | 9.71 |
| teal | #0E817B | #FFFFFF | 4.72 | #0B605C | #16CAC1 | #0B0D10 | 9.50 |
| violet | #7C49D4 | #FFFFFF | 5.58 | #6A30CF | #C4ACEC | #0B0D10 | 9.69 |
| coral | #EC7B65 | #0B0D10 | 7.03 | #A32C14 | #F2A292 | #0B0D10 | 9.60 |
| amber | #FFA852 | #0B0D10 | 10.17 | #8A4500 | #F8A34F | #0B0D10 | 9.58 |
| rose | #DA2B71 | #FFFFFF | 4.60 | #A51D53 | #EEA0BF | #0B0D10 | 9.65 |

Roles: `--acc` (fill), `--acc-on` (text on fill), `--acc-t` (accent used as text or icon on a surface), `--acc-soft` (12 % light, 16 % dark tint for selected rows and chips). In light themes fill and text differ; in dark themes one colour does both with ink on top. Status colours (`ok` `warn` `bad` `off`) are checked against all surfaces too.

State colours, shared:

| role | light | dark |
|---|---|---|
| ok / live | #0E6844 | #3DD68C |
| warn / waking / low battery | #865000 | #F5B544 |
| bad / failed / alarm | #AE2A2A | #F27B7B |
| off / idle | #515C6B | #9AA3B1 |

Detection boxes on video use fixed on-video colours (person #FFD25A, vehicle #7FD1FF, alarm #FF5A5A) with a dark-ink label, so they read on any scene and in both themes.

## Shared type, spacing, elevation rules

- Font: system stack (Segoe UI, system-ui) for UI, Cascadia Mono / Consolas for time stamps and telemetry. Nothing to bundle. Optional: bundle Nunito (about 100 KB) for the wordmark only, if the owner wants a friendlier logo in C.
- Spacing: 4 px base unit (4, 8, 12, 16, 24). Tile gap: A 12, B 2, C 10. Touch targets are at least 40 px on mobile, 30 px on desktop pointer UI (B is the exception for dense rows, 30 px, which still meets WCAG 2.2 target size 24 px).
- Elevation: three levels only. Flat (surface + 1 px line), raised (selected / hover = tint), floating (popups, dock) = one soft shadow. No blur, no backdrop filter, no glow.
- Motion: 120 ms fade on hover controls, switch slide, spinner. Reduced motion stops the spinner. In egui each of these needs `ctx.request_repaint()` while animating (or `animate_bool`).

---

## A. Hearth (calm, neutral, Beeper-like)

Rationale. The camera is the content, so the app gets out of the way: warm off-white canvas, white list panel, one accent used sparingly. Familiar messenger layout (rail, list, content) lowers the learning cost for non-technical users and for family members who only open the app to look. Safest choice, closest to the current app, easiest to build.

Shell: 64 px rail (grid, notifications with badge, schedule, add, settings, about) + 260 px camera list (search, groups with counts, status line per camera, unread badge) + content. Popups are centred modals; notifications are a right-docked window of cards.

Tokens (light / dark): bg #F6F3EE / #141517; surface 1 #FFFFFF / #1C1E21; surface 2 #EFEBE4 / #25282C; surface 3 #E5E0D6 / #2E3238; line #E2DDD3 / #2F3338; strong line #837C70 / #7E8590; text #1F1D1A / #ECEAE6; text 2 #58534A / #B4B1AA; text 3 #665F55 / #9C998F.
Type scale (px): 11.5, 12.5, 14, 16, 20, 26. Radii: control 6, field/button 10, popup 16, tile 12, window 14. Elevation: popup shadow `0 14px 44px rgba(20,18,14,.26)`.

Components: rail button with badge, camera list item (thumbnail-free, status dot + text), group header, search field with Ctrl K hint, grid layout switch (1/4/9/16), tile (header with name, REC and resolution chips, hover footer), PTZ overlay, notification card with picture, filter chips, settings sidebar + rows, switch, segmented control, slider, swatch picker, modal, lightbox, timeline, stepper, toast-free confirmation inline.

UX changes vs today: persistent list with live status instead of a hidden panel; one accent ring for the selected tile; notifications become cards with a picture and two clear targets; settings split into seven sections with a live accent preview; schedule editor reachable from the rail.

egui feasibility:
- Rail, list, grid: `SidePanel` + `CentralPanel`, painter-drawn tiles. Easy.
- Tile hover footer with 120 ms fade: `ui.ctx().animate_bool`; easy.
- Notification window: `show_viewport_immediate` popup or `egui::Window` fallback anchored right; cards are custom `Frame`s; the picture is an `egui::Image` with a clickable `Response`, the rest a second sense region. Easy.
- Segmented controls, switches, swatches: custom widgets (about 30 lines each) or `selectable_value`. Easy.
- Timeline: custom painter, drag with `Sense::click_and_drag`. Medium.
- Day strip in schedule: painter rects with a hatch pattern; hatching is drawn as line segments (clip rect). Medium.
- Warm neutrals and 12 % tint: plain `Color32` maths; precompute, no `color-mix` in egui.

## B. Control Room (dark-first, operator tooling)

Rationale. For people who run 9 to 16 cameras all day (home lab, shop, small office). Maximum video, minimum padding (2 px gaps), everything addressable: a toolbar, a device tree, an inspector with PTZ and telemetry, a status bar with bandwidth, disk, CPU and version. Dark first because it is watched in a dim room and dark chrome makes video read as the brightest thing on screen. Most distinct from today, highest information density, highest build effort.

Shell: 44 px toolbar (tabs, layout switch, search, clock, add, settings) + 236 px device tree (filter chips with counts, groups, row = status dot, thumbnail, name, state) + grid + 264 px inspector (selected camera preview, PTZ pad, presets, stats grid, actions) + 26 px status bar. PTZ lives in the inspector so tiles stay clean. Notifications are master/detail (list left, big picture right).

Tokens (light / dark): bg #E9EDF2 / #090B0E; surface 1 #FFFFFF / #0F1318; surface 2 #F1F4F8 / #161B22; surface 3 #E3E8EE / #1E252E; line #D3DAE3 / #232B35; strong line #78828F / #718090; text #10151B / #E7ECF2; text 2 #414B58 / #A6B0BE; text 3 #556070 / #8893A3.
Type scale (px): 10.5, 12, 13, 14.5, 17, 22; tabular numerals and a mono face for clocks, bitrate, disk. Radii: 3, 5, 8 (popup), tile 3, window 8. Elevation: popup `0 12px 34px rgba(0,0,0,.62)`, otherwise 1 px lines only.

Components: toolbar tab with underline, device tree row, filter chip with count, inspector sections, PTZ pad (112 px), stats definition grid, status bar cells, master/detail notification list, dense form rows, tabs-left settings dialog.

UX changes vs today: PTZ moves out of the tile into a docked inspector (no covering the video, bigger hit targets, gamepad focus lands there); health numbers always visible; keyboard-first (search focus, tree navigation); notification triage is one screen (list + picture + actions).

egui feasibility:
- Docked panels: `TopBottomPanel` x2, `SidePanel` x2. Native fit; this is egui's strongest layout.
- Device tree: `CollapsingHeader` + custom rows. Easy.
- Inspector with scroll-less fixed layout: needs min window size (about 1100 px wide) or it should collapse the inspector below that. Decision for the build.
- 2 px gaps and square tiles: trivial.
- Mono telemetry: bundle nothing, use `FontFamily::Monospace`; tabular figures are fine in egui's default mono.
- Status bar live numbers: continuous repaint is not needed; repaint at 1 Hz.
- Master/detail notifications: two child `ui`s in a `Window`. Easy.
- Dense rows below 30 px are a gamepad/touch problem; B is desktop-first and should not ship to mobile as is (the mobile screen uses a simpler layout).

## C. Porch (bold, friendly, photo-first)

Rationale. Make the app feel like a home photo feed, not a security console. No permanent sidebar: the grid owns the window and the camera list is a drawer opened from a floating pill dock. Large radii (22 px tiles, pill buttons), warm cream and coral, big touch targets (48 px dock buttons), notifications as a two-column photo feed where the picture is the hero. Best for families and for the Android/iOS version, because the same layout works on a phone. Highest risk: floating dock overlaps the grid and costs 96 px of height; less dense.

Shell: 72 px top bar (wordmark, greeting with status sentence "6 cameras watching, 1 person detected", bell) + optional 280 px drawer + grid + floating dock (Camera list, layout 1/4/9/16, Playback, Schedule, Add, Settings). Popups are large rounded cards. Notifications are a 2-column photo feed grouped by day.

Tokens (light / dark): bg #FBF6EE / #1A1613; surface 1 #FFFFFF / #241F1A; surface 2 #F4ECDF / #2E2823; surface 3 #EBE1D0 / #39322B; line #E8DECE / #3B342D; strong line #8A7F70 / #8C8275; text #241E17 / #F4EDE3; text 2 #574D40 / #C2B8A9; text 3 #675C4D / #A59B8C.
Type scale (px): 12, 13.5, 15, 17, 22, 30 (largest of the three). Radii: 8, 12, 24 (popup), tile 20, window 22; buttons are full pills. Elevation: popup `0 22px 54px rgba(36,28,20,.3)`; the dock reuses the same shadow so it reads as floating.

Components: floating dock, drawer, greeting header, pill buttons, large choice cards (add flow), photo-feed card, bell with badge, pill segmented control, 48 px controls.

UX changes vs today: sentence-style status instead of counters; list is on demand so video gets full width; notifications look like a photo library; add-camera uses four large choice cards (find on network, manual RTSP, vendor bridge, import); phone layout is the same design scaled, not a separate product.

egui feasibility:
- Floating dock: `egui::Area` anchored bottom centre with a pill `Frame` (`Rounding::same(99)`); easy. Needs the grid to reserve bottom padding (done in the mock).
- Big radii: native `CornerRadius`. Cards and tiles clip children with `painter.with_clip_rect`; video texture rounding needs a rounded `Mesh` or a masked `Image` (egui `Image::corner_radius` exists in 0.37; verify at build time).
- Two-column photo feed: `Grid` or manual column layout inside `ScrollArea`; equal-height rows are easy because the picture is 16:9.
- Drawer slide: `animate_bool` on width. Easy.
- Pulse or slide animations: need repaint while running; keep them to 150 ms.
- Wordmark in Nunito: needs a bundled font (optional).

---

## Decision (2026-12-04)

The owner approved the recommendation below. A. Hearth is the base. It borrows C's sentence-style status and big-card add flow, and B's status bar, which comes later as an option. Default accent: blue. The manual-override rule for preset schedules (hold until the next scheduled transition) is decided.

## Recommendation

Pick A as the base, with two ideas borrowed from the others.

- A fits the stated goal best (modern, easy, pretty, "Beeper for cameras"), is the smallest step from the current app, and every part maps to egui primitives that already exist in the codebase, so risk and cost are lowest.
- Borrow from C: the sentence-style status and the big-card add flow.
- Borrow from B: the 26 px status bar and the optional docked inspector as a "pro layout" toggle later.
- Choose C instead if the Android/iOS version is the main product soon, because its layout carries over to a phone with the least change. Choose B only if the target user is an operator with 10+ cameras.
- Default accent: blue is the safest. Teal is the best fit with the green "live" dot only if live dots become a different shape; coral and amber need the icon + word rule above.

## Watch items before building

- Amber accent next to the warning colour, coral next to the danger red: state must always carry an icon and a label (already done in the mocks).
- Animations (spinner, progress bar, hover fades) need egui repaint requests; keep the idle app at zero repaint.
- No blur: scrims are flat 50 to 55 % black.
- The manual-override rule for the preset schedule is decided: hold until the next scheduled transition.
- Mock fonts are system fonts; real rendering in egui uses the bundled font set (Vietnamese glyph coverage must be checked, as today).
- The Playwright MCP could not run (no Chrome installed), so the screenshots were produced with headless Chromium through `build/shots.js`. Browser rendering differs from egui in text hinting and sub-pixel layout; treat spacing as intent.

## Screenshots (`screenshots/`)

Naming: `<direction>-<screen>[-dark|-light][-<accent>][-en].png`. No theme suffix means the direction default (A light, B dark, C light), Vietnamese, default accent.

- All 13 screens for each direction in the default theme.
- Opposite theme: grid, notif, settings, schedule, mobile for each direction.
- English long-string check: notif, settings, schedule for each direction.
- Accent variants: `a-grid-amber.png`, `b-grid-violet.png`, `c-grid-teal.png`.

## Rebuild

```
cd docs/design/redesign/build
node build.js                              # writes the three HTML files and index.html
node contrast-check.js --table             # accent and state contrast, exits non-zero on failure
node shots.js ../screenshots a grid,notif  # needs a local Chromium, args: outdir dir screens [theme] [accent] [lang] [w] [h]
```

Sources: `tokens.js` (neutrals, states), `accents.js` (six accents), `tokcss.js` (CSS variables and the scale), `base.css` (shared components), `layout.css`, `shell.css`, `a.css` `b.css` `c.css` (direction shells), `dialogs.js` and `screens.js` (markup), `app.js` (state, tabs, lightbox, switches).

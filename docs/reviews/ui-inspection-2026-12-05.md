# Peeper UI inspection against the mockups (2026-12-05)

Scope: installed build (main eae2ef2, Rose accent) versus `docs/design/screens/`, `docs/design/redesign/` (HTML a/b/c, build CSS and JS), `ui-redesign.md`, `brand.md`, `beeper-notes.md`, `popups.md`.

## Method and limits

- Live capture with `orca computer` in background mode, 1:1 screenshots kept outside the repo. Camera video, names, serials, IPs and accounts are not reproduced here; cameras are called "camera 1", "camera 2".
- Reached by element-index clicks: main grid, schedule, Settings, Add camera, Import, Accounts and bridges, Notifications, About, Playback, Fullscreen. All dialogs closed with Cancel or Close. No setting, account, camera or PTZ was changed.
- Not reachable: coordinate clicks and key presses need foreground (`--restore-window`), which the brief forbids. Interactive sections inside popups (Settings tabs beyond Advanced, schedule editing, detection-area editor, hover and focus states, light theme) are reviewed from code only. Each finding is tagged [live] or [code].
- Popup windows expose an empty UIA tree (only the OS title bar). Sent to manual verification with Narrator or Accessibility Insights.
- a11y: knowledge base not consulted. No PRODUCT.md or DESIGN.md exists (suggest `/impeccable init` afterwards).
- Brief correction: the "32 px single-line schedule rows" claim is not in the mockup or docs. Mockup `.sr` rows are about 52-56 px (`docs/design/redesign/build/layout.css` ~103-135), single line at wide widths. The 32 px figure is the Beeper sidebar pill row (`beeper-notes.md`). Real schedule rows are about 78 px, two lines.
- Doc drift: real tokens (`ui/theme.rs:708-735`) equal the mockup `tokens.js`; the token tables in `ui-redesign.md` and `popups.md` are stale.
- All paths below are under `src/camdeck-app/src/ui/` unless stated.

## 1. Main grid, title bar, sidebar

Verdict: matches on structure (rail 64 px, list 258-260 px = `LIST_W`), worse on tile density and polish.

- [live] Tile gap is 12 px (`mod.rs:307`, `theme.rs` `TILE_GAP`); mockup ~6 px. Wastes about 6 px per seam. Fix: `size::TILE_GAP` to 6-8.
- [live] Tile is taller than its 16:9 picture: about 35 px black strip under the video; mockup tiles hug the picture. Header is an opaque 30 px bar above the video; mockup overlays a gradient on the picture. Code: `tile.rs:1200` (`TILE_BAR_H + 10` scrim) plus tile sizing in `mod.rs` grid layout.
- [live] State is shown twice: green dot plus a "Live" chip (`tile.rs:650-680`, `header_chips` always pushes a `State` chip; dot at `tile.rs:1203-1206`). Mockup uses dot plus REC/resolution/source chips only. Fix: drop the State chip when the dot is shown and the state is Live.
- [live] A second tile carries a cyan outline whose meaning is not explained. `outline()` at `tile.rs:586` only knows accent (selected) and hairline (hover); cyan comes from the alarm border. Add a legend or tooltip, or tint by alarm type.
- [live] Title bar: wordmark is plain text (no mark); search pill (`mod.rs:827`) and the sidebar search field both show a Ctrl K keycap (`shell.rs:554-559`); the leaf Eco button in the toolbar duplicates the Eco badge (`mod.rs:799`). Fix: show the keycap once, keep one Eco control.
- [live] UIA: native and custom window buttons both exist (duplicate caption buttons); two "Assign camera" buttons share one name; the search field has no accessible name.
- Better than mockup: none observed on this screen.

## 2. Preset schedule

Verdict: worse (density) than the mockup.

- [live] Row about 78 px, two lines: line 1 has toggle, 56 px time field, chevron, "#N" DragValue, name, "Run now" (96 px) and trash; the day chips wrap to a second line (`preset_schedule.rs:456-617`, chips at `:586`, margin (12,10)). Mockup row is 52-56 px with chips inline at wide widths. Fix: place chips on line 1 when the pane is at least `WIDE_PANE_W` (520, `:29-44`), otherwise keep two lines.
- [code] Header and master toggle sit inside `right_to_left` (`:655-661`); the toggle has a label through `toggle_switch` (`theme.rs:969-1007`, Role::Switch), which is good.
- [code] Day buttons are 28x24 (`DAY_BTN_W/H`), icon buttons 24. Below the 24x24 WCAG 2.5.8 floor only if hit area equals the visual; AA passes at exactly 24. Recommend 28-30 for touch.
- [code] Left column width `(total.x*0.34).clamp(176, 244)` (`:749-803`) is fine.
- Footer has Cancel (added in 1641a15); good.

## 3. Settings (Advanced captured) and Add camera

- Add camera [live]: matches the mockup (field order, button hierarchy).
- Settings Advanced [live]: matches; section spacing within tokens.
- Detection area entry [code]: only reachable from the tile "More" menu (`detection_area.rs:111` called from `audio.rs:221`). Mockup `docs/design/redesign/build/dialogs.js:65` puts "Detection area / Draw area" as a Settings row. Discoverability is worse. Fix: add a Settings row that opens the same editor.

## 4. Import dialog (580x500)

Verdict: worse than the mockup.

- [live] Serial shown twice per camera row: monospace under the name on the left (`import.rs:492-556`) and again in the row. Privacy and clutter. Fix: show it once, or only in a tooltip.
- [live] IP field has only a hint (`import.rs:535-537`, `IP_FIELD_W=140` at `:488`); the hint disappears on typing, so no persistent label (WCAG 3.3.2, 1.3.1). Invalid state is colour only (`p.danger`, `:538-540`) with a hover tooltip. Fix: visible column header or label, plus an icon or text for the invalid state (1.4.1).
- [live] Details shows a raw RFC3339 timestamp with a 7-digit fraction: `ImportPrevious` (`i18n/en.rs:635`) fed by `import.rs:254`. Format as a local date and time.
- [live] Paths in Details look escaped (observed on screen; code uses `path.display()` in `i18n/mod.rs:2493-2543`, so the escaping comes from the stored string; not confirmed in code).
- [live] "Found 0 devices" (`en.rs:629`) contradicts the listed cameras: it counts the LAN scan, the list comes from the file. Reword to "Found N on the network".
- [live] Disabled red "Import (0)" next to "Skip": a danger-looking primary on Rose. Use the accent primary style, and a clear disabled state.

## 5. Accounts and bridges (560x520)

Verdict: worse than the mockup.

- [live] On Rose, the on-state toggle and the red "Sign out" danger button share nearly the same hue; on-state and danger read the same. Mitigate by a distinct danger hue on Rose (or restrict Rose, warn in the swatch picker) in `theme.rs:295-480`.
- [live] Connect, Disconnect and Sign out are all visible for every account regardless of state (`bridges.rs:469-519`). Gate by connection state; keep only one Secondary plus one overflow.
- [live] A separate "+ Sign in" button under the cloud camera list (`bridges.rs:536-548`) duplicates the Connect concept and sits far from the account row.
- [live] Right-aligned "Linked: ..." and "In grid" labels are unclear without context.
- [live] Content scrolls and is cut at the bottom edge with no fade; fine functionally.
- Good: status chip "Running" with dot plus text (not colour alone).

## 6. Notifications (491x801)

Verdict: worse than the mockup.

- [live] Filter row wraps: the Kind dropdown falls alone to line 2 (`notifications.rs:1153-1225`). Mockup has one chip row. Fix: shorten the chips or move Camera and Kind into one row.
- [live] Every card title reads "Alert" in plain white with no type tint; mockup tints by type (person, vehicle, motion).
- [live] All cards say "Just now" with a red dot; badge reads 99+ and "All 266". Time is not informative; use relative or absolute time.
- [live] Cards about 112 px tall, thumbnail 164x92 (`:23-26`, `show_alarm_card` `:856`); no detection boxes drawn on the thumbnails (the mockup has them).

## 7. About (460x533)

Verdict: matches (close).

- [live] Both "Third-party notices" and "Licences" use the same link glyph (`about.rs:276-297`, `Icon::Link`). Use distinct icons or none.
- [live] No "Up to date" chip beside the version (mockup has it); update row at `about.rs:207-268`.
- [live] Wordmark weight lighter than the mockup's bold; the two links sit on two off-centre rows (`about.rs:436`).

## 8. Playback (in-pane)

Verdict: matches on layout, less polished.

- [live] "Recorded" bar is one continuous dull maroon, low contrast against the track; legend swatch maroon versus Person pink is hard to tell apart (`playback.rs:1112` `timeline_panel`, `legend` `:1625`). Use the accent for recorded stretches as in the mockup.
- [live] "Jump to event" chip strip clips at the right edge ("17:3") with a horizontal scrollbar (`:1490`, `:1537`). Add a fade or arrows.
- [live] Two "Back to live" controls (title bar and header X).
- [live] Disabled speed buttons have very low contrast (disabled is exempt from 1.4.3, but they still hide the speed choices; consider showing them enabled).
- No modal, no clip range selection (mockup has both).

## 9. Fullscreen

Verdict: worse than the mockup.

- [live] Top bar, tile and bottom strip are stacked, not overlaid (`fullscreen.rs:115-128`, `top_bar` `:273`). Mockup overlays on the video.
- [live] Failed-state card: "Retry now" and "Back" are left of centre (Retry centre x about 512 versus text centre x about 640). `tile.rs:1450-1463` uses `ui.horizontal` inside a centred vertical layout. Fix: wrap in `ui.vertical_centered` or use `with_layout(Layout::top_down(Align::Center))` plus a fixed-width row.
- [live] Chips read "Connecting" and "259p": a low resolution in fullscreen suggests the substream or Eco path (confirm).
- [live] 2 px coral outline around the whole video.
- [live] Bottom toolbar is icon-only and left-aligned (`fullscreen.rs:417`); mockup has a centred pill, a red REC button and labels. No on-video PTZ pad (mockup has one).
- [live] Filmstrip shows one other camera as a small thumbnail (`:507`).

## 10. Detection-area UI [code only]

Verdict: not comparable live (writes to the camera; not exercised). Code review:

- Editor canvas is `Sense::click_and_drag()` with no keyboard path and no `widget_info` or accessible name (`detection_area.rs` `body`, ~:185-235). WCAG 2.1.1 and 4.1.2, Critical. Fix: arrow keys move a cursor, Space toggles a cell, Select all and Clear already exist; add `widget_info` and a text summary ("12 of 64 cells selected").
- Overlay fill `accent.gamma_multiply(0.38)` (`:70-72`) is colour only; grid lines `text.gamma_multiply(0.2)`, 1 px (`:93-108`) are under 3:1 non-text contrast (1.4.11). Fix: raise grid alpha to about 0.45, add an outline on selected cells.
- Help text "Drag over the picture to mark or unmark cells..." (`i18n/en.rs:721-740`) is mouse-only wording; add the keyboard variant once implemented.
- Editor window 360-640 wide, default 560x520 (`~:330-375`); footer order Select all and Clear on the left, Cancel and Save on the right: good.

## Cross-cutting a11y

Verified live: duplicate and unnamed UIA elements on the main window (section 1); empty UIA tree in every popup.
Sent to manual verification: whether a screen reader can read popup content at all (candidate Critical: all popup content invisible to assistive technology; popups are separate OS windows through `modal.rs`, `show_viewport_immediate`, and eframe's AccessKit tree may not be enabled per viewport). Test with Narrator before treating as confirmed.
Keyboard focus order and visible focus rings in popups were not testable in background mode.

## Prioritized list

P0
1. Popup windows expose an empty UIA tree (verify with Narrator; check AccessKit per viewport in `modal.rs`).
2. Detection-area editor is mouse only and unnamed (`detection_area.rs` body ~:185-235).
3. Failed tile "Retry now"/"Back" misaligned (`tile.rs:1450-1463`).
4. Rose accent equals danger hue; toggle on-state and Sign out look the same (`theme.rs:295-480`, `bridges.rs:469-519`).
5. Import IP field: no persistent label, invalid by colour only (`import.rs:535-540`).

P1
6. Tile gap 12 versus 6 and the black strip under the picture (`mod.rs:307`, `tile.rs:1200`).
7. Duplicate state dot plus "Live" chip; unexplained cyan outline (`tile.rs:650-680`, `:586`).
8. Preset schedule row 78 px two-line versus 52-56 px (`preset_schedule.rs:456-617`).
9. Import: serial twice, raw ISO timestamp, "Found 0 devices" wording (`import.rs:492-556`, `en.rs:629,635`).
10. Accounts: gate Connect/Disconnect/Sign out by state; move "+ Sign in" (`bridges.rs:469-548`).
11. Notifications: filter row wraps, untinted "Alert", no boxes on thumbnails (`notifications.rs:1153-1225`).
12. Fullscreen bars stacked, not overlaid; no PTZ pad (`fullscreen.rs:115-128`, `:417`).
13. Detection area has no Settings entry (`audio.rs:221`, mockup `dialogs.js:65`).

P2
14. About: same icon twice, no "Up to date" chip (`about.rs:276-297`, `:207-268`).
15. Playback: chip strip clip, recorded colour, double "Back to live" (`playback.rs:1490,1537,1625`).
16. Duplicate Eco and search affordances; Ctrl K keycap twice (`mod.rs:799,827`, `shell.rs:554-559`).
17. Detection grid lines under 3:1 (`detection_area.rs:93-108`).
18. Update the stale token tables in `ui-redesign.md` and `popups.md`; add PRODUCT.md and DESIGN.md.

## Follow-ups after the UI pass (branch lane/ui3)

Done in `lane/ui3`: items 3 to 11 and 17 of the list above (tile grid and failed card, theme tokens, accounts, import, preset schedule, notification filter row, detection-area keyboard and accessible name, grid line contrast). Left open, with the reason:

Accessibility
- Popup windows and AccessKit (item 1): not fixable from the app. eframe 0.37 calls `init_accesskit` for the ROOT viewport only (`glow_integration.rs`, in the block after the repaint proxy is set up). Immediate viewports created in `render_immediate_viewport` get a window and an `egui_winit::State` but no AccessKit adapter, and there is no option or per-viewport switch. `Context::enable_accesskit` is global and only fills the tree; nothing delivers it for a popup. Options: wait for or send an upstream change, or draw the popups as an `egui::Area` or `Window` inside the root viewport. Do not hack the winit adapter. Still to check with Narrator on a build.
- Detection-area editor: the picture now has a keyboard path and a name. A screen reader hears it as one check box (the cell under the cursor) with the grid name and totals; a user may expect a real grid of cells. A selected-cell outline (not only fill colour, 1.4.1) is still open.
- Detection area has no Settings entry (item 13, mockup `dialogs.js:65`): Settings is global and has no camera picker, and the entry needs the per-camera `detection_area` offer. It is not a small change; the tile More menu remains the only entry.

Not done
- Fullscreen overlay bars and the PTZ pad (item 12, inspection item 10 of the blueprint).
- About and Playback P2 items (14, 15), duplicate Eco and search affordances (16).
- Stale token tables in `ui-redesign.md` and `popups.md`; PRODUCT.md and DESIGN.md (18).
- Blueprint 9.1 items not applied: Settings margins and `section_heading`, status chip padding, `StatusTone::Idle`, `error_notice` padding, 3 px bar on the selected list row, default sizes of Settings, About and Detection area, tooltip and toast styling, `dialog_actions_with_focus` radius (`radius::MD` versus `radius::CONTROL`).
- Notifications: no card type tint and no detection boxes on thumbnails. The blueprint does not specify a tint, so none was invented.

Kept on purpose or deviating from the blueprint (decide before changing)
- Caption bar stays at the top of the tile (blueprint: bottom); tile aspect is a fixed 16:9, not per stream.
- Focus and selection rings stay inside the tile (blueprint: outside).
- The cyan outline on a tile is the alarm border, by design.
- Preset schedule: a row goes to one line at 520 px, not 480, because the run-now button is kept (icon only, no chevron). The camera row thumbnail is an icon tile, not a snapshot.
- Accounts: link state is inferred from the bridge state and whether cloud devices are listed, so a connected account with no cameras shows Connect. Sign out needs the bridge up.
- Import: the finding about escaped paths in the details was not reproduced and is untouched.

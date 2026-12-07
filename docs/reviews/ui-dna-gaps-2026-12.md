# UI DNA Gaps Audit (2026-12)

Date: 2026-12-06  
Base commit: `35c1166` (0.5.9)  
Reference specs: [docs/design/ui-dna.md](../design/ui-dna.md), [DESIGN.md](../../DESIGN.md), [src/camdeck-app/src/ui/theme.rs](../../src/camdeck-app/src/ui/theme.rs).

All paths below are under `src/camdeck-app/src/ui/` unless noted. Line numbers were verified directly in production code (excluding `#[cfg(test)]` modules).

---

## Scope & Coverage

- **Inventoried:** 38 files under `src/camdeck-app/src/ui/` (plus verified `notify_toast.rs` and `brand.rs`, neither of which paints egui UI).
- **Deep-audited (29 in-scope files + `theme.rs` reference):** `shell.rs`, `mod.rs`, `modal.rs`, `icons.rs`, `toast.rs`, `fullscreen.rs`, `ptz.rs`, `playback.rs`, `playback_header.rs`, `quick.rs`, `detect_overlay.rs`, `detection_area.rs`, `notifications.rs`, `pad.rs`, `about.rs`, `add_camera.rs`, `bridges.rs`, `import.rs`, `mcp_connect.rs`, `clip_export.rs`, `device_sheet.rs`, `update_dialog.rs`, `shortcut_settings.rs` *(audited separately below in case grouped with Settings)*, `audio.rs`, `talk.rs`, `record.rs`, `snapshot.rs`, `live_quality.rs`, `zoom.rs`.
- **Clean / N/A in-scope files (5):** `talk.rs`, `record.rs`, `snapshot.rs` (delegate to `icons::button_on_dark` / `icons::button_sized`), `live_quality.rs` (delegates to `menu::heading` + `menu::segmented`), `zoom.rs` (UV math only).
- **Good news on RGB literals:** Zero hard-coded `Color32::from_rgb` / `from_rgba_*` / `from_gray` / `Color32::WHITE` literals remain in the 29 in-scope files. Remaining colour bugs are WCAG contrast/semantic-role mismatches, light-palette tokens leaking onto dark video, and banned fill-as-text pairs.

### Files skipped (actively modified in parallel lanes)

- `settings.rs` & `settings/layout_tests.rs` — skipped per scope filter (active lane).
- `pad_settings.rs` — skipped per scope filter (active lane).
- `titlebar.rs` — skipped per scope filter (active lane).
- `grid.rs` — skipped per scope filter (active lane).
- `tile.rs` — skipped per scope filter (active lane).
- `menu.rs` — skipped per scope filter (active lane).
- `preset_schedule.rs` — skipped per scope filter (active lane).

---

## P0 — Always-Visible Primary Chrome & Main Viewport

### P0-1. Uppercase text and extra letter spacing on sidebar group headers
- **Status:** Fixed in 75814f0.
- **Where:** `shell.rs:637, 641, 645`
- **Current:** `group_header` renders `name.to_uppercase()` with `extra_letter_spacing: 0.6` and truncates via `TextWrapping::truncate_at_width(name_max)` without adding a hover tooltip when elided.
- **Rule violated:** `ui-dna.md` §1 Principle 3, §2.7, §7 & `DESIGN.md` (*"Text is never in capitals and never uses letter spacing"*; *"A single-line label truncates with an ellipsis and shows the full text in a tooltip"*).
- **Fix:** Render `name` as-is with `extra_letter_spacing: 0.0` (`theme::font(text::CAPTION)` or `theme::font_semibold(text::CAPTION)`) and attach `resp.on_hover_text(name)` when `galley.elided`.

### P0-2. Raw `ui.button` inside the camera-list context menu
- **Status:** Fixed in 75814f0.
- **Where:** `shell.rs:492`
- **Current:** Inside `super::menu::list(...)`: `if ui.button(i18n::t(Key::ListSetGroup)).clicked()`.
- **Rule violated:** `ui-dna.md` §3.5 & §7 (*"Menu actions use `menu::action` rows (icon + label + hover fill), never input-styled boxes"*).
- **Fix:** Replace with `super::menu::action(ui, Icon::Edit, i18n::t(Key::ListSetGroup))` (or `super::menu::item(...)`).

### P0-3. Duplicate un-scrimmed Talk button painted straight on video, overlapping PTZ zoom-out
- **Where:** `mod.rs:567-588`
- **Current:** When `can_talk && tile.reveal > 0.0 && ptz.arrows`, `mod.rs` draws a second `talk::button(ui, state, id, TILE_ACTION)` directly on raw video with no scrim pill, duplicating the scrimmed mic button in `tile_actions` (`mod.rs:741-743`) and landing on the same rect as `ptz.rs:535-538` `zoom_out_rect`.
- **Rule violated:** `ui-dna.md` §3.1 & `DESIGN.md` ("The Inset Rule": *"Don't: Put buttons straight on video"*).
- **Fix:** Remove the duplicate raw-video mic button and rely on the single scrimmed mic button in `tile_actions`, or move it into an inset `theme::dark().scrim` pill clear of PTZ zoom controls.

### P0-4. Dialogs and floating panels fill with `bg_panel` instead of `bg_raised`; mismatched frameless border
- **Where:** `modal.rs:723, 782, 909, 1244, 1381`
- **Current:** Native and embedded dialogs (`show_window`, `show_embedded_window`) and Hearth panels (`show_hearth_panel`, `show_embedded_hearth_panel`) fill with `pal.bg_panel` (`#1C1E21` dark) instead of `pal.bg_raised` (`#25282C`); frameless chrome (`723`) strokes `p.border_strong` while the embedded fallback (`910`) strokes `pal.border`.
- **Rule violated:** `ui-dna.md` §2.1 (`bg_raised`: *"Menus, egui windows, dark toast"*), §2.9 (*"Hairline: 1 px `border`"*), §3.9 (*"Their egui fill is `bg_raised` with a 1 px border and radius 16"*).
- **Fix:** Fill modal/panel surfaces with `pal.bg_raised` (or update §3.9 if `bg_panel` is intentional) and unify the outer hairline border on `pal.border`.

### P0-5. Headings use `.strong()` instead of Semibold 600, and dialog/empty-state title scale mismatches
- **Status:** Partly fixed in 75814f0 (shell.rs titles only; modal.rs, mod.rs and playback_header.rs belong to other lanes).
- **Where:** `modal.rs:668`, `shell.rs:391, 900`, `mod.rs:1115`, `playback_header.rs:155`
- **Current:** `modal.rs:668` draws dialog titles with `theme::font(text::TITLE).strong()` (16 px regular weight; egui's `.strong()` only changes colour and does not pick `SEMIBOLD_FAMILY`). `shell.rs:391, 900` and `mod.rs:1115` also use `.strong()`, and the empty-state hero at `mod.rs:1115` uses `text::HEADING` (20) instead of `text::DISPLAY` (26).
- **Rule violated:** `ui-dna.md` §2.7 (Semibold 600 for headings/buttons; `DISPLAY` 26 = empty-state hero, `HEADING` 20 = dialog/page titles, `TITLE` 16 = section titles).
- **Fix:** Use `theme::font_semibold(text::HEADING)` for dialog titles, `theme::font_semibold(text::DISPLAY)` for `mod.rs:1115`, and `theme::font_semibold(text::TITLE)` for section titles.

### P0-6. Layout switch segments are 26 px tall, use `Role::Button`, and add a 4th segmented style
- **Status:** Fixed in 75814f0 (28 px segments, RadioButton roles in a named RadioGroup, space tokens); the switch keeps its raised-pill look, so the 4th segmented style in §8 #7 remains.
- **Where:** `shell.rs:1018-1102`
- **Current:** `switch_segment` height is `size::ICON_BUTTON - 2.0 * SWITCH_PAD` = `26.0` px (`< 28` minimum hit target), announces `Role::Button` instead of `Role::RadioButton`, and draws `bg_input` + `bg_raised` + `1px border_strong` + `1.5px accent` underline (a 4th variant on top of `ui-dna.md` §8 #7).
- **Rule violated:** `ui-dna.md` §6 (28×28 minimum hit target; segmented cells = `Role::RadioButton`) and §2.9 (1.5 px stroke outside icons).
- **Fix:** Raise track height to `32.0` (28 px segments) or list it explicitly as an exception, switch AccessKit role to `Role::RadioButton` inside a `RadioGroup`, and replace `SWITCH_PAD`/`SWITCH_GAP` literals with `space::XXS`.

### P0-7. Off-scale 10 px font in sidebar unread badge
- **Status:** Fixed in 75814f0.
- **Where:** `shell.rs:327`
- **Current:** `paint_badge` constructs `egui::FontId::proportional(10.0)`.
- **Rule violated:** `ui-dna.md` §2.7 & `DESIGN.md` (smallest scale step is `text::CAPTION = 11.5`; no raw font sizes).
- **Fix:** Use `theme::font(text::CAPTION)` with a slightly larger badge radius, or formalize a `theme::text::BADGE` token in `theme.rs` and `ui-dna.md`.

### P0-8. Elided sidebar camera names omit full name in tooltip; `side_action` never truncates
- **Status:** Fixed in 75814f0.
- **Where:** `shell.rs:713, 749-755, 805-811`
- **Current:** `camera_row` truncates `name` while `row_tooltip` (`713`) shows only `LAN`/`Cloud` (+ not-in-grid), omitting the full camera name when elided. `side_action` (`805`) calls `p.text(...)` without truncation and can overflow at 150% text scale.
- **Rule violated:** `ui-dna.md` §2.7 & §6 (*"truncate, don't overlap"*; full text in tooltip).
- **Fix:** Prepend `name` to `row_tooltip` when `galley.elided`, and render `side_action` via `LayoutJob` with `truncate_at_width` + tooltip on elision.

### P0-9. Reversed Tab order in popup headers with extra actions
- **Where:** `modal.rs:672-685`
- **Current:** `popup_header_with_extra` uses `Layout::right_to_left(Align::Center)`, creating `close_icon_button` before `extra(ui)` (so Tab visits Close before "Mark all read" in Notifications).
- **Rule violated:** `ui-dna.md` §6 (*"Tab order matches the visual order. Create widgets left to right and top to bottom"*).
- **Fix:** Lay out left-to-right so `extra` precedes Close in focus order.

---

## P1 — Frequent Controls, Viewport Overlays, Fullscreen, PTZ, Playback & Toasts

### P1-1. WCAG contrast failure on Fullscreen REC chip and active REC button (~2.2:1)
- **Status:** Fixed in 948fb63.
- **Where:** `fullscreen.rs:187, 446-447`
- **Current:** `chip_list` sets REC chip `fg: color::TEXT` (`#ECEAE6`) on `bg: color::RECORDING` (`#F27B7B`), and `tool_on_fill(Tool::Record)` fills the round REC button with `color::RECORDING` behind `color::TEXT`. Contrast is ~2.2:1 (fails WCAG AA 4.5:1 text and 3:1 UI contrast).
- **Rule violated:** `ui-dna.md` §1 Principle 6, §2.3, §6 (`recording`/`danger` `#F27B7B` is a foreground/dot colour; `danger_fill` `#B82A2E` + `on_danger` `#FFFFFF` is the red fill pair).
- **Fix:** Use `theme::dark().danger_fill` (`#B82A2E`) with `theme::dark().on_danger` (`#FFFFFF`) (~6.0:1).

### P1-2. WCAG contrast failure on Playback Play/Pause hover fill (~2.7:1)
- **Status:** Fixed in 61b7ffb.
- **Where:** `playback.rs:1436`
- **Current:** `toggle_button` hover uses `(p.accent, p.on_accent)`. In dark mode `p.accent` is `#5B9BFF` behind `#FFFFFF` (~2.7:1).
- **Rule violated:** `ui-dna.md` §2.2 & §6 (`accent` is for strokes/text/focus rings; `accent_fill_hover` is the hover fill behind `on_accent`).
- **Fix:** Use `(p.accent_fill_hover, p.on_accent)`.

### P1-3. Animated `egui::Spinner` in Playback state card (plus 4 more in dialogs — see P2-1)
- **Status:** Fixed in 61b7ffb.
- **Where:** `playback.rs:991`
- **Current:** `ui.add(egui::Spinner::new().size(24.0).color(c))` during `PlaybackStatus::Loading` (contradicting line `1289` in the same file: *"Quiet: a muted hint, no spinner, no popup"*).
- **Rule violated:** `ui-dna.md` §1 Principle 1, §4 & `DESIGN.md` (*"No looping animation, shimmer or spinner. Busy states change their label"*).
- **Fix:** Replace with a static icon (`Icon::Playback` / `Icon::Refresh`) and busy status label.

### P1-4. Local detection tile highlight border uses 4 px radius instead of `TILE` (12 px)
- **Status:** Fixed in e46a55d.
- **Where:** `detect_overlay.rs:785` (and light-palette lookups at `742, 811, 839`)
- **Current:** `painter.rect_stroke(tile, 4.0, Stroke::new(3.0, color), StrokeKind::Inside)` mismatches the 12 px rounded tile (`paint_alarm` at line `815` correctly uses `theme::radius::TILE`).
- **Rule violated:** `ui-dna.md` §2.6 & §3.1 (*"Tile: radius `TILE` 12"*).
- **Fix:** Replace `4.0` with `theme::radius::TILE`, and use `theme::dark()` for dark-video overlay strokes/text.

### P1-5. Detection area editor paints light-theme `theme::palette()` tokens onto dark video
- **Status:** Fixed in e46a55d.
- **Where:** `detection_area.rs:194, 237, 254, 606`
- **Current:** On the dark `BG_TILE` video canvas, grid lines use `theme::palette().text.gamma_multiply(0.45)` (in light mode `#1F1D1A` at 45% on `#090A0C` is nearly invisible), and cell fills/strokes/focus ring use `theme::palette().accent`.
- **Rule violated:** `ui-dna.md` §3.1 (*"Don't: Use light-theme palette colours on video"*) & §7 (*"works in dark and light mode"*).
- **Fix:** Switch canvas grid lines, cell fills/borders, and focus ring to `theme::dark()`.

### P1-6. Custom bottom-centre toast in `pad.rs` bypasses `ToastHost`
- **Status:** Fixed in bb8e010.
- **Where:** `pad.rs:340-368`
- **Current:** `show_notice` draws its own `Area` at `CENTER_BOTTOM` offset `-space::XL` (`-24`), with `bg_raised` (even in light mode), `radius::MD` (6 px), no E1 shadow, no 16 px glyph, `BODY` 14 px text, and no AccessKit `Role::Status` live region; can collide with `ToastHost`.
- **Rule violated:** `ui-dna.md` §3.6 (`ToastHost` contract).
- **Fix:** Route gamepad notices through `super::toast::notify(ctx, ToastKind::Info, ...)`.

### P1-7. Off-scale monospace fonts, 22 px chip hit targets, wrong chip radius, and missing focus/a11y in Playback
- **Status:** Fixed in 948fb63 (`theme::text::MONO` and `fullscreen.rs` clock) and 61b7ffb (`playback.rs`).
- **Where:** `playback.rs:42, 1136, 1474-1481, 1541, 1549, 1596-1607, 1737`, `fullscreen.rs:357`
- **Current:**
  - `CHIP_H = 22.0` (`< 28` hit target) with `radius::MD` (6) instead of `radius::PILL` across speed, segment, and event chips.
  - Raw monospace sizes `11.0` (`1474, 1541, 1596`), `10.0` (`1737`), and `14.0` (`fullscreen.rs:357`).
  - `speed_chips` lack `paint_focus_ring` and AccessKit `Role::RadioButton`/`selected`; `event_chip` (`1607`) uses `WidgetInfo::labeled` instead of `WidgetInfo::selected`; timeline track (`1136`) lacks `widget_info` and `paint_focus_ring`.
- **Rule violated:** `ui-dna.md` §2.6, §2.7, §3.7, §6.
- **Fix:** Raise `CHIP_H` to `size::BUTTON_H_SM` (`28.0`), switch to `radius::PILL` / `theme::chip`, standardize monospace to `12.0` (`theme::text::MONO`), and add focus rings + AccessKit roles/states.

### P1-8. Reversed Tab order in `playback_header.rs` and `playback.rs` playbar
- **Status:** Fixed in 0111c4b (`playback_header.rs`) and 61b7ffb (`playback.rs`).
- **Where:** `playback_header.rs:116-129`, `playback.rs:1297-1417`
- **Current:** Both wrap multiple interactive controls in `Layout::right_to_left(Align::Center)`, reversing Tab order across Close/Cloud/SD/Today/Next/Prev and across speed/Clear/Export/Play.
- **Rule violated:** `ui-dna.md` §6 (left-to-right creation order).
- **Fix:** Compute right-cluster width (matching `shell::content_header`) and create widgets left-to-right.

### P1-9. Playback header custom controls diverge from `theme.rs`
- **Status:** Fixed in 0111c4b.
- **Where:** `playback_header.rs:20, 24, 26, 120, 152-160, 227-270, 292-349`
- **Current:** `CHIP_H = 26.0` (`< 28` target) re-implements `theme::chip`; Close uses `icons::button` (30×30 square `radius::MD`) instead of `theme::close_icon_button` (28×28 pill, 12 px glyph); `today_button` draws a `radius::MD` (6) button instead of `radius::CONTROL` (10); `HEADER_H = 52.0` and `TODAY_H = 28.0` duplicate `size::POPUP_HEADER_H` and `size::BUTTON_H_SM`; truncated title (`152-160`) has no elision tooltip.
- **Rule violated:** `ui-dna.md` §2.6, §2.7, §2.8, §3.4, §3.7, §6.

### P1-10. PTZ overlay and presets popup gaps
- **Status:** Fixed in d9e81bc.
- **Where:** `ptz.rs:273, 316-333, 529-656, 726, 765-825`
- **Current:**
  - `ptz.rs:818`: `ui.button(format!("+ {}", ...))` inside the presets popup (input-styled box + literal `"+"` instead of `menu::action(ui, Icon::Plus, ...)` — §3.5 & §5).
  - `ptz.rs:726, 770, 791, 807`: `PRESET_ICON = 24.0` (`< 28` target); `ui.separator()` (`817`) instead of `menu::separator(ui)`; literal `gap = 2.0` (`765`) instead of `space::XXS`.
  - `ptz.rs:529-555`: Zoom `+`/`-` buttons are `side = 26.0` (`< 28`) flush on individual `radius::MD` scrim rects (`0 px` inset — violates the 3 px Inset Rule in §3.1 / `DESIGN.md`).
  - `ptz.rs:560-656`: Speed and Tap-to-point pills use `radius::MD` (6), ~20–22 px height (`< 28`), literal `vec2(14.0, 6.0)`, and `point_mode_pill` signals ON state by colour alone (Principle 5).
  - `ptz.rs:273`: `show_chrome` does not keep the PTZ chrome visible when keyboard focus is inside it (§3.1).
  - `ptz.rs:316-333`: Closed presets `ComboBox` over dark video uses the active light/dark theme palette (white box over dark video in light mode — §3.1); raw `28.0` literal instead of `size::BUTTON_H_SM`.

### P1-11. Tile More menu (`quick.rs` & `detection_area.rs`) gaps
- **Status:** Fixed in 153919a (quick.rs) and e46a55d (detection_area.rs).
- **`detection_area.rs:308`:** "Edit detection area" inside the More menu renders as `theme::add_button(Secondary)` (bordered box) instead of `super::menu::action(ui, Icon::Edit, ...)` like sibling rows in `audio.rs:226, 234` (§3.5 & §7).
- **`quick.rs:137-165`:** Sensitivity stepper uses `Layout::right_to_left` (Tab visits `+` before `−`), `24.0` button size (`< 28`), and raw symbol AccessKit/tooltip names `"+"` / `"−"` instead of words (§3.8 & §6).
- **`quick.rs:96-107`:** Inline siren confirm puts `DangerSolid` on the left and Secondary Cancel on the right (§3.3), uses `ui.separator()` instead of `menu::separator(ui)`, and calls `theme::add_kind(...)` directly without `paint_focus_ring` (use `theme::add_button`).
- **`quick.rs:203, 224, 253-268`:** `ui.separator()` instead of `menu::separator(ui)`; `toggle_chip` (Human/Vehicle) is `26.0` high (`< 28`), `radius::MD` (6) instead of `radius::PILL` (`theme::chip`), missing `WidgetInfo::selected`, and signals state by fill colour alone (Principle 5).

### P1-12. Playback video clipping, focus-ring radius, and action order
- **Status:** Fixed in 61b7ffb.
- **Where:** `playback.rs:756, 768, 1022-1030, 1126, 1390`
- **Current:** Video surface uses `radius::MD` (6) with unclipped square `painter.image(...)` instead of rounded `radius::TILE` (12) (§3.1); `paint_focus_ring(ui, &resp, radius::MD)` (`1030, 1390`) draws a 6 px ring inside `radius::CONTROL` (10 px) buttons; `state_card` (`1022-1029`) puts Primary on the left and Secondary on the right (§3.3); timeline card (`1126`) uses `radius::MD` (6) instead of `CONTROL`/`MODAL`.

### P1-13. Fullscreen fade duration, missing title tooltip, and off-scale chip constants
- **Status:** Fixed in 4fd929b.
- **Where:** `fullscreen.rs:42, 385-393, 455-456`
- **Current:** `FADE_SECS = 0.2` instead of `0.12` (§1 Principle 1 & §4); truncated `top_bar` camera name (`390`) lacks an elision tooltip (§2.7); off-scale literals `CHIP_PAD = 9.0` and `CHIP_DOT = 7.0`.

---

## P2 — Secondary Dialogs & Panels

### P2-1. Four more animated `ui.spinner()` calls in dialogs
- **Where:** `about.rs:191`, `add_camera.rs:1291, 1772`, `import.rs:694`
- **Rule violated:** `ui-dna.md` §1 Principle 1, §4 & `DESIGN.md` (*"No looping animation, shimmer or spinner. Busy states change their label"*).
- **Fix:** Remove `ui.spinner()` and show calm busy copy / busy button label.

### P2-2. Banned `accent_fill_hover` used as link text colour (~3.0:1 contrast)
- **Where:** `about.rs:294`
- **Current:** `icon_link` hovers to `fg = p.accent_fill_hover` (`#215CC4` on `#1C1E21` in dark mode = ~3.0:1, failing 4.5:1).
- **Rule violated:** `ui-dna.md` §2.2 & §6 (*"`accent_fill` is a fill, never a text colour"*).
- **Fix:** Keep `p.accent` (with the existing hover underline at `305-314`) or `p.text`.

### P2-3. Uppercase section captions in `about.rs` and `update_dialog.rs`
- **Where:** `about.rs:112`, `update_dialog.rs:105`
- **Current:** `i18n::t(Key::AboutBuiltWith).to_uppercase()` and `i18n::t(Key::UpdateNotes).to_uppercase()`.
- **Rule violated:** `ui-dna.md` §1 Principle 3 & §2.7 (*"Text is never in capitals"*).
- **Fix:** Remove `.to_uppercase()`; use sentence-case `CAPTION` or `theme::section_heading`.

### P2-4. Notification Center & Lightbox gaps
- **Where:** `notifications.rs:288, 322-328, 523, 731-765, 960, 983, 1012-1019, 1118-1122, 1222, 1260`
- **Gaps:**
  - `288`: off-scale `FontId::new(10.5, Monospace)` (`< 12.0`).
  - `1118-1122`: card-wide click target `row_sense` has no AccessKit `widget_info` and no `paint_focus_ring`.
  - `731-765`: Lightbox caption bar uses `Layout::right_to_left` (Primary before Secondary -> reversed Tab order); `lightbox_secondary_button` (`523`) uses regular `theme::font(text::BODY)` instead of `font_semibold`.
  - `1222, 1260`: filter `ComboBox`es lack `paint_focus_ring` and AccessKit labels.
  - `322-328`: `preview_button` uses `theme::palette().accent` instead of `theme::dark().accent` over the dark video thumbnail.
  - `1012-1019`: truncated camera name has no elision tooltip (§2.7).
  - `960, 983`: off-scale `item_spacing.y = 3.0`, `item_spacing.x = 5.0` (plus raw on-scale literals `10`, `12.0`, `6.0`, `(14, 10)`, `8.0`, `2.0`, `34.0`, `28.0`, `52.0`).
  - `1043` (and `add_camera.rs:1739`): uses `Icon::Eye` (note `ui-dna.md` §5 says *"No eye, lens or keyhole imagery (see brand.md)"* — primarily about brand marks, worth clarifying if `Icon::Eye` for view/password-reveal is permitted).

### P2-5. Detection Area dialog footer and `ComboBox` gaps
- **Where:** `detection_area.rs:368-379, 653-663`
- **Current:** Footer uses `Layout::right_to_left` (Save before Cancel -> reversed Tab order), passes raw `ButtonKind::Primary` when disabled without `theme::shown_kind` or `disabled_tip` (§3.3), and omits `theme::dialog_enter`; `target_row` `ComboBox` (`368`) lacks `paint_focus_ring` and `.height(modal::max_popup_height(...))`.
- **Fix:** Use `theme::dialog_actions` + `theme::dialog_enter`, and add focus ring + max popup height to the `ComboBox`.

### P2-6. `add_camera.rs` hit targets, AccessKit, Tab order, banner colour, and spacing
- **Where:** `add_camera.rs:636, 916-920, 1188-1211, 1313, 1445-1449, 1524, 1720, 1822-1826`
- **Gaps:** Clickable `step_pill` (`916-920`) is `24.0` px tall (`< 28`) with no `widget_info`; `eye_toggle_button` (`1720`) is `28.0 × 26.0` (`< 28`); `saved_camera_list` (`1188-1211`) uses `Layout::right_to_left` (Delete before Edit); brand `ComboBox` (`1524`) lacks `paint_focus_ring`/`max_popup_height`; `ui.link` (`1313`) lacks focus ring and 28 px height; Connected banner (`1822-1826`) pairs blue `p.info_bg` with green `p.online` border (missing `Palette::success_bg`); off-scale `Margin::symmetric(24, 18)` (`636`) and `1.0` gap (`1445`), plus 15+ raw on-scale spacing literals.

### P2-7. `detect_overlay.rs` Settings button bypasses `add_kind` / focus ring; unnamed `RadioGroup`
- **Where:** `detect_overlay.rs:987-989, 1008, 1031`
- **Current:** Line `987` calls `ui.add(theme::button(ButtonKind::Secondary, label))` directly instead of `theme::add_button(...)`, dropping both `add_kind` (causes hover border-width shift) and `paint_focus_ring`. Lines `1008, 1031` call `theme::segmented_control` instead of `segmented_control_named`, leaving both radio groups unnamed in AccessKit.

### P2-8. `device_sheet.rs` destructive reboot confirm uses `Danger` outline instead of `DangerSolid`
- **Where:** `device_sheet.rs:164, 178`
- **Current:** Uses `DialogAction::danger(...)` because `theme::DialogAction` lacks `danger_solid()` (§3.3: *"Destructive confirmations use DangerSolid"*). Busy Reboot button also keeps the same label without `disabled_tip`, and footer omits `dialog_enter`.

### P2-9. `clip_export.rs` floating card styling and Primary-on-left
- **Where:** `clip_export.rs:136-145, 170-179`
- **Current:** Bottom-left export cards use `p.bg_panel`, `radius::LG` (10 px), and no shadow instead of `toast_surface()`, `radius::TOAST` (16 px), and `toast_shadow()`; `saved_card` places Primary ("Open folder") left of Secondary ("Dismiss") (§3.3).

### P2-10. `about.rs` and `update_dialog.rs` dialog hygiene
- **`about.rs:288, 341-398, 476`:** `icon_link` and author link row are ~20 px tall (`< 28`); error box (`386-398`) is hand-rolled with `p.border` + `p.danger` `CAPTION` instead of `theme::error_notice`; Primary update buttons (`341-381`) sit inside the scrolling body (`show_footer(false)` at `mod.rs:1459` — §3.9).
- **`update_dialog.rs:161-175, 202-210`:** Hand-draws `check_mark` polyline (`Stroke::new(1.5, color)`, `3.0` literal) instead of `icons::glyph(ui, Icon::Check, ...)` (§5); `ui.link` ("Skip this version") lacks focus ring & 28 px target (use `ButtonKind::Ghost`); disabled Primary lacks `.disabled_tip(...)`; footer omits `dialog_enter`.

### P2-11. `import.rs` invalid-field styling and `bridges.rs` inline actions
- **`import.rs:573-576`:** Invalid IP `TextEdit` tints text `p.danger` instead of painting a 2 px `danger` border (§6).
- **`bridges.rs:409, 491, 537, 540, 569, 659, 757, 788-792`:** Inline login form renders `theme::dialog_actions` (Primary) inside the scrolling body (§3.9); mixes `icon_text_button(Secondary)` and `add_button(Secondary)` side by side, exposing the two conflicting Secondary looks (`ui-dna.md` §8 #2).

### P2-12. Colour-only error/warning text without icon or `error_notice`
- **Where:** `detection_area.rs:298, 404, 419, 424, 491`, `clip_export.rs:124`, `update_dialog.rs:149`, `add_camera.rs:681, 1300, 1780-1792`, `mcp_connect.rs:426-435`.
- **Rule violated:** `ui-dna.md` §1 Principle 5 (*"Status is never colour alone"*) & §3.7.

### P2-13. `mod.rs` camera-group `ComboBox` and verify-code `disabled_tip`
- **Where:** `mod.rs:1273, 1387-1398`
- **Current:** `camera_group_body` `ComboBox` lacks `paint_focus_ring`, `max_popup_height`, and `labelled_by`; disabled Primary `verify_code_submit` (`1273`) lacks `.disabled_tip(...)`.

### P2-14. `shortcut_settings.rs` *(listed separately in case grouped with `settings*`)*
- Mostly exemplary (§3.8), with three small gaps:
  1. `shortcut_settings.rs:324`: `Note::Reserved` warning is plain `p.warning` text without `Icon::Warning` (unlike `conflict()` at `369` — Principle 5).
  2. `shortcut_settings.rs:502, 504, 522-523`: off-scale `3` in `Margin::symmetric(space::SM as i8, 3)` and `3.0` dash gap.
  3. `shortcut_settings.rs:238-243, 376-394`: re-implements `theme::section_heading` inline; places Primary ("Use {key} here") left of Secondary Cancel (matches §3.8 text, differs from §3.3).

---

## P3 — Minor Token Hygiene, Off-Scale Literals & Subtle Drift

1. **Motion fade duration drift:** `shell.rs:663` (`HOVER_FADE_SECS = 0.1`) and `fullscreen.rs:42` (`FADE_SECS = 0.2`) vs `0.12` in `ui-dna.md` §4 and `theme.rs:1090`.
2. **Monospace size fragmentation (no `theme::text::MONO` token):** `theme.rs:2322` sets `TextStyle::Monospace = 12.0`, while callers hand-build `FontId` at `10.0` (`playback.rs:1737`), `10.5` (`notifications.rs:288`), `11.0` (`playback.rs:1474, 1541, 1596`), `11.5` (`add_camera.rs:1185, 1408`, `import.rs:537`, `playback.rs:1313`), `12.5` (`add_camera.rs:1880, 1897`, `import.rs:546`, `mcp_connect.rs:178, 517`), `14.0` (`fullscreen.rs:357`), and `16.0` (`playback.rs:1279`).
3. **Raw corner-radius literals:** `mcp_connect.rs:170` (`.corner_radius(6.0)` -> `radius::MD`/`CONTROL`), `about.rs:71` (`CornerRadius::same(16)` -> `radius::MODAL`), `playback.rs:1693, 1777, 1804, 1814, 1827` (`same(2)`/`same(3)` off-scale), `detect_overlay.rs:767, 778` (`2.0`), `icons.rs:978` & `playback.rs:1450` (`(side / 2.0) as u8` -> `radius::PILL`).
4. **Raw spacing / margin / size literals:**
   - `mcp_connect.rs:171` (`Margin::same(8)` -> `space::SM`).
   - `about.rs:77, 133, 329, 362, 390, 406, 479` (`26.0`, `2.0`, `12`, `8`, `6.0`).
   - `modal.rs:662, 1264, 1282, 1404` (`10.0`, `6`, `(14, 8)`).
   - `icons.rs:913` (`4.0`), `bridges.rs:636` & `import.rs:527, 561` (`2.0`).
   - `playback.rs:1599, 1643, 1691, 1734` (`4.0`, `10.0`); `playback_header.rs:235, 304` (`10.0`).
   - `shell.rs:280-281` (duplicates `theme::selected_row_bar`), `407-412`, `557` (proportional `bg_raised` keycap instead of `kbd_cap`), `633-635`, `761` (`11.0` icon), `802` (`15.0` icon), `1090-1096` (`5.0` off-scale).
   - `mod.rs:775` (`BAR_DIVIDER_W = 9.0` off-scale), `777, 780` (`232.0`/`28.0` duplicate `SIDEBAR_W`/`INPUT_H_SM`), `858` (`space::MD + 1.0` = 13 px off-scale), `868` (clips search hint instead of eliding).
   - `detect_overlay.rs:769` (`1.0` off-scale), `842` (`vec2(6.0, 2.0)` -> `S6, XXS`).
   - `clip_export.rs:155` & `update_dialog.rs:142` (`desired_height(6.0)` -> `space::S6`).
   - `audio.rs:210, 214` & `detect_overlay.rs:939, 946` (slider focus ring uses `radius::MD` 6 instead of `radius::CONTROL` 10).
5. **Toast, icon & button-style nits:**
   - `toast.rs:292`: `ToastKind::Success` uses `p.online` instead of `p.success`.
   - `toast.rs:385`: raw `4.0` left accent strip width -> `space::XS`.
   - `toast.rs:364`: `size::TOAST_CLOSE = 24.0` (`< 28` target; not listed in `ui-dna.md` §6 / §8 #8 exceptions).
   - `icons.rs:1052-1053` vs `ui-dna.md`: §3.4 says selected icon uses `text` (matches code), whereas §5 says selected icon uses `accent` (small spec contradiction).
   - `mcp_connect.rs:191, 444, 527, 556, 582`: calls `icon_text_button(..., None, ...)` with `icon = None`, producing the alternate Secondary button style (`ui-dna.md` §8 #2) inside Settings.

---

## Systemic Gaps in `theme.rs` Itself (Not Yet Listed in `ui-dna.md` §8)

Fixing these shared primitives resolves multiple call-site violations at once:

1. **`theme::error_notice` (`theme.rs:1279-1297`) omits the 16 px warning glyph** required by `ui-dna.md` §3.7 (*"a 16 px glyph and 12.5 px text"*).
2. **`theme::row_label` (`theme.rs:1308`) renders subtitles at `text::CAPTION` (11.5)** instead of `text::BODY_SM` (12.5) per `ui-dna.md` §3.7.
3. **`theme::DialogAction` (`theme.rs:2059-2095`) has no `danger_solid()` constructor**, preventing dialogs such as `device_sheet.rs:164` from using `DangerSolid` for destructive confirmations (§3.3).
4. **`theme::icon_text_button` `DangerSolid` (`theme.rs:1656-1659`) ignores `p.danger_fill_hover`** on hover (§3.3 table).
5. **`theme::section_heading` (`theme.rs:1114`) uses `theme::font(...).strong()`** instead of `theme::font_semibold(...)` (same weight bug as P0-5).
6. **Missing tokens driving literal/semantic drift:**
   - `theme::text::MONO = 12.0`
   - `theme::motion::FADE_SECS = 0.12`
   - `Palette::success_bg` (removes the blue `info_bg` + green `online` mismatch in `add_camera.rs:1822`)

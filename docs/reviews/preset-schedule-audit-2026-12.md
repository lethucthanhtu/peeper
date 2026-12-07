# Preset Schedule UI Audit (Owner Item 18 — 2026-12)

Code-verified design, craft, and accessibility audit of the Preset Schedule editor (`src/camdeck-app/src/ui/preset_schedule.rs`, host dialog wiring in `src/camdeck-app/src/ui/mod.rs`, view-model in `src/camdeck-app/src/preset_schedule.rs`, and `i18n/{en,vi}.rs`) against Peeper UI DNA, `DESIGN.md`, `brand.md`, `blueprint.md`, `theme.rs`, and WCAG 2.2 AA / AccessKit requirements.

- **Base commit:** `main` `35c1166` (v0.5.9)
- **Wave 6 resolution (2026-12-07):** All P0 items (#1–#4) and all in-file P1 items (#5–#14, including weekday hit targets bumped to `28×28` with `space::XS` `4 px` gap, keyboard toggle, AccessKit toggle/groups/TabList, and linked-camera deduplication) were fixed in `src/camdeck-app/src/ui/preset_schedule.rs`, `src/camdeck-app/src/preset_schedule.rs`, and the `Dialog::PresetSchedule` wiring in `src/camdeck-app/src/ui/mod.rs`. Cross-file items (`DialogsState::return_focus` for all dialogs, i18n wording in `i18n/{en,vi}.rs`, and remaining P2/P3 polish) stay tracked below.
- **Method:** Static code audit + WCAG contrast verification across Dark, Light, and all 8 derived `AccentPref` presets (including Rose, Green, Amber, Graphite).
- **Note on native popup UIA:** Per UI DNA §8.15, native OS popup viewports expose an empty UIA tree under eframe 0.37; AccessKit fixes below apply immediately to embedded fallbacks and kittest suites and will propagate automatically once per-viewport AccessKit lands.

---

## Resolution Status (2026-12-07)

| Status | Audit Items | Notes |
|---|---|---|
| **Fixed** | P0 #1–#4 | Left-to-right row Tab order, removed card-wide `0.62` opacity, `dialog_enter` / `text_edit_enter` Enter-to-save, AccessKit labels on Time and Preset inputs. |
| **Fixed** | P1 #5–#14 (in-file) | Disabled `Done` and `Run now` reason tooltips/descriptions, `2 px` danger focus/invalid borders + `Icon::Warning` + `Live::Polite`, selected camera row `p.text` Semibold + `selected_row_bar` + disabled `cant_leave` tabs, paused day strip + `3 px` inner segment radius + bordered segments + `2 px p.accent` now triangle + AccessKit strip summary, `FocusTarget` in `ScheduleEditorState` (empty/Add/Remove), responsive `avail_h` & `ScrollArea::both()`, truncated preset tooltip, `28×28` weekday & row icon buttons with `4 px` gap, `Role::TabList` / `Role::Group` containers. |
| **Fixed (bonus from P2)** | P2 #15, #17, #25 | Custom-painted weekday toggle chips with hover/pressed states & Semibold, `TextStyle::Monospace` on Time, `font_semibold(TITLE)` on header, omitted weekday suffix on strip when `now == None`. |
| **Open (P2 / cross-file)** | P1 #10 host part (`DialogsState::return_focus`), P2 #16 active-dot description nuance, P2 #18 (`i18n/{en,vi}.rs` `RailSchedule`/`FsSchedule`/`Done`→`Save`), P2 #19 (dynamic `master_label` / footer width / `bg_rail` outside `ScrollArea`), P2 #20 (`DragValue` input well visuals), P3 #21–#24 | Deferred to keep this lane strictly scoped to `preset_schedule.rs` and avoid cross-file/i18n churn. |

---

## Parallel-Lane Collision Map (Camera Labels)

Another lane is editing camera labels in `src/camdeck-app/src/ui/preset_schedule.rs` concurrently. Exact lines touching camera labels and camera rows:

- `preset_schedule.rs:230-288` (`camera_row`: camera `name`, `subtitle`, active dot)
- `preset_schedule.rs:291-337` (`camera_column`: `Key::PresetScheduleCameras`, `state.display_name(&cam.id)`, `camera_row` call, hover tooltip)
- `preset_schedule.rs:713-719` (`editor_pane` header closure: `state.display_name(device)`)
- `preset_schedule.rs:962` (test fixture camera names)

Findings inside those ranges are tagged **`[CAMERA-LABEL ZONE — PHASE 2]`**. **Phase 1** resolves every P0 and almost every P1 issue with **zero line overlap** against the camera-label lane.

---

## Ranked Gap List

### P0 — Critical (Broken Core Keyboard & WCAG AA Failures)

| Rank | Location (`file:line`) | Rule Broken | Evidence & Impact | Fix |
|---:|---|---|---|---|
| **1** | `ui/preset_schedule.rs:622-651` | UI DNA §6 (Tab order matches visual order); WCAG 2.4.3 | `schedule_row` puts `Remove`, `Run now`, and `day_chips` inside `Layout::right_to_left(Align::Center)`. Visual order is `Toggle → Time → Preset → [Mo..Su] → Run now → Remove`, but keyboard Tab jumps `Preset → Remove → Run now → Mo..Su` (and in narrow mode hits `Remove` before `Run now`). | Replace `right_to_left` with a computed leading spacer `(ui.available_width() - trailing_w).max(0.0)` and create `day_chips` (when `single`), then `Run now`, then `Remove` strictly left to right (matching `theme::dialog_actions` at `theme.rs:2171-2176`). |
| **2** | `ui/preset_schedule.rs:549-551` | UI DNA §1.6 & §6 (≥4.5:1 text, ≥3:1 UI); WCAG 1.4.3 & 1.4.11 | Card-wide `ui.set_opacity(OFF_ROW_OPACITY)` (`0.62`) composites every primitive over `bg_card`, breaking contrast on active/critical elements: selected day chip (`on_accent` on `accent_fill`) drops to **2.00:1 (Light)** / **4.02:1 (Dark)**; validation error text (`p.danger` on `bg_card`, `:672-676`, which still blocks saving!) drops to **2.86:1 (Dark)** / **3.04:1 (Light)**; unselected day-chip borders drop to **2.31:1 / 2.13:1**; light-mode rest icons drop to **2.93:1**; even the row's own `toggle_switch` is dimmed. | Remove card-wide `ui.set_opacity(0.62)`. Keep `toggle_switch`, validation errors, shadowed warnings, and action icons at 1.0 opacity. Style inactive row controls with opaque contrast-safe tokens (`p.text_muted` for inactive preset name; muted `bg_active` + `border_strong` + `p.text` semibold or full-opacity `accent_fill` on day chips). |
| **3** | `ui/preset_schedule.rs:566-580, 915-942`; `ui/mod.rs:1710-1721` | UI DNA §3.3 & §6, `DESIGN.md` (`dialog_enter`) | `show_body` never calls `theme::text_edit_enter` on time inputs, and `show_footer` never calls `theme::dialog_enter`. Pressing Enter does nothing (unlike Add camera, Bridges, and Settings). | Return a `BodyOutcome { msgs, field_enter, popup_was_open }` from `show_body`, and trigger Primary save in `show_footer` when `can_save && theme::dialog_enter(ui, body.field_enter, body.popup_was_open)`. |
| **4** | `ui/preset_schedule.rs:566-594` | UI DNA §1.6, §6, §7; WCAG 4.1.2 (Name, Role, Value) | Time `TextEdit` and Preset `DragValue` only call `.on_hover_text(...)` (mouse tooltip), giving them **no AccessKit label**. Screen readers announce an unnamed text box and a bare `"#1"` spinbutton without `"Preset"` or the resolved preset title. | Attach `accesskit_node_builder` labels (`Key::PresetScheduleTime` on Time `TextEdit`; `Key::PresetSchedulePreset` + resolved preset name as description on Preset `DragValue`). |

### P1 — High (Contrast, Accessibility, Validation, Disabled States & Layout)

| Rank | Location (`file:line`) | Rule Broken | Evidence & Impact | Fix |
|---:|---|---|---|---|
| **5** | `ui/preset_schedule.rs:923-926` | UI DNA §3.3 (`disabled_tip` on disabled Primary) | `DialogAction::primary(...).enabled(can_save)` omits `.disabled_tip(...)`. When a row has an error, the disabled Primary button gives zero explanation on hover. | Add `.disabled_tip(i18n::t(Key::PresetScheduleFixToSave))` (vi `"Sửa các dòng được đánh dấu để lưu."`, en `"Fix the highlighted rows to save."`). |
| **6** | `ui/preset_schedule.rs:635-642` | UI DNA §3.4 & §6 (disabled icon button explains why) | Disabled `Run now` (`target.is_none()`) still shows `"Run now"` as its tooltip instead of explaining why it cannot run (out of range, presets still loading, or preset `#N` missing on camera). | Choose specific disabled tooltip: `PresetScheduleInvalidPreset`, `PresetSchedulePresetsLoading`, or `PresetSchedulePresetMissing` (`"This camera has no preset #{n}."` / `"Camera chưa có vị trí #{n}."`). |
| **7** | `ui/preset_schedule.rs:510-517, 534-538, 664-690` | UI DNA §1.5 (not colour alone) & §6 (2 px `danger` border); Blueprint §6.2; WCAG 1.4.1 & 4.1.3 | `flag_invalid` uses `radius::MD` (6 px) on `radius::CONTROL` (10 px) inputs and `1.0 px` stroke even when focused; invalid row cards (`!row.is_valid()`) keep plain `p.border` (and missing weekdays show no visual outline despite `"Fix the highlighted rows"`); error lines lack `Icon::Warning` and have no AccessKit live region; shadowed warning also lacks `Live::Polite`. | Use `radius::CONTROL` and `2.0 px p.danger` stroke in `flag_invalid`; border invalid cards with `p.danger` (and outline empty `day_chips` in `p.danger`); prepend `Icon::Warning` (12 px, `p.danger`) to every validation line; mark validation messages and shadowed warnings with `accesskit_node_builder` `Live::Polite` / `Live::Assertive`. |
| **8** | `ui/preset_schedule.rs:247, 275` **`[CAMERA-LABEL ZONE — PHASE 2]`** | UI DNA §2.2, §6, §7 (≥4.5:1 on non-blue accents); `theme.rs:73-75` | Selected `camera_row` paints 14 px `p.accent` text on `p.accent_soft`. Fails 4.5:1 across non-blue accents: **Light Rose 4.16:1**, **Dark Graphite 4.26:1**, **Light Green 4.33:1**, **Dark Green 4.37:1**, **Light Amber 4.38:1**, **Dark Rose 4.41:1**. Also omits the 3 px left selection bar (`theme::selected_row_bar`). | *(Phase 2)* Draw selected `name` in `p.text` with `theme::font_semibold(text::BODY)` (>10:1 on all accents in both modes) and paint `theme::selected_row_bar(rect)` in `p.accent`. |
| **9** | `ui/preset_schedule.rs:341-449, 754-760` | UI DNA §1.5, §2.6 (inner radius), §6; Blueprint §5.6 & §6.5; WCAG 1.1.1 & 1.4.11 | 24 h day strip has no AccessKit summary (tooltip-only); still paints bright active coloured segments when master switch `mem.enabled == false`; segment fills (`gamma_multiply(0.45)`) measure **1.82–2.07:1 (Light)** / **2.16–2.97:1 (Dark)** vs `bg_input` (<3:1 UI contrast); lacks hour tick marks and Blueprint's `2 px p.accent` now-line + 6 px triangle (`1.5 px p.text` collides with `#preset` text); inner segment radius uses `6 px` inside a `6 px` frame with `3 px` inset (should be `3 px`). | Pass `enabled` to `day_strip_view` (show calm `"Schedule is off for this camera"` well when off); add `1 px tone_for` border with `3 px` radius on each segment; draw `border_strong` ticks + `p.text_muted` hour labels + `2 px p.accent` now-marker with 6 px triangle; add AccessKit summary label on the strip. |
| **10** | `ui/preset_schedule.rs:575-577, 796-814`; `ui/mod.rs:147-197, 1742-1748` | UI DNA §6 (focus returns to opener); Blueprint §5.8 & §7 | When a camera has 0 rows, `focus_first` stays `true` with nothing focused; clicking `Add schedule` does not move focus to the new row's Time field; removing a row drops focus; `DialogsState` never saves or restores opener focus when closing a dialog. | Replace `focus_first: bool` with `focus_target: Option<FocusTarget>` (`FirstControl`, `RowTime(usize)`, `AddButton`) so empty state focuses master switch/`Add`, Add focuses the new Time input, and Remove focuses the next row or `Add`. Save and restore `return_focus: Option<egui::Id>` in `DialogsState`. |
| **11** | `ui/preset_schedule.rs:835-838` | UI DNA §3.9 (85% height cap), §6 (150% scale), §7 (min window) | `avail_h = total.y.max(200.0)` overrides `modal::MIN_BODY_H` (`64.0`), pushing the sticky footer off-screen on short viewports (e.g. 150% zoom on 720p); `nav_w.clamp(176, 244) + 1 + content_w.max(200)` forces ≥377 px width and clips horizontally on narrow windows. | Clamp `avail_h = total.y.max(64.0)` and scale `nav_w` proportionally below 377 px (`(total.x * 0.34).clamp(176.0_f32.min(total.x * 0.4), 244.0)`, `content_w = (total.x - nav_w - 1.0).max(0.0)`). |
| **12** | `ui/preset_schedule.rs:612-617` | UI DNA §2.7 & §7 (truncated single-line label must show full text in tooltip) | `egui::Label::new(...).truncate()` on the preset name has no `.on_hover_text(...)`, hiding clipped preset names from users. | Chain `.on_hover_text(name)` (or show when `galley.elided`, matching `theme::nav_item`). |
| **13** | `ui/preset_schedule.rs:33, 584-594, 624-642` | UI DNA §6 (≥28×28 hit targets; focus ring on every focusable widget) & §7 | Row action buttons (`ICON_BTN = 24.0`) sit inside a `28 px` control line and fall below 28×28 needlessly; `DragValue` (`:584-590`) never draws `paint_focus_ring` when keyboard-focused; `DAY_BTN = 24×24` (from Blueprint §5.6) is not recorded in UI DNA §8. | Bump `ICON_BTN` to `size::BUTTON_H_SM` (`28.0`, update `WIDE_ROW_W` to `528.0`), call `theme::paint_focus_ring(ui, &preset_resp, radius::CONTROL)` when valid, and document `DAY_BTN = 24×24` in `docs/design/ui-dna.md` §8.8. |
| **14** | `ui/preset_schedule.rs:291-337` **`[PHASE 2]`**, `:472-501`, `:541-691` | UI DNA §1.6 & §6; ARIA 1.2 (`tab` in `tablist`, grouped row controls) | `camera_row` emits `Role::Tab` with no `Role::TabList` container; `day_chips` sits flat without a `Role::Group` (leaving `Key::PresetScheduleDays` unused); repeated rows emit identical `"Monday"` / `"Run now"` / `"Remove"` buttons with no row `Role::Group`. | Wrap `day_chips` in `Role::Group` labeled `PresetScheduleDays`; wrap each `schedule_row` in `Role::Group` with a row summary (`"07:00 · #1 Door"`); *(Phase 2)* wrap `camera_column` items in `Role::TabList`. |

### P2 — Medium (Interactive States, Typography, Microcopy & Alignment)

| Rank | Location (`file:line`) | Rule Broken | Evidence & Impact | Fix |
|---:|---|---|---|---|
| **15** | `ui/preset_schedule.rs:472-501` | UI DNA §2.7 (Semibold 600); hover/pressed feedback | `egui::Button::new(...).fill(fill)` overrides hover/active states so day chips never respond to hover or press; `RichText::new(...).color(fg).strong()` is a no-op in egui when `.color()` is set. | Custom-paint day chips: `accent_fill` → `accent_fill_hover` (on), `transparent` → `bg_hover` / `bg_active` (off), `theme::font_semibold(text::CAPTION)` when on, `paint_focus_ring(..., radius::MD)`, `PointingHand`, and `WidgetInfo::selected(Role::Button, true, on, day_name)`. |
| **16** | `ui/preset_schedule.rs:240-250, 283-286, 324-333` **`[CAMERA-LABEL ZONE — PHASE 2]`** | UI DNA §1.5 & §6; WCAG 4.1.2 | When `!mem.can_save()`, other camera rows stay `Sense::click()` and `enabled = true` in AccessKit while silently ignoring clicks/Enter; the active `p.accent` dot (`:283-286`) has no text/AccessKit equivalent. | *(Phase 2)* Use `Sense::hover()` and `enabled = !cant_leave` in `WidgetInfo`, visually soften blocked tabs (still ≥4.5:1), and expose active/paused status in the row's AccessKit description. |
| **17** | `ui/preset_schedule.rs:569, 716-718` (`:716-718` **`[PHASE 2]`**) | UI DNA §2.7, `DESIGN.md` (12 mono, Semibold 600) | Time input uses `FontId::monospace(text::BODY_SM)` (`12.5 px`) instead of `TextStyle::Monospace` (`12.0 px`); camera pane title uses `.font(theme::font(text::TITLE)).color(p.text).strong()` (no-op bold). | Use `egui::TextStyle::Monospace` at `:569`; *(Phase 2)* use `theme::font_semibold(text::TITLE)` at `:716-718`. |
| **18** | `i18n/vi.rs:894, 911, 940`; `i18n/en.rs:912` | `brand.md` (Vietnamese-first, no jargon); Blueprint §5.6 (`[Hủy] [Lưu]`) | `Key::RailSchedule` (`"Lịch preset của camera"`) and `Key::FsSchedule` (`"Lịch preset"`) mix English `"preset"` into Vietnamese, whereas the editor uses `"vị trí"`. Footer `"Done"` / `"Xong"` beside `"Cancel"` / `"Hủy"` obscures that changes commit on click. | Update `vi.rs:911` → `"Lịch vị trí của camera"` and `vi.rs:940` → `"Lịch vị trí"`; align footer Primary to `Key::Save` (`"Save"` / `"Lưu"`). |
| **19** | `ui/preset_schedule.rs:300-309` **`[PHASE 2]`**, `:725-751, 802-820, 927-940` | UI DNA §2.5 & §3.7 (label-left / control-right); alignment craft | Wide editor header hard-codes `inner_w - 230.0`; narrow header flips toggle LEFT of label; `Add schedule` + `PresetScheduleHoldHint` top-aligns 11.5 px caption next to a 34 px button; `show_footer` hard-codes `buttons_w = 224.0`, top-aligns the footer note, and can collapse `note_w` to `0.0`; `camera_column` places `ScrollArea` outside `bg_rail`, leaving a mismatched scrollbar gutter. | Measure `master_label` dynamically and keep label-left / toggle-right in narrow mode; place `PresetScheduleHoldHint` below `Add schedule` with `space::SM`; measure footer button width, vertically centre the note, and hide/wrap cleanly below `120 px`; *(Phase 2)* move `bg_rail` frame outside `ScrollArea`. |
| **20** | `ui/preset_schedule.rs:556, 584-590` | Visual consistency & craft | Time renders as a recessed `bg_input` field while sibling Preset (`DragValue`) renders as a grey `bg_hover` button and relies on a `button_padding.y = 3.0` hack. | Scope `bg_input` + `1 px border_strong` + `radius::CONTROL` visuals around `DragValue` so Time and Preset read as sibling inputs. |

### P3 — Polish & Craft

| Rank | Location (`file:line`) | Rule / Craft Note | Evidence & Fix |
|---:|---|---|---|
| **21** | `ui/preset_schedule.rs:624-642, 796-798` | Destructive affordance & safety | Trash sits 8 px from Play with instant deletion and no undo. Add `danger` hover tint on Trash and an optional inline `"Schedule removed · Undo"` calm bar (Esc dismisses it before closing dialog). |
| **22** | `ui/preset_schedule.rs:754-770` | Empty state clarity | When `mem.rows.is_empty()`, an empty 30 px day strip + 5 hour labels still take space above `"No scheduled positions yet."`; if a camera has 0 saved presets (`presets == Some(&[])`), nothing explains why `Run now` cannot work. Fold the empty message calmly into the strip area and add a muted no-presets hint. |
| **23** | `ui/preset_schedule.rs:32, 41, 43, 70, 86, 254, 273, 274, 307, 311, 433, 438, 656, 661, 671, 855, 867` | UI DNA §2.5 & §7 (no raw spacing/size literals) | Replace numeric literals with `space::*` / `size::*`, fix legend swatch corner radius (`438` → `3` px or `PILL`), and fix `single_line_min_w()` gap count (`6.0 * space::SM` when preset name is present). |
| **24** | `ui/preset_schedule.rs:804-811` | UI DNA §8.2 (divergent `icon_text_button` Secondary) | `Add schedule` uses `icon_text_button(Secondary)` (`bg_active` + `border`) instead of `theme::button(Secondary)` (`bg_hover` + `border_strong`). Fix in `theme.rs:1627-1638` during a theme pass or keep tracked under UI DNA §8.2. |
| **25** | `ui/preset_schedule.rs:757` | Calm accuracy | When local clock is unavailable (`now == None`), `now.map_or(Weekday::Mon, ...)` labels the strip `"Monday"` regardless of the real day. Omit the weekday suffix when `now.is_none()`. |

---

## Phased Fix Plan

### Phase 1 — Zero-Collision P0 + P1 Fixes (Safe in Parallel with Camera-Label Lane)

Touches **zero lines** in `preset_schedule.rs:230-337` or `:713-719`.

1. **`src/camdeck-app/src/preset_schedule.rs`**
   - Replace `focus_first: bool` with `focus_target: Option<FocusTarget>` (`FirstControl`, `RowTime(usize)`, `AddButton`) and update `add_row()` / `remove_row()` to set the next focus target cleanly.
2. **`src/camdeck-app/src/ui/preset_schedule.rs`** *(only `:29-121`, `:341-693`, `:724-942`, and `#[cfg(test)]`)*
   - Constants (`:29-96`): tokenize spacing literals, bump `ICON_BTN = size::BUTTON_H_SM` (`28.0`), update `WIDE_ROW_W = 528.0` and `single_line_min_w()`.
   - `day_strip_view` (`:341-449`): accept `enabled: bool` and `now: Option<(Weekday, u16)>`; render paused state cleanly; add `1 px tone_for` border + `3 px` inner radius on segments; draw `border_strong` ticks + `p.text_muted` labels + `2 px p.accent` now-line with 6 px top triangle; attach AccessKit summary label.
   - `day_chips` (`:460-501`): wrap in `Role::Group` (`PresetScheduleDays`); custom-paint hover/pressed states, `font_semibold` when selected, contrast-safe off-row look, `paint_focus_ring(..., radius::MD)`, and `WidgetInfo::selected`.
   - `flag_invalid` & `schedule_row` (`:509-693`):
     - `flag_invalid`: `radius::CONTROL`, `2.0 px p.danger` stroke.
     - Remove card-wide `ui.set_opacity(OFF_ROW_OPACITY)`; keep toggle, errors, warnings, and icons at 1.0 opacity.
     - Card border: `p.danger` on `!row.is_valid()`, `p.warning` on `shadowed`, else `p.border`; outline empty `day_chips` in `p.danger`.
     - Time `TextEdit`: `TextStyle::Monospace`, AccessKit label (`PresetScheduleTime`), capture `theme::text_edit_enter`.
     - Preset `DragValue`: `bg_input` well visuals, `paint_focus_ring(..., radius::CONTROL)`, AccessKit label (`PresetSchedulePreset`) + description (resolved name).
     - Truncated preset name: add `.on_hover_text(...)` tooltip.
     - **Tab order (`:622-651`):** remove `Layout::right_to_left`; insert computed spacer and emit `day_chips` (if `single`) → `Run now` (with specific disabled reason tooltip) → `Remove` left to right.
     - Wrap `schedule_row` in `Role::Group` with row summary.
     - Validation lines (`:664-678`): prepend `Icon::Warning` (12 px, `p.danger`) + `Live::Polite`/`Live::Assertive`; add `Live::Polite` to shadowed warning (`:679-690`).
   - `editor_pane` (`:724-821`), `show_body` (`:826-880`), `show_footer` (`:882-942`):
     - Dynamic `master_label` width and label-left/toggle-right in narrow mode; move `PresetScheduleHoldHint` below `Add schedule`; pass `mem.enabled` into `day_strip_view`; consume `focus_target`.
     - Clamp `avail_h = total.y.max(64.0)` and proportional `nav_w`/`content_w`.
     - Return `BodyOutcome`; wire `theme::dialog_enter` in `show_footer`; add `.disabled_tip(PresetScheduleFixToSave)`; switch Primary to `Key::Save`; vertically centre footer note with width guard.
3. **`src/camdeck-app/src/ui/mod.rs`**
   - Update `Dialog::PresetSchedule` host closure (`:1715-1716`) for `BodyOutcome`.
   - Save and restore `return_focus: Option<egui::Id>` in `DialogsState` (`:147-197`) so closing any dialog returns focus to its opener.
4. **`src/camdeck-app/src/i18n/{mod,en,vi}.rs`**
   - Fix `Key::RailSchedule` (`vi.rs:911` → `"Lịch vị trí của camera"`) and `Key::FsSchedule` (`vi.rs:940` → `"Lịch vị trí"`).
   - Add `PresetScheduleFixToSave`, `PresetSchedulePresetsLoading`, `PresetSchedulePresetMissing`, and `PresetScheduleOffNote` in both `en.rs` and `vi.rs`.
5. **`docs/design/ui-dna.md`**
   - Record `DAY_BTN = 24×24` (Blueprint §5.6) under §8 Open inconsistencies (entry 8).

### Phase 2 — Camera-Label Zone Fixes (Apply After Parallel Camera-Label Lane Merges)

Touches `preset_schedule.rs:230-337` and `:713-719`:

1. `camera_row` (`:230-288`): draw selected `name` in `p.text` (`font_semibold`) + `theme::selected_row_bar(rect)` in `p.accent`; make `cant_leave` non-clickable (`Sense::hover()`, `enabled = false` in `WidgetInfo`, muted visuals); expose active/paused status in AccessKit description; replace raw spacing literals.
2. `camera_column` (`:291-337`): move `Frame::new().fill(p.bg_rail)` outside `ScrollArea`; wrap camera rows in `Role::TabList` (`Key::PresetScheduleCameras`).
3. `editor_pane` title (`:713-719`): switch `.strong()` no-op to `theme::font_semibold(text::TITLE)`.

### Phase 3 — Optional P3 Craft Polish

- Inline `"Schedule removed · Undo"` bar (with `Esc` dismissal before closing dialog) and `danger` hover tint on Trash.
- Integrated empty-state strip + muted no-presets hint when `presets == Some(&[])`.

---

## Test Plan

### Unit Tests (`src/camdeck-app/src/ui/preset_schedule.rs`)

1. `off_row_and_day_chip_colors_meet_wcag_aa_in_both_modes_and_rose_accent`: assert contrast `>= 4.5` (text) and `>= 3.0` (UI borders/chips/errors) across `DARK`, `LIGHT`, and derived `Rose`, `Amber`, `Green`, `Graphite` accents — directly guarding against the 2.00:1 off-row and 4.16:1 Light Rose regressions.
2. `day_strip_segments_meet_ui_contrast_and_inner_radius`: assert segment stroke/fill contrast and inner radius (`radius::MD - 3`).
3. `enter_saves_when_valid_and_does_nothing_when_invalid`: test `show_footer` with `field_enter` and `dialog_enter`.
4. `disabled_done_and_run_now_carry_reason_tooltips`: assert `PresetScheduleFixToSave`, `PresetSchedulePresetsLoading`, `PresetSchedulePresetMissing`, and `PresetScheduleInvalidPreset` tooltips.
5. `narrow_and_short_viewports_never_overflow`: render `show_body` + `show_footer` at `(340, 260)` and at `1.5×` zoom, asserting zero overflow past viewport bounds.
6. `paused_master_switch_hides_active_strip_segments`: verify `!mem.enabled` draws the paused note instead of active segments, and `now == None` omits the weekday suffix.
7. Update `the_row_sizes_follow_the_blueprint` for `ICON_BTN == size::BUTTON_H_SM` (`28.0`) and `WIDE_ROW_W == 528.0`.

### Integration / kittest & AccessKit Tests (`src/camdeck-app/tests/ui_accesskit.rs`)

1. `preset_schedule_tab_order_matches_visual_left_to_right`: Tab across a wide single-line row and assert `rect.center().x` increases monotonically (`Toggle < Time < Preset < Mo..Su < Run now < Remove`), and on a narrow row (`Run now < Remove` before line 2 `Mo..Su`).
2. `preset_schedule_inputs_and_groups_have_accesskit_names_and_live_errors`: query Time by `Role::TextInput` + label `PresetScheduleTime`, Preset by `PresetSchedulePreset`, weekday container by `Role::Group` (`PresetScheduleDays`), enter `"25:99"` and verify live error node + alert glyph, and verify duplicate-time `Live::Polite` shadowed warning.
3. `preset_schedule_enter_saves_and_esc_closes_returning_focus`: inside `modal::show_window`, focus an opener button → open dialog → verify initial focus (both with rows and with 0 rows) → verify `Enter` emits `SavePresetSchedule` and `Esc` emits `CloseDialog` and restores focus to the opener.
4. `preset_schedule_add_and_remove_manage_focus`: click `Add schedule` → focus lands on the new row's Time field; click `Remove` → focus moves cleanly to the next row or `Add schedule`.
5. *(Phase 2)* `preset_schedule_camera_column_exposes_tablist_and_blocked_state`: verify `Role::TabList` wraps `Role::Tab` items and invalid edits disable non-selected camera tabs in AccessKit.

# Preset Schedule UI Audit (Owner Item 18 — 2026-12)

Code-verified design, craft, and accessibility audit of the Preset Schedule editor (`src/camdeck-app/src/ui/preset_schedule.rs`, host dialog wiring in `src/camdeck-app/src/ui/mod.rs`, view-model in `src/camdeck-app/src/preset_schedule.rs`, schedule deduplication in `src/camdeck-app/src/state.rs` and `src/camdeck-app/src/composition/ptz_routing.rs`, and `i18n/{en,vi}.rs`) against Peeper UI DNA (`docs/design/ui-dna.md`), `DESIGN.md`, `brand.md`, `blueprint.md`, `theme.rs`, and WCAG 2.2 AA / AccessKit requirements.

- **Original audit base:** `main` `35c1166` (v0.5.9)
- **Wave 6 resolution (2026-12-07):** All P0 items (#1–#4), all in-file P1 items (#5–#14), weekday hit targets (`28×28`, `space::XS` `4 px` gap, keyboard toggle, AccessKit toggle state), linked-camera deduplication & physical-camera schedule deduplication, and QC follow-ups were fixed and verified with unit + kittest/AccessKit tests. Remaining P2/P3 and cross-file items are listed under [Remaining Open Items](#remaining-open-items).
- **Method:** Static code audit + automated WCAG AA contrast checks across Dark, Light, and all 8 `AccentPref::ALL` presets (`Blue`, `Teal`, `Green`, `Amber`, `Rose`, `Violet`, `Graphite`, `Windows`).
- **Note on native popup UIA:** Per UI DNA §8.15, native OS popup viewports expose an empty UIA tree under eframe 0.37; AccessKit fixes apply immediately to embedded fallbacks and kittest suites and will propagate automatically once per-viewport AccessKit lands.

---

## Resolved Items (P0, In-File P1, and QC Follow-Ups)

| Status | Audit Item | Summary of Resolution |
|---|---|---|
| **Fixed** | **P0 #1** — Row Tab order | Replaced `Layout::right_to_left` in `schedule_row` with a computed leading spacer so visual order and keyboard Tab order match left to right (`Toggle → Time → Preset → [Mo..Su] → Run now → Remove`). |
| **Fixed** | **P0 #2** — Off-row contrast | Removed card-wide `ui.set_opacity(0.62)`. Inactive rows keep `toggle_switch`, errors, warnings, and action icons at 1.0 opacity, and off-row selected day chips use opaque `bg_active` + `border_strong` + `p.text` Semibold (≥4.5:1 text, ≥3:1 UI across Dark, Light, and all 8 `AccentPref::ALL` accents). |
| **Fixed** | **P0 #3** — Enter-to-save | Added `BodyOutcome` (`show_body_with_tiles` + `show_footer_outcome`), wired `theme::text_edit_enter` and `theme::dialog_enter` in `ui/mod.rs` (`Dialog::PresetSchedule`). Pressing Enter on an invalid Time field disables `TextEdit`'s return-key focus surrender so focus stays on Time and bumps the validation error live region to `Live::Assertive`. |
| **Fixed** | **P0 #4** — Input AccessKit labels | Attached `accesskit_node_builder` labels (`PresetScheduleTime`, `PresetSchedulePreset`) and descriptions (error text when invalid, resolved preset name when valid) to Time `TextEdit` and Preset `DragValue`, with stable `id_salt` scoping so validation layout changes never drop Time focus. |
| **Fixed** | **P1 #5** — Disabled Primary tooltip | `show_footer_outcome` attaches `.disabled_tip(...)` from `first_invalid_reason(&mem.rows)` so a disabled **Done** button explains the blocking validation error. |
| **Fixed** | **P1 #6** — Disabled `Run now` reason | `run_now_disabled_reason` gives disabled **Run now** buttons a specific tooltip and AccessKit description (`PresetScheduleInvalidPreset`, `PtzNoPresets`, or `PadNoPreset`), while keeping `PresetScheduleRunNow` as the AccessKit button label. |
| **Fixed** | **P1 #7** — Validation styling & live regions | `flag_invalid` uses `2 px p.danger` with `radius::CONTROL`; invalid cards use `p.danger` borders; empty `day_chips` outline in `p.danger`; validation lines prepend `Icon::Warning` and expose `Live::Polite` (or `Live::Assertive` on invalid Enter); shadowed warnings expose `Live::Polite`. |
| **Fixed** | **P1 #8** — Selected camera row contrast & tab state | `camera_row` paints selected names in `p.text` Semibold (`theme::font_semibold(text::BODY)`) with `theme::selected_row_bar(rect)` in `p.accent`, exposes `Role::Tab` with AccessKit `is_selected` state (not a toggle), and uses `Sense::hover()` + `enabled = false` when `!mem.can_save()`. |
| **Fixed** | **P1 #9** — Day strip contrast, paused state & AccessKit | `day_strip_view` shows a calm paused well when `!mem.enabled`, omits the weekday suffix when `now == None`, uses `STRIP_SEG_RADIUS` (`radius::MD - 3`) with `1 px tone_for` borders, `border_strong` ticks + `p.text_muted` hour labels, a `2 px p.accent` now-line + top triangle, and an AccessKit summary label. |
| **Fixed** | **P1 #10 (in-file)** — Editor focus targets | Replaced `focus_first: bool` with `FocusTarget` (`FirstControl`, `RowTime(usize)`, `AddButton`) in `ScheduleEditorState` (`src/camdeck-app/src/preset_schedule.rs`) so empty state, Add, and Remove place focus cleanly. |
| **Fixed** | **P1 #11** — Short/narrow viewport overflow | Clamped `avail_h = total.y.max(64.0)`, scaled `nav_w` proportionally below 377 px, and switched the editor pane to `ScrollArea::both()`. |
| **Fixed** | **P1 #12** — Truncated preset name tooltip | Chained `.on_hover_text(&name)` onto truncated preset name labels in `schedule_row`. |
| **Fixed** | **P1 #13** — Hit targets & `DragValue` focus ring | Bumped weekday toggle chips (`DAY_BTN_W/H`) and row action icons (`ICON_BTN`) to `size::BUTTON_H_SM` (`28×28`) with `DAY_GAP = space::XS` (`4 px`), and painted the focus ring on Preset `DragValue` in both valid and invalid states (inset `2 px p.accent` inside `2 px p.danger` when invalid). |
| **Fixed** | **P1 #14** — AccessKit groups & `TabList` | Wrapped `camera_column` rows in `Role::TabList` (`PresetScheduleCameras`), `day_chips` in `Role::Group` (`PresetScheduleDays`), and each `schedule_row` in `Role::Group` with its row summary. |
| **Fixed** | **Bonus P2 #15, #17, #25 & Linked Cameras** | Custom-painted weekday toggle chips with hover/pressed/Semibold states; `TextStyle::Monospace` on Time; `font_semibold(TITLE)` on header; unambiguous serial grouping (`group_by_serial` in `ptz_routing.rs`), empty-serial normalisation (`normalize_serial`), group preset lookup (`group_presets`), twin schedule migration/deduplication (`state.rs`), and dirty-editor id stability (`sync_open_device`). |

---

## Remaining Open Items

### P2 — Medium (Deferred / Cross-File)

| Rank | Location | Rule / Issue | Proposed Fix |
|---:|---|---|---|
| **10 (host)** | `src/camdeck-app/src/ui/mod.rs` (`DialogsState`) | UI DNA §6 (focus returns to opener) | Save and restore `return_focus: Option<egui::Id>` in `DialogsState` when closing dialogs (cross-dialog host change, outside this lane). |
| **16 (partial)** | `ui/preset_schedule.rs` (`camera_row`) | UI DNA §1.5 (not colour alone) | `cant_leave` non-clickable state and subtitle AccessKit description are fixed; the active `p.accent` dot still relies on schedule count text rather than an explicit active/paused status word in the description. |
| **18** | `src/camdeck-app/src/i18n/{en,vi}.rs` | `brand.md` (Vietnamese-first); Blueprint §5.6 | `Key::RailSchedule` (`"Lịch preset của camera"`) and `Key::FsSchedule` (`"Lịch preset"`) mix English `"preset"` into Vietnamese; footer Primary reads `"Done"` / `"Xong"` rather than `"Save"` / `"Lưu"`. |
| **19** | `ui/preset_schedule.rs` (`camera_column`, `editor_pane`, `show_footer`) | UI DNA §2.5 & §3.7 alignment | Wide header still uses `inner_w - 230.0`, `Add schedule` + `PresetScheduleHoldHint` top-align next to each other, `show_footer` estimates `buttons_w` with a fixed formula, and `camera_column` keeps `ScrollArea` outside `bg_rail`. |
| **20** | `ui/preset_schedule.rs` (`schedule_row`) | Visual consistency | Preset `DragValue` uses default button-like styling instead of recessed `bg_input` + `border_strong` well visuals matching Time `TextEdit`. |

### P3 — Polish & Craft

| Rank | Location | Note |
|---:|---|---|
| **21** | `ui/preset_schedule.rs` (`schedule_row`) | Add `danger` hover tint on Trash and optional inline `"Schedule removed · Undo"` calm bar. |
| **22** | `ui/preset_schedule.rs` (`editor_pane`) | Fold the empty-state message into the day strip area and show a muted hint when `presets == Some(&[])`. |
| **23** | `ui/preset_schedule.rs` | Replace remaining minor layout literals (`14.0`, `230.0`, `32.0`) and refine `single_line_min_w` gap accounting when a preset name is shown. |
| **24** | `ui/preset_schedule.rs` (`editor_pane`) & `ui/theme.rs` | `Add schedule` uses `icon_text_button(Secondary)` tracked under UI DNA §8.2. |

---

## Verified Tests

### Unit Tests (`src/camdeck-app/src/ui/preset_schedule.rs`)

- `the_row_sizes_follow_the_ui_dna_minimums`
- `a_drawn_row_is_36_high_on_one_line_and_72_when_the_days_wrap`
- `off_row_and_day_chip_colors_meet_wcag_aa_in_both_modes_and_all_accents` (checks Dark & Light across all 8 `AccentPref::ALL` presets)
- `rendered_weekday_chips_meet_ui_dna_minimum_size_and_gap_in_both_languages`
- `disabled_done_and_run_now_carry_reason_tooltips`
- `enter_saves_when_valid_and_does_nothing_when_invalid`
- `narrow_and_short_viewports_never_overflow`
- `linked_cameras_dedupe_five_entries_to_three_physical_cameras`
- `linked_pair_keeps_the_provider_that_has_presets`
- `canonical_device_maps_linked_twin_to_preset_provider`
- `empty_tile_serial_falls_back_to_state_names`
- `sync_open_device_loads_twin_schedule_keeps_dirty_id_stable_and_never_runs_two_schedules`
- `group_presets_reads_from_preset_owner_when_capability_and_presets_differ`
- `invalid_drag_value_paints_both_danger_border_and_focus_ring`

### Unit Tests (`src/camdeck-app/src/state.rs`)

- `schedule_saved_on_cloud_twin_follows_the_canonical_lan_camera_without_duplicates`
- `blank_serials_never_link_cameras_for_schedules`

### Unit Tests (`src/camdeck-app/src/composition/ptz_routing.rs`)

- `group_by_serial_refuses_ambiguous_suffix_merges_regardless_of_order`
- `match_cloud_by_serial_rejects_ambiguous_suffix_candidates`

### Integration / kittest & AccessKit Tests (`src/camdeck-app/tests/ui_accesskit.rs`)

- `preset_schedule_row_controls_work_via_accesskit`
- `preset_schedule_weekday_buttons_size_spacing_keyboard_and_accesskit`
- `preset_schedule_dedupes_linked_cameras_and_binds_preset_provider` (asserts `Role::TabList`, deduplicated tabs, and `is_selected` without `toggled`)
- `preset_schedule_tab_order_accesskit_labels_live_errors_and_focus` (asserts left-to-right visual/Tab order, AccessKit labels, `Live::Polite` error, Enter on invalid Time keeping focus with error description, and Add/Remove focus)

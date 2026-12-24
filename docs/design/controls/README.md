# Controls & Gamepad Redesign (Owner Item 14)

Design specification, code-verified gap list, three interactive HTML mockups, recommendation, and implementation plan for unifying keyboard shortcuts and full-coverage gamepad remapping in Peeper.

- **Base commit:** `main` `35c1166` (v0.5.9)
- **Design ground truth:** [`docs/design/ui-dna.md`](../ui-dna.md), [`DESIGN.md`](../../../DESIGN.md), [`docs/design/brand.md`](../brand.md), [`docs/design/blueprint.md`](../blueprint.md), [`src/camdeck-app/src/ui/theme.rs`](../../../src/camdeck-app/src/ui/theme.rs)
- **Interactive mockups (self-contained, Peeper dark style):** open [`index.html`](index.html) or any option directly:
  - [`option-a-controls-subtabs.html`](option-a-controls-subtabs.html) — **Option A: Unified `Controls` tab with `Keyboard | Gamepad` sub-tabs (Recommended)**
  - [`option-b-controls-matrix.html`](option-b-controls-matrix.html) — Option B: Unified `Controls` tab with dual-column side-by-side matrix
  - [`option-c-separate-tabs.html`](option-c-separate-tabs.html) — Option C: Keep separate `Gamepad` and `Shortcuts` tabs (10-tab rail)

---

## (a) Code-Verified Gap List

### 1. Action Registry Coverage vs Current Gamepad Support

`ActionId` (`src/camdeck-app/src/actions/id.rs`, with `ActionId::ALL`) defined **21 actions** at the base commit, across 5 categories (`View`, `Layout`, `Camera`, `Ptz`, `App`). The table lists those 21. The registry has grown since: `ActionId::ALL` now has 30 (the quick controls, `PresetSchedule`, `DeviceSheet` and `ShowShortcuts` were added). Meanwhile `gamepad::mapping::Action` (`src/camdeck-app/src/gamepad/mapping.rs:10-24`) is a separate, closed **12-action enum** where only 3 actions map cleanly to the registry:

| # | `ActionId` (`actions/id.rs`) | Stable ID | Category | Trigger | Default Key | Current Gamepad Support |
|---|---|---|---|---|---|---|
| 1 | `Fullscreen` | `view.fullscreen` | View | Press | `F` | Supported (`Action::Fullscreen`, `South`; `dispatch::run` delegates backward to `ui::pad::action`) |
| 2 | `FocusNext` | `view.focus_next` | View | Press | `.` | Partial (`Action::Next` `RB`: cycles camera only in fullscreen; pages grid otherwise, `ui/pad.rs:257-269`) |
| 3 | `FocusPrev` | `view.focus_prev` | View | Press | `,` | Partial (`Action::Prev` `LB`: same split behavior, `ui/pad.rs:257-269`) |
| 4 | `Search` | `view.search` | View | Press | `Ctrl+K` | Missing |
| 5 | `Notifications` | `view.notifications` | View | Press | `N` | Missing |
| 6 | `Layout1` | `layout.1` | Layout | Press | `1` | Missing (only cyclic `Action::Layout` on `Select`, `ui/pad.rs:252-256`) |
| 7 | `Layout4` | `layout.4` | Layout | Press | `2` | Missing |
| 8 | `Layout9` | `layout.9` | Layout | Press | `3` | Missing |
| 9 | `Layout16` | `layout.16` | Layout | Press | `4` | Missing |
| 10 | `Snapshot` | `camera.snapshot` | Camera | Press | `S` | Supported (`Action::Snapshot`, `West`; `dispatch::run` delegates to `ui::pad::action`) |
| 11 | `Record` | `camera.record` | Camera | Press | `R` | Missing |
| 12 | `Mute` | `camera.mute` | Camera | Press | `M` | Supported (`Action::Audio`, `North`: tap mutes, hold+D-pad recalls preset 1–4, `controller.rs:223-240`) |
| 13 | `Talk` | `camera.talk` | Camera | Hold | `Space` | Missing (`ui/mod.rs:608-613` only checks tile/fullscreen mic and `keys.talk`) |
| 14–17 | `PtzUp/Down/Left/Right` | `ptz.*` | PTZ | Hold | Arrows | Analog-only hard-coded left stick (`controller.rs:253`); not digitally bindable |
| 18–19 | `PtzZoomIn/Out` | `ptz.zoom_*` | PTZ | Hold | `+`/`=`, `-` | Missing (LT/RT drive **digital** tile zoom only; `controller.rs:309` hard-codes optical `zoom = 0.0`) |
| 20 | `Eco` | `app.eco` | App | Press | `Ctrl+E` | Missing |
| 21 | `Settings` | `app.settings` | App | Press | `Ctrl+,` | Missing |

**Important non-regression constraint (8 pad-only behaviors):** Replacing `gamepad::mapping::Action` with only `ActionId` would break ADR-0022 navigation: `Back` (`East`, only action allowed over modals at `ui/pad.rs:174-175, 213-223`), `More` (`Start`, `:247-251`), `CycleLayout` (`Select`, `:252-256`), `PrevPage`/`NextPage` (`:266-267`), 2D grid step `GridUp/Down/Left/Right` (`:270-282, 301-323`), `Preset(1..=4)` (`controller.rs:223-240`), and analog zoom/pan (`controller.rs:287-298`). The gamepad target type must therefore be a union: `PadTarget::App(ActionId)` + `PadTarget::Nav(PadNavAction)`.

### 2. Gaps in Input Handling, Capture, Conflicts, Persistence & UI DNA

| Area | Location (`file:line`) | Gap |
|---|---|---|
| **Disconnected dispatch** | `gamepad/mapping.rs:10-24`, `actions/dispatch.rs` (`run`) | Closed 12-action pad enum; `dispatch::run` delegates backward into `ui::pad::action` instead of gamepad dispatching through `actions::dispatch::run`. |
| **Triggers unmappable** | `gamepad/gilrs_source.rs:115-133, 135-141` | `LeftTrigger2` / `RightTrigger2` return `None` as digital buttons and are only read as analog zoom axes. No digital press/release threshold with hysteresis (`>= 0.50` / `<= 0.35`). |
| **No `Trigger::Hold` support** | `gamepad/controller.rs:232`, `ui/mod.rs:608-613`, `gamepad/controller.rs:309` | Button releases are discarded (`(_, false) => {}`) except `Audio`. Held `Talk` and held digital `Ptz*` cannot work; optical PTZ zoom is hard-coded `0.0`. |
| **Modal/lightbox bypass** | `ui/pad.rs:72` | `modal` omits `state.notifications.viewing_picture.is_some()` and `egui::Popup::is_any_open(ctx)` (unlike `main_window_free` and `gate_open` in `actions/dispatch.rs`), so pad buttons fire behind the lightbox. |
| **Capture leaks on tab switch / close** | `ui/settings.rs:236-240, 366-368`, `ui/mod.rs:467-480` | `mem.shortcuts.clear()` runs on tab switch and reopen, but `Controller::capture` is never cancelled — leaving capture armed invisibly after leaving the tab or closing Settings. |
| **Capture ignores `enabled == false`** | `gamepad/controller.rs:203-209` | Capture runs before the `if !active` guard, mutating bindings even while gamepad input is disabled. |
| **Capture mutates before UI conflict check** | `gamepad/controller.rs:203-208`, `ui/pad.rs:181` | `Controller::event` immediately calls `self.bindings.bind(...)` and emits `Command::Bound`, preventing inline conflict confirmation in the UI. |
| **Silent conflict swap (UI DNA #19)** | `gamepad/mapping.rs:148-156`, `docs/design/ui-dna.md:456-458, 627-629` | Binding an input already in use silently swaps the two actions with zero warning, contradicting the inline conflict row pattern in `shortcut_settings.rs:344-396`. |
| **Old `selectable_label` UI (UI DNA #20)** | `ui/pad_settings.rs:189-214`, `docs/design/ui-dna.md:630-633` | Remap list is hidden in a closed `CollapsingHeader` with a raw 2-column `Grid` and `selectable_label` instead of `theme::settings_row`, `theme::kbd_cap`, dashed `capture_cell`, and `[Reset] [Change]` buttons. |
| **No Esc/Tab cancel or focus return** | `ui/pad_settings.rs:50-245` | Pressing `Esc` during pad capture closes Settings (and leaves capture armed); `Tab` does not cancel capture; focus is never restored to the row's `Change` button. |
| **No Clear / Unbind or per-action Reset** | `gamepad/mapping.rs:94-157`, `ui/pad_settings.rs:195-239`, `ui/shortcut_settings.rs:410-493` | `Bindings` cannot store an unbound action (`[]`); neither Gamepad nor Shortcuts exposes a `Clear` action to unbind cleanly. Only a global pad reset exists. |
| **Unconfirmed global Reset** | `ui/pad_settings.rs:227-239` | `PadReset` is always enabled and wipes all bindings + analog settings in one click with no confirmation (unlike `shortcut_settings.rs:270-314`). |
| **Config format & lenient serde** | `src/camdeck-config/src/model.rs:154-225` | `GamepadConfig.bindings` is `BTreeMap<String, String>` (cannot represent `[]` unbound or multi-bind) and lacks the lenient deserializer that `ShortcutsConfig` has (`:198-225`). |
| **Missing AccessKit spoken names & live regions** | `gamepad/mod.rs:82-110`, `ui/pad_settings.rs:160-168, 207` | `PadButton::glyph()` returns symbols (`"D-pad ↑"`, `"A / Cross"`), `selectable_label` omits the action name, sliders (`deadzone`, `ptz_speed`) have no AccessKit labels, and zero `Live::Polite`/`Live::Assertive` regions exist. |
| **Weak analog & controller UX** | `ui/pad_settings.rs:101-185, 248-290`, `gamepad/controller.rs:122-136, 253` | Redundant 6-item static keycap grid uses dual glyphs instead of `glyph_for(kind)`; no glyph-style preference (`Auto/Xbox/PS`), no stick swap or trigger-mode choice, deadzone slider shows `0.20` without `%`, and stick test wells omit the deadzone ring. |
| **Non-scrolling Settings nav rail** | `src/camdeck-app/src/ui/settings.rs:296-319` | Nav rail is a fixed `allocate_ui_with_layout` with no `ScrollArea`. At `min_size(540, 400)` (`avail_h = 348 px`), adding Accounts & bridges and MCP overflows the rail! |

---

## (b) Settings Tab Bar Math & Three Design Options

### Settings Nav Rail Budget (with Parallel Settings Lane)

The Settings dialog (`ui/mod.rs:1437-1448`) has `min_size(540, 400)` (`avail_h = 348 px` below the 52 px header) and `default_size(940, 680)` (`avail_h = 628 px`). Each `theme::nav_item` is `38 px` tall with `2 px` vertical gap and `24 px` rail padding (`settings.rs:307-310`), giving:

```text
H(N) = 24 + 38*N + 2*(N - 1) = 22 + 40*N
```

| Tab Bar Configuration | Tabs `N` | Rail Height `H(N)` | Margin at `min_size` (`348 px`) | Margin at `default_size` (`628 px`) |
|---|---:|---:|---:|---:|
| Current v0.5.9 (`35c1166`) | 8 | 342 px | +6 px (barely fits) | +286 px |
| **Accounts + MCP added; Gamepad + Shortcuts merged → `Controls`** | **9** | **382 px** | **−34 px** (1 tab scrolls) | **+246 px** |
| Accounts + MCP added; Gamepad & Shortcuts kept separate | 10 | 422 px | −74 px (2 tabs clipped/scroll) | +206 px |

**Mandatory rail safeguard (all options):** Wrap the Settings left nav rail (`settings.rs:296-319`) in `egui::ScrollArea::vertical().id_salt("camdeck.settings.nav")` so neither 9 tabs nor 150% DPI scaling can ever clip bottom tabs at `min_size(540, 400)`.

---

### Option A — Unified `Controls` Tab with `Keyboard | Gamepad` Sub-Tabs *(Recommended)*

- **Mockup:** [`option-a-controls-subtabs.html`](option-a-controls-subtabs.html)
- **Nav bar (9 tabs):** Appearance, Storage, Notifications, **Controls**, Detection, Accounts & bridges, MCP, Start-up & updates, Advanced.
- **Layout:** A `theme::segmented_control_named` switcher (`Keyboard` | `Gamepad`) sits at the top of the `Controls` pane (matching the segmented pattern already used in `Appearance` and `Notifications`).
  - **Keyboard:** Preserves the exact shipped `shortcut_settings.rs` categorized cards (View, Layout, Camera, PTZ, App), adding an inline `Clear binding` Ghost button inside the capture bar so resting rows stay clean at 540 px.
  - **Gamepad:**
    1. **Controller card:** `Use gamepad` toggle, connected controller status row (green dot + controller name + `Auto | Xbox | PS` glyph-style selector, or calm offline status when disconnected), and collapsible **Live test** showing stick wells with a **live dashed deadzone ring** + trigger bars with a 50% digital bind threshold line.
    2. **Sticks & triggers card:** `Deadzone` (`%`), `PTZ speed` (`%`), `Triggers` segmented (`Digital zoom` | `Optical PTZ` | `Buttons`), `Invert vertical tilt`, `Swap left and right sticks`, `Accept input in background`.
    3. **Categorized binding cards** (`View`, `Layout`, `Camera`, `PTZ`, `App`, `Navigation & presets`): 1:1 visual and keyboard/a11y parity with `Keyboard` — `kbd_cap` (or `Not set` in `text_faint`), reserved `Reset` Ghost slot, Secondary `Change` (`Cancel` while capturing), dashed `accent_soft`/`accent` `"Press a button…"` capture cell, inline `Clear binding` during capture, inline warning conflict box (`Icon::Warning` + consequence + Primary `"Use {input} here"` + Cancel), and in-place confirmed `"Reset all gamepad controls"`.
- **Pros:** Keeps the rail at 9 tabs; one clear mental model ("Controls") for all input remapping; full card width (287–670 px) so 540 px min width and 150% text scale pass cleanly; keyboard-only users never see gamepad clutter; maximum component reuse between Keyboard and Gamepad.
- **Cons:** One extra click (`Gamepad` segment) to reach gamepad settings when Keyboard is selected (mitigated by remembering the last active sub-tab in `SettingsState` and/or auto-opening `Gamepad` if navigated via a connected-pad notice).

### Option B — Unified `Controls` Tab with Side-by-Side Dual-Column Matrix

- **Mockup:** [`option-b-controls-matrix.html`](option-b-controls-matrix.html)
- **Nav bar (9 tabs):** Same 9 tabs as Option A.
- **Layout:** Compact collapsible "Controller settings" card at the top, followed by categorized 3-column tables (`Action` | `Keyboard` | `Gamepad`) so both bindings for every action are visible simultaneously.
- **Pros:** Instant side-by-side comparison at 940 px width; no sub-tab switching.
- **Cons:** **Fails narrow-width ergonomics** — at `MIN_W = 540 px`, card inner width is only `287 px` (`540 - 183.6 nav - 1 divider - 36 pane pad - 32 card pad`), where two caps + two Change buttons + two reserved Reset slots cannot fit on one line, forcing every row into a noisy 3-line vertical stack; forces keyboard-only users to scan an empty Gamepad column and hardware card; pad-only navigation actions leave empty `—` cells in the Keyboard column.

### Option C — Keep Separate `Gamepad` and `Shortcuts` Tabs (10-Tab Rail)

- **Mockup:** [`option-c-separate-tabs.html`](option-c-separate-tabs.html)
- **Nav bar (10 tabs):** Appearance, Storage, Notifications, **Gamepad**, **Shortcuts**, Detection, Accounts & bridges, MCP, Start-up & updates, Advanced.
- **Layout:** Identical upgraded Gamepad pane as Option A, kept as its own top-level Settings tab beside `Shortcuts`.
- **Pros:** Smallest change to `SettingsSection` enum and existing shortcut tests; users searching the rail specifically for "Gamepad" see it immediately.
- **Cons:** Pushes the Settings rail to **10 tabs (422 px)**, overflowing `min_size` by 74 px (hiding the last 2 tabs below the fold); splits two views of the exact same 21-action registry across two sibling tabs, inviting future visual and behavioral drift (the root cause of UI DNA inconsistencies #19 and #20).

---

## (c) Recommendation

**Adopt Option A — Unified `Controls` tab with `Keyboard | Gamepad` segmented sub-tabs.**

1. **Right-sizes the new Settings rail:** With Accounts & bridges and MCP gaining top-level tabs, merging Shortcuts + Gamepad into `Controls` holds the rail to 9 tabs (saving 40 px) and pairs cleanly with making the rail vertically scrollable for 400 px min-height and 150% DPI safety.
2. **Survives 540 px and 150% text scale without compromise:** Unlike the dual-column matrix (Option B), single-device rows preserve Peeper's exact `settings_row` + `kbd_cap` + reserved `Reset` slot geometry and keep keyboard-only users completely free of controller noise.
3. **Eliminates drift by construction:** Sharing `capture_cell`, `conflict_row`, `action_row`, and `reset_all_confirm` across both sub-tabs guarantees 100% visual, keyboard, and AccessKit parity and closes UI DNA Open Inconsistencies #19 and #20 permanently.

---

## (d) Developer Implementation Plan

### 1. Core Data Structures

```rust
// src/camdeck-app/src/gamepad/mod.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PadInput {
    Button(PadButton), // 14 standard buttons: South/East/West/North, LB/RB, Select/Start, LS/RS, DPad*
    LeftTrigger,       // synthesized digital press >= 0.50, release <= 0.35
    RightTrigger,
}

// src/camdeck-app/src/gamepad/mapping.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PadNavAction {
    Back,
    More,
    CycleLayout,
    PrevPage,
    NextPage,
    GridUp,
    GridDown,
    GridLeft,
    GridRight,
    Preset1,
    Preset2,
    Preset3,
    Preset4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PadTarget {
    App(crate::actions::ActionId), // all 21 action-registry actions
    Nav(PadNavAction),             // pad-specific navigation & contextual actions
}

/// Modeled directly on `actions::Keymap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadMap {
    inputs: BTreeMap<PadTarget, Vec<PadInput>>,
}
```

### 2. Backward-Compatible Config Migration (`src/camdeck-config/src/model.rs`)

Keep config `version = 1` (`camdeck-config/src/migrate.rs:6`) with zero breaking changes for existing users:

1. In `GamepadConfig`:
   - Add `#[serde(default)]` fields: `stick_swap: bool`, `trigger_mode: TriggerMode` (`DigitalZoom` default, `OpticalPtz`, `Buttons`), `glyph_style: PadGlyphPref` (`Auto` default, `Xbox`, `PlayStation`, `Generic`).
   - Change `bindings` to `BTreeMap<String, Vec<String>>` with a custom lenient deserializer (`lenient_pad_bindings`, modeled on `lenient_bindings` at `model.rs:208-225`) that accepts **both** legacy single-string values (`snapshot = "west"` → `vec!["west"]`) and new array values (`"camera.record" = ["ls"]`, `"view.fullscreen" = []` for unbound), logging and skipping malformed entries instead of failing config load.
2. In `PadTarget::from_id(s: &str)` (read-side alias table; `PadMap::to_config()` always writes canonical IDs and only writes entries differing from defaults):
   - `"fullscreen"` → `App(ActionId::Fullscreen)` (`"view.fullscreen"`)
   - `"snapshot"` → `App(ActionId::Snapshot)` (`"camera.snapshot"`)
   - `"audio"` → `App(ActionId::Mute)` (`"camera.mute"`)
   - `"back"` / `"more"` / `"layout"` / `"prev"` / `"next"` → `Nav(Back / More / CycleLayout / PrevPage / NextPage)`
   - `"up"` / `"down"` / `"left"` / `"right"` → `Nav(GridUp / GridDown / GridLeft / GridRight)`
3. Button names (`"south"`, `"east"`, `"west"`, `"north"`, `"lb"`, `"rb"`, `"select"`, `"start"`, `"ls"`, `"rs"`, `"up"`, `"down"`, `"left"`, `"right"`) remain unchanged in `PadInput::from_name`, plus `"lt"` and `"rt"`.

### 3. File-by-File Work Breakdown

1. **`src/camdeck-config/src/model.rs`**
   - Add `TriggerMode`, `PadGlyphPref`, `stick_swap`, and `lenient_pad_bindings` on `GamepadConfig`.
2. **`src/camdeck-app/src/gamepad/mod.rs` & `gilrs_source.rs`**
   - Add `PadInput` (`name()`, `from_name()`, `glyph_for(PadKind)`, localized `spoken(PadKind)` with zero symbols).
   - Document `Button::Mode` (Xbox Guide / PS) as reserved/ignored on Windows.
3. **`src/camdeck-app/src/gamepad/mapping.rs`**
   - Implement `PadNavAction`, `PadTarget`, and `PadMap` (`from_config`, `from_config_logged`, `to_config`, `inputs`, `target_for`, `conflict`, `bind` taking input cleanly without silent swap, `unbind`, `reset`, `reset_all`, `is_default`).
4. **`src/camdeck-app/src/gamepad/controller.rs`**
   - Use `PadMap`; add digital trigger hysteresis (`PRESS = 0.50`, `RELEASE = 0.35`) when `trigger_mode == Buttons` OR during capture.
   - During capture: guard on `self.cfg.enabled`, emit `Command::Captured(PadInput)` **without mutating bindings**, and swallow the matching release.
   - Track held `PadTarget`s for `ActionId::Talk` and digital `ActionId::Ptz*` (`PtzMove` while held, `PtzStop` immediately on release, focus loss, disconnect, or modal open).
   - Wire `stick_swap` and `TriggerMode::OpticalPtz` (driving `PtzVelocity.zoom` instead of hard-coded `0.0`).
5. **`src/camdeck-app/src/actions/dispatch.rs` & `src/camdeck-app/src/ui/pad.rs` & `ui/mod.rs` & `ui/ptz.rs`**
   - Invert the dependency: move shared fullscreen/snapshot/audio handlers into `actions::dispatch::run`; `ui/pad.rs` dispatches `Command::Target(PadTarget::App(a))` directly into `actions::dispatch::run`.
   - Keep `PadTarget::Nav(nav)` handling in `ui/pad.rs`.
   - Fix `modal` gate at `ui/pad.rs:72` to include `state.notifications.viewing_picture.is_some() || egui::Popup::is_any_open(ctx)`.
   - Expose `PadUi::talk()` → merge into `talk_held` at `ui/mod.rs:608-613`; expose `PadUi::held_ptz()` → merge cleanly in `ui/ptz.rs`.
   - Expose `PadUi::take_captured() -> Option<PadInput>` for `PadPanel`, and call `ui_state.pad.capture(None)` whenever `Dialog::Settings` closes (`ui/mod.rs:174-179`) or the user leaves `Controls > Gamepad`.
6. **`src/camdeck-app/src/ui/controls_settings.rs` (new) + `shortcut_settings.rs` + `pad_settings.rs`**
   - Extract shared UI primitives into `controls_settings.rs`: `capture_cell`, `conflict_row`, `reset_all_confirm`, `action_row` (with reserved `Reset` slot and inline `Clear binding` inside the capture bar so resting rows never overflow `MIN_W = 540`), and `ControlsSubTab::Keyboard | Gamepad`.
   - Upgrade `pad_settings.rs` (`PadPanel`) to mirror `ShortcutPanel`: `Esc` cancels capture/conflict/reset-all without closing Settings; `Tab`/`Shift+Tab` leaves capture and moves focus; focus restores to the row's `Change` button; `Live::Polite` prompts and `Live::Assertive` conflict announcements; AccessKit labels on Deadzone and PTZ speed sliders (`%` format); deadzone circle drawn in the live stick test wells.
7. **`src/camdeck-app/src/ui/settings.rs`** *(coordinate with parallel Settings lane)*
   - Merge `SettingsSection::Gamepad` and `SettingsSection::Shortcuts` into `SettingsSection::Controls` (label `"Controls"` / `"Điều khiển"`).
   - Wrap the left nav rail (`:296-319`) in `egui::ScrollArea::vertical().id_salt("camdeck.settings.nav")`.
   - Clear both `mem.shortcuts.clear()` and `mem.pad.clear()` (plus cancel controller capture) when leaving `Controls`, switching sub-tabs, or reopening Settings (`request_focus()`).
8. **`src/camdeck-app/src/i18n/{mod,en,vi}.rs`**
   - Add English and Vietnamese keys for `SettingsControls`, sub-tabs, spoken gamepad inputs (Xbox/PS/Generic), capture/conflict/clear/reset-all, disconnected hint, trigger modes, stick swap, and `PadNavAction` labels.
9. **`docs/design/ui-dna.md`**
   - Close Open Inconsistencies #19 and #20 once the code ships.

### 4. Test Plan

#### Unit Tests
- **`camdeck-config` (`model.rs`):**
  - Legacy v0.5.9 `[gamepad.bindings]` single-string entries (`snapshot = "west"`) deserialize cleanly.
  - New array bindings (`"camera.record" = ["ls"]`, `"view.fullscreen" = []`) round-trip through TOML.
  - Malformed `[gamepad]` entries are skipped leniently without breaking config load.
- **`gamepad/mod.rs` & `gamepad/mapping.rs`:**
  - All 16 `PadInput`s round-trip `name()` ↔ `from_name()`.
  - `PadInput::spoken(kind)` returns non-empty, symbol-free spoken words in both `Lang::En` and `Lang::Vi` for `Xbox`, `PlayStation`, and `Generic`.
  - Every `ActionId::ALL` (21) and `PadNavAction::ALL` (13) has a unique canonical `id()`, unique `En`/`Vi` label, and conflict-free defaults.
  - Legacy config keys migrate to canonical `PadTarget`s on load and re-serialize canonically.
  - `PadMap::conflict`, `bind` (replaces cleanly, never silently swaps), `unbind` (persists `[]`), `reset`, `reset_all`, and duplicate-entry warning in `from_config_logged`.
- **`gamepad/controller.rs` & `ui/pad.rs`:**
  - Digital trigger hysteresis (`0.55` press once; `0.45..0.60` jitter ignored; `0.30` release).
  - Capture emits `Command::Captured` without mutating bindings, swallows release, and does nothing when `!cfg.enabled`.
  - Held `ActionId::Talk` and digital `ActionId::Ptz*` release cleanly on button up, disconnect, focus loss, and modal open.
  - `stick_swap` and `TriggerMode::OpticalPtz` route axes accurately.
  - All 21 `ActionId`s dispatched from gamepad produce identical `Msg`s to keyboard dispatch; lightbox open blocks non-`Back` pad commands.

#### egui Layout & kittest / AccessKit Tests
- **`src/camdeck-app/src/ui/settings/layout_tests.rs`:**
  - `the_controls_keyboard_and_gamepad_tabs_fit_the_narrowest_dialog`: `SettingsSection::Controls` (both `Keyboard` and `Gamepad` sub-tabs) at `MIN_W = 540.0` and `DEFAULT_W = 720.0`, `Lang::Vi` and `Lang::En`, Dark and Light, zero clipping/overlap.
  - `the_gamepad_page_fits_while_capturing_conflicting_and_resetting`: mirrors `the_shortcuts_page_fits_while_capturing_and_while_asking` (`layout_tests.rs:390-441`) across `Capturing`, `Conflict`, `ResetAll`, and `Disconnected` vs `Connected`.
  - `the_settings_nav_rail_fits_at_min_height`: verifies at `540 × 400` that all 9 nav tabs are accessible inside the scrollable rail with zero overlap.
- **`src/camdeck-app/tests/ui_accesskit.rs`:**
  - `controls_tab_switches_subtabs_and_clears_pending_capture`: switches `RadioButton` `Keyboard` ↔ `Gamepad` and confirms pending capture cancels.
  - `gamepad_bind_conflict_clear_and_reset_via_accesskit`: clicks `Change: Start or stop recording (Not set)` → checks dashed cell + `Live::Polite` prompt → injects `PadInput::Button(PadButton::LeftStick)` → verifies config save and spoken accessible name → triggers conflict against `Snapshot` (`West`) → verifies `Live::Assertive` note + focus on `"Use X / Square here"` → verifies `Cancel` and `"Use … here"` + `Clear binding` + per-action `Reset` + `Reset all` (`Cancel` focused first).
  - `gamepad_esc_and_tab_cancel_without_closing_dialog`: inside `modal::show_window`, verifies `Esc` cancels capture/conflict/reset-all while keeping Settings open, `Tab`/`Shift+Tab` leaves capture and advances focus, and plain `Esc` closes Settings.
  - `gamepad_sliders_have_accessible_names_and_capture_clears_on_close`: checks Deadzone and PTZ speed slider AccessKit labels and verifies `Controller::capturing()` returns to `None` on tab switch or dialog close.

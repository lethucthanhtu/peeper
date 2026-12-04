# Peeper Popups & Dialogs Design Language

Status: active (2026-12-03). Reference: Beeper Desktop visual language (structure, hierarchy,
surface elevation, controls, and motion only — zero Beeper branding, icons, names, or assets).

All popup/dialog tokens live in [`src/camdeck-app/src/ui/theme.rs`](../../src/camdeck-app/src/ui/theme.rs)
and all floating window chrome lives in [`src/camdeck-app/src/ui/modal.rs`](../../src/camdeck-app/src/ui/modal.rs).

---

## 1. Floating Window Architecture

Dialogs and floating panels run as **native OS windows** via `eframe 0.37` multi-viewport support
(`egui::Context::show_viewport_immediate`), so users can drag Settings, Add Camera, Bridges,
Notifications, Device Sheet, Clip Export, or the Alarm Picture Viewer outside the main window and
onto another monitor.

- **Decorations**: follow the user's `[ui] system_title_bar` preference live.
  - *Frameless (default)*: custom header bar (`44 px`) with title + close button, native OS drag
    (`ViewportCommand::StartDrag`), 1 px outer `border_strong` frame, and edge/corner resize
    handles for resizable popups.
  - *System title bar*: native Windows title bar carries the title and close control; the inner
    content starts directly below without duplicating the title bar.
- **Placement & memory**:
  - First open centres modal dialogs over the main window's outer rect (and anchors the
    Notification Centre near the top-right of the main window).
  - Position and size are remembered per dialog kind in memory and persisted in `layout.toml`
    (`[popups.<kind>]`) across restarts.
  - Saved coordinates are validated against minimum sizes and reasonable virtual-desktop bounds so
    an unplugged monitor never hides a popup off-screen.
- **Z-order & modality**:
  - A floating popup is raised above other windows once, when it opens
    (`WindowLevel::AlwaysOnTop` on its first frame, without taking focus), and is then an ordinary
    window (`WindowLevel::Normal`), so it never stays over the main window or the application the
    user switches to. **Settings** -> **Appearance** -> **Keep popups on top of other windows**
    (`[ui] popups_on_top`, off by default) keeps every popup at `AlwaysOnTop` (ADR-0026).
  - Modal dialogs cover the main window with a translucent scrim (`scrim_modal`) that blocks main
    window interaction without pausing live video; clicking the scrim focuses the modal window.
  - Non-modal floating panels (Notification Centre) leave the main window interactive.
  - The Alarm Picture Viewer is a resizable lightbox that fits the window. It opens from the picture
    in a Notification Centre card (a keyboard-focusable button: `Tab` to it, `Enter` to open;
    clicking elsewhere on the card still opens playback at that event). It closes on `Esc`, on the
    close button, or on a click outside it (`ModalSpec::dismiss_on_outside_click`: the main-window
    scrim click in native mode, a click outside the window in the embedded fallback). Other modals
    keep ignoring outside clicks so a stray click never discards a form.
  - `Esc` closes the active popup (when no inner combo/menu is open); `Enter` triggers the primary
    action; clicking the OS close button or closing the main window closes popups cleanly.
- **Fallback**: when multi-viewport is unavailable (`ctx.embed_viewports()`, headless tests, or a
  runtime window-creation failure), the shared helper falls back automatically to a styled embedded
  `egui::Window` inside the main viewport.

---

## 2. Surfaces, Elevation, Radius & Shadow

Beeper Desktop distinguishes layers with subtle neutral luminance steps rather than heavy borders:
a quiet window canvas, a slightly elevated grouped card surface, and inset input wells.

### Corner Radius Scale (`theme::radius`)

| Token | Value | Use |
|---|---|---|
| `SM` | `4 px` | Tiny badges, compact focus rings, progress tracks |
| `MD` | `6 px` | Inline compact controls, small menu items |
| `CONTROL` | `8 px` | Buttons, text inputs, combo boxes, sidebar nav pills |
| `CARD` | `10 px` | Grouped settings cards (`.prefs-group`), toast banners |
| `LG` | `12 px` | Embedded modal windows, floating panels, Settings right pane |
| `PILL` | `999 px` (`255` in `CornerRadius`) | Toggle switch tracks, status pills, circular close buttons |

### Shadows (`theme::apply_palette`)

- **Elevated modal / embedded window**: soft downward shadow `offset: [0, 12]`, `blur: 28`,
  `spread: 0` (`window_shadow`: dark `rgba(0, 0, 0, 0.58)`, light `rgba(0, 0, 0, 0.14)`).
- **Floating menu / combo popup**: `offset: [0, 6]`, `blur: 20`, `spread: 2` (`popup_shadow`:
  dark `rgba(0, 0, 0, 0.48)`, light `rgba(0, 0, 0, 0.11)`).
- **Native OS popups**: rely on Windows DWM drop shadow (with a 1 px `border_strong` outline in
  frameless mode for crisp separation on dark/light desktops).

---

## 3. Spacing Scale (`theme::space`)

All popup spacing stays on a 4 px grid:

| Token | Value | Use |
|---|---|---|
| `XS` | `4 px` | Label-to-input gap, tight icon-to-label gap |
| `SM` | `8 px` | Button bar gap, sibling control spacing, nav item vertical gap |
| `MD` | `12 px` | Grouped card row vertical padding, inner panel margins |
| `LG` | `16 px` | Dialog outer content padding, card-to-card section spacing |
| `XL` | `24 px` | Major section breaks inside wide panes |

---

## 4. Typography Scale (`theme::text`)

Font family: Windows system **Segoe UI** with Vietnamese glyph coverage (already installed by
`i18n::install_fonts`).

| Role | Token | Size | Weight | Colour |
|---|---|---|---|---|
| Window / section heading | `HEADING` | `18.0 pt` | Semibold (`strong`) | `text` |
| Dialog header title | `TITLE` | `15.5 pt` | Semibold (`strong`) | `text` |
| Row label / body copy | `BODY` | `13.5 pt` | Regular (or `strong` for emphasis) | `text` |
| Secondary / helper text | `BODY_SM` | `12.5 pt` | Regular | `text_muted` |
| Group heading / caption / badge | `CAPTION` | `11.5 pt` | Semibold (group titles) / Regular | `text_faint` / `text_muted` |

---

## 5. Header & Footer Anatomy

- **Header** (frameless OS popup & embedded fallback):
  - Full-width horizontal bar (`44 px` height), `16 px` horizontal padding.
  - Left: dialog title (`text::TITLE`, semibold, `pal.text`), draggable to move the OS window.
  - Right: `28 × 28 px` ghost circular/rounded close icon button (`Icon::Close`), subtle `bg_hover`
    fill on hover, accessible label `i18n::close_dialog()`.
  - Bottom edge: `1 px` hairline divider (`pal.border`).
- **Scrollable Body**:
  - Vertical `ScrollArea` with solid non-floating scrollbar gutter (`theme::scroll_style()`).
  - Padding: `16 px` horizontal, `14–16 px` vertical.
- **Sticky Footer**:
  - Top edge: `1 px` hairline divider (`pal.border`), background `bg_panel` or `bg_raised`.
  - Padding: `12 px` vertical, `16 px` horizontal.
  - Right-aligned action buttons (`8 px` gap): non-primary actions on the left, primary action on
    the far right (`theme::dialog_actions`).

---

## 6. Sectioned Settings Layout (Beeper Reference)

The Settings popup uses a two-pane master-detail layout (`720 × 540` default, `540 × 400` min):

```text
┌──────────────────────────────────────────────────────────────────────┐
│ Settings                                                         [✕] │
├────────────────────┬─────────────────────────────────────────────────┤
│  ● Appearance      │  Appearance                                     │
│    Storage         │  ┌───────────────────────────────────────────┐  │
│    Notifications   │  │ Language                      [System  ▾] │  │
│    Gamepad         │  ├───────────────────────────────────────────┤  │
│    Advanced        │  │ Theme                         [System  ▾] │  │
│                    │  ├───────────────────────────────────────────┤  │
│                    │  │ Use system title bar               [ ○  ] │  │
│                    │  └───────────────────────────────────────────┘  │
├────────────────────┴─────────────────────────────────────────────────┤
│                                                             [Close]  │
└──────────────────────────────────────────────────────────────────────┘
  Left nav: 184 px     Right pane: scrollable grouped cards (max 560 px)
```

- **Left navigation rail** (`184 px` wide, `bg_panel` fill, right hairline `border`):
  - One pill row per section (`34 px` tall, `8 px` radius, `10 px` horizontal padding): icon
    (`15 px`) + section label.
  - Active item: `bg_active` pill fill, `text` strong, accent icon tint (`accent`).
  - Hovered item: `bg_hover` pill fill.
  - Sections: **Appearance**, **Storage**, **Notifications**, **Gamepad**, **Advanced**.
- **Right content pane** (`bg_raised` fill, scrollable):
  - Section heading (`text::HEADING`, semibold) at top.
  - **Grouped settings cards** (`theme::settings_group`): `bg_card` fill, `1 px` `border`, `10 px`
    radius.
  - **Setting rows** (`theme::settings_row` / `theme::toggle_row`): `44 px` minimum height, `12 px`
    horizontal / `10 px` vertical padding, label (+ optional muted subtitle) on the left, control
    (toggle switch, dropdown, slider, or action button) right-aligned, separated by `1 px` hairline
    dividers inside the card.

---

## 7. Controls & Component Styles

### Buttons (`theme::ButtonKind`)

All buttons have `32 px` height in popups (`size::DIALOG_BUTTON_H`), `8 px` corner radius, fixed
border width across states (no hover jump), and a `2 px` `accent` keyboard focus ring.

| Kind | Idle Fill | Border | Text | Hover / Pressed |
|---|---|---|---|---|
| `Primary` (filled) | `accent_fill` | None | `on_accent` (semibold) | `accent_fill_hover` |
| `Secondary` (subtle) | `bg_hover` | `1 px` `border_strong` | `text` | `bg_active` |
| `Ghost` (quiet) | `transparent` | None | `text_muted` | `bg_hover` / `text` |
| `Danger` (destructive) | `danger_fill` | None | `on_danger` (semibold, fixed white) | `danger_fill_hover` |

### Toggle Switch (`theme::toggle_switch`)

Replaces raw checkboxes for binary preferences inside grouped settings rows:

- **Dimensions**: `36 × 20 px` pill track, `14 px` circular knob (`3 px` inset).
- **Off**: track `toggle_off`, knob `toggle_knob` (white/light).
- **On**: track `accent_fill`, knob `on_accent` (white).
- **Disabled**: dimmed neutral fill, non-interactive.
- **Focus**: `2 px` `accent` focus ring around the track.
- **Accessibility**: `egui::Role::Switch` with checked state and accessible label.

### Text Inputs & Combo Boxes

- Rounded `8 px` (`radius::CONTROL`), `bg_input` inset fill, `1 px` `border` (resting) / `2 px`
  `accent` (focused), `8 px` vertical × `10 px` horizontal inner breathing room.
- Field labels sit above or to the left in `text_muted` (`text::CAPTION` or `text::BODY_SM`).

---

## 8. Light & Dark Colour Tokens (`theme::DARK` & `theme::LIGHT`)

Every text/surface pair is verified by unit tests in `ui/theme.rs` to meet **WCAG AA** (`>= 4.5:1`
for body/muted text and button fills; `>= 7.0:1` for primary text; `>= 3.0:1` for non-text UI
components).

| Token | Dark (`#RRGGBB`) | Light (`#RRGGBB`) | Role |
|---|---|---|---|
| `bg_app` | `#0E1013` | `#EEF1F5` | Main window canvas |
| `bg_panel` | `#15181C` | `#F4F6F9` | Settings left nav, toolbar, sidebar, footer strip |
| `bg_raised` | `#1C2026` | `#FFFFFF` | Popup window background |
| `bg_card` | `#22272F` | `#F7F8FA` | Grouped settings cards inside popups |
| `bg_input` | `#121417` | `#EEF1F5` | Text inputs, combo boxes, inset wells |
| `bg_hover` | `#282E37` | `#E6EBF1` | Hover fill, secondary button fill |
| `bg_active` | `#303844` | `#DCE3EC` | Active nav pill, pressed state |
| `border` | `#2A2F36` | `#DDE2EA` | Hairline dividers, card borders |
| `border_strong` | `#404853` | `#BAC4D2` | Frameless window outline, secondary button border |
| `text` | `#E6E8EB` | `#14181F` | Primary text |
| `text_muted` | `#A3AAB3` | `#424A57` | Secondary text, row descriptions |
| `text_faint` | `#8A929C` | `#596270` | Group headings, hints, placeholders |
| `accent` / `accent_fill` | `#5B9BFF` / `#2868D6` | `#1A5FCC` / `#2060CE` | Focus ring, active icon / Primary fill, active toggle. Values shown are the default Blue; see ADR-0031 for the other presets |
| `danger` / `danger_fill` | `#F06A6A` / `#B82A2E` | `#BA2428` / `#B8262A` | Error text / Destructive button fill |
| `toggle_off` | `#3A424E` | `#C5CDD8` | Unchecked toggle switch track |
| `toggle_knob` | `#FFFFFF` | `#FFFFFF` | Toggle switch thumb |
| `scrim_modal` | `rgba(0, 0, 0, 0.44)` | `rgba(15, 23, 42, 0.24)` | Main-window backdrop while a modal is open |

---

## 9. Motion

- **Toggle switch knob**: smooth `120 ms` (`0.12 s`) glide driven by `ctx.animate_bool_with_time`
  so it repaints **only while transitioning** and sleeps at `0%` CPU once settled.
- **Hover & press feedback**: immediate (`egui` native response, zero idle repaint).
- **No idle animations**: no pulsing spinners or continuous repaint loops in idle popups.

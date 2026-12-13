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
  - *Frameless (default)*: custom header bar (`52 px`, `size::POPUP_HEADER_H`) with title + close
    button, native OS drag (`ViewportCommand::StartDrag`), 1 px outer `border` frame
    (`theme::popup_stroke`), and edge/corner resize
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
- **Z-order & modality** (ADR-0048; the rule is "every popup can be Alt+Tabbed"):
  - **Owned windows.** Every native popup (Settings, About, Update, Add camera, Import, Bridges,
    Clip export, Device sheet, Detection area, Notification Centre, picture lightbox) is an
    **owned window of the main window** (`GWLP_HWNDPARENT`), set by
    `src/camdeck-app/src/popup_owner.rs`. `WS_EX_APPWINDOW` is cleared on the popup and kept
    cleared by a `WM_STYLECHANGING` subclass, because winit rewrites extended styles on later
    changes. Effects:
    - Alt+Tab and the taskbar show **one** Peeper entry, not one per popup.
    - A popup is always above the main window, but not above other apps: Alt+Tab to another app
      and the popup goes behind it. Alt+Tab or the taskbar button brings the main window and its
      popups back together; the last active popup takes focus.
    - Minimizing the main window hides its popups, and closing it destroys them.
  - **Always above the main window, also when it replaces another popup.** A popup window is
    created and activated in the middle of a frame, before its owner is set. So:
    - The focus goes back to the main window (`reactivate_owner` and the root `Focus` command)
      only when the **last** popup closed. Settings -> Manage closes Settings and opens Bridges in
      one frame; a popup is still open, so the main window is not raised over it.
    - The first time a popup window is found and owned, it is stacked above the main window and
      the popups it already has (`SetWindowPos` after the window just above the highest of them,
      or `HWND_TOP`; no activation, no move), so a new popup never opens behind an older one. A
      popup that is already above the main window keeps its place. Setting the owner alone
      does not reorder windows. A topmost popup (keep-on-top) is left alone, and a popup that is
      only re-verified keeps its place.
    - The decision (`focus_handoff`) is pure; the window calls sit behind the `PopupOs` trait in
      `src/camdeck-app/src/popup_os.rs`, with a fake in the tests.
  - **Not topmost.** A popup uses `WindowLevel::Normal`. There is no raise on arrival.
    **Settings** -> **Appearance** -> **Keep popups on top of other windows** (`[ui] popups_on_top`,
    off by default) is the explicit opt-in: popups are owned and `AlwaysOnTop`, so they stay above
    other apps even when you switch away. Alt+Tab still lists Peeper once.
  - **In-app confirmations (modal).** Verify code, Save preset, Rename preset and Camera group
    are embedded overlays (`ModalSpec::embedded(true)`), not OS windows. They draw
    inside the main window over a dimmed scrim (`scrim_modal`), block the main window, trap focus,
    close on `Esc` and return focus to the control that opened them (recorded before the body is
    drawn, since some bodies take the focus on their first frame). Each has an accessible name.
    They never appear in Alt+Tab or the taskbar. Live video keeps playing behind the scrim.
  - **Non-modal windows.** Settings, About, Update, Add camera, Import, Bridges, Clip export,
    Device sheet, Detection area, Preset schedule and the Notification Centre have **no scrim**; the main window
    stays interactive while they are open (`ModalSpec` defaults to `modal: false`). Only one dialog
    is open at a time.
  - The Alarm Picture Viewer is the only native popup that stays modal: it keeps the main-window
    scrim, and a click on the scrim focuses the viewer. It is a resizable lightbox that fits the
    window. It opens from the picture in a Notification Centre card (a keyboard-focusable button:
    `Tab` to it, `Enter` to open; clicking elsewhere on the card still opens playback at that
    event). It closes on `Esc`, on the close button, or on a click outside it
    (`ModalSpec::dismiss_on_outside_click`: the main-window scrim click in native mode, a click
    outside the window in the embedded fallback). Other modals keep ignoring outside clicks so a
    stray click never discards a form.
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
| `MD` | `6 px` | Inline compact controls, small menu items, badges |
| `CONTROL` | `10 px` | Buttons, text inputs, combo boxes, sidebar nav pills |
| `CARD` | `10 px` | Grouped settings cards (`.prefs-group`), toast banners |
| `LG` | `10 px` | Floating panels, Settings right pane |
| `TILE` | `12 px` | Camera tiles in the grid |
| `MODAL` / `POPUP` | `16 px` | Embedded modal windows and OS popup windows |
| `PILL` | `999 px` (`255` in `CornerRadius`) | Toggle switch tracks, status pills, circular close buttons, the fullscreen tool pill |

There is no `SM` (4 px) token any more; the blueprint folded it into `MD`.

### Shadows (`theme::apply_palette`)

- **Elevated modal / embedded window**: soft downward shadow `offset: [0, 12]`, `blur: 28`,
  `spread: 0` (`window_shadow`: dark `rgba(0, 0, 0, 0.58)`, light `rgba(0, 0, 0, 0.14)`).
- **Floating menu / combo popup**: `offset: [0, 6]`, `blur: 20`, `spread: 2` (`popup_shadow`:
  dark `rgba(0, 0, 0, 0.48)`, light `rgba(0, 0, 0, 0.11)`).
- **Native OS popups**: rely on Windows DWM drop shadow (with the same 1 px `border` outline as an
  embedded window, `theme::popup_stroke`, in frameless mode).

---

## 3. Spacing Scale (`theme::space`)

All popup spacing stays on a 2 px grid:

| Token | Value | Use |
|---|---|---|
| `XXS` | `2 px` | Blueprint step, no caller yet |
| `XS` | `4 px` | Label-to-input gap, tight icon-to-label gap |
| `S6` | `6 px` | Settings row vertical padding (`SETTINGS_ROW_PAD`), fullscreen tool pill padding |
| `SM` | `8 px` | Button bar gap, sibling control spacing, nav item vertical gap |
| `S10` | `10 px` | Blueprint step, no caller yet |
| `MD` | `12 px` | Grouped card row padding, inner panel margins |
| `S14` | `14 px` | Blueprint step, no caller yet |
| `LG` | `16 px` | Dialog outer content padding, card-to-card section spacing |
| `S20` | `20 px` | Modal header and footer horizontal padding, window margin |
| `XL` | `24 px` | Major section breaks inside wide panes |

---

## 4. Typography Scale (`theme::text`)

Font family: Windows system **Segoe UI** with Vietnamese glyph coverage (already installed by
`i18n::install_fonts`).

| Role | Token | Size | Weight | Colour |
|---|---|---|---|---|
| Empty-state / About headline | `DISPLAY` | `26.0 pt` | Semibold (`font_semibold`) | `text` |
| Window / section heading | `HEADING` | `20.0 pt` | Semibold (`font_semibold`) | `text` |
| Dialog header title | `TITLE` | `16.0 pt` | Semibold (`font_semibold`) | `text` |
| Row label / body copy | `BODY` | `14.0 pt` | Regular (or `strong` for emphasis) | `text` |
| Secondary / helper text | `BODY_SM` | `12.5 pt` | Regular | `text_muted` |
| Group heading / caption / badge | `CAPTION` | `11.5 pt` | Semibold (group titles) / Regular | `text_faint` / `text_muted` |

---

## 5. Header & Footer Anatomy

- **Surface**: every popup, native or embedded, fills with `theme::popup_surface` (`bg_raised`)
  and draws a 1 px `border` hairline (`theme::popup_stroke`); `theme::popup_frame` combines both.
  The surface colour lives in that one token.
- **Header** (frameless OS popup & embedded fallback):
  - Full-width horizontal bar (`52 px`, `size::POPUP_HEADER_H`), `20 px` left and `8 px` right
    padding.
  - Left: dialog title (`text::TITLE`, `theme::font_semibold`, `pal.text`), draggable to move the
    OS window.
  - Right: header actions (`ICON_BUTTON`, `30 px`), then a `28 × 28 px` ghost close icon button
    (`Icon::Close`) at the right edge, subtle `bg_hover` fill on hover, accessible label
    `i18n::close_dialog()`.
  - Tab order: header actions, Close, then the body. The title drag strip is not a Tab stop.
  - Bottom edge: `1 px` hairline divider (`pal.border`).
- **Scrollable Body**:
  - Vertical `ScrollArea` with solid non-floating scrollbar gutter (`theme::scroll_style()`).
  - Padding: `20 px` horizontal, `16 px` vertical.
- **Sticky Footer**:
  - Top edge: `1 px` hairline divider (`pal.border`), background `bg_panel`
    (`theme::popup_footer_fill`), bottom corners rounded with the embedded window.
  - Padding: `12 px` vertical, `20 px` horizontal (`size::POPUP_FOOTER_H` `58 px` total).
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
- **Group margin (known deviation)**: blueprint §9.1 asks for a `16 x 0` group inner margin with
  `12 px` vertical row padding. The code keeps `SETTINGS_GROUP_MARGIN = Margin::symmetric(16, 6)`
  and each `settings_row` adds `SETTINGS_ROW_PAD` (`6 px`) above and below, so a row still sits
  `12 px` from the card edge. The split exists because free content in a card (a button, a list)
  also needs a little room from the edge, which a `16 x 0` margin would not give it.

---

## 7. Controls & Component Styles

### Buttons (`theme::ButtonKind`)

All buttons have `34 px` height in popups (`size::DIALOG_BUTTON_H`), `8 px` corner radius, fixed
border width across states (no hover jump), and a `2 px` `accent` keyboard focus ring.

| Kind | Idle Fill | Border | Text | Hover / Pressed |
|---|---|---|---|---|
| `Primary` (filled) | `accent_fill` | None | `on_accent` (semibold) | `accent_fill_hover` |
| `Secondary` (subtle) | `bg_hover` | `1 px` `border_strong` | `text` | `bg_active` |
| `Ghost` (quiet) | `transparent` | None | `text_muted` | `bg_hover` / `text` |
| `Danger` (destructive) | `danger_fill` | None | `on_danger` (semibold, fixed white) | `danger_fill_hover` |

### Toggle Switch (`theme::toggle_switch`)

Replaces raw checkboxes for binary preferences inside grouped settings rows:

- **Dimensions**: `40 × 22 px` pill track (`size::TOGGLE_W` × `size::TOGGLE_H`), circular knob.
- **Off**: track `bg_hover` (`bg_active` on hover) with a `1 px` `border_strong` outline, knob `border_strong`.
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
| `bg_app` | `#141517` | `#F6F3EE` | Main window canvas |
| `bg_panel` | `#1C1E21` | `#FFFFFF` | Settings left nav, toolbar, sidebar, popup footer strip |
| `bg_raised` | `#25282C` | `#FFFFFF` | Popup window background |
| `bg_card` | `#2A2D32` | `#F9F7F3` | Grouped settings cards inside popups |
| `bg_input` | `#141517` | `#F6F3EE` | Text inputs, combo boxes, inset wells |
| `bg_hover` | `#2E3238` | `#EFEBE4` | Hover fill, secondary button fill |
| `bg_active` | `#383D44` | `#E5E0D6` | Active nav pill, pressed state |
| `border` | `#2F3338` | `#E2DDD3` | Hairline dividers, card borders, popup outline |
| `border_strong` | `#7E8590` | `#837C70` | Secondary button border, toggle off outline and knob |
| `text` | `#ECEAE6` | `#1F1D1A` | Primary text |
| `text_muted` | `#B4B1AA` | `#58534A` | Secondary text, row descriptions |
| `text_faint` | `#9C998F` | `#665F55` | Group headings, hints, placeholders |
| `accent` / `accent_fill` | `#5B9BFF` / `#2868D6` | `#1A5FCC` / `#2060CE` | Focus ring, active icon / Primary fill, active toggle. Values shown are the default Blue; see ADR-0031 for the other presets |
| `danger` / `danger_fill` | `#F27B7B` / `#B82A2E` | `#AE2A2A` / `#B8262A` | Error text / Destructive button fill |
| `recording` | `#F27B7B` | `#AE2A2A` | REC dot, fullscreen REC tool while recording |
| `toggle_knob` | `#FFFFFF` | `#FFFFFF` | Toggle switch thumb |
| `scrim_modal` | `rgba(0, 0, 0, 0.55)` | `rgba(0, 0, 0, 0.47)` | Main-window backdrop while a modal is open |

The separate `toggle_off` token is gone (blueprint §9.1): an off toggle is a `bg_hover` track
(`bg_active` on hover) with a `border_strong` outline and knob (`theme::toggle_colors`).

---

## 9. Motion

- **Toggle switch knob**: smooth `120 ms` (`0.12 s`) glide driven by `ctx.animate_bool_with_time`
  so it repaints **only while transitioning** and sleeps at `0%` CPU once settled.
- **Hover & press feedback**: immediate (`egui` native response, zero idle repaint).
- **No idle animations**: no pulsing spinners or continuous repaint loops in idle popups.

# Peeper UI DNA

The design rules every Peeper UI change follows. This file describes what the **shipped code**
does (0.5.6 UI fixes included). `src/camdeck-app/src/ui/theme.rs` is the source of truth for values. When this file
and the code disagree, the code wins and the gap goes in [Open inconsistencies](#open-inconsistencies).

Related docs: [blueprint.md](blueprint.md) (the original spec), [brand.md](brand.md) (mark,
wordmark, microcopy), [ui-redesign.md](ui-redesign.md) (layout A), [popups.md](popups.md).
The short summary is [DESIGN.md](../../DESIGN.md) in the repo root.

## 1. Principles

1. **Lightweight.** The UI costs nothing while idle. Zero repaints at rest and no looping
   animation. The REC indicator is a static dot plus text, never a pulse. The only motion is a
   0.12 s fade.
2. **Video first.** Tiles get the space. Tile backgrounds stay near-black (`bg_tile #090A0C`)
   in both themes. At rest the picture stays clean: the camera name sits on the raw picture
   with only a thin dark halo, and status chips keep their own small pills. Controls appear on
   hover or focus, on a dark scrim pill, and a soft top fade comes in with them.
3. **Calm chrome.** Muted neutrals, one accent, and status colour only where it means
   something. No gradients, glow or shimmer. Text is never in capitals and never uses letter
   spacing. Microcopy is calm, with no exclamation marks.
4. **Beeper-like.** Peeper is "Beeper for cameras": a sidebar and a 44 px toolbar, soft
   16 px cards and popups, pill chips, and a single blue accent. Light mode is warm cream
   paper, not cool grey.
5. **Status is never colour alone.** Every state pairs its colour with an icon or a word.
6. **Accessible by construction.** Every interactive widget sets an AccessKit role, name and
   state. Text contrast is at least 4.5:1 and UI parts at least 3:1, and `theme.rs` tests
   enforce this.

## 2. Tokens

All tokens live in `theme.rs`. Read colours through `theme::palette()` (it follows the current
mode) or `theme::palette_for(mode)`. The legacy `theme::color::*` constants hold dark values
only. Use them only on surfaces that are dark in both themes, such as tiles and video overlays.

### 2.1 Colour: surfaces, borders and text

| Token | Dark | Light | Use |
|---|---|---|---|
| `bg_app` | `#141517` | `#F6F3EE` | Window background |
| `bg_panel` | `#1C1E21` | `#FFFFFF` | Sidebar, toolbar, panels |
| `bg_raised` | `#25282C` | `#FFFFFF` | Menus, egui windows, dark toast |
| `bg_card` | `#2A2D32` | `#F9F7F3` | Settings group cards |
| `bg_input` | `#141517` | `#F6F3EE` | Text fields |
| `bg_tile` | `#090A0C` | `#090A0C` | Camera tile (dark in both themes) |
| `bg_hover` | `#2E3238` | `#EFEBE4` | Hover fill, Secondary button |
| `bg_active` | `#383D44` | `#E5E0D6` | Pressed and selected fill |
| `bg_rail` | `#25282C` | `#EFEBE4` | Nav rail, segmented container |
| `border` | `#2F3338` | `#E2DDD3` | 1 px hairlines, card outlines |
| `border_strong` | `#7E8590` | `#837C70` | Input and button outlines (≥3:1) |
| `text` | `#ECEAE6` | `#1F1D1A` | Primary text |
| `text_muted` | `#B4B1AA` | `#58534A` | Secondary text, resting icons |
| `text_faint` | `#9C998F` | `#665F55` | Placeholders, hints |

### 2.2 Colour: accent

| Token | Dark | Light | Use |
|---|---|---|---|
| `accent` | `#5B9BFF` | `#1A5FCC` | Accent text, focus ring, links, cursor |
| `accent_fill` | `#2868D6` | `#2060CE` | Primary button fill, text selection |
| `accent_fill_hover` | `#215CC4` | `#1850B4` | Primary button hover |
| `accent_soft` | `#263245` | `#E4ECF9` | Selected row, Ghost hover |
| `on_accent` | `#FFFFFF` | `#FFFFFF` | Text on `accent_fill` |

The user can choose an accent preset: Blue (default), Teal, Green, Amber, Rose, Violet, Graphite
or Windows. `derive_accent` builds the four accent tokens from the preset and keeps the WCAG
ratios above. Never hard-code the blue. `accent_fill` is a fill, never a text colour.

### 2.3 Colour: semantic status

| Token | Dark | Light | Meaning |
|---|---|---|---|
| `success` (= `online`) | `#3DD68C` | `#0E6844` | Live or online, success toast |
| `eco` (= `success`) | `#3DD68C` | `#0E6844` | Eco mode on: the toolbar leaf glyph |
| `eco_soft` | `#213B32` | `#E2EDE9` | Square behind the Eco leaf while on |
| `warning` | `#F5B544` | `#865000` | Needs attention |
| `danger` (= `error` = `recording`) | `#F27B7B` | `#AE2A2A` | Error text, REC dot |
| `danger_fill` | `#B82A2E` | `#B8262A` | DangerSolid button, close caption hover |
| `danger_fill_hover` | `#A02226` | `#9C1E22` | Their hover and pressed state |
| `offline` | `#9AA3B1` | `#515C6B` | Offline, disabled icons |
| `info` | `#5B9BFF` | `#1A5FCC` | Info glyphs (same value as `accent`) |
| `info_bg` | `#162C4E` | `#E2EEFF` | Info notice fill |
| `warning_bg` | `#42300C` | `#FEF3D6` | Warning notice fill |
| `danger_bg` | `#4A181A` | `#FDE8E9` | Error notice fill |

**Semantic green (success / eco).** `success` is the one green: live, saved, and the Eco
(power-saving) state all use it. The palette fields `eco` and `eco_soft` name the Eco state:
`eco` is the same value as `success`, and `eco_soft` is `eco` at 16% (dark) or 12% (light) over
`bg_panel`, built like `accent_soft`. `eco` on `eco_soft` reads at 6.45:1 (dark) and 5.69:1
(light). Eco is semantic, so a custom accent never changes it. A `theme.rs` test checks all of
this. There is no `color::ECO` constant; use the palette fields. Never use the detection green
(`animal #6EE65A`) or the brand Porch Amber for status.

### 2.4 Colour: overlays, detection and shadow

| Token | Dark | Light | Use |
|---|---|---|---|
| `scrim` | black α176 | — | Tile hover action pill |
| `scrim_soft` | black α140 | — | Tile chips, hover top fade |
| `color::TEXT_HALO` | black α200 | — | 1 px halo under the tile name and ring behind the live dot |
| `scrim_modal` | black α140 | black α120 | Main window behind a native modal |
| `window_shadow` | black α150 | black α44 | egui windows |
| `popup_shadow` | black α90 | black α36 | Menus, toasts |
| `cloud_segment` | `#2DAAA0` | `#0E7C74` | Cloud recording on the timeline |
| detection person / vehicle / animal / motion | `#FFB81C` / `#28C8FF` / `#6EE65A` / `#FF5AD2` | same | Detection overlays and event chips only |

Brand colours (Peeper Blue `#2563D9`, Sky `#6FA3FF`, Porch Amber `#FFB938`, Cream, Night) are
for the mark and marketing only. See [brand.md](brand.md).

### 2.5 Spacing (`theme::space`)

| Token | px | Typical use |
|---|---|---|
| `XXS` | 2 | Segmented inner margin |
| `XS` | 4 | Grid row gaps, tight groups |
| `S6` | 6 | Tile gap, settings row padding |
| `SM` | 8 | Default item spacing, dialog button gap, toast gap |
| `S10` | 10 | Chip and notice padding |
| `MD` | 12 | Between settings groups, toast padding |
| `S14` | 14 | Button horizontal padding |
| `LG` | 16 | Card padding, indent, toast offset from the bottom |
| `S20` | 20 | Window margin |
| `XL` | 24 | Section breaks |

egui defaults set in `apply_palette` are: item spacing 8×8, button padding 14×7, interact
size 40×28, window margin 20, menu margin 6 (tooltips and combo boxes; `menu.rs` menus use
`MENU_PAD` 10 instead, see 3.5), indent 16.

### 2.6 Radius (`theme::radius`)

| Token | px | Use |
|---|---|---|
| `MD` | 6 | Menu items, icon buttons, keycaps, tile badges, tooltips |
| `CONTROL` | 10 | Buttons, inputs, egui widget states, segmented container, tile action pill |
| `CARD` / `LG` | 10 | Notices (see inconsistency 1) |
| `TILE` | 12 | Camera tile |
| `MODAL` | 16 | Settings group cards, egui windows |
| `POPUP` | 16 | Menus |
| `TOAST` | 16 | Toasts |
| `PILL` | 255 | Chips, close button, rail selection |

Nested corners: an inner element uses the outer radius minus the inset. For example, a
segment inside a 10 px container with a 2 px margin uses 8.

### 2.7 Typography (`theme::text`)

Segoe UI everywhere in the app (the Nunito wordmark is brand only). The weights are regular and
Semibold 600 (button labels and headings).

| Token | Size / line | Use |
|---|---|---|
| `DISPLAY` | 26 / 32 | Empty-state hero |
| `HEADING` | 20 / 26 | Dialog and page titles (egui `Heading`) |
| `TITLE` | 16 / 22 | Section titles |
| `BODY` | 14 / 20 | Body, buttons, menu items (egui `Body`, `Button`) |
| `BODY_SM` | 12.5 / 18 | Toast text, segment labels, setting hints |
| `CAPTION` | 11.5 / 16 | Chips, keycaps, menu headings (egui `Small`) |
| `MONO` | 12 / 16 | Keycaps, technical values |

Rules: no uppercase and no letter spacing. A single-line label truncates with an ellipsis
and shows the full text in a tooltip. List rows never wrap. Toast text wraps to at most 2 rows.

### 2.8 Sizes (`theme::size`)

| Token | px | | Token | px |
|---|---|---|---|---|
| `TOOLBAR_H` | 44 | | `INPUT_H` / small | 36 / 28 |
| `SIDEBAR_W` | 232 | | `TOGGLE` | 40×22 |
| `RAIL_W` / `RAIL_BUTTON` | 64 / 44 | | `POPUP_HEADER_H` | 52 |
| `LIST_W` | 260 | | `POPUP_FOOTER_H` | 58 |
| `ICON_BUTTON` | 30 | | `SETTINGS_NAV_W` | 216 |
| `DIALOG_BUTTON_H` | 34 | | `TOAST_W` | 360 (max 92%) |
| `DIALOG_BUTTON_MIN_W` | 76 | | `TOAST_MIN_H` / `TOAST_GAP` | 44 / 8 |
| `BUTTON_H_SM` | 28 | | `TOAST_CLOSE` | 24 |
| `TILE_BAR_H` | 30 | | `ACCENT_SWATCH` | 26 |
| `TILE_GAP` | 6 | | `MENU_MIN_W` | 168 |
| `TOAST_ICON` | 16 | | `MENU_ITEM_H` | 32 |
| `LAYOUT_ICON` | 16 | | `MENU_ICON` | 16 |

Title bar caption buttons are 46 px wide (`titlebar::CAPTION_BTN_W`). The resize border is
6 px and the resize corner 12 px.

### 2.9 Strokes

| Stroke | Width | Where |
|---|---|---|
| Hairline | 1 px `border` | Cards, menus, windows, toasts, dividers |
| Control outline | 1 px `border_strong` | Secondary button, hovered widget, inputs |
| Focus ring | 2 px `accent`, inside | Every focusable widget (`paint_focus_ring`) |
| Active widget | 2 px `accent` | egui `active` state |
| Selected tile | 3 px `accent` | Tile outline |
| Status strip | 4 px left | Warning and error toasts |
| Icon | 1.5 × scale (min 1.25) | All vector icons |
| Text cursor | 2 px `accent` | Text fields |

### 2.10 Elevation

| Level | Offset / blur | Colour | Where |
|---|---|---|---|
| E0 | none | — | Cards and panels: separated by a hairline, not a shadow |
| E1 | [0, 6] / 18 | `popup_shadow` | Menus, toasts (`toast_shadow`) |
| E3 | [0, 12] / 28 | `window_shadow` | Embedded egui windows |

Dialogs are separate OS windows, so they paint no egui shadow (the OS adds one). While a modal
is open, the main window gets `scrim_modal`.

## 3. Components

### 3.1 Camera tile and hover bar (`ui/tile.rs`, `ui/mod.rs`)

- Tile: `bg_tile` fill, radius `TILE` 12. Tiles sit 6 px apart in the grid (`TILE_GAP`).
- Picture: clipped to the rounded tile (`tile::picture_outline`) wherever it reaches the tile
  edge, letterboxed or not, so video never pokes past the 12 px corners.
- Caption row: there is **no caption strip or flat scrim**. At rest the camera name sits on the
  raw picture on the left of the top `TILE_BAR_H` 30 row, painted white over a 1 px
  `color::TEXT_HALO` halo (the name drawn at the 8 offsets in `tile::NAME_HALO`), so it reads on
  any picture. State chips start from the right edge (`rect.max.x − MD`).
- Live dot: a live tile shows a 6 px `success` dot just before the name, 8 px from it, instead
  of a state chip. A 1.5 px `color::TEXT_HALO` ring (`tile::CHIP_DOT_RING`) sits behind it so
  it reads on a bright picture.
- Hover fade: on hover only, a `scrim_soft` gradient runs from the tile top down to transparent
  at 30 px (`caption_fade`), clipped to the tile radius. Nothing dark covers the picture at
  rest.
- Chips: 20 high, 7 px padding, 6 px gap, 12 px icon, 6 px dot, `scrim_soft` fill, `PILL`
  radius. A live tile shows no chip, only the live dot by the name. Any other state shows a chip
  with an icon and a word, and no live dot.
- Badges: 22 high, 14 px icon, 6 px padding, radius `MD`. They sit under the caption row at
  `TILE_BAR_H + SM`. The siren badge is clickable.
- **Hover action bar.** It is inset in the top right corner, `ACTIONS_INSET` 8 px in from the
  tile top and right edges (`tile::actions_rect`), clear of the rounded corner.
  - Layout: buttons are `TILE_ACTION` 26 square with a 2 px gap. They sit on a backing pill with
    **3 px inset padding** on every side (`TILE_ACTION_PAD`), so the pill is
    `n·26 + (n−1)·2 + 6` wide and 32 high.
  - Look: the pill fill is `scrim` (black α176) with radius `ACTIONS_RADIUS` (`CONTROL` 10).
    Buttons use `icons::button_on_dark`.
  - Button order: snapshot, record, playback, talk (if supported), pins in their saved order,
    More, fullscreen, close.
  - Pins use the same 26 px button, 2 px gap and 3 px inset as fixed buttons. Pins drop first
    when the bar is too wide and stay available in More; fixed buttons never drop. Each pin only
    appears on cameras whose More menu offers that action. Right-click a pinned button to unpin.
  - Visibility: the bar fades in over 0.12 s on hover or focus. It stays while focus is inside
    it or while the More menu is open (`set_actions_pinned`).
- Outlines and rings, all drawn **inside** the tile:
  - Hovered: 1 px `border_strong`.
  - Selected: 3 px `accent`.
  - Alarm: 3 px alarm border. When the tile is also selected, the selection draws as 2 px
    `accent` inset 3.
  - Keyboard focus: 2 px `accent` on the edge plus 2 px white inset 2. When the tile is selected,
    the white ring is inset 3.

| Do | Don't |
|---|---|
| Put tile controls on the dark scrim pill with its 3 px inset, 8 px in from the corner | Put buttons straight on video, flush against the pill edge, or on the rounded corner |
| Keep the name readable with its halo; fade a scrim in on hover only | Paint a permanent black strip over the video |
| Clip the picture to the tile radius | Let square video corners show past the rounded tile |
| Show state as dot or chip plus a word | Show state by colour alone, or animate a REC pulse |
| Keep the bar visible while it has focus or its menu is open | Hide controls a keyboard user is inside |
| Use `color::*` dark tokens on the tile (it is dark in both themes) | Use light-theme palette colours on video |

### 3.2 Toolbar and title bar (`ui/titlebar.rs`, `ui/shell.rs`)

- Toolbar: `TOOLBAR_H` 44, `bg_panel`. Icon buttons are `ICON_BUTTON` 30. Groups are split by a
  9 px divider slot (`BAR_DIVIDER_W`). The tile action cluster takes `3·30 + 2·4`.
- The frameless title bar is the drag region. Its caption buttons (minimise, maximise, close)
  are 46 wide:
  - Rest: transparent with a `text_muted` icon.
  - Hover: `bg_hover` with a `text` icon. Pressed: `bg_active`.
  - **Close** hovers `danger_fill` and presses `danger_fill_hover`, with an `on_danger` icon.
- A setting can switch to the system title bar (`sync_decorations`).
- Eco toggle (`eco_colors`):
  - On: an `eco_soft` square with an `eco` filled leaf (`LeafFilled`).
  - Off: transparent with a `text_muted` outline leaf (`Leaf`); hover fills `bg_hover` with a
    `text` leaf.
  - The eco green never follows the accent.
- Layout switch: each segment shows a grid glyph (`Icon::Grid`, 1/4/9/16 cells) at
  `LAYOUT_ICON` 16, centred 2 px above the middle so the selected underline clears it. The
  accessible name and tooltip stay the tile count ("4-tile grid").

| Do | Don't |
|---|---|
| Use `icons::button` with a tooltip for every toolbar action | Add text buttons or a second accent to the toolbar |
| Use red only on hover of the close caption | Tint other caption buttons |

### 3.2.1 Rail provider buttons (`ui/side_bridges.rs`, `ui/shell.rs`, ADR-0058)

Beeper's account list, for cameras: one button per source of cameras in the 64 px rail,
under the **All cameras** button. The 0.5.14 rows under the camera list are gone.

- Order: sidebar toggle, grid, add camera, a divider, **All cameras** (`Icon::Stack`, active
  while no filter is set; shown when at least one provider exists), then **LAN / ONVIF** first
  (only when LAN cameras exist), then each enabled bridge in config order, then the flexible
  gap, then settings and about. Status comes from the existing `BridgeState` and tile states;
  there are no protocol fields.
- Button: a `RAIL_BUTTON` 44 square, radius `CONTROL`. Hover fills `bg_hover`. There is no
  separate press tint.
- Mark: a 26 px `bg_hover` square (radius `MD`) centred in the button, holding the first letter
  of the bridge name in `BODY_SM`-scaled semibold (half the mark's side), or `Icon::Video` for
  LAN. Peeper ships no vendor logos. The mark is `text_muted` at rest, `text` on hover and
  `accent` while active.
- Active (the list is filtered to this provider): an `accent_soft` fill and a 3x22 `accent` bar
  on the button's left edge. The bar means the state is not carried by colour alone.
- Status badge: centred on the mark's bottom-right corner (2 px in), on a 6 px `bg_rail` ring
  so it reads on both themes. Colour and shape both say the status (Not Colour Alone):

  | Status | Tone | Shape |
  |---|---|---|
  | Connected | `Good` | Filled dot, radius 4 |
  | Connecting | `Warn` | Open ring, radius 3.2, 1.6 stroke |
  | Error, Not installed | `Bad` | Filled disc radius 4.6 with an `on_danger` "!" |
  | Signed out, Disabled after repeated errors, Not playing (LAN with every camera closed or paused) | `Idle` | Filled disc radius 4.6 with a `bg_rail` dash |

- Alert badge: a count pill at the button's top-right (`right_top + (-8, 8)`), `danger_fill` with
  `on_danger` `CAPTION` text, for the unread alarms of that provider's cameras. It is the same
  `paint_badge` as the title bar bell.
- Tooltip and AccessKit name: "{name}, {status}, {n} cameras", plus ", {n} unread alerts" when
  there are alerts. Role Button, selected while active.
- Click or Enter toggles the filter on that provider (a second click clears it) and opens a
  folded sidebar. The filter is view state, never saved.
- Overflow: when the providers do not fit above settings and about, the last slot becomes a
  **+N** button (`BODY_SM` semibold, same colours, alert badge summed over the hidden ones). Its
  popup lists each hidden provider as "{name} · {status}". It reads as active while the filter is
  one of them.
- Context menu (right-click, or Shift+F10 / context key, anchored to the button when opened by
  keyboard): **Reconnect** (`Icon::Refresh`) and **Open settings** (`Icon::Gear`), then **Sign
  out** (`Icon::Lock`) for a bridge with a signed-in account. Sign out turns the menu into
  "Yes, sign out of {name}" (focus moves to it) and **Cancel**. On LAN, Reconnect retries only
  cameras that failed or went offline, never ones the user closed or paused.
- Filtered list: while a filter is on, the line under the list title reads "Showing {name}"
  (`CAPTION`, `text_muted`) with an `accent` **Show all** link, in place of the "watching" count.

| Do | Don't |
|---|---|
| Pair the badge colour with its shape | Show status by colour alone |
| Keep the provider buttons in the rail, after **All cameras** | Put providers back in the camera list |
| Ask before Sign out | Sign out on the first click |

### 3.2.2 List header and camera cards (`ui/shell.rs`, `ui/side_cards.rs`, ADR-0058)

The camera list has two display modes, saved as `[ui] list_mode` (`"list"`, the default, or
`"cards"`; any other value reads as `"list"`).

- View toggles: two 26 px icon buttons at the right of the list title, `Icon::ListRows`
  (**List view**) then `Icon::Cards` (**Card view**), 2 px apart, 16 px icons, radius
  `CONTROL`. Active: `accent_soft` fill and an `accent` icon. Rest: a `text_muted` icon. Hover:
  `bg_hover`. They are two Tab stops, List before Cards, with the focus ring. AccessKit: Button,
  name "List view" / "Card view", selected for the current mode.
- List mode is the camera row of ADR-0041: unchanged.
- Card: full sidebar width, height `width * 9 / 16 + CAPTION_H` (`side_cards::CAPTION_H` 40),
  radius `MD`. Hover: `bg_hover` with the shared `hover_fade`. Selected: `accent_soft` fill and a
  1.5 px `accent` stroke inside. Focus: the 2 px `accent` ring. AccessKit: ListItem, "{name},
  {status}", selected.
- Preview: a 16:9 rect inset by `XS`, radius `MD`, on `bg_tile` from the **dark** palette in
  both themes (video is always shown on a dark ground, as in the grid). The picture is
  letterboxed to fit. With no picture, a 22 px `Icon::Camera` in the dark `text_faint`.
- Source chip: on the preview's top-left, `XS` in. `CAPTION` text in the dark `text` on the dark
  `scrim_soft` fill, radius `MD`. It shows the provider name ("EZVIZ", "LAN / ONVIF"). It is
  skipped when it would not fit the preview's width.
- Caption: a status dot (radius 4, `StatusTone` colour) and the name in `BODY_SM`, truncated; the
  name is `text` when the camera is in the grid and `text_muted` when it is not. Under it, the
  state word in `CAPTION` `text_muted`. The word sits next to the dot, so the status is never
  colour alone.
- Preview source, in order: the newest frame of a tile that already decodes, else a still Peeper
  holds (the latest ready alarm thumbnail, else the latest preset thumbnail), else the
  placeholder. A card never opens a stream (RAM goal G1). Stills live in a cache of at most 64
  textures (`MAX_PREVIEWS`), least recently checked out first, and a card rechecks at most every 3 s
  (`REFRESH`). Only cards on screen ask. The cache is emptied in list mode. This is a
  deliberate, bounded exception to the Idle Rule: while the card list is drawn, the shell asks
  for one `request_repaint_after(REFRESH)` so a new alarm or preset picture appears without input.
  List mode, a folded sidebar and a hidden list ask for none, and there is no animation.
- Selection, the right-click **Set group...** menu, search and group headers work in both modes.
  The collapsed sidebar (rail only) is unchanged.

| Do | Don't |
|---|---|
| Keep the preview ground dark in both themes | Tint the preview with the light `bg_tile` |
| Reuse a still Peeper already has | Open a stream or poll the camera for a card picture |
| Keep the single 3 s refresh tick | Add a second timer or an animation to cards |
| Pair the status dot with its word | Show a card's status by the dot alone |

### Themes

The rail provider button and the card use palette tokens only, so both themes work with no
special case:

| Part | Token | Dark | Light |
|---|---|---|---|
| Active button, selected card, active toggle | `accent_soft` fill, `accent` bar, outline or icon | accent over the dark panel | accent over the light panel |
| Hover (button, toggle, card) | `bg_hover` | dark hover | light hover |
| Badge ring | `bg_rail` | dark rail | light rail |
| Alert pill | `danger_fill`, `on_danger` | same in both | same in both |
| Mark ground | `bg_hover` | dark hover | light hover |
| Card preview ground | `bg_tile` (dark palette) | `bg_tile` | the same dark `bg_tile` |
| Source chip | `scrim_soft`, dark-palette `text` | light text on scrim | the same, light text on scrim |
| Placeholder icon | dark-palette `text_faint` | dim light grey | the same |
| Name, status word | `text`, `text_muted` | light on dark | dark on light |

### 3.3 Buttons (`theme::button`, `DialogAction`)

All buttons have radius 10, height 34 (`DIALOG_BUTTON_H`), minimum width 76 in dialogs, and a
Semibold 600 `BODY` label.

| Kind | Rest | Hover |
|---|---|---|
| Primary | `accent_fill`, `on_accent` text | `accent_fill_hover` |
| Secondary | `bg_hover` + 1 px `border_strong` | `bg_active` |
| Ghost | transparent, `accent` text | `accent_soft` |
| Danger | outline in `danger` | `danger_bg` |
| DangerSolid | `danger_fill`, `on_danger` text | `danger_fill_hover` |

- One Primary per dialog, on the right. `dialog_button_order` puts the other actions on the left
  in their given order and the Primary last. They are right-aligned with an 8 px gap.
  Tab order follows the visual order.
- A disabled Primary draws as Secondary (`shown_kind`), and its reason shows as a tooltip
  (`disabled_tip`).
- Enter runs the Primary when a field submitted, or when nothing has focus and no popup is open
  (`dialog_enter`).
- Destructive confirmations use DangerSolid. A busy button changes its label and has no
  spinner animation.

| Do | Don't |
|---|---|
| Use one Primary, rightmost | Use two Primaries, or put the Primary on the left |
| Keep a disabled Primary grey with a reason tooltip | Use a disabled accent that can read as danger with the Rose accent |

### 3.4 Icon buttons (`icons.rs`)

- Square, 30 (toolbar), 26 (tile) or 24 (toast close). Radius `MD` 6.
- Fill: transparent at rest, `bg_hover` on hover, `bg_active` when selected, `border_strong`
  when pressed.
- Glyph colour: `text_muted` at rest, `text` on hover or when selected, `offline` when disabled.
  The glyph is drawn inside `rect.shrink(side·0.24)`.
- AccessKit: Role::Button, named by its tooltip. The tooltip is required.
- On video, use `button_on_dark` or `round_on_dark` (the fullscreen pill) instead.
- `close_icon_button` is a 28×28 pill with a 12 px Close glyph. It fills `bg_hover` on hover and
  `bg_active` when pressed.

### 3.4.1 Copy button (`ui/copy_button.rs`)

- Every "copy to the clipboard" spot uses `copy_button::show`. It is an `icons::button`, so it
  has the icon-button size, radius `MD` 6 and `text_muted` glyph at rest from 3.4.
- **Copy in a block** (`copy_button::code_block`): when the copied text is shown, it sits in a
  snippet block (`bg_input` fill, 1 px `border`, radius `MD` 6, `space::SM` 8 padding) and the
  Copy button sits inside it in the top-right corner, like the copy button of a Markdown code
  block. The text gets the width left of the button minus `space::SM`, so a long line wraps
  before it reaches the button. The block is a group node for screen readers.
- **Next to other buttons** (the MCP token row: Reveal, Copy token, Regenerate): the copied value
  is not shown, so the button stays in the row, `space::SM` 8 from its neighbours. Set the
  row's `item_spacing.x` to `space::SM`; Settings pages zero it, which made the buttons touch.
- Rest: Copy icon. The tooltip and accessible name are given by the caller ("Copy token" for the
  MCP token, "Copy: <caption>" for each Connect an AI app block); with none given they read
  "Copy".
- After a successful copy, for `FEEDBACK_SECS` (2 s): Check icon, `bg_active` fill (the selected
  fill), and the tooltip and accessible name read "Copied".
  - The click schedules one `request_repaint_after` for the end of the window, so the button
    goes back by itself with no input and no looping repaint. A second click restarts the 2 s.
  - The timing lives in `CopyFeedback`, which takes the time as an argument so tests need no
    clock.
- The button reports success only when the `copy` closure returns true. A failed copy stays at
  rest and does not claim "Copied".
- The caller shows any toast. The button itself paints none.
- Token clipboard clearing (60 s, only if the clipboard still holds the token) is separate and
  unchanged.

| Do | Don't |
|---|---|
| Use `copy_button::show` for every copy action | Draw a one-off text "Copy" button |
| Put the button in the block's top-right with `copy_button::code_block` | Put the Copy button under or beside the snippet block |
| Keep action buttons in a row `space::SM` apart | Let buttons touch because the page zeroed the item spacing |
| Give the button a name that says what it copies, when there is more than one | Leave several identical "Copy" names on one page |
| Let the check revert on its own after 2 s | Hold the check until the next input, or loop a repaint |
| Keep the rest state when the copy failed | Show "Copied" for a copy that did not happen |

### 3.5 Menus (`ui/menu.rs`)

- Container: an egui popup menu with `bg_raised` fill, 1 px `border`, radius `POPUP` 16,
  `size::MENU_PAD` 10 padding on every side and E1 shadow.
  - The padding is the menu radius minus the row radius (16 − 6), so a hovered row's corners
    run parallel to the menu's. It is set on the popup frame in `menu.rs`, not through egui's
    shared `menu_margin`, which tooltips and combo boxes keep at 6.
  - Width: 264 by default, 168 minimum, 220 for lists.
  - Height: capped by `modal::max_popup_height` (65% of the viewport), and the menu scrolls.
  - It closes on an outside click or Esc.
- **Action row** (`menu::action(ui, icon, label)`): the standard menu row for actions.
  - Full width, `MENU_ITEM_H` 32 high, no frame, Role::MenuItem.
  - A `MENU_ICON` 16 `text_muted` glyph `MENU_ROW_INSET` 8 px in from the content edge, then
    the `BODY` `text` label 8 px after it. Long labels truncate with an ellipsis.
  - Fill: `bg_hover` on hover or focus, `bg_active` when pressed, radius `MD` 6. Disabled rows
    use `text_muted`. Each row has a focus ring.
  - Example: the tile More menu (`audio.rs`).
- **Plain item** (`menu::item`): a label-only choice, full width, at least `BUTTON_H_SM` 28 high,
  transparent fill, no stroke, radius `MD` 6, `BODY` label, egui hovered fill. Long labels
  truncate and show a tooltip. Use `menu::action` when the row is an action with an icon.
- **Row inset** (`menu::inset`): everything in a menu that is not an action or pick-list row
  (headings, switches, labels, sliders, segmented controls, the quick-control grid) goes inside
  `menu::inset`, which adds `MENU_ROW_INSET` 8 px left and right. Its text then starts where an
  action row's icon starts, so a section such as Detection area (heading, switch, then the
  "Edit detection area…" action) reads as one column.
- **Pin row** (`menu::pin_row`): an action row with a trailing pin icon, for the "Pin to the
  hover bar" section of the tile More menu. The pin is filled and `text` coloured when the
  action is pinned, outline and `text_muted` when not. Role::MenuItemCheckBox, named
  "Pin {name} to the bar". See 3.1 for how pins sit on the bar.
- Heading (`menu::heading`): `CAPTION`, strong, `text_muted`.
- Separator (`menu::separator`): a 1 px `border` line with 8 px above and below.
- Inline choice (`menu::segmented`):
  - Container: `bg_input` with a 1 px border, radius 6, margin 2.
  - Cells: 24 high, `CAPTION`, Role::RadioButton.
  - The selected cell fills `accent_fill` with `on_accent` text.

| Do | Don't |
|---|---|
| Make a menu row look like a row: no border, fill only on hover | Style a menu item like a text input (outline, `bg_input` fill, inset) |
| Group with separators and a muted heading | Use a bordered box per item |
| Truncate with a tooltip | Wrap a menu label onto two lines |
| Put headings, switches and sliders in `menu::inset` | Let text content sit on the menu's padding edge while action icons sit 8 px in |

### 3.6 Toasts (`ui/toast.rs`)

- Placement:
  - Bottom centre, 16 px above the edge, newest on top.
  - At most 3 visible, 8 px apart.
  - Width `min(360, 92%)`, at least 44 high.
- Frame: `toast_surface` (`bg_raised` dark, `bg_panel` light), 1 px `border`, radius 16,
  E1 shadow, padding 12×10.
- Row: one horizontal row whose items are **centred vertically**. It holds a `TOAST_ICON` 16 px glyph, the
  `BODY_SM` text (2 rows at most, then an ellipsis and tooltip), and a 24 px close button.
  Items are 8 px apart. The glyph is centred on the text block (within 1 px) for both one-line
  and two-line messages.
- Kinds:

| Kind | Glyph and colour | Timeout | Strip |
|---|---|---|---|
| Info | Info, `info` | 5 s | — |
| Success | Check, `success` | 5 s | — |
| Warning | Warning, `warning` | stays | 4 px `warning` |
| Error | Warning, `danger` | stays | 4 px `danger` |

- Hover or focus pauses the countdown. Esc on the focused close button dismisses the toast.
- AccessKit: errors use Role::Alert with an assertive live region. All other kinds use
  Role::Status with a polite live region.

| Do | Don't |
|---|---|
| Centre the glyph vertically against the text | Pin the glyph to the top line |
| Let warnings and errors stay until dismissed | Auto-dismiss an error |
| Pair the colour with a glyph and a strip | Rely on colour only |

### 3.7 Settings rows (`theme::settings_group` and related)

- Group card: `bg_card` fill, 1 px `border`, radius `MODAL` 16, inner margin 16×6. Groups are
  12 px apart.
- `settings_row`: at least 30 high with 6 px row padding. The label sits on the left (`BODY`),
  with an optional hint (`BODY_SM`, `text_muted`) under it. The control sits on the right.
- `toggle_row` uses `theme::toggle`:
  - Size 40×22, `PILL` radius, 16 px knob inset 3.
  - The knob animates over 0.12 s.
  - AccessKit Role::Switch.
- Rows inside a card are separated by `settings_divider` (a 1 px `border` line).
- A control that appears only sometimes (the Reset button of a changed shortcut) keeps its slot
  when hidden, so the controls beside it do not move.
- A group action that discards data (Reset all shortcuts) asks in place, never in a modal: the
  question (`BODY_SM`, polite live region), then Cancel and a Primary Confirm. Cancel is first in
  Tab order and holds the focus, so Enter is the safe answer. Esc answers Cancel.
  - Regenerate token (MCP tab) uses the same pattern. The Danger **Regenerate** button is replaced
    by the question and Cancel (Secondary) and Confirm (Primary). Nothing is sent until Confirm.
    After either answer, focus returns to Regenerate. Cancel and Confirm carry the question as
    their accessible description, so a screen reader that lands on either hears what it answers.
- Chips: 28 high, `PILL` radius.
- Status chips have a 10×5 margin.
- Error notices: radius 10, padding 12×10, a `*_bg` fill, a status-colour border, a 16 px glyph
  and 12.5 px text.
- Settings navigation:
  - The column is 216 wide.
  - `nav_item` is 38 high with Role::Tab. The icon is 16 px at x+20 and the label starts at x+38.
  - Tabs, top to bottom (`SettingsSection::ALL`, so Tab order matches the picture):

    | Tab | Icon | Holds |
    |---|---|---|
    | Appearance | `Sun` | Theme and accent colour |
    | Accounts & bridges | `Link` | One row: Bridges, with a Secondary "Manage" button that opens the bridges dialog |
    | Areas | `Areas` | Open the 2D area sketch map, create, rename and delete camera areas, assign/reorder cameras, accept or ignore local multi-signal suggestions |
    | Storage | `Disk` | Snapshot and recording folders |
    | Notifications | `Bell` | Notification kinds and cameras |
    | Gamepad | `Gamepad` | Pad bindings |
    | Shortcuts | `Keyboard` | Shortcut remap rows |
    | Local detection | `Cpu` | On-device detection options |
    | Start-up and updates | `Power` | Start-up, tray and update options |
    | MCP | `Plug` | AI agent access and control, the local port and token, Connect an AI app |
    | Advanced | `Sliders` | Eco mode, Decoding, Log level, Data folder |

  - Put a setting on the tab named for its job. Do not park a feature on Advanced because no tab
    fits yet: Advanced holds only low-level tuning.
  - Each tab is one or more `settings_group` cards. A tab with a single row, like Accounts &
    bridges, still uses a card so it matches the others.
- Folder rows (Storage, `folder_field`): a `BODY` Semibold label, a monospace path field, then
  one `dialog_actions` row: Secondary **Browse…**, Ghost Reset, Primary Apply (Primary last).
  - Browse opens the native folder dialog on a worker thread, so the window keeps painting and
    stays usable. Both Browse buttons are disabled while either dialog is open, so there is only
    one at a time. A folder picked after the user moved to another tab is still applied at once.
  - A picked folder goes through the same check as Apply. Cancel changes nothing. Typing a path
    still works.
  - Reset is enabled only when a custom folder is set.
- `segmented_control` (in settings and dialogs):
  - Container: `bg_rail` fill with a 1 px border, radius 10, margin 2, 34 high.
  - Segments: 28 high, `BODY_SM`, Role::RadioButton.
  - Selected segment: `bg_panel` with a 1 px border and `text` colour. Hover: `bg_active`.
    Rest: `text_muted`.
- Decoding rows (Settings > Advanced, `decoding_rows`):
  - Row 1: label "Decoding" with its tooltip as the subtitle, and a three-segment
    `segmented_control` `Auto | GPU | CPU` (named group "Decoding"). Same shape as Detection device.
  - Row 2, the GPU picker: only with two or more hardware GPUs and never in CPU mode (the CPU never
    touches a GPU). A 220 wide ComboBox named "Decoding GPU": "System default" first, then each GPU
    by name, `#2` on identical names. When the saved GPU is gone, the row's subtitle says so
    ("Chosen GPU not found, using {name}").
  - Status line under the rows: `CAPTION`, `text_muted`, a polite live `Role::Status` so a screen
    reader hears it change. It takes the `warning` colour only when the GPU was asked for and a
    camera fell back, and the text names the reason, so colour is never the only cue. With one GPU
    there is no picker, so a missing saved GPU is shown as its own warning line.
  - Segmented cells are Tab stops (arrow keys: see the gap below). The F3 tile overlay shows the
    same fact per tile: `HW <adapter>` or `CPU (<short reason>)`.

| Do | Don't |
|---|---|
| Put one setting per row: label left, control right | Put two controls on one row |
| Group related rows in one card with dividers | Float rows on the panel with no card |
| Use a toggle for on/off, and a segmented control for 2–4 choices | Use a checkbox for a live on/off setting |

### 3.8 Gamepad and shortcut remap rows (`ui/pad_settings.rs`, `ui/shortcut_settings.rs`)

- **Keycap** (`kbd_cap`): `CAPTION` mono text, 22 high, 14 px padding, minimum width 68 in the
  reference grid and 28 in a shortcut row, radius `MD`, `bg_active` fill, 1 px `border`. It is
  display only: the Change button beside it is the control.
  - The reference grid pairs each cap with a `BODY_SM` `text_muted` description. It has two
    columns when the width is at least 360, otherwise one.
  - A shortcut row shows one cap per binding, or "Not set" in `text_faint` when there is none.
  - A cap reads as text, so an action's keys are spoken in words ("Control plus Shift plus Up
    arrow") in the Change button's accessible name, not as symbols.
- **Shortcut row** (Settings > Shortcuts): the action name (and a `BODY_SM` hint for a held key)
  on the left, then keycaps, Reset (Ghost, only when changed) and Change (Secondary).
  - Widgets are made left to right, Reset then Change, so Tab matches the picture. Reset keeps
    its width when hidden. Both sit under a stable id per action, so focus survives Reset
    appearing.
  - Change reads "Change: {action} ({keys})" to a screen reader, Reset "{Reset}: {action}".
- **Capture state** (Shortcuts): clicking Change swaps the keycaps for a **capture cell** in the
  row, and the button reads Cancel.
  - The cell is `accent_soft` with a 1.5 px dashed `accent` outline, radius `MD`, and the words
    "Press a key..." in `BODY_SM`: the state shows by shape and text, not by colour alone.
  - Under the row, a `CAPTION` `text_muted` prompt names the action (polite live region). A
    refused key adds a `warning` line saying why (polite), and the capture goes on.
  - Esc cancels the capture and never closes the dialog. Tab and Shift+Tab also end it and then
    move the focus as usual. Focus returns to that action's Change button.
- **Conflict row** (Shortcuts): a key already used by another action does not bind. Under the row:
  - A 16 px Warning glyph and a `CAPTION` note in `warning`: "Conflict: {key} is used by "{other}".",
    then in `text_muted` what happens: ""{other}" will become Not set." (or "will lose {key}."
    when it has another key).
    The two lines are one assertive live region, so the consequence is read with the conflict.
  - Primary "Use {key} here" (focused first) and Secondary Cancel.
  - Esc means Cancel and never closes the dialog. After either answer, focus returns to that
    action's Change button.
  - Never blocks with a modal.
- **Press to bind** (the gamepad "Buttons" section): a 2-column grid. The left column is the
  action label. The right column is a `selectable_label` showing the bound button glyph, with
  a focus ring.
  - Click it to start capture. The cell turns selected and reads "press a button"
    (`PadPressButton`).
  - Click it again to cancel.
- **Gamepad conflict.** No conflict UI ships there. Binding a button that is already in use
  **swaps** the two actions (`Bindings::bind`), so no button ever has two actions (inconsistency
  19).
- Leaving the Shortcuts page, or closing the dialog, forgets a pending capture, conflict or
  reset question.

| Do | Don't |
|---|---|
| Show the listening state in the row itself, with a cell and words | Open a modal to capture a key |
| Show bindings as keycaps (`kbd_cap`) | Show raw key IDs |
| Let Esc, a second click or Tab leave the capture | Leave capture stuck with no way out |
| Pair the warning colour with the glyph and a word, and say what the other action becomes | Say only that the key is taken |

### 3.9 Dialogs and popups (`ui/modal.rs`)

- Dialogs are native OS viewports. Their egui fill is `bg_raised` with a 1 px border and radius
  16. When native viewports are unavailable, an embedded window is the fallback.
- Layout: a header 52 tall, a scrolling body (at least 64), and a sticky footer 58 tall that
  holds `dialog_actions`.
- Size caps: 85% of the viewport height. Each dialog kind remembers its own position and size.
- While a modal is open, the main window gets `scrim_modal`.
  - Live video keeps playing behind it.
  - Clicking the scrim focuses the modal. It closes the modal only when that dialog opted in.
- The header close button is `close_icon_button`. Esc closes the dialog.
- No slide or scale animation.

| Do | Don't |
|---|---|
| Put actions in the sticky footer: secondary actions left, Primary right | Put action buttons inside the scrolling body |
| Let the body scroll and keep the header and footer fixed | Let the dialog grow past 85% of the viewport |
| Keep video live under the scrim | Pause streams while a dialog is open |

### 3.10 Map screen (`ui/map/`, ADR-0060 addendum, ADR-0070)

One calm, central-pane **Map** screen always reachable from the **Map** button at the top of the
camera sidebar (shown even when `state.areas()` is empty) and **Settings > Areas** (**Open
map**). Live tiles hide while the map is open (same as Playback). Before a build it is the area
sketch described below, with a **Build map from cameras** banner; after a build it is the site
canvas with each area drawn as a named zone, a zone bar to rename the picked area (`Esc` closes
the bar first) and the same header, new-area bar and suggestions strip (ADR-0070).

- **Empty state (zero areas):** When `state.areas()` is empty, the map renders a centred
  `settings_group` card inside a vertical scroll area with `Icon::Areas`, a `Role::Heading` title
  (**No areas yet**), a plain-language explanation of areas, and a **Create area** button that opens
  and focuses the inline new-area bar (plus **Add camera** as Primary when no cameras exist yet).
  Any ADR-0060 local suggestions strip still appears above with explicit **Accept** / **Ignore**
  buttons and is never applied silently. Closing the map with `Esc` or **Back to grid** returns
  focus to the visible sidebar **Map** button even when zero areas exist.

- **Three-surface elevation (palette tokens only, zero literals):**
  - Canvas: `bg_panel` fill, 1 px `border` hairline, radius `TILE` 12, with a subtle 50-unit dot
    grid (`border` minor dots, `border_strong` at 35% alpha every 4 steps).
  - Unassigned strip (shown only when auto-placed unassigned cameras exist): `bg_app` fill, 1 px
    `border`, radius `CONTROL` 10, `CAPTION` `text_muted` heading.
  - Area regions: `bg_card` fill, 1 px `border_strong`, radius `MODAL` 16, top header separated by
    a 1 px `border` hairline with `BODY` semibold name, `CAPTION` camera count, and a 24 px
    `Icon::Edit` rename button. Hovered: `bg_hover` + 1.5 px `border_strong`. Active drag, keyboard
    focus, or camera drop target: `accent_soft` fill + 2 px `accent` stroke. Bottom-right corner
    holds a 24×24 resize grip (`text_muted`, `accent` on hover/focus).
  - Camera markers: 34 px tall rounded pills (width 104–176 px, radius `CONTROL` 10), `bg_raised`
    fill + 1 px `border_strong` (`bg_hover` on hover, `accent_soft` + 2 px `accent` when focused or
    dragged). Each marker pairs status shape + colour (`success` filled dot for live, `warning`
    open ring for connecting/waking, `danger` filled dot for failed/alarm, `offline` open ring for
    offline/paused) with `Icon::Camera` and a truncated `BODY_SM` semibold name plus full tooltip.
- **Suggestions strip:** Shown above the canvas only when local suggestions exist; `bg_card` fill,
  1 px `border`, radius `CONTROL` 10, naming the local signal (`From camera names`, `From saved
  group`, `Same local network`, `Same account`) alongside **Ignore** (Ghost) and **Accept**
  (Secondary). Never applied silently.
- **Full keyboard & AccessKit parity:** Every area header (`Role::Button`, `"Area: {name}, {count}"`),
  resize handle (`Role::Button`, `"Resize area: {name}"`, description `"Arrow keys or drag to
  resize; Enter or Space expands."`, chosen over 1D `Role::Splitter` for reliable Windows UIA
  exposure of a 2D corner grip), and camera marker (`Role::Button`, `"{camera}, {state}, in {area}"` /
  `unassigned`) draws the 2 px `accent` focus ring and locks arrow keys via `set_focus_lock_filter`
  while focused so unmodified arrows move/resize instead of shifting focus away. Arrows move
  cameras/areas (stopping at the area edge so arrow moves never silently unassign), `Shift+Arrows`
  resize areas, `Enter`/`Space`/AccessKit `Click` expand via the resize handle or open inline rename
  on an area header (`F2` also renames), `Enter`/`Space` open a camera, and `Esc` (cancelling drag →
  inline rename → new-area draft first) or **Back to grid** closes the map and returns focus to the
  sidebar **Map** button when visible (or to the rail sidebar toggle when collapsed). Inline-rename
  validation errors render as a real `Live::Assertive` label strip below the canvas where markers
  cannot cover them, and an always-mounted polite `Role::Status` live region in the footer
  re-announces repeated moves and clears after announcement. Zero idle repaints.

| Do | Don't |
|---|---|
| Layer canvas (`bg_panel`), areas (`bg_card`), and markers (`bg_raised`) with tokens | Hard-code map colours or shadows |
| Pair marker status colour with shape and accessible state words | Show camera state by dot colour alone |
| Keep every drag/resize/rename action reachable from the keyboard | Ship pointer-only canvas interactions |
| Keep idle repaints at zero | Animate drop targets or pulsing camera dots |

### 3.11 PTZ preset picker views (`ui/ptz.rs`, `ui/preset_schedule.rs`, ADR-0056 / ADR-0059)

Both the tile PTZ **Presets** popup and the **Preset schedule** row picker share one persisted view
mode (`[ui] preset_view_mode = "cards" | "list" | "table"`, defaulting to `"cards"` so ADR-0056
thumbnail cards stay unchanged for existing users; unknown values fall back to `"cards"`).

- **Header view toggle:** A fixed-height 26 px header row pairs the muted `CAPTION` title on the
  left with three 26 px icon toggle buttons on the right (`Icon::Cards` **Preset cards**,
  `Icon::ListRows` **Preset list**, `Icon::Table` **Preset table**), matching the camera sidebar's
  `view_toggle` component (3.2.2) with `accent_soft` fill + `accent` icon when active, `bg_hover` on
  hover, 2 px gap, and left-to-right Tab order. Switching modes persists `Msg::SetPresetViewMode`
  and keeps the popup open.
- **Cards mode (default):** Unchanged ADR-0056 two-column thumbnail card grid (`348 px` popup width;
  1 column below `224 px`), plus keyboard arrow navigation (`Arrow` keys + `Home` / `End`).
- **List mode:** Compact `34 px` rows inside `Role::List`. Each row has a focusable `Role::ListItem`
  (active `Icon::Check` + `accent_soft` fill + `1.5 px` `accent` border when selected, monospace
  `#N`, single-line ellipsized name with full tooltip), an explicit `28 px` **Go to position** /
  **Select position** icon button (`Icon::ArrowRight`), and (in the tile picker) `28 px` **Rename**
  and **Delete position** icon buttons. Inline rename swaps the row to `TextEdit` + Save + Cancel.
- **Table mode:** Structured 5-column grid (`480 px` preferred popup width, clamped to viewport and
  wrapped in a horizontal `ScrollArea` so narrow popups keep all columns readable without overlap):
  - AccessKit hierarchy: `Role::Grid` → `Role::Row` → `Role::ColumnHeader` (`#`, `Name`, `Source`,
    `Schedule`, `Actions`) and `Role::GridCell` data cells with row/column indices; the `Name`
    `GridCell` holds an actionable `Role::Button` child (exposing `Action::Click` and `selected`)
    so screen readers announce the row go-to control as clickable.
  - `bg_rail` header row (`28 px`, `CAPTION` semibold `text_muted`, never uppercase) over `bg_panel`
    `34 px` rows separated by 1 px `border` hairlines (`accent_soft` + `Icon::Check` on the active
    preset).
  - **Source** displays `Camera`, `Cloud` (cloud bridge or EZVIZ cloud-borrowed LAN names from
    0.5.22), `Peeper` (local-only fallback), or `Default`, with explanatory tooltips. **Schedule**
    shows compact scheduled times, `Paused`, or `—`, with full day/time details on hover.
- **Untrusted text & keyboard safety:** All preset names strip control and invisible characters
  (`camdeck_bridge::text::is_invisible`), collapse whitespace runs, and render as plain text (no
  markup). While the presets popup is open, arrow keys lock to preset navigation (`ArrowUp` /
  `ArrowDown` / `Home` / `End`; `Enter` goes to the focused preset) and continuous PTZ keyboard
  panning is suppressed. Zero idle repaints.

### 3.12 PTZ panorama scan (`ui/ptz/scan.rs`, `ui/ptz/scan_dialog.rs`, ADR-0046)

Three patterns for anything that makes a camera move by itself.

- **Entry in the Presets popup:** a `menu::action` row (`Icon::Camera`, **Scan panorama…**) in the
  tile's Presets popup, shown only when the camera can be scanned. While another camera scans,
  the row is disabled and its disabled-hover hint says why (**Another camera is being scanned**).
  It is hidden on the camera being scanned.
- **Approve-before-start modal:** a `modal::show_window` dialog with the choices on top, a muted
  summary of what the plan will do, then an approval block: a heading (**Before the camera moves
  by itself**), plain lines on what will happen and what Peeper cannot stop, and a Secondary
  **I understand, allow scanning** button that turns into a muted "allowed until you close the
  app" line once pressed. The footer has Ghost **Cancel** and Primary **Start scan**; Primary stays
  disabled until the session is approved and the plan is valid. Approval is per session and only
  this button grants it.
- **In-tile running banner with Stop:** a foreground card at the top middle of the tile,
  `space::SM` from its top edge, at most 340 px wide: `bg_panel` fill, 1 px `border`, `radius::LG`.
  A `BODY_SM` strong headline (**Scanning: manual controls will cancel**) is a polite live region;
  under it a `CAPTION` `text_muted` progress line (phase · counts) and a Secondary **Stop scan**
  button. It is drawn whether or not the PTZ chrome is visible, so a camera never moves unseen.

## 4. Motion

- **One motion:** 0.12 s fades (`tile::FADE_SECS` for tile chrome, and the toggle knob). Use ease-out.
- No looping animation, shimmer or spinner. Busy states change their label.
- No dialog slide or scale. Popups appear immediately.
- The app repaints only on input, a video frame or a fade in progress. Idle cost is zero.
- Reduce motion: the blueprint asks for it, but the code has no switch yet (inconsistency 21).

## 5. Icons

- Every icon is a vector stroke drawn by `icons::paint` on a 16-unit grid. No icon font,
  bitmap or Unicode glyph.
- The stroke is 1.5 × scale (minimum 1.25), with round caps and outline style.
- Sizes: 16 in rows, menus and toasts; 20 in the rail; 12–14 in tile chips and badges; 12 in
  the close button.
- Colour: `text_muted` at rest, `text` on hover, `accent` when selected, `offline` when
  disabled. Status icons use their status colour.
- No eye, lens or keyhole imagery (see brand.md).

## 6. Focus, keyboard and AccessKit

- **Focus ring.** Every focusable widget draws `paint_focus_ring`: a 2 px `accent` stroke
  inside the widget at its own radius. Never remove it, and never draw it outside a clipped
  rect.
  - Text fields: a 2 px `accent` border, or a 2 px `danger` border on error.
  - Tiles: the double ring from 3.1.
- **Tab order** matches the visual order. Create widgets left to right and top to bottom. Never
  reorder Tab with `focus` tricks.
  The rail goes: sidebar toggle, grid, add camera, All cameras, the providers (or **+N**),
  settings, about. The sidebar then goes: List view, Card view, search, Map, cameras,
  Accounts & bridges, Add camera.
- **Keys:**
  - Esc closes the top popup, menu, toast or dialog. A pending answer inside the dialog (a key
    capture, a shortcut conflict, the reset-all question, the regenerate-token question) takes the Esc first and cancels
    itself; the dialog stays open.
  - A key capture takes every key but Tab (and Esc) as input. Tab and Shift+Tab end it and move
    the focus.
  - Enter runs the dialog Primary (`dialog_enter`).
  - Segmented controls and the grid move with Tab today. Arrow keys are not wired
    (inconsistency 22).
  - Focus returns to the opener when a popup closes, and to the Change button when a capture,
    conflict or reset question ends.
- **AccessKit.** Each widget sets a role, a name and a state:

| Widget | Role | Name and state |
|---|---|---|
| Buttons, icon buttons | Button | Label or tooltip, disabled |
| Toggle | Switch | Label, on/off |
| Segmented cells | RadioButton | Label, selected |
| Settings nav | Tab | Label, selected |
| List rows | ListItem | Camera name, selected |
| Rail provider buttons | Button | "{name}, {status}, {n} cameras[, {n} unread alerts]", selected while filtered |
| **All cameras**, **+N** | Button | Label ("All cameras", "{n} more bridges"), selected while active |
| List / Card view toggles | Button | "List view" / "Card view", selected for the current mode |
| Camera cards | ListItem | "{name}, {status}", selected |
| Preset picker view toggles | Button | "Preset cards" / "Preset list" / "Preset table", selected for the current mode |
| Preset list items | List / ListItem | Preset name, selected; paired with explicit Go/Select, Rename, Delete buttons |
| Preset table | Grid / Row / ColumnHeader / GridCell | Columns `#`, `Name`, `Source`, `Schedule`, `Actions`; `Name` `GridCell` contains an actionable `Button` (`Click`, selected) |
| Toast | Alert (error) / Status | Text, live region assertive / polite |
| Copy button | Button | Caller name ("Copy token", "Copy: <caption>"; "Copy" by default), then "Copied" for 2 s |
| Shortcut Change / Reset | Button | "Change: {action} ({keys in words})", "Reset: {action}" |
| Shortcut prompt, refused key, reset question | Label | Text, live region polite |
| Shortcut conflict note | Label | Text with the consequence, live region assertive |

- Hit targets are at least 28×28. The 26 px tile buttons are a known exception
  (inconsistency 8).
- Contrast is at least 4.5:1 for text and 3:1 for UI parts, and `theme.rs` tests check it.
  Banned pairs (from blueprint §0):
  - `text_faint` on `bg_active` (dark).
  - `accent` text on `bg_active` (light).
  - `danger` text on `bg_active` (dark).
  - `accent_fill` used as text.
- The layout must survive 150% text scaling: truncate, don't overlap.

## 7. Reviewer checklist

Run this for every UI change:

- [ ] Every colour, size, radius and font comes from `theme.rs` tokens. No new literals, or
  each new literal has a comment explaining why.
- [ ] The change works in dark **and** light mode, and with a non-blue accent preset such as Rose.
- [ ] Contrast is at least 4.5:1 for text and 3:1 for UI. None of the banned pairs appear.
- [ ] Status shows colour plus an icon or word. Eco uses the `eco` / `eco_soft` palette fields.
- [ ] No new looping animation and no idle repaint. Any fade is 0.12 s. The only timer is Card view's 3 s picture refresh (3.2.2).
- [ ] Every interactive widget has an AccessKit role and name, plus a state where relevant.
  Icon buttons have tooltips.
- [ ] The focus ring is visible on every new focusable widget. Tab order matches the visual order.
- [ ] Esc and Enter behave as described in section 6. Focus returns to the opener.
- [ ] Menu actions use `menu::action` rows (icon + label + hover fill), never input-styled boxes.
- [ ] Dialogs have one Primary on the right, with actions in the sticky footer.
- [ ] Toast glyphs are centred vertically. Errors and warnings stay until dismissed.
- [ ] Tile controls sit on a dark scrim pill with inset padding and stay while focused. Nothing
  dark covers the picture at rest; the name relies on its halo.
- [ ] Text is never in capitals and has no letter spacing. Long text truncates with an ellipsis
  and a tooltip. Microcopy is calm and Vietnamese first.
- [ ] The layout works at 150% text scale and at the minimum window size.
- [ ] Any new divergence from this file is added to Open inconsistencies.

## 8. Open inconsistencies

Each entry records a place where the code and the docs disagree, or where the code disagrees
with itself. Each one says what the code does today. Nothing here has been changed yet. The
0.5.6 UI fixes resolved the old Eco token and menu item entries (see 2.3 and 3.5).

1. **Card radius.** The `radius::CARD` comment says 10 for "settings cards and toasts". The
   code uses `MODAL` 16 for `settings_group` and `TOAST` 16 for toasts. Blueprint R3 agrees with
   the code. Only notices use 10.
2. **Two Secondary button looks.** `theme::button` Secondary is `bg_hover` with a 1 px
   `border_strong` outline. `icon_text_button` Secondary is `bg_active`, turns `bg_rail` on
   hover, and uses a 1 px `border` stroke.
3. **Light palette comment.** The LIGHT palette comment says "cool paper". The values are warm
   cream (`#F6F3EE`, `#EFEBE4`), which matches brand.md.
4. **Legacy `color` module** holds dark values only. Code that uses it outside dark-only surfaces
   ignores light mode.
5. **Shared values.** `danger`, `error` and `recording` are one colour, and `online` and
   `success` are one colour. A REC dot and an error look the same.
6. **Spacing literals.** The `space` module says there is "no other gap". The code still uses
   literals such as 2, 3, 5, 11, 22 and 38 (tile action pad and gap, status chip margin, nav
   label x).
7. **Segmented controls (3 versions).**
   - Blueprint §6.4: `bg_input` container, selected `accent_soft` with an `accent` bold label.
   - `theme::segmented_control`: `bg_rail` container, selected `bg_panel` with a border and
     `text` colour.
   - `menu::segmented`: `bg_input` container, radius 6, selected `accent_fill` with
     `on_accent` text.
8. **Hit target.** The blueprint §7 minimum is 28×28. Tile action buttons are 26, and
   ui-redesign.md documents 26.
9. **Icon button look.** The blueprint says icon buttons have radius 10 and press to
   `bg_active`. `icons::icon_button` uses radius `MD` 6 and presses to `border_strong`.
10. **Nav label x.** The blueprint says 44. `nav_item` puts the label at x+38.
11. **Tile gap.** ui-redesign.md says 4 px. `TILE_GAP` is 6.
12. **Ghost hover.** The blueprint says `bg_hover` on hover and `accent_soft` when pressed. The
    code fills `accent_soft` on hover.
13. **Toasts.**
    - Error uses the Warning glyph. There is no separate error glyph; the strip and colour tell
      them apart.
    - The blueprint says toasts with an action last 8 s. The code only times Info and Success
      (5 s), and Warning and Error never expire.
14. **E2 shadow.** The blueprint defines E2 ([0,14] / 44). Nothing uses it, because dialogs are
    OS windows.
15. **Popup accessibility.** Native popup viewports expose an empty UIA tree. eframe 0.37 runs
    AccessKit only for the root viewport (see ui-inspection-2026-12-05). Every AccessKit rule
    above currently holds only in the main window and in embedded fallbacks.
16. **Stale token tables.** The token tables in ui-redesign.md and popups.md predate the
    current `theme.rs` values. This file and `theme.rs` replace them.
17. **Tile focus ring placement.** The blueprint §2.3 draws the tile focus ring outside the
    tile. The code draws it inside, on purpose, so neighbouring tiles and clipping don't hide
    it.
18. **Font weight.** Blueprint §0.7 says only bold weights are used. The code uses Semibold 600
    for buttons and headings.
19. **Gamepad conflict state.** Keyboard shortcuts have a conflict row (3.8). Gamepad binding
    still has none: binding swaps the two actions silently, so the user gets no message saying
    which action lost its button.
20. **Gamepad remap cell style.** The keyboard capture cell is a dashed accent cell that
    replaces the keycaps. The gamepad press-to-bind cell is still a plain egui
    `selectable_label`, not a `kbd_cap`, so the gamepad list and the keycap reference grid look
    different from the shortcut rows.
21. **Reduce motion.** Blueprint §7 says the app respects reduce motion. No code reads the OS
    setting, so the 0.12 s fades always run.
22. **Arrow keys.** Blueprint §8 expects arrow keys inside segmented controls and the grid.
    `segmented_control` and `menu::segmented` cells are separate Tab stops with no arrow
    handling.

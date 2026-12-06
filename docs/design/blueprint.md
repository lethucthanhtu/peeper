# Peeper design blueprint

Status: proposal for implementation. Author role: UI/UX designer. Base commit: `eae2ef2` (main).
Scope: the whole Peeper (CamDeck) UI, Hearth direction (A), dark and light, Vietnamese first.

This file is the numeric spec an egui developer implements without guessing. Where it says
"mockup" it means `docs/design/redesign/` plus `ui-redesign.md`, `popups.md` and `beeper-notes.md`.
Where it says "code" it means `src/camdeck-app/src/ui/theme.rs`, `modal.rs`, `shell.rs`,
`preset_schedule.rs` and the dialog default sizes in `ui/mod.rs`, read at the base commit.

## 0. Ground rules and decisions

1. The mockup is the target. Where a mockup value fails WCAG AA or cannot be built in egui, this file
   keeps the code value and says why (section 9, "Kept on purpose").
2. The code palette already equals the Hearth warm neutrals. Colour work is small. Most of the gap
   is sizes, radii, button styles and the toggle.
3. All sizes are logical px (egui points at 100 % scale). Multiply nothing here by DPI.
4. Status is never colour-only: every status colour travels with a glyph, a label or a shape.
5. Idle repaint stays zero. No looping animation anywhere (recording shows a static dot and the text
   "REC", not a pulse). Hover and state fades are 120 ms (`animate_bool_with_time(.., 0.12)`) and stop
   requesting repaints when done.
6. Contrast targets: 4.5:1 for text under 18 px (or under 14 px bold), 3:1 for large text and for UI
   boundaries or glyphs a user needs to find (borders of inputs, toggle off state, focus ring).
   Disabled controls are exempt but keep their label legible enough to read.
7. Two font weights exist in the egui setup: regular and bold (`RichText::strong()`). The mockup's 600
   and 800 map to bold. If Segoe UI Semibold is loaded later, buttons and field labels move to 600.
8. Banned colour pairs (measured, section 2.4): `text_faint` on `bg_active` in dark (3.84),
   `accent` text on `bg_active` in light (4.49), danger text on `bg_active` in dark (4.11),
   `accent_fill` as text colour in either theme.

Impeccable setup note: the repo has no PRODUCT.md or DESIGN.md, so the impeccable init step was
skipped. The design docs and mockups named above were treated as the visual authority.

## 1. Spacing, sizes and layout constants

### 1.1 Scale

Base unit 4. Named steps (existing `space::*` in bold):

| Token | px | Typical use |
|---|---|---|
| s-0 | 2 | list item gap in nav, hairline gaps, segmented control padding |
| **XS** | 4 | icon to tiny label, gap between stacked rows in a tight group |
| s-2 | 6 | tile grid gap, label to field, chip internal vertical padding |
| **SM** | 8 | default `item_spacing`, footer button gap, icon to label |
| s-4 | 10 | input horizontal padding, nav row horizontal padding, list row gap |
| **MD** | 12 | list row padding, footer vertical padding, card row padding |
| s-6 | 14 | content area side and bottom padding |
| **LG** | 16 | panel header side padding, card horizontal padding |
| s-8 | 20 | dialog horizontal padding, settings title block |
| **XL** | 24 | gap between settings groups, large section gaps |
| s-10 | 32 | empty-state vertical rhythm only |

Add `space::XXS = 2`, `space::S6 = 6`, `space::S10 = 10`, `space::S14 = 14`, `space::S20 = 20`
(names free to choose) so no layout code writes a bare number.

### 1.2 Fixed dimensions

| Item | Value | Notes |
|---|---|---|
| Window outer padding | 0 | The window is edge to edge. Rounded corners come from the OS. |
| Title bar (toolbar) height | 44 | `size::TOOLBAR_H`. Caption buttons 46 wide each (three: 138). |
| Resize border | 6, corner 12 | unchanged |
| Rail width (always visible except fullscreen) | 64 | `size::RAIL_W`, rail buttons 44 x 44, radius 16 (section 4.2) |
| List panel width (sidebar open) | 260 | `size::LIST_W` |
| Sidebar collapsed | 64 | rail only; list hidden (`sidebar_open = false`) |
| Sidebar expanded | 324 | rail 64 + list 260 (the 1 px divider is inside the list width) |
| Content area padding | top 8, sides 14, bottom 14 | grid and live view sit inside this |
| Tile grid gap | 6 | code 12 |
| Panel header (list) | height 48; padding left 16, right 16 | 20 bold title |
| List search | margin 6 12 8, height 36 | uses the input spec |
| List row (camera) | 46 | radius 10, padding 0 10, gap 10 |
| List group header | 28 | 11.5 bold, padding 10 12 4 |
| List footer | padding 12, one full-width button, height 34 | |
| Settings nav | width 216, row 38, row gap 2, padding 12 10 | `nav_item` |
| Dialog header | 52 | code 48 |
| Dialog horizontal padding | 20 | header, body, footer share it |
| Dialog body vertical padding | 16 | |
| Dialog footer | height 58 = 12 + 34 + 12; button gap 8 | `DEFAULT_FOOTER_H` 54 becomes 58 |
| Settings pane padding | 28 horizontal (18 when pane under 540 wide), 18 vertical | |
| Settings group card padding | 16 horizontal, 0 vertical; rows carry 12 vertical | |
| Group to group gap | 24 | |
| Label to field gap | 6 | |
| Preset schedule row | height 32, row pitch 36 (4 gap) | single line, section 5.6 |
| Icon button | 30 (24 inside dense rows) | |
| Control heights | button 34 (small 28), input 36 (small 28), chip 26, badge 18, toggle 22 | section 6 |
| Tile caption row | 30, no strip; hover fade black alpha 140 to 0 | `TILE_BAR_H` |
| Tile hover action bar | 8 in from the tile top and right, pill radius 10 (inside the tile radius 12) | `tile::ACTIONS_INSET`, `ACTIONS_RADIUS` |
| Tile picture clip | The picture is clipped to the tile outline (radius 12) wherever it reaches the tile edge, letterboxed or not | `tile::picture_outline` |
| Menu minimum width | 180 | `MENU_MIN_W` |
| Menu action row | full width, 32 tall, 16 icon 8 in from the left, label 8 after it; no frame, `bg_hover` fill on hover or focus (radius 6), focus ring; groups split by a separator with 8 above and below | `MENU_ITEM_H`, `MENU_ICON`, `menu::action`, `menu::separator` |

### 1.3 Egui style values to set in `apply_palette`

| Field | Code | Blueprint |
|---|---|---|
| `item_spacing` | 8 x 8 | 8 x 8 (unchanged) |
| `button_padding` | 12 x 5 | 14 x 7 (14 px text has a 20 px row, so 20 + 14 = 34) |
| `interact_size` | 40 x 28 | 40 x 28 (unchanged; buttons and inputs force their own min heights) |
| `window_margin` | LG 16 | 20 |
| `menu_margin` | SM 8 | 6 |
| `indent` | 16 | 16 |
| `text_edit_width` | 240 | 240 |
| `combo_width` | 160 | 160 |

## 2. Colour tokens

Names are the `Palette` fields in `theme.rs`. Ratios are WCAG 2.x relative luminance, measured with
a script against the stated background. "On" lists the surfaces the pair is allowed on.

### 2.1 Surfaces and lines

| Token | Dark | Light | Role |
|---|---|---|---|
| `bg_app` | #141517 | #F6F3EE | window background, title bar, content area (layer 0) |
| `bg_panel` | #1C1E21 | #FFFFFF | list panel, dialog and popup body (layer 1) |
| `bg_raised` | #25282C | #FFFFFF | menus, tooltips in dark, rail in dark (layer 2) |
| `bg_rail` | #25282C | #EFEBE4 | rail, settings nav |
| `bg_card` | #2A2D32 | #F9F7F3 | settings group card (layer 2 inside a dialog) |
| `bg_input` | #141517 | #F6F3EE | text fields, search, segmented track |
| `bg_hover` | #2E3238 | #EFEBE4 | hover fill, secondary button fill |
| `bg_active` | #383D44 | #E5E0D6 | pressed fill, nav hover |
| `bg_tile` | #090A0C | #090A0C | video tile background (both themes) |
| `border` | #2F3338 | #E2DDD3 | dividers, card outlines (decorative, 1.3 : 1) |
| `border_strong` | #7E8590 | #837C70 | control outlines, toggle off, icons at rest |
| scrim modal | black alpha 140 | black alpha 120 | behind dialogs (mockup .55) |
| scrim | alpha 176 | alpha 176 | fullscreen overlays |

Layers step up in lightness in dark and stay near white in light. A dialog on top of `bg_app`
uses `bg_panel`; a card inside that dialog uses `bg_card`; a menu above the dialog uses `bg_raised`.

### 2.2 Text, accent, status

| Token | Dark | Light | On panel (dark / light) |
|---|---|---|---|
| `text` | #ECEAE6 | #1F1D1A | 13.90 / 16.81 |
| `text_muted` | #B4B1AA | #58534A | 7.80 / 7.63 |
| `text_faint` | #9C998F | #665F55 | 5.86 / 6.30 |
| `accent` (text, icons) | #5B9BFF | #1A5FCC | 6.03 / 5.91 |
| `accent_fill` | #2868D6 | #2060CE | white on it 5.20 / 5.79 |
| `accent_fill_hover` | #215CC4 | #1850B4 | white 6.19 / 7.38 |
| `on_accent` | #FFFFFF | #FFFFFF | |
| `accent_soft` | #263245 | #E4ECF9 | text on it 10.76 / 14.14; accent on it 4.66 / 4.97 |
| `online` (success) | #3DD68C | #0E6844 | 8.91 / 6.81 |
| `eco` (Eco on: the toolbar leaf; = success, never the accent) | #3DD68C | #0E6844 | on `eco_soft` 6.45 / 5.69 |
| `eco_soft` (square behind the Eco leaf while on) | #213B32 | #E2EDE9 | `eco` at 16 % / 12 % over `bg_panel` |
| `eco_soft_hover` (that square under the pointer) | #244A3B | #D4E4DD | `eco` at 24 % / 18 % over `bg_panel` |
| `warning` | #F5B544 | #865000 | 9.21 / 6.64 |
| `danger` (error, recording) | #F27B7B | #AE2A2A | 6.28 / 6.64 |
| `offline` | #9AA3B1 | #515C6B | 6.56 / 6.79 |
| `danger_fill` | #B82A2E | #B8262A | white on it 6.16 / 6.27 |
| `danger_fill_hover` | #A02226 | #9C1E22 | |
| `on_danger` | #FFFFFF | #FFFFFF | |
| `info` | #5B9BFF | #1A5FCC | |
| `info_bg` | #162C4E | #E2EEFF | info on it 5.04 / 5.04; text on it 11.62 / 14.34 |
| `warning_bg` | #42300C | #FEF3D6 | warning on it 6.97 / 6.01; text on it 10.53 / 15.22 |
| `danger_bg`, `recording_bg` | #4A181A | #FDE8E9 | danger on it 5.49 / 5.66; text on it 12.17 / 14.33 |
| alarm pill fill | #C23434 | #C23434 | white on it 5.48 |
| `toggle_knob` | #FFFFFF | #FFFFFF | on `accent_fill` only (section 6.3) |
| `cloud_segment` | #2DAAA0 | #0E7C74 | timeline cloud segment |
| detection overlays | person #FFB81C, vehicle #28C8FF, animal #6EE65A, motion #FF5AD2 | same | drawn over video with a 1 px black alpha 140 outline |

`toggle_off` (#3A424E dark, #C5CDD8 light) is retired. It measures 1.65 / 1.60 against the panel and
fails the 3 : 1 UI rule. Section 6.3 builds the off state from `bg_hover` and `border_strong`.

Status colours as backgrounds: for a tinted status chip use the status colour at 16 % (dark) or
10 % (light) over `bg_panel`. Measured: dark ok tint #213B32, warning #3F3627, danger #3E2D2F with
the status colour as text at 6.45, 6.55 and 4.87. All pass 4.5 on that tint, danger is the weakest,
so a danger chip uses `danger_bg` (5.49) rather than the 16 % tint.

### 2.3 Focus

| Case | Spec |
|---|---|
| Any control | 2 px `accent` ring drawn inside the rect, radius equal to the control (`paint_focus_ring`) |
| Text field | border becomes 2 px `accent`. Error + focus: 2 px `danger` |
| Video tile and image thumbnails | 2 px white ring, then 2 px `accent` ring outside it, so it reads over any frame |
| Selected tile | 3 px `accent` ring outside the tile, radius tile + 3 |
| Selected list row | `accent_soft` fill and a 3 px `accent` bar on the left edge (shape, not colour alone) |

`accent` against `bg_app`: 6.59 dark, 5.34 light. Against `bg_card`: 4.99 / 5.52. Both exceed 3 : 1.

### 2.4 Pairs measured (for reviewers)

| Pair | Dark | Light |
|---|---|---|
| `text` on app / panel / raised / card / hover / active | 15.21 / 13.90 / 12.32 / 11.50 / 10.73 / 9.11 | 15.19 / 16.81 / 16.81 / 15.71 / 14.15 / 12.78 |
| `text_muted` on same | 8.53 / 7.80 / 6.92 / 6.45 / 6.02 / 5.11 | 6.90 / 7.63 / 7.63 / 7.13 / 6.42 / 5.80 |
| `text_faint` on same | 6.41 / 5.86 / 5.19 / 4.85 / 4.52 / **3.84** | 5.69 / 6.30 / 6.30 / 5.89 / 5.30 / 4.79 |
| `accent` text on same | 6.59 / 6.03 / 5.34 / 4.99 / 4.65 / **3.95** | 5.34 / 5.91 / 5.91 / 5.52 / 4.97 / **4.49** |
| `border_strong` on app / panel / card / hover | 4.91 / 4.49 / 3.71 / 3.46 | 3.73 / 4.13 / 3.86 / 3.48 |
| status on card (ok / warn / bad / off) | 7.37 / 7.62 / 5.19 / 5.43 | n/a (light card is near panel; use panel values) |
| danger text on hover / active | 4.84 / **4.11** | 5.59 / 5.05 |
| tooltip text on tooltip fill | #ECEAE6 on #25282C 12.32 | #F6F3EE on #1F1D1A 15.19 |

Bold numbers are the banned combinations from section 0.

## 3. Typography

Family: Segoe UI (then Segoe UI Variable, system-ui, Noto Sans). Monospace: Cascadia Mono, then
Consolas. The wordmark may use Nunito (brand.md); UI text never does. Vietnamese stacked diacritics
need line height of at least 1.4 x size, hence the values below. No uppercase transform anywhere
(deliberate: uppercase Vietnamese loses legibility), no letter-spacing change.

| Role | Size / line height | Weight | Colour | Used for |
|---|---|---|---|---|
| Display | 26 / 32 | bold | `text` | About screen title, empty-state headline |
| Heading | 20 / 26 | bold | `text` | settings pane section title, list panel title |
| Title | 16 / 22 | bold | `text` | dialog title, card title |
| Body | 14 / 20 | regular | `text` | default text, button labels (bold), input text |
| Body small | 12.5 / 18 | regular (bold for field labels) | `text_muted`, `text` for values | helper text, field label, hint, tooltip, tab labels in dense areas |
| Caption | 11.5 / 16 | regular (bold for group headers, chips) | `text_muted` | list group headers, badges, chips, timestamps |
| Mono | 12 / 16 | regular | `text` | IP addresses, RTSP URLs, codes, log lines, time fields |

Rules: field label 12.5 bold `text_muted` above the field, hint 11.5 `text_muted` below it. Never
put `text_faint` on `bg_active`, and use `text_faint` only for placeholders, disabled and
tertiary metadata (it passes 4.5 on app, panel, raised, card and hover in both themes).
Truncate with an ellipsis and give the full text in a tooltip; never wrap list rows.

## 4. Radii, strokes, elevation

### 4.1 Radii

| Token | px | Use |
|---|---|---|
| R1 (`radius::MD`, SM merged) | 6 | day buttons, thumbs, tooltips, small chips, scrollbar thumbs |
| R2 (`CONTROL`, `CARD`, `LG`) | 10 | buttons, inputs, list rows, nav rows, schedule rows, notices |
| RT (`TILE`) | 12 | video tiles |
| R3 (`POPUP`, `MODAL`) | 16 | dialogs, popups, settings group cards, option cards, toasts |
| PILL | 255 | badges, chips, toggle track and knob |

The selected segment inside a segmented control uses 8 (container 10 minus its 2 px padding).

`radius::SM` (4) is removed. `radius::MODAL` becomes 16 (same as `POPUP`).

### 4.2 Strokes

| Item | Width | Colour |
|---|---|---|
| Divider, card outline, dialog outline | 1 | `border` |
| Control outline (secondary button, input, toggle off, segmented) | 1 | `border_strong` |
| Focus ring | 2 | `accent` (section 2.3) |
| Selected tile ring | 3 | `accent` |
| Icon glyphs | 1.5 line icons, 16 px box (20 px in the rail) | `text_muted` rest, `text` hover, `accent` selected |
| Rail button | 44 x 44, radius 16 (a squircle by design, equals R3) | selected: `accent_soft` fill, `accent` icon |

### 4.3 Elevation

| Level | Surface | egui `Shadow` (offset, blur, spread) | Colour |
|---|---|---|---|
| E0 | everything in the window body | none | border only |
| E1 (new) | tooltip, dropdown menu, toast | [0, 6], 18, 0 | black alpha 90 dark, alpha 36 light |
| E2 | dialog, popup | [0, 14], 44, 0 (`popup_shadow`) | black alpha 130 dark, alpha 66 light |
| E3 | the OS window | [0, 12], 28, 0 (`window_shadow`) | alpha 150 dark, alpha 44 light |

Dialogs sit on a scrim (section 2.1). Dark theme relies on the lighter layer plus the 1 px
`border`; light theme relies on the shadow plus the border.

## 5. Screen layouts

All diagrams are at the reference window of 1280 x 760. Numbers are px. `|` and `-` are edges.

### 5.1 Main window

```
+----------------------------------------------------------------------------------+
| TITLE BAR 44   bg_app                                           [ _ ][ [] ][ X ] |
+-----+------------------+---------------------------------------------------------+
| R   | LIST 260 bg_panel| CONTENT bg_app                                          |
| A   | header 48        | padding top 8, sides 14, bottom 14                      |
| I   | search 36        | +------------+ 6 +------------+ 6 +------------+          |
| L   | group hdr 28     | | tile r12   |   | tile       |   | tile       |          |
|     | row 46           | | bar 30     |   |            |   |            |          |
| 64  | row 46           | +------------+   +------------+   +------------+          |
| bg_ | ...              | 6 gap vertical                                          |
| rail| footer 12 pad    | +------------+   +------------+   +------------+          |
|     | button 34        | |            |   |            |   |            |          |
+-----+------------------+--------------------------------------------------------+
```

Content width at the reference size: 1280 - 64 - 260 = 956, minus 28 padding = 928. Three columns
give tiles of (928 - 12) / 3 = 305.3 wide. The tiles split the whole content area evenly, so a
taller or wider window stretches the tiles, not the picture: the picture keeps the stream's aspect
(16:9 default), is centred and letterboxed or pillarboxed inside `bg_tile`, never stretched or cropped. Selected tile: 3 px accent ring. Tile caption row 30
at the top, straight on the picture with no strip behind it: the name (white, 12.5) has a 1 px
black alpha 200 halo on all eight sides (`color::TEXT_HALO`, `tile::NAME_HALO`), and on hover a black alpha 140 fade runs
from the tile top to nothing at 30, clipped to the tile radius. The live dot (6) has a 1.5 ring in the same halo colour (`CHIP_DOT_RING`). Chips 20 high (existing), recording
badge 22 high. Collapsed sidebar: the list disappears and the content gains 260 px, nothing else moves.
Fullscreen: rail, list and title bar hidden (code: `list: sidebar_open && !full`).

Responsive: below 900 px width the list auto-closes (user can reopen as an overlay of 260 px with
E2 and a scrim). Below 720 px the grid drops to one column.

### 5.2 Title bar (44)

```
|12| [sidebar toggle 30] 8 [logo 20] 8 "Peeper" 14 bold ... [search 232x28, min 150] ... [layout 30] 4 [icons 30] 8 [_ 46][[] 46][X 46] |
```

Fill `bg_app`, no bottom border (the rail and list edges give structure). Search: height 28,
radius 10, `bg_input`, 1 px `border_strong`, icon 16 at left, placeholder `text_faint`. The empty
strip between zones is the drag area. Caption buttons 46 x 44, hover `bg_hover`, close hover
`danger_fill` with white glyph (6.16). Layout/snap buttons open a menu (E1). Keep the non-client
hit-testing behaviour of the last commits.

### 5.3 Sidebar (rail 64, list 260)

Rail: fill `bg_rail`, padding 12 0, button gap 6, buttons 44 x 44, badge 14 px circle at the
top-right of a button (count in 11.5 bold on `danger_fill`, white text 6.16). Settings and
Accounts buttons sit at the bottom, 12 px from the edge.

List panel: `bg_panel`, 1 px `border` on the right. Header: 48 high, title 20 bold, padding 16 16 8.
Search below (6 12 8 margin). Groups: header 28 (11.5 bold `text_muted`), rows 46:

```
| 10 | status dot 8 | 10 | name 14 (truncate) .......... | meta 11.5 muted | 10 |
```

Row states: rest transparent, hover `bg_hover`, selected `accent_soft` with a 3 px accent bar,
focus 2 px ring. Offline rows show the name in `text_muted` and an `offline` dot plus the word
"Ngoại tuyến" in the meta slot (not colour only). Footer: 12 padding, one full-width secondary
button "Thêm camera" (34 high).

### 5.4 Settings dialog (940 x 680, min 540 x 400)

```
+--------------------------------------------------------------------------------+
| HEADER 52   Cài đặt  (title 16 bold)                                    [ X 30]|
+----------------+--+------------------------------------------------------------+
| NAV 216        |  | PANE bg_panel, padding 28 / 18                             |
| bg_rail        |1 | Section title 20 bold                                      |
| padding 12 10  |px| 24 gap                                                     |
| row 38 gap 2   |  | caption 12.5 bold muted                                    |
| icon 16, x=20  |  | +--------------------------------------------------+       |
| label 14       |  | | card bg_card r16, 1px border, padding 0 16       |       |
| active:        |  | | row: padding 12 0 | label col | control col  gap 16 |       |
|  accent_soft   |  | | ---- 1px border divider ---------------------- |       |
|                |  | | row ...                                          |       |
+----------------+--+-+--------------------------------------------------+-------+
```

Pane content width: 940 - 216 - 1 - 56 = 667. Row: label column takes the remaining width and wraps
(14 `text`, 12.5 `text_muted` subtitle, 2 px between); the control column is right aligned,
min 120. Row height is content driven with a 52 px minimum (12 + 28 + 12). Under 540 px pane width,
padding drops to 18 and the control column stacks under the label.

### 5.5 Import and Accounts dialogs

Import (580 x 500, min 440 x 360):

```
+-----------------------------------------------------------+
| HEADER 52   Nhập camera                              [X]  |
+-----------------------------------------------------------+
| body padding 20 / 16                                      |
| helper 12.5 muted, max 2 lines                            |
| 12 gap                                                    |
| +-------------------------------------------------------+ |
| | card bg_card r16 padding 0 16                         | |
| | heading row 44: "Camera tìm thấy" 14 bold   [rescan 30]|
| | ---- divider ---------------------------------------- | |
| | row 52: [check 18] name 14 / ip mono 12   [IP 140x36] | |
| | ---- divider ---------------------------------------- | |
| | row 52 ...                                            | |
| +-------------------------------------------------------+ |
| 16 gap, then "Chi tiết" collapsible (ghost, 12.5 bold)    |
+-----------------------------------------------------------+
| FOOTER 58                         [Đóng 34] 8 [Nhập 34]   |
+-----------------------------------------------------------+
```

The camera list scrolls inside the card when taller than the body. The primary action sits on the
right and is the last in tab order. A device Peeper could not read fully shows the unverified badge
(section 6.7) beside its model text.

Accounts (bridges, 560 x 520, min 420 x 360):

```
+-----------------------------------------------------------+
| HEADER 52   Tài khoản                                [X]  |
+-----------------------------------------------------------+
| body padding 20 / 16                                      |
| row 60 (card r16, padding 12 16, gap 8 between cards):    |
| [icon box 36 r10] name 14 bold / sub 12.5 muted ..[chip 26]  [30 menu]|
| ...                                                       |
| [+ Thêm tài khoản]  ghost, 34                             |
+-----------------------------------------------------------+
| FOOTER 58                                      [Đóng 34]  |
+-----------------------------------------------------------+
```

Status chip: dot 8 plus label 11.5 bold, height 26, padding 10 5, fill `bg_input` (danger uses
`danger_bg`). Labels: "Đang chạy" (online), "Đang kết nối" (warning), "Lỗi" (danger),
"Đã tắt" (offline). Failure detail goes in an `error_notice` under the row, never in the chip.

### 5.6 Preset schedule (880 x 620, min 620 x 420)

Single-line rows of 32 px. This is a deliberate departure from the mockup's two-line rows of 54 to
58 px; the mockup width of 1000 is not needed.

```
+----------------------------------------------------------------------------------+
| HEADER 52   Lịch đặt trước                                                 [X]   |
+---------------------+------------------------------------------------------------+
| CAMERA COL 244      | PANE padding 24 / 16                                       |
| (176 min, 34 % of w)| day strip 30 high: Mon..Sun labels, tick row 14            |
| bg_rail, pad 12     | 12 gap                                                     |
| row 40, gap 6       | row 32, pitch 36:                                          |
| [thumb 40x24 r6]    | [toggle 40x22] 8 [time 72x28] 8 [preset 1fr, min 120 x28]  |
|  name 14 / meta 11.5|  8 [day x7, 24x24, gap 2 = 180] 8 [delete 24]              |
| selected: accent_soft| ... wide mode when row width >= 480 (WIDE_ROW_W)           |
+---------------------+------------------------------------------------------------+
| FOOTER 58                  [Hủy 34] 8 [Lưu 34]  (primary right)                  |
+----------------------------------------------------------------------------------+
```

Row: height 32, radius 10, fill `bg_card`, 1 px `border`, padding 0 8. All controls inside are 28
high (24 for day buttons), vertically centred. Off rows (toggle off) keep their layout and draw at opacity
0.62 with all text in `text` (never `text_muted`): measured 5.42 dark and 4.63 light on `bg_card`, still
above 4.5. `text_muted` at 0.62 falls to 3.44 / 2.92, so rows hold no muted text. The toggle state
carries the meaning too, so inactivity is not colour only. Day buttons: 24 x 24, radius
6, selected = `accent_fill` with white bold 11.5 letter, unselected = transparent with 1 px
`border_strong` and `text_muted` letter. Time field uses mono 12, 24 h "HH:MM". Narrow mode
(row width under 480): the day buttons wrap to a second line inside the same card, row height
32 + 4 + 24 + 4 = 64.

The day strip: 30 high, hour ticks 14 high, `border_strong` ticks, labels 11.5 `text_muted`.
Current time marker: 2 px `accent` line with a 6 px triangle on top. The pane refreshes every 30 s
(existing). Rows are keyboard reachable in reading order; Enter on a row focuses its time field.

Behaviour, not visual (owner decision, 2026-12-05): when a user picks a preset by hand while a schedule
row is active, the manual choice holds until that camera's next scheduled transition, which then runs
normally. With no transition left to run, the choice stays until the schedule is edited or the app restarts.

### 5.7 Detection area editor (560 x 520, widths 360 to 640)

No mockup exists. This is new design.

```
+----------------------------------------------------------+
| HEADER 52   Vùng phát hiện - <camera name>          [X]  |
+----------------------------------------------------------+
| body padding 20 / 16                                     |
| help 12.5 muted: "Chạm vào ô để bật hoặc tắt vùng."      |
| 12 gap                                                   |
| +------------------------------------------------------+ |
| | VIDEO PREVIEW, width = body, aspect = stream (16:9)  | |
| | bg_tile, radius 10, grid rows x cols overlay         | |
| | cell: 1 px white alpha 110 + 1 px black alpha 80     | |
| | selected cell: accent fill alpha 96, 2 px accent     | |
| |   border, and a 12 px check glyph at the cell corner | |
| | cursor cell: 2 px white ring + 2 px black outer ring | |
| +------------------------------------------------------+ |
| 8 gap                                                    |
| status line 12.5: "6 / 8 ô được chọn"  (left)            |
|   saved state: check + "Đã lưu" in `online` (right)      |
| warn notice (empty area): warning_bg, 1 px warning,      |
|   icon + "Chưa chọn ô nào, camera sẽ không báo chuyển động." |
+----------------------------------------------------------+
| FOOTER 58  [Chọn tất cả ghost][Xóa ghost]   [Hủy][Lưu]   |
+----------------------------------------------------------+
```

At 560 wide the body is 520 and the preview about 520 x 292. Stacked height is 52 header + 16 padding +
18 help + 12 gap + 292 preview + 8 gap + 18 status + 12 gap + 44 notice + 16 padding + 58 footer = 546,
so the default height rises from 520 to 560 to avoid a scroll; below 546 the body scrolls. Selection never relies on colour alone: border thickness, the check glyph and the "n / total"
count all change. Keyboard: arrow keys move the cursor cell, Space toggles it, A selects all,
Delete clears, Enter saves, Esc cancels. A "human zone" hint is a caption 11.5 `text_muted` line under
the help text when the camera supports person detection, with a 12 px person glyph in the person
overlay colour #FFB81C (decorative; the words carry the meaning). Loading: skeleton `bg_hover`
block in the preview, no spinner animation (static "Đang tải ảnh").

### 5.8 Other dialogs, defaults (width x height, min)

| Dialog | Code | Blueprint |
|---|---|---|
| Settings | 880 x 640 (540 x 400) | 940 x 680 (540 x 400) |
| About | 440 x 560 (380 x 420) | 440 x 580 (380 x 420) |
| Update | 500 x 430 (420 x 320) | unchanged |
| Add camera | 660 x 612 (500 x 460) | unchanged |
| Import | 580 x 500 (440 x 360) | unchanged |
| Accounts (bridges) | 560 x 520 (420 x 360) | unchanged |
| Verify code | 400 x 240 (340 x 210) | unchanged |
| Save / rename preset | 380 x 200 (320 x 180) | unchanged |
| Preset schedule | 760 x 560 (620 x 420) | 880 x 620 (620 x 420) |
| Camera group | 380 x 240 (320 x 200) | unchanged |
| Detection area | 560 x 520 (360 to 640 wide) | 560 x 560 |
| Clip export | 440 x 270 (360 x 230) | unchanged |
| Device sheet | 400 x 360 (340 x 260) | unchanged |

Every dialog is capped at 85 % of the viewport height and 92 % of its width, centred, with E2 and
the modal scrim. Esc closes unless a popup inside is open. First field focused on open. The
primary action is bottom right, Enter submits.

## 6. Components

### 6.1 Buttons

Sizes: medium 34 high, padding 14, radius 10, label 14 bold, minimum width 76; small 28 high,
padding 10, label 12.5 bold, minimum width 56; icon button 30 x 30 (24 in dense rows), radius 10,
16 px icon. Gap between adjacent buttons 8. Focus ring on every state: section 2.3.

| Kind | Rest | Hover | Pressed | Disabled |
|---|---|---|---|---|
| Primary | fill `accent_fill`, label `on_accent`, no stroke | fill `accent_fill_hover` | `accent_fill_hover` mixed 12 % with black | opacity 0.5 |
| Secondary | fill `bg_hover`, 1 px `border_strong`, label `text` | fill `bg_active` | `bg_active`, 2 px `accent` stroke | opacity 0.5 |
| Ghost | transparent, label `accent` | fill `bg_hover` | fill `accent_soft` | opacity 0.5 |
| Icon button | transparent, icon `text_muted` | fill `bg_hover`, icon `text` | fill `bg_active`, icon `text` | opacity 0.5 |
| Danger (outline) | transparent, 1 px `danger`, label `danger` | fill `danger_bg` | `danger_bg`, 2 px `danger` stroke | opacity 0.5 |
| Danger solid | fill `danger_fill`, label `on_danger` | fill `danger_fill_hover` | `danger_fill_hover` | opacity 0.5 |

One primary per dialog, on the right. The destructive confirm step (delete camera, remove account)
uses Danger solid; any other destructive action in a form uses the outline. Ghost on `bg_active`
is not allowed in light (4.49). Label wording is short, verb first ("Lưu", "Nhập", "Xóa camera").
Disabled and busy: show the busy label ("Đang lưu"), do not animate.

### 6.2 Inputs

| Part | Spec |
|---|---|
| Height | 36 (small 28 for the title-bar search and dense rows); `TextEdit::margin` 10 x 8 |
| Fill, border | `bg_input`, 1 px `border_strong` (4.49 / 4.13 on panel) |
| Radius | 10 |
| Text | 14 `text`; mono 12 for IP, URL and code fields |
| Placeholder | `text_faint` (6.41 dark / 5.69 light on `bg_input`) |
| Focus | border 2 px `accent` |
| Error | border 1 px `danger`; message under it, 11.5 `danger` with an 12 px alert glyph and the text; with focus 2 px `danger` |
| Disabled | fill `bg_hover`, text `text_faint`, no border change |
| Label and hint | 12.5 bold `text_muted` above (gap 6); hint 11.5 `text_muted` below (gap 4) |
| Select / combo | same box, 16 px chevron right, popup is a menu (6.8) |
| Slider | track 4 high `bg_active`, filled part `accent_fill`, knob 16 with 2 px `accent_fill` border and `bg_panel` fill, hit area 24 |

### 6.3 Toggle

Size 40 x 22, pill, animates 120 ms. Knob 16 px, inset 3 from the track.

| State | Track | Border | Knob |
|---|---|---|---|
| Off | `bg_hover` | 1 px `border_strong` | `border_strong` |
| Off hover | `bg_active` | 1 px `border_strong` | `border_strong` |
| On | `accent_fill` | none | `toggle_knob` (white, 5.20 / 5.79 on the track) |
| Disabled | same as state, opacity 0.5 | | |

Off border and knob measure 4.49 / 4.13 on the panel and 3.46 / 3.48 on `bg_hover`. A toggle
always sits next to its label (clickable too) and announces role Switch with its state.

### 6.4 Tabs and segmented control

Segmented control: container `bg_input`, 1 px `border`, radius 10, padding 2. Segments 28 high,
minimum 32 wide (icon only) or label + 12 padding, radius 8, label 12.5. Selected: `accent_soft`
fill, `accent` label bold. Unselected: transparent, `text_muted`. Hover: `bg_hover`.

The title-bar layout switch is icon only: each segment shows a 16 px grid glyph (`size::LAYOUT_ICON`,
`Icon::Grid`) of 1, 4, 9 or 16 squares, centred; only the selected glyph sits 2 above centre so
its underline clears it. The squares are laid out in device pixels, all the same whole-pixel size,
so even the 16-square glyph stays sharp at 125 % and 150 % scaling. Its accessible name and
tooltip stay the tile count ("4-tile grid").

Page tabs (inside dialogs, e.g. filters): 36 high row, label 14, gap 20, bottom line 1 px `border`;
selected: label bold `text` plus a 2 px `accent` underline across the label width; unselected
`text_muted`; hover `text`. Focus ring 2 px inside, radius 6. Role Tab, state announced.

Vertical tabs (settings nav): `nav_item`, 38 high, radius 10, icon 16 at x = 20, label 14 at x = 44,
selected `accent_soft` with `accent` icon, hover `bg_active`.

### 6.5 Tooltips

Fill `bg_raised` in dark, `#1F1D1A` in light; text 12.5 in `text` (dark) or `#F6F3EE` (light);
12.32 and 15.19. Padding 10 x 6, radius 6, 1 px `border` in dark and none in light, E1 shadow, max
width 280, wraps. Delay 500 ms, appears on keyboard focus as well, stays while hovered, Esc
dismisses. A tooltip never holds the only copy of important information. Icon-only buttons always
have a tooltip and an accessible name.

### 6.6 Toasts (in-app)

Windows toasts (`notify_toast.rs`) are native and outside this spec. In-app toast:

| Part | Spec |
|---|---|
| Position | bottom centre of the content area, 16 above the bottom edge; stack gap 8, newest on top, 3 visible |
| Size | width 360 (max 92 % of the content width), min height 44, padding 10 x 12, radius 16 |
| Surface | `bg_raised` dark, `bg_panel` light, 1 px `border`, E1 shadow |
| Content | 16 px status glyph (`size::TOAST_ICON`) + 12.5 `text` message (max 2 lines) + optional ghost action + 24 px close icon button; all centred on one row as tall as the message, so the glyph sits on the middle of a one- or two-line message |
| Variants | info: `info` glyph. success: `online` check. warning: 4 px `warning` left border + glyph. error: 4 px `danger` left border + glyph |
| Timing | 5 s; 8 s with an action; errors stay until closed. Pause while hovered or focused. Announced politely (error: assertive) |

The left border and the glyph make the variant readable without colour.

### 6.7 Badges, chips and the "unverified" badge

| Component | Height | Padding | Fill | Text |
|---|---|---|---|---|
| Badge | 18 | 0 8 | `bg_input` | 11.5 bold `text_muted` |
| Count badge | 14 circle (min width 14) | 0 4 | `danger_fill` | 11.5 bold white (6.16) |
| Status chip | 26 | 10 x 5 | `bg_input` (`danger_bg` for failure) | dot 8 + 11.5 bold `text_muted` |
| Alarm pill | 22 | 0 8 | #C23434 | 11.5 bold white (5.48) |
| Tile chip | 20 | 7 | black alpha 140 | 11.5 white, dot 6, icon 12 |

All are pills (radius 255) except the tile chip (radius 6).

Unverified badge. Meaning: Peeper read this value from a source it could not confirm (a camera that
does not report it reliably, an ONVIF field left empty, a guess from the model name). Placement:
right after the value or label it qualifies, never alone. Look: height 18, padding 0 8, radius 255,
fill transparent, 1 px `border_strong` outline (not a status colour), a 12 px "?" circle glyph and
the label "Chưa xác minh" (English "Unverified") in 11.5 bold `text_muted` (7.80 dark / 7.63 light on
the panel; outline 4.49 / 4.13). The glyph and the word mean it is not colour only. The tooltip
(and the accessible description) reads: "Peeper chưa xác nhận được giá trị này từ camera." and
"Peeper could not confirm this value from the camera." A verified value has no badge: absence is the
default. Do not use warning yellow, it implies a fault; this is uncertainty.

### 6.8 Menus and popups

Menu: `bg_raised`, 1 px `border`, radius 16 outer with 6 padding, items 32 high, radius 8, padding
0 10, icon 16 + 8 + label 14; hover `bg_hover`; separator 1 px `border` with 6 vertical margin;
min width 180, max 320. E1 shadow (E2 for a popup attached to a dialog title).

### 6.9 Notices

`error_notice`, `warning` and `info` blocks: radius 10, padding 12 x 10, 1 px border in the status
colour, fill the matching `*_bg`, glyph 16 at the left, text 12.5 `text`. Status colour is the border
and the glyph; the text stays `text` (11.62 to 15.22).

## 7. Motion and states

| Item | Spec |
|---|---|
| Hover and toggle fades | 120 ms ease-out, repaint only while animating |
| Dialog open | no slide; fade scrim 120 ms. Respect "reduce motion" by skipping the fade |
| Skeleton, loading | static blocks and text, no shimmer |
| Hover target | pointer cursor on clickable rows, buttons and tiles |
| Min hit area | 28 x 28 (touch 40 where a touch screen is detected) |

## 8. Accessibility checklist per screen

- Every control has a role, name and state (egui `WidgetInfo`); icon-only buttons have names.
- Tab order follows reading order; dialogs trap focus, restore it on close.
- Focus ring visible on all controls (section 2.3).
- All text pairs in sections 2.2 and 2.4 pass 4.5 except the banned ones, which are never used.
- Status, selection and errors carry a glyph, label or shape in addition to colour.
- Text scaling to 150 %: dialogs grow within the 85 % cap and then scroll their body, never clip.
- Keyboard: Esc closes, Enter confirms, arrow keys move in lists, grids and segmented controls.

## 9. Current code to blueprint

### 9.1 Differences (change these)

| Item | Code | Blueprint |
|---|---|---|
| Tile grid gap (`mod.rs GAP` = `TILE_GAP`) | 12 | 6 |
| Dialog button height (`DIALOG_BUTTON_H`) | 32 | 34 (add `BUTTON_H_SM` 28) |
| `button_padding` | 12 x 5 | 14 x 7 |
| Text input height | about 28 (interact size) | 36 (small 28) |
| Toggle (`TOGGLE_W` x `TOGGLE_H`) | 36 x 20 | 40 x 22 |
| Toggle off look | `toggle_off` fill (1.65 / 1.60 on panel), no border | `bg_hover` fill, 1 px `border_strong`, knob `border_strong` |
| `toggle_off` token | #3A424E / #C5CDD8 | removed |
| Popup header (`POPUP_HEADER_H`) | 48 | 52 |
| Footer height (`DEFAULT_FOOTER_H`) | 54 | 58 |
| Dialog body padding | 16 x 14 | 20 x 16 |
| Dialog footer padding | 16 x 12 | 20 x 12 |
| `window_margin` | 16 | 20 |
| `menu_margin` | 8 | 6 |
| `radius::SM` | 4 | removed (use 6) |
| `radius::MODAL` and settings group card | 14 | 16 |
| Settings group inner margin | 14 x 6 | 16 x 0, rows 12 vertical |
| Settings pane padding | 26 / 18 | 28 / 18 |
| Section heading (`section_heading`) | 11.5 bold `text_faint` | 12.5 bold `text_muted` |
| Ghost button label | `text_muted` | `accent` (icon buttons keep `text_muted`) |
| Danger button | filled `danger_fill` | outline; `DangerSolid` added for final confirms |
| Pressed button fill (widget active) | `border_strong` fill (text 3.10 dark, 4.07 light) | `bg_active` + 2 px accent stroke |
| Status chip padding | 10 x 3 (22 high) | 10 x 5 (26 high) |
| `StatusTone::Idle` colour | `text_faint` | `offline` |
| `error_notice` padding | 12 x 8 | 12 x 10 |
| Selected list row | `accent_soft` fill only | plus 3 px `accent` left bar |
| Tile focus | single 2 px accent ring | white 2 px plus accent 2 px |
| Settings default | 880 x 640 | 940 x 680 |
| About default | 440 x 560 | 440 x 580 |
| Preset schedule default | 760 x 560 | 880 x 620 |
| Detection area default | 560 x 520 | 560 x 560 |
| Schedule camera row (`CAMERA_ROW_H`) and thumb | 52, 28 x 28 | 40, 40 x 24 |
| Schedule day button (`DAY_BTN`) | 28 x 24 | 24 x 24 |
| Schedule row height | not a token (content driven) | 32 single line, 64 narrow (`ROW_H`, new) |
| Shadow for menus, tooltips, toasts | egui default | E1 [0,6] 18, alpha 90 / 36 |
| Unverified badge | none | new, section 6.7 |
| Tooltip and toast styling | egui default | sections 6.5, 6.6 |
| Detection editor selection cue | not specified | accent fill + border + check + count (5.7) |

### 9.2 Unchanged and verified equal

Palette hex values (all `bg_*`, text, border, accent, status), font sizes 11.5 / 12.5 / 14 / 16 / 20 / 26,
mono 12, `TOOLBAR_H` 44, `RAIL_W` 64, `LIST_W` 260, list row 46, group header 28, `SETTINGS_NAV_W` 216, nav
row 38, `ICON_BUTTON` 30, `CONTROL` radius 10, `TILE` 12, `POPUP` 16, popup shadow [0,14] blur 44, window
shadow [0,12] blur 28, hover fade, popup max height 85 %.

### 9.3 Kept on purpose (mockup differs, code wins)

| Item | Mockup | Code kept | Reason |
|---|---|---|---|
| Light accent fill and text | #3570DE fill, #1D52B4 text | #2060CE fill, #1A5FCC text | white on fill 5.79 vs 4.64; margin matters for small bold labels |
| Dark accent | light #9AB8EF fill with ink text | #2868D6 fill with white text | already passes (5.20), keeps one button look in both themes |
| Accent choices | 6 (blue, teal, violet, coral, amber, rose) | 8 (adds graphite and Windows) | graphite and "follow Windows" serve users who want less colour; every swatch has been contrast checked in code (`accent_preview`) |
| Secondary button border | `border` (1.3 : 1) | `border_strong` | the control edge is 4.49 / 4.13, the label alone should not be the only affordance |
| Group card fill | `bg_panel` plus line | `bg_card` plus line | gives a layer step, a card on a pane of the same fill reads flat in dark |
| Hover fill of primary | lighter (brightness 1.08) | darker `accent_fill_hover` | white label contrast rises (6.19 / 7.38) |
| Top bar 56 in content | present | merged into the 44 title bar | the brief keeps the Beeper-style title bar |
| Uppercase list headers | uppercase, tracked | sentence case | Vietnamese diacritics lose legibility in capitals |
| Preset schedule rows | two-line, 54 to 58 | single line 32 | owner brief |
| Schedule row radius | 16 | 10 | 16 on a 32 px row is a pill; radius 10 keeps the card look |

## 10. Open questions

1. Weights: confirm whether Segoe UI Semibold may be loaded (changes button and label weight 700 to 600).
2. Schedule override: decided. A manual preset choice holds until the camera's next scheduled transition (5.6).
3. Toasts: is an in-app toast wanted, or only Windows notifications? (6.6 is ready if yes.)
4. Notification panel (mockup 460 x 712, anchored right) and the playback dialog (1120 x 660) are mockup
   only here; this file does not respec them beyond the shared tokens.
5. Unverified badge wording: "Chưa xác minh" is proposed; confirm with the Vietnamese copy owner (v3-dialog-copy.md).

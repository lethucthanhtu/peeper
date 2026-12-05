# CamDeck V2 UI redesign

Status: implemented on branch `v2-ui-redesign`. Owner decision: **Layout A** (collapsible left
sidebar plus a slim top toolbar) with a **blue accent**. References: [ui-references.md](ui-references.md).
Message-flow diagram: [ui-layout.html](ui-layout.html) (archify; open in a browser).

The redesign changes the look and the interaction layer only. Every `Msg` the UI sends is one
that existed before; reducer, wiring and media code are untouched.

## 1. Layout

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ ☰  CamDeck  [1][4][9][16] ‹ Trang 1/2 ›        ⦿ ⏺ ▶ │ 🔗 ⚙  [+ Thêm camera] │ toolbar 44 px
├───────────────┬──────────────────────────────────────────────────────────────┤
│ CAMERA     3  │ ┌───────────────┐ ┌───────────────┐                          │
│ ● Cổng trước  │ │ tile          │ │ tile          │                          │
│   LAN         │ │               │ │               │                          │
│ ● Sân sau     │ └───────────────┘ └───────────────┘   grid 1 / 4 / 9 / 16    │
│ ○ Phòng khách │ ┌───────────────┐ ┌───────────────┐   4 px gaps              │
│               │ │ tile          │ │ + empty slot  │                          │
│ ───────────── │ └───────────────┘ └───────────────┘                          │
│ 🔗 Tài khoản  │                                                              │
│ ⇩ Nhập từ tệp │                                                              │
│ + Thêm camera │                                                              │
└───────────────┴──────────────────────────────────────────────────────────────┘
  sidebar 232 px (☰ hides it)
```

- **Toolbar** (`ui/mod.rs::toolbar`), left to right: sidebar toggle, wordmark, grid segment
  (1/4/9/16, sends `SetGrid`), page chevrons with "Trang n/m" (only with more than one page;
  `PrevPage`/`NextPage`). Right side: tile tools (snapshot, record, playback), a divider,
  bridges (`OpenBridges`), settings (`OpenSettings`), the primary "Thêm camera" (`OpenAddCamera`).
- **Sidebar** (`ui/mod.rs::sidebar`): "Camera" header with a count, one row per camera
  (status dot, truncated name, LAN/Cloud badge, accent bar when selected). Clicking a row selects
  that camera and walks to its page (`page_of` + `page_steps`, pure and tested). A camera not in
  the layout shows "Chưa có trong lưới" on hover. Bottom actions: bridges, import, add.
- **Grid** (`ui/grid.rs`): 1, 4, 9 or 16 tiles with 4 px gaps. Click selects a tile (blue outline),
  double-click toggles fullscreen, Esc toggles fullscreen when no text field has focus.
- **Fullscreen**: the existing `ToggleFullscreen` message; the tile fills the central area.

## 2. Tile chrome (`ui/tile.rs`)

- Top name bar on a soft scrim: status dot, camera name (truncated with an ellipsis), LAN/Cloud
  badge (`Source::of`), PTZ hint under it when relevant. The bar stays visible so the grid can be
  scanned without hovering.
- Hover bar (top right): fullscreen toggle and snapshot, 26 px buttons.
- Outline: blue 2 px when selected, faint border on hover (`tile::outline`).
- **State overlay** (`overlay_for`, pure and tested): a centred card with an icon or spinner,
  a Vietnamese title, a one-line detail, and actions, primary first.

| State / hint | Tone | Detail (Vietnamese) | Actions |
|---|---|---|---|
| Opening, Reconnecting, DeviceLost | info | spinner | Thử lại when retryable |
| AuthFailed / Hint::EnterPassword | danger | auth_failed_detail | password field, Thử lại |
| ImageEncryption | danger | image_encryption_detail | Thử lại |
| SecretStoreUnavailable | danger | secret_store_detail | Thử lại |
| ProviderUnavailable | danger | provider_detail | Mở tài khoản, Thử lại |
| **LiveNotSupported** (cloud twin) | info | live_not_supported_detail | **Thêm camera** (add it over LAN) |
| FfmpegMissing | danger | ffmpeg_missing_detail | none (reinstall) |
| Closed | offline | offline_detail | Thử lại |
| Paused | muted | none | none |

- **Empty slot**: "+ Gán camera" button with an outline on hover. Click opens a menu of cameras that are not on
  the page and sends `AssignTile`. Double-click toggles fullscreen as before.

## 3. PTZ (`ui/ptz.rs`)

- Round D-pad drawn on the tile on hover, radius scaled to the tile (`pad_radius`), centre dot,
  zoom +/- beside it. Pressing a sector sends the same `PtzCmd` stream as before.
- Keyboard: arrows pan/tilt, `+`/`=` and `-` zoom. The target is the hovered tile, else the
  selected one (`keyboard_target`), only when egui does not want the keyboard.
- Speed: a pill next to the pad cycles Chậm / Vừa / Nhanh (0.25 / default / 1.0), stored per
  session; `velocity_at` scales the vector.
- Presets list and "PTZ qua cloud" hint unchanged.

## 4. Toolbar tools

- **Snapshot** acts on the selected tile; disabled with "Chụp ảnh (chọn một ô đang phát trước)"
  when nothing is selected and "Chỉ chụp được khi đang xem trực tiếp" when the tile is not live.
- **Record** and **Playback**: visible, disabled placeholders with tooltips, so the toolbar does
  not reflow when they ship.

## 5. Dark tokens (`ui/theme.rs`)

| Token | Value | Use |
|---|---|---|
| BG_APP / BG_PANEL / BG_RAISED / BG_CARD | #141517 / #1C1E21 / #25282C / #2A2D32 | window, toolbar+sidebar, dialogs/menus, settings cards |
| BG_INPUT / BG_TILE | #141517 / #090A0C | inset fields / video background |
| BG_HOVER / BG_ACTIVE | #2E3238 / #383D44 | hovered / pressed controls |
| BORDER / BORDER_STRONG | #2F3338 / #7E8590 | dividers / control outlines |
| TEXT / TEXT_MUTED / TEXT_FAINT | #ECEAE6 / #B4B1AA / #9C998F | body / secondary / captions |
| ACCENT / ACCENT_FILL / ACCENT_FILL_HOVER | #5B9BFF / #2868D6 / #215CC4 | selection, focus / primary button |
| ONLINE / WARNING / DANGER / OFFLINE | #3DD68C / #F5B544 / #F27B7B / #9AA3B1 | state only |
| RECORDING / DANGER_FILL | #F27B7B / #B82A2E | REC dot and fullscreen REC tool / destructive button |

The light palette and the reasoning behind every value are in `docs/design/blueprint.md` §2;
`theme.rs` is the source of truth when the two disagree.

Spacing 2/4/6/8/10/12/14/16/20/24 (`space::XXS`..`XL`), radius 6/10/12/16/pill (`MD`, `CONTROL` =
`CARD` = `LG`, `TILE`, `MODAL` = `POPUP`, `PILL`), text 11.5/12.5/14/16/20/26 (`CAPTION`, `BODY_SM`,
`BODY`, `TITLE`, `HEADING`, `DISPLAY`). Unit tests in `theme.rs` keep text
on its backgrounds at WCAG AA (4.5:1) and white on the accent fills at 4.5:1. Icons are vector
paths drawn by the painter (`ui/icons.rs`), so no icon font or new dependency.

## 6. Empty states, dialogs, add/import

- **No cameras**: centred "Chưa có camera nào" with a one-line explanation, the primary
  "Thêm camera", and quiet "Nhập camera" (`OpenImport`) and EZVIZ sign-in (`OpenBridges`).
- **Dialogs** (Settings, Thêm camera, Nhập camera, Tài khoản & cầu nối): one centred window on
  `BG_RAISED`, Vietnamese title, close button; Esc closes. Content modules are unchanged.
- **Add / import flow**: toolbar or sidebar "Thêm camera" → `OpenAddCamera`; sidebar "Nhập từ tệp" or the
  empty state → `OpenImport`; first start still offers the import once (`import-done.toml`).
- **Toasts**: bottom right, coloured by kind (`toast_colors`), "Đóng" sends `DismissBanner`.

## 7. Accessibility

- Every icon button carries an accessible label (`Role::Button` + tooltip text), list rows use
  `Role::ListItem`; contrast checked by tests; full keyboard path for grid, PTZ and dialogs (Esc).
- Hit targets: 30 px toolbar buttons, 26 px tile buttons, D-pad sectors scale with the tile.

## 8. Screenshots

Release build, scratch `CAMDECK_HOME` with three fake LAN cameras on TEST-NET addresses
(192.0.2.x, unreachable), so tiles show the connecting/reconnecting states.

| | |
|---|---|
| ![Empty slots](screens/01-empty-slots.png) | ![Assign menu](screens/02-assign-menu.png) |
| ![Selected tile, reconnecting](screens/03-selected-reconnecting.png) | ![Add camera dialog](screens/04-add-camera-dialog.png) |

## 9. Measurement

`camdeck.exe --perf-report` (60 s, release, three unreachable LAN cameras): first present 795 ms,
private working set 43.9 MB at 60 s, against the G1 budget of 125 MB. The report has no
frame-time metric; the redesign adds no per-frame work beyond small `Vec<Msg>` values and a few
painter strokes per icon, and the app still repaints only on events.

## 10. Follow-ups

- Dialog content modules (settings, add, import, bridges) still use default buttons; give their
  primary action `primary_button` in a later pass.
- Record and playback are placeholders.

# ADR-0035: Hearth Panels and Dialogs (Wave 4)

- Status: Accepted
- Date: 2026-12-04
- Deciders: Wave 4 lane `ui-panels` (following ADR-0033 Hearth redesign and ADR-0031 Accent colour)

## Context

ADR-0033 shipped the first slice of the "A. Hearth" redesign (left icon rail, camera list, grid
header, rounded tiles). Five secondary surfaces remained on the pre-Hearth visual language:
Notification Center, Picture Lightbox, Settings, Add Camera, and About.

Several functional and visual gaps also existed on those surfaces:
- The alarm picture viewer rendered as an `egui::Window` on `Order::Middle`, behind the
  `Order::Foreground` Notification Center panel, and its prev/next controls had inverted polarity.
- Settings used ComboBoxes and plain radio buttons, had no live accent preview, truncated the
  Vietnamese "Khởi động và cập nhật" rail label at default width, and rendered a redundant bottom
  `Close` bar.
- Add Camera dumped saved LAN cameras, WS-Discovery scan output, and every manual field onto one
  scrolling page.
- About had a left-aligned header with separate cards instead of the centred Hearth hero and
  "Built with" chips.

## Decisions

1. **Shared Hearth chrome and widgets (`ui/theme.rs`, `ui/modal.rs`, `ui/icons.rs`)**
   - Added additive `Palette` tokens (`scrim_lightbox`, `lightbox_btn_bg`, `lightbox_btn_hover`,
     `lightbox_sub`, `preview_wall`, `preview_floor`, `preview_sofa`) so zero colour literals exist
     outside `ui/theme.rs`.
   - Extended `ModalSpec` with optional leading header `.icon(Icon)` and `.show_footer(bool)` so
     Settings and About omit the bottom footer bar (closing via header `X` or `Esc`) while
     honouring `default_size.y` (clamped to viewport height) in embedded fallback mode.
   - Added reusable Hearth widgets (`chip`, `static_chip`, `icon_text_button`, `segmented_control`,
     `accent_swatch_labeled`, `accent_preview_box`, `kbd_cap`) and a flush `show_hearth_panel`
     helper for Notification Center.

2. **Notification Center + Full-Viewport Lightbox (`ui/notifications.rs`)**
   - Rendered Notification Center as a 460 px Hearth panel with quick category chips (`All`,
     `People`, `Motion`, `System`), a compact camera selector, and a compact single-kind selector
     (`filter_kinds`), day-grouped headers, 16:9 picture cards (`HH:MM` badge + hover ring),
     54×54 icon tiles for pictureless events, and explicit **View picture** / **Playback** buttons
     for keyboard and gamepad accessibility.
   - Rendered the Picture Lightbox via `modal::show_lightbox_viewport`: in production (native OS
     viewports) it opens in its own frameless, raised, focused viewport centred over the parent
     window (`1040×680`, min `520×360`) above the Notification Center window; in embedded fallback
     it draws an `Order::Foreground` full-viewport overlay moved to the top. `Esc` closes only the
     lightbox (even if focus is on Notification Center), `Left`/`Right` step through pictures while
     keyboard PTZ is suppressed (`ui/ptz.rs`), **Save picture** writes atomically with
     `OpenOptions::create_new(true)` on the UI thread, and **Play back** opens playback.

3. **Settings (`ui/settings.rs`, `ui/pad_settings.rs`, `ui/detect_overlay.rs`)**
   - Widened default Settings to 880×640 with a 216 px `bg_rail` sidebar while preserving
     `MIN_W = 540.0` so all narrow-dialog layout invariants in `ui/settings/layout_tests.rs` pass.
   - Replaced Theme, Language, Detection device, Detection speed, and Decoding controls with
     Hearth segmented controls; added labelled accent swatches + live preview box; formatted DND
     time pickers with leading zeros (`HH:MM → HH:MM`); added Gamepad status dot + 2-column keycap
     grid and Local detection privacy subtitle.
   - Split **Start-up and updates** into two distinct cards (**Start-up** and **Updates**) with an
     explicit comment slot inside **Updates** for lane `updater`'s upcoming auto-update switches.
   - Kept **Eco mode** as the first row of **Advanced** and added a **Bridges → Manage** shortcut.

4. **Add Camera 3-step wizard (`ui/add_camera.rs`)**
   - Structured adding a camera into **Choose method** (2×2 big cards: Scan [recommended default],
     Manual, Vendor bridge → `Msg::OpenBridges`, Import → `Msg::OpenImport`), **Connect**
     (radio-selectable WS-Discovery list + 2-column credentials form with show/hide password eye
     toggle + inline connection test), and **Finish** (connected/ready banner + Name + summary).
   - Preserved saved LAN camera Edit, Delete, and Change/Clear password under a collapsible
     **Manage saved LAN cameras** section on Step 1 so Step 1 stays uncluttered while no capability
     is lost.

5. **About (`ui/about.rs`)**
   - Centred Hearth layout (72 px mark, bold wordmark, version + live `UpdateStatus` chip,
     tagline, **Check for updates** + **Third-party notices** + **Licences**, inline update
     available/failed cards, **Built with** chips, privacy footer, and author links).

## Consequences

- Every secondary panel and dialog now shares the Hearth visual system across Light/Dark and VI/EN.
- Lane `updater` has an isolated **Updates** card in Settings without merge conflicts.
- Main window shell/grid/tiles, playback timeline, PTZ pad, preset schedule, and updater logic
  remain untouched.

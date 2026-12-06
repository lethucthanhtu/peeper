# ADR-0026: Floating OS-Window Popups and Beeper-Inspired Dialog Design

- **Status:** Accepted
- **Date:** 2026-12-03

## Context

Previously, all Peeper dialogs (`Settings`, `Add Camera`, `Import`, `Bridges`, `Verify Code`,
`Save/Rename Preset`, `Clip Export`, `Device Sheet`, `Alarm Picture Viewer`) and the
`Notification Centre` were rendered as embedded `egui::Window` / `egui::Area` widgets clipped
inside the main window. Users with multi-monitor setups could not move dialogs off the video grid
or onto another display, and the Settings dialog was a single long vertical list of checkboxes.

The owner requested:
1. Popups and modals can be dragged outside the main application window (and onto other monitors).
2. Dialog layout and visual language follow the Beeper Desktop design aesthetic (clean grouped
   cards, left-rail sectioned settings, pill toggles, clear button hierarchy, light & dark modes).

## Decision

1. **Real OS windows via `eframe 0.37` immediate viewports (`show_viewport_immediate`).**
   - Every dialog and floating popup is rendered through one shared helper in
     `src/camdeck-app/src/ui/modal.rs`.
   - `eframe 0.37` (`glow` backend) shares one `egui_glow::Painter` and OpenGL context across all
     viewports, so video textures, alarm pictures, thumbnails, CAPTCHA images, and vector icons
     render without texture duplication.
   - Using `show_viewport_immediate` keeps dialogs borrowing `&AppState`, `&dyn TileSource`,
     `&DialogContext`, and `&mut UiState` directly without adding channel/lock plumbing.
   - Live video in the main window continues playing uninterrupted while any popup is open, and
     closing the main window closes all child viewports automatically.
   - Idle popups do not schedule continuous repaints; only active animations (such as the 120 ms
     toggle glide) request repaints until settled.

2. **Safe automatic fallback to embedded windows.**
   - In `egui 0.37`, `Context::show_viewport_immediate` panics if the backend's immediate viewport
     renderer returns without invoking the callback (for example, if native window creation fails).
   - The shared helper checks `ctx.embed_viewports()` first (covering headless unit tests) and
     guards native viewport creation so a failed window creation switches cleanly to embedded
     fallback for the session instead of panicking.

3. **Window chrome, modality, and z-order.**
   - *Superseded in part by ADR-0048 (2026-12-06): the z-order and modality rules of this decision
     and of the 2026-12-04 update below no longer apply. Popups are now owned windows, and only
     the confirmations and the picture lightbox dim the main window.*
   - Popup decorations mirror the main window's `[ui] system_title_bar` setting live. Frameless
     popups provide a Beeper-style draggable header bar (`ViewportCommand::StartDrag`), a 1 px
     outer border, and edge/corner resize handles for resizable dialogs.
   - Modal dialogs paint a translucent scrim (`scrim_modal`) over the main window that blocks
     pointer/scroll input to the grid while keeping live video visible; clicking the scrim focuses
     the modal viewport. Non-modal floating panels (Notification Centre) leave the main window
     interactive.
   - ~~While any Peeper viewport is focused, open popups use `WindowLevel::AlwaysOnTop`.~~
     Superseded on 2026-12-04, see the note at the end.

4. **Per-dialog-kind position and size persistence in `layout.toml`.**
   - Each popup kind (`settings`, `add_camera`, `import`, `bridges`, `verify_code`, `save_preset`,
     `rename_preset`, `clip_export`, `device_sheet`, `alarm_picture_viewer`, `notifications_panel`)
     stores its last outer position and inner size as integer points (`PopupRect`) in
     `camdeck_config::model::Layout::popups` (`layout.toml`, omitted when empty).
   - On first open (or when saved coordinates are invalid), modal popups open centred on the main
     window's outer rect and the Notification Centre opens aligned near its top-right.
   - Initial position/size are frozen when the popup opens so `ViewportBuilder::patch` never fights
     user drags or resizes; updated geometry is committed to `layout.toml` when movement settles or
     when the popup closes.

5. **Beeper-inspired design tokens and sectioned Settings.**
   - Visual tokens and reusable controls (`bg_card`, `scrim_modal`, `toggle_off`, `toggle_knob`,
     `ButtonKind::Ghost`, `toggle_switch`, `settings_group`, `settings_row`) live in
     `src/camdeck-app/src/ui/theme.rs` with WCAG AA contrast checks in both light and dark modes.
   - Settings moves to a two-column layout: a left navigation rail (Appearance, Storage,
     Notifications, Gamepad, Advanced) and a scrollable right pane of grouped cards with pill
     toggles.
   - Design specifications are documented in `docs/design/popups.md`.

## Consequences

- **Positive:** Users can place Settings, Notifications, Add Camera, or Alarm Picture Viewer on a
  second monitor while keeping live camera feeds unobstructed; all dialogs share one chrome,
  keyboard contract (`Esc` / `Enter`), and light/dark token set.
- **Trade-offs:** `show_viewport_immediate` renders an open popup on the same pass as the main
  window when the main window repaints (e.g. during live video). Dialog UIs are lightweight, so
  the overhead is small and disappears completely when dialogs are closed; if future profiling
  ever shows a heavy always-open floating viewer competing with video, that individual viewer can
  be promoted to `show_viewport_deferred` behind the same `PopupSpec` abstraction.
- **No new dependencies:** Built purely on `eframe 0.37` / `egui` already in the workspace.

## Update 2026-12-04: popups are no longer always on top

> Superseded in part by ADR-0048 (2026-12-06): the "raised once on arrival" rule below is removed.
> Popups are owned windows of the main window and are not topmost. **Keep popups on top** stays as
> the opt-in described here.

The owner reported "the popup is always on top". The rule in decision 3 set
`WindowLevel::AlwaysOnTop` on every frame while any Peeper window had focus, so a popup (Settings,
Notification Centre and so on) stayed over the main window and over any other window the owner
clicked into, as long as Peeper was active. That is the pinning the owner did not want.

- A popup is built at `WindowLevel::AlwaysOnTop` on the frame that creates it, so it appears in
  front of other windows on arrival, and is moved to `WindowLevel::Normal` from the next frame
  (the manager asks for one extra repaint so that happens without input). After that it is an
  ordinary window: clicking another window puts that window in front of it.
- Winit applies the level with `SWP_NOACTIVATE`, so raising the level does not take focus. A
  popup the owner opens by clicking still takes focus as before, so Esc and Tab work; the
  popups are user-opened, so no window is created with `with_active(false)`.
- **Settings -> Appearance -> Keep popups on top of other windows** (`[ui] popups_on_top`, off by
  default) is the strict mode: every popup is `AlwaysOnTop` on every frame. Turning it off
  releases open popups on the next frame.
- The rule is `ui::modal::popup_window_level`; the per-popup arrival state lives in
  `PopupManager`. `any_app_viewport_focused` was removed.

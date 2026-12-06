# Popups and Alt+Tab: why floating popups do not behave like part of the app

Status: research note, 2026-12-06. No production code was changed. Owner-visible symptom: the
floating popups (ADR-0026, `docs/design/popups.md`) feel glued to the app window and get in the
way of switching to other applications with Alt+Tab.

## Summary

- **No Win32 modality exists in the code.** There is no `EnableWindow(false)`, no owner HWND, no
  `SetCapture`, no modal message loop and no per-frame focus grab. The "modal" popups are an egui
  scrim painted over the main window (`src/camdeck-app/src/ui/modal.rs:367`), not OS modality.
- **Every popup is an unowned, top-level window that Windows lists as a separate application.**
  winit gives every unowned window `WS_EX_APPWINDOW`. `with_taskbar(false)` only calls
  `ITaskbarList::DeleteTab`, which removes the taskbar button but not the Alt+Tab entry. The probe
  below shows `WS_EX_APPWINDOW` set on a `with_skip_taskbar(true)` window.
- **A popup is created `WS_EX_TOPMOST`.** `popup_window_level(_, arriving=true)` returns
  `AlwaysOnTop` for the first frame (`modal.rs:165`). With `[ui] popups_on_top` on, the popup stays
  topmost on every frame.
- **Every dialog dims and blocks the main window.** `ModalSpec::new` defaults to `modal: true`
  (`modal.rs:429`) and `dialog_spec` never overrides it, so Settings, About, Update and the rest
  all behave as app-modal.
- **The fix is ownership, not more flags.** Make popups owned windows of the main window with
  `WS_EX_APPWINDOW` cleared. An owned popup is always above its owner, follows its minimize and
  close, and does not get its own Alt+Tab entry. Windows shows the app once and activates the last
  active popup when it is selected. egui and eframe 0.37 have no owner API, so this needs a small
  Win32 helper. Winit rewrites the extended styles on later changes, so the helper needs a
  `WM_STYLECHANGING` subclass (verified by probe). Confirmations should become embedded overlays
  that have no OS window. All other popups become non-modal.

I could not press Alt+Tab against the owner's running Peeper. The Alt+Tab-list conclusion below
rests on Microsoft's documented rules and on window-style readings of a probe built from the same
winit version. A manual checklist is in the Test plan.

## Findings

Versions (`Cargo.lock`): `eframe 0.37.0`, `egui 0.37.0`, `egui-winit 0.37.0`, `winit 0.30.13`,
`windows 0.62.2`. Registry source read from
`E:\Applications\Rust\cargo\registry\src\index.crates.io-1949cf8c6b5b557f`.

### F1. What the popup viewport builder sets

`src/camdeck-app/src/ui/modal.rs:174-199`, `build_viewport_builder`:

- `with_decorations`, `with_resizable`, `with_inner_size`, `with_min_inner_size`
- `with_minimize_button(false)`, `with_maximize_button`, `with_close_button(true)`
- `with_taskbar(false)` (line 190)
- `with_window_level(level)` (line 191)

Not set anywhere: an owner or parent, `with_active`, `with_mouse_passthrough`,
`WS_EX_TOOLWINDOW`. `rg` over `src/` finds `ViewportBuilder` only at `main.rs:216` (the main
window) and this builder. The lightbox uses the same builder
(`modal.rs:1429-1436`, `build_viewport_builder(..., false, level)`).

### F2. Window level: topmost on arrival, optionally forever

- `modal.rs:158-171` `popup_window_level`: `AlwaysOnTop` when `keep_on_top || arriving`.
- `modal.rs:341-352` `PopupManager::window_level`: the first frame of a popup is `arriving`, so the
  window is created `WS_EX_TOPMOST`. The next frame sends `WindowLevel::Normal`, and a repaint is
  requested for it.
- `modal.rs:762`, `1022`, `1215`, `1466`: the four popup entry points
  (`show_window`, `show_anchored_panel`, `show_hearth_panel`, `show_lightbox_viewport`) all call it.
- Strict mode: `[ui] popups_on_top` (`camdeck-config/src/model.rs:515`, `state.rs:2228`,
  `ui/settings.rs:542`, `ui/mod.rs:462-466`). Off by default. When on, every popup is topmost on
  every frame, which pins it over every other application.

How winit handles it (`window_state.rs`): the flag `ALWAYS_ON_TOP` becomes `WS_EX_TOPMOST` at
creation (line 276-278). A later level change is `SetWindowPos(HWND_TOPMOST | HWND_NOTOPMOST,
SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)` (lines 339-360). egui forwards it as
`ViewportCommand::WindowLevel` (`egui-winit/src/lib.rs:2086-2090`).

### F3. `with_taskbar(false)` does not hide the window from Alt+Tab

- `egui/src/viewport.rs:523-528` documents `with_taskbar` as "whether show or hide the window icon
  in the taskbar". `egui-winit/src/lib.rs:2447-2449` maps it to winit `with_skip_taskbar(!show)`.
- winit `window.rs:1249` calls `set_skip_taskbar` on create; `window.rs:1498-1535` implements it with
  `ITaskbarList::DeleteTab` / `AddTab`. `DeleteTab` only removes the taskbar button
  (<https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist-deletetab>).
- winit `window.rs:1333-1342`: with no owner it sets `WindowFlags::ON_TASKBAR`, and
  `window_state.rs:273-275` turns that into `WS_EX_APPWINDOW`. `WS_EX_APPWINDOW` "forces a top-level
  window onto the taskbar when the window is visible"
  (<https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles>), and the
  Alt+Tab list follows the same style rules
  (<https://devblogs.microsoft.com/oldnewthing/20071008-00/>: `WS_EX_TOOLWINDOW` and
  `WS_EX_APPWINDOW` exist to put a window in or take it out of the list regardless of the default
  rule).
- Probe result (below): a `with_skip_taskbar(true)` window has `ex=0x00040110`, which includes
  `WS_EX_APPWINDOW (0x40000)`.

So every popup is an extra Alt+Tab entry, and the popup has no taskbar button.

### F4. No ownership anywhere, and no API for it in egui

- `rg -i "owner|parent_window|with_owner"` in `egui-0.37.0/src/viewport.rs`, `egui-winit-0.37.0/src`
  and `eframe-0.37.0/src` finds nothing that sets an owner. `create_winit_window_attributes`
  (`egui-winit/src/lib.rs:2238`) never calls winit's `with_owner_window`.
- winit supports it: `with_owner_window(HWND)` (`winit-0.30.13/src/platform/windows.rs:455-467`;
  docs: <https://docs.rs/winit/0.30.13/x86_64-pc-windows-msvc/winit/platform/windows/trait.WindowAttributesExtWindows.html>).
  An owned window is always above its owner, is destroyed with it and is hidden when the owner is
  minimized. winit then creates it without `ON_TASKBAR`, so it is created without
  `WS_EX_APPWINDOW`.
- eframe 0.37 exposes `NativeOptions::window_builder` and `event_loop_builder` hooks
  (`eframe/src/epi.rs:361-363, 352-354`), but those apply to the root window only. Child viewport
  windows are built in `glow_integration.rs` from the `ViewportBuilder`, with no hook.
- `ViewportBuilder::patch` marks a `taskbar` change as "recreate the window"
  (`egui/src/viewport.rs:921-924`), so that value must stay constant for a popup.

### F5. Modality is a scrim, not OS modality

- `modal.rs:367-390` `paint_modal_scrim`: an `egui::Area` (`Order::Foreground`) over the main
  viewport, `Sense::click_and_drag()`. It paints `scrim_modal`; a click sends
  `ViewportCommand::Focus` to the popup (line 385).
- `modal.rs:287-291`, `836-839`, `1500-1507`: `modal_open_this_frame` drives it.
- `modal.rs:429`: `ModalSpec::new` sets `modal: true`. Only the notification panel and
  hearth/anchored panels pass `.modal(false)` (`modal.rs:1010`, `1203`). `ui/mod.rs:1435-1545`
  (`dialog_spec`) never overrides it, so Settings, About, Update, Add Camera, Import, Bridges,
  Verify code, Save and Rename preset, Preset schedule and Camera group are all modal. `clip_export`,
  `device_sheet` and `detection_area` also build specs with `ModalSpec::new`.
- The ADR-0026 claim "modal dialogs ... keep live video visible" is true, but the dialog is a
  separate, unowned, Alt+Tab-listed window, and the main window beneath it is dimmed and inert.

### F6. Focus handling: no loop, one synthetic Alt press

- `rg` for `request_focus` in the app finds widget focus only (`ui/mod.rs:175-193`,
  `ui/detection_area.rs:917`, `ui/about.rs:41`, `ui/bridges.rs:298`). No viewport is re-focused
  every frame.
- OS-level focus requests are event-driven: `modal.rs:385` (scrim click), `modal.rs:1502`
  (lightbox arrival), `main.rs:276-278` (tray or toast activate).
- `ViewportCommand::Focus` is `window.focus_window()` (`egui-winit/src/lib.rs:2106-2110`), which in
  winit is `force_window_active` (`window.rs:1016-1026, 1537-1575`): it injects a synthetic Alt
  key down and up with `SendInput`, then `SetForegroundWindow`. That is only on a click or on
  lightbox arrival, so it is not the cause, but it is the one place the app can inject Alt.
- No popup is built with `with_active(false)`; popups are user-opened, so they take focus
  (ADR-0026 update note).

### F7. Win32 modal mechanisms that are absent

`rg` over `src/` (excluding bridges and media) for `EnableWindow`, `SetCapture`, `ReleaseCapture`,
`ClipCursor`, `BlockInput`, `SetWindowsHookEx`, `HWND_TOPMOST`, `GWLP_HWNDPARENT`, `DialogBox`,
`GetMessage`-style loops:

- `GetMessageW` loops exist only in the tray window thread (`tray.rs:599`) and the single-instance
  window thread (`single_instance.rs:429`). Both are hidden `WS_EX_TOOLWINDOW` message windows.
- `SetForegroundWindow`: `tray.rs:477` only, to make the tray menu dismiss correctly.
- `MessageBoxW`: `single_instance.rs:265`, a fatal-startup path.
- `SetWindowSubclass`: `snap_layouts.rs:142-155`, the main window only.

winit calls `SetCapture` while a mouse button is held in a window, which is normal and ends on
button release (`winit event_loop.rs:980`).

### F8. Probe: what winit 0.30.13 produces on Windows

A throwaway program in `E:\Applications\CargoTarget\camdeck\tmp\lanes\w4-popup\probe\` (outside the
repo, not committed) creates windows the way CamDeck does and reads the flags with
`GetWindowLongPtrW`:

| Window | `GWL_EXSTYLE` | APPWINDOW | TOPMOST | owner |
|---|---|---|---|---|
| main (default) | `0x00040110` | yes | no | no |
| A: CamDeck popup (frameless, skip taskbar, AlwaysOnTop) | `0x00040118` | yes | yes | no |
| B: skip taskbar only | `0x00040110` | yes | no | no |
| C: owned + skip taskbar + AlwaysOnTop | `0x00000118` | no | yes | yes |
| D: owned only | `0x00000110` | no | no | yes |
| A after `set_window_level(Normal)` | `0x00040110` | yes | no | no |
| C after `set_window_level(Normal)` | `0x00000110` | no | no | yes |

Additional runtime findings:

- Setting the owner after creation with `SetWindowLongPtrW(GWLP_HWNDPARENT)` and clearing
  `WS_EX_APPWINDOW` works, until winit next rewrites the styles. A level flip
  (`set_window_level`) made `WS_EX_APPWINDOW` come back (`0x00040110`, owner still set). That is
  `window_state.rs:398-424`: any flag diff rebuilds the full style from its own flags, and a window
  created unowned has `ON_TASKBAR` set.
- A `SetWindowSubclass` hook that clears `WS_EX_APPWINDOW` in `WM_STYLECHANGING` for
  `GWL_EXSTYLE` survived a level flip plus `set_resizable(false)` plus `set_decorations(true)`:
  `ex=0x00000110`, owner set. Docs:
  <https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-stylechanging>.
- A read-only `EnumWindows` + `GetWindowLongPtrW` over the owner's running `peeper.exe` (no popup
  was open) showed the main window with `ex=0x00040110` (APPWINDOW, not topmost, enabled) and only
  hidden helper windows beside it. This matches the probe's main window. No values from
  `E:\Applications\Peeper` were read or printed.

The `alt_tab_rule` column in the probe output used the simplified rule "unowned, or
`WS_EX_APPWINDOW`, and not `WS_EX_TOOLWINDOW`". Chen notes the exact algorithm is an
implementation detail, so treat it as the documented intent and confirm with the manual checklist.

## Root cause

The Windows mechanisms involved, and which of them applies:

1. **Disabled owner (true OS modality).** `EnableWindow(owner, FALSE)` makes the owner refuse
   activation and input while the dialog lives
   (<https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enablewindow>). Alt+Tab
   still works, but the owner's entry then activates the dialog. winit exposes `set_enable`
   (`window.rs:897`), but egui never calls it and CamDeck has no owner. **Does not apply.**
2. **Owned window and Alt+Tab.** An owned popup is hidden from Alt+Tab by default unless it has
   `WS_EX_APPWINDOW`, and is always above its owner
   (<https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features>, "Owned Windows").
   `WS_EX_TOOLWINDOW` hides a window from the taskbar and Alt+Tab outright
   (<https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles>), but it is only
   needed for unowned windows. **This is the mechanism CamDeck is missing.**
3. **Topmost.** `WS_EX_TOPMOST` windows stay above all non-topmost windows even when deactivated.
   Popups have it on their first frame (and forever in strict mode). **Applies, partly.**

CamDeck's popups are unowned, `WS_EX_APPWINDOW`, topmost on arrival, and modal-by-scrim.
Consequences:

- Each open popup is an additional Alt+Tab entry next to the main window, and the popup has no
  taskbar button because of `DeleteTab`, so the user cannot find it from the taskbar.
- With the main window dimmed and inert (F5) and the popup possibly behind another application, the
  app looks stuck: clicking the Peeper taskbar button is expected to raise only the main window (not verified live),
  because an unowned popup is not tied to it. Only the scrim click (or Alt+Tab to the popup's own entry)
  brings the popup forward.
- The topmost arrival frame, and the strict mode, put a window above whatever the user switched to.

I did not find any code path that intercepts Alt+Tab itself. The system switcher cannot be blocked
by these windows. The user-visible effect "popups block switching" comes from the extra entries,
the missing taskbar button, the inert dimmed main window and the topmost pin. If the owner has
`popups_on_top` enabled in Settings, the pin is permanent; I did not read the owner's config to
check.

## Proposed fix

Goal: popups are non-topmost owned windows that do not block other apps. App-modality only for real
confirmations, done as an in-app overlay.

### P1. Make popups owned, non-topmost windows (new Win32 helper)

New Windows-only module `src/camdeck-app/src/popup_owner.rs` (the crate already enables
`Win32_UI_WindowsAndMessaging` and `Win32_UI_Shell` for `snap_layouts.rs`).

- `adopt(popup_hwnd, main_hwnd)`:
  1. `SetWindowLongPtrW(popup, GWLP_HWNDPARENT, main)` (sets the owner of a top-level window,
     <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptra>).
  2. Clear `WS_EX_APPWINDOW` from `GWL_EXSTYLE`.
  3. `SetWindowSubclass` with a `WM_STYLECHANGING` handler that clears `WS_EX_APPWINDOW` from
     `styleNew` for `GWL_EXSTYLE`, so winit's later style rewrites (F8) cannot restore it.
  4. `SetWindowPos(.., SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED)`.
- Main HWND: capture it with the same pattern as `snap_layouts::install_for`
  (`snap_layouts.rs:158-168`, called at `ui/mod.rs:379`), and store it for the popup manager.
- Popup HWND discovery (egui gives no handle for child viewports): after the frame that creates a
  popup, `EnumThreadWindows(GetCurrentThreadId())` and adopt the one unowned, visible top-level
  window that is not the main window and not yet adopted, matching on `GetWindowTextW` equal to
  `spec.title`. Do this from `PopupManager::end_frame` (`modal.rs:274`) only while an entry is
  not yet adopted, so the steady-state cost is zero. Add `adopted: bool` to `ActivePopup`
  (`modal.rs:203`).
- Remove the arrival raise: an owned window is always above its owner, so `popup_window_level`
  (`modal.rs:165`) becomes `if keep_on_top { AlwaysOnTop } else { Normal }`, and
  `ActivePopup.raised` plus the extra repaint in `window_level` (`modal.rs:341-352`) go away.
  `popups_on_top` stays as an explicit opt-in (still topmost, still owned).

Why not `WS_EX_TOOLWINDOW`: it hides the window from Alt+Tab as well, but it also changes the
caption to the thin tool-window style when `system_title_bar` is on. Ownership with
`WS_EX_APPWINDOW` cleared hides the popup entry and keeps the normal caption.

Behaviour change to note: an owned popup is hidden when the main window is minimized, and cannot go
behind the main window. A popup on a second monitor therefore minimizes with the app
(`hide_to_tray` already closes dialogs and the notification centre, `app.rs:335-342`).

### P2. Replace OS-window confirmations with embedded overlays

The embedded renderer already exists (`show_embedded_window`, `modal.rs:867`, with its own scrim at
`modal.rs:883-893`). Add `ModalSpec::embedded(bool)` (default false) so `show_window` takes the
embedded branch (`modal.rs:750`: `use_native = !embed_viewports && !embed_fallback && !spec.embedded`).
Mark the small, non-resizable confirmations:

- `Dialog::VerifyCode` (`ui/mod.rs:1500`), `SavePreset` (1509), `RenamePreset` (1518),
  `PresetSchedule` (1527), `CameraGroup` (1538).

These are dimmed, in-app, and have no OS window, so they cannot interfere with Alt+Tab or the
taskbar. A user does not need to drag them to a second monitor.

### P3. Everything else becomes non-modal

- `modal.rs:429`: change the default to `modal: false`. Opt in with `.modal(true)` only for the
  embedded confirmations (their scrim already comes from the embedded path) and the picture
  lightbox (`ui/notifications.rs:596`).
- Settings, About, Update, Add Camera, Import, Bridges, Clip export, Device sheet and Detection
  area stay native owned windows, with no scrim. The main window stays interactive.
- The native scrim (`paint_modal_scrim`, `modal.rs:367`) then only serves the lightbox. Keep it
  there.
- Dialog state is global (`state.dialogs.open: Option<Dialog>`), so only one dialog is open at a
  time. Non-modal dialogs do not change that.

### P4. Docs and ADR

- Add `docs/adr/00NN-popup-ownership.md` superseding the z-order text of ADR-0026 decision 3 and
  the 2026-12-04 update; update `docs/design/popups.md` ("Z-order & modality") and the
  `Keep popups on top` setting description.
- Record the upstream gap (no owner in egui/eframe viewports) in the ADR and as an egui issue (see
  Open questions).

## Test plan

Unit tests (no window needed), in `modal.rs` tests and the new module:

- `popup_window_level`: `Normal` unless `keep_on_top` (replace the `arriving` cases at
  `modal.rs:1760-1816`).
- `build_viewport_builder` and `build_lightbox_viewport_builder`: `taskbar == Some(false)`,
  `window_level == Some(Normal)` by default, `AlwaysOnTop` only when asked
  (update the assertions at `modal.rs:1733-1745` and `2106-2115`).
- `ModalSpec::new(..).modal` defaults to false; the confirmation specs from `dialog_spec` are
  `embedded && modal`; every other dialog spec is `!modal && !embedded` (table test over `Dialog`
  variants in `ui/mod.rs`).
- `show_window` with `embedded(true)` takes the embedded path even when native viewports are
  available (extend the headless test near `modal.rs:1995`).
- Pure style helpers in `popup_owner.rs`: `without_appwindow(ex)` clears only
  `WS_EX_APPWINDOW`; a helper `listed_in_alt_tab(ex, has_owner)` implements the documented
  simplified rule, and a table test covers unowned, owned, APPWINDOW and TOOLWINDOW cases.

Win32 integration test (`src/camdeck-app/tests/popup_owner_win32.rs`, `#[cfg(windows)]`):

1. Create two real top-level windows with `CreateWindowExW` (as `single_instance.rs` does): a main
   window and a popup with `WS_EX_APPWINDOW | WS_EX_TOPMOST`.
2. Call `popup_owner::adopt(popup, main)`.
3. Assert with `GetWindowLongPtrW(GWL_EXSTYLE)` that `WS_EX_APPWINDOW` is clear, with
   `GetWindow(GW_OWNER)` that the owner is the main window, with `IsWindowEnabled(main)` that the
   owner is still enabled, and that `WS_EX_TOOLWINDOW` is not set.
4. Simulate winit: `SetWindowLongW(GWL_EXSTYLE, ex | WS_EX_APPWINDOW)` and assert the subclass
   strips it again.
5. Destroy the main window and assert the popup is destroyed with it.

This needs no winit and no GPU. Run it through the build wrapper described in
`E:/Applications/CargoTarget/camdeck/tmp/lanes/orca-common.md`. The probe in
`tmp/lanes/w4-popup/probe` is the reference for expected values.

Manual Alt+Tab checklist (needs the owner or a desktop session; do not run against the owner's live
install without asking):

1. Open Settings. Alt+Tab shows one Peeper entry, not two. The popup has no taskbar button.
2. With Settings open, Alt+Tab to another app: Settings goes behind it (not topmost). The main
   window is not dimmed and still responds.
3. Click the Peeper taskbar button: the main window and Settings both come forward.
4. Alt+Tab back to Peeper: the last active popup is activated; Esc closes it.
5. Open Save preset: it appears as an in-app dimmed overlay; the grid is blocked; Alt+Tab to another
   app still works; coming back keeps the overlay.
6. Drag Settings to a second monitor; repeat steps 2-4.
7. Minimize the main window: owned popups hide; restore brings them back.
8. Turn on "Keep popups on top": popups stay above other apps; Alt+Tab still lists Peeper once.
   Turn it off: popups return to normal stacking on the next frame.
9. Close to tray with a popup open: popups close (existing `app.rs:335-342`).
10. Picture lightbox: opens above the notification centre, Esc closes only it, Alt+Tab unaffected.
11. Windows 10 and 11, one monitor and two monitors.

## Risks

- **winit rewrites styles.** Any style change by winit (level, resizable, decorations) re-applies
  `WS_EX_APPWINDOW` for windows created unowned (F8). The `WM_STYLECHANGING` subclass handles this;
  without it, ownership is silently undone. Pin a test for it (Test plan step 4) and recheck on
  winit upgrades.
- **HWND discovery is heuristic.** egui hides child windows. Matching by title among unowned thread
  windows can pick the wrong window if two popups open in the same frame, or a popup shares the main
  window's title. One dialog is open at a time (`Dialogs.open`), plus at most the notification
  centre and the lightbox, so a first-frame adopt with a "not yet adopted" set is enough; fall back
  to doing nothing (current behaviour) if no unique match is found.
- **Window recreation.** egui recreates a viewport window for some builder changes
  (`viewport.rs:921-930`). The popup builder keeps `taskbar`, `has_shadow` and similar constant, but
  a recreation would produce an unowned window; `adopted` must reset when the window is rebuilt.
- **Owned windows hide with the owner.** A user who parks the notification centre on a second
  monitor and minimizes the main window will see it disappear. This changes the current behaviour
  and the ADR-0026 promise of independent monitors only slightly (they still drag anywhere).
- **Z-order.** A popup can never sit behind the main window. That is intended, but it means a popup
  can cover the video it is about; the user can still move it.
- **Embedded confirmations lose OS window features** (moving off the app, resizing beyond the main
  window). Accepted for small, non-resizable confirmations.
- **Unsafe code.** The helper adds FFI (`SetWindowSubclass`, `SetWindowLongPtrW`). Keep it small,
  with the same safety comments as `snap_layouts.rs`, and remove the subclass on `WM_NCDESTROY`.
- The synthetic Alt press in winit `focus_window` (F6) remains; it only runs on click or lightbox
  arrival and is not changed here.

## Open questions

1. Does the owner want popups to hide when the main window is minimized (owned-window behaviour), or
   should the notification centre stay visible on another monitor? If the latter, that one panel
   stays unowned and needs `WS_EX_TOOLWINDOW` or a taskbar entry of its own.
2. Should `Keep popups on top` stay? With ownership the arrival raise is unnecessary; the strict
   mode would remain only for owners who want a pinned notification centre.
3. Which confirmations count as "genuinely needed"? The proposal embeds Verify code, Save preset,
   Rename preset, Preset schedule and Camera group. Update and Settings stay non-modal windows.
4. Is it worth sending the missing owner option to egui upstream (`ViewportBuilder::with_owner`
   backed by winit `with_owner_window`)? That would remove the HWND-discovery heuristic. Tracking
   issue for related viewport work: <https://github.com/emilk/egui/issues/3556>.
5. Background: <https://github.com/rust-windowing/winit/issues/2059> discusses the same
   taskbar/Alt+Tab/owner gap for overlay windows.

## References

- Owned windows: <https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features>
- Extended window styles: <https://learn.microsoft.com/en-us/windows/win32/winmsg/extended-window-styles>
- Which windows appear in Alt+Tab (Chen): <https://devblogs.microsoft.com/oldnewthing/20071008-00/>
- `EnableWindow`: <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-enablewindow>
- `SetWindowLongPtr` / `GWLP_HWNDPARENT`: <https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowlongptra>
- `WM_STYLECHANGING`: <https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-stylechanging>
- `ITaskbarList::DeleteTab`: <https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-itaskbarlist-deletetab>
- winit Windows extensions: <https://docs.rs/winit/0.30.13/x86_64-pc-windows-msvc/winit/platform/windows/trait.WindowAttributesExtWindows.html>
- egui `ViewportBuilder`: <https://docs.rs/egui/0.37.0/egui/viewport/struct.ViewportBuilder.html>
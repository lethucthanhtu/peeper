# ADR-0048: Popups are owned windows; confirmations are in-app overlays

- Status: Accepted (owner, 2026-12-06: "every popup can be Alt+Tabbed")
- Date: 2026-12-06
- Supersedes in part: ADR-0026 decision 3 (window chrome, modality and z-order) and its update of
  2026-12-04 ("popups are no longer always on top")
- Relates to: ADR-0026 (floating popups), ADR-0040 (Hearth panels and dialogs), `docs/design/popups.md`
- Evidence: `docs/research/popup-modality.md` (research note, 2026-12-06, with the window-style probe)

## Context

ADR-0026 made every dialog and floating panel a native OS window through eframe viewports. The
2026-12-04 update stopped the "always on top" pinning, but the owner still found that popups get in
the way of switching to other applications with Alt+Tab. The research note found why:

- **Every popup is an unowned top-level window.** winit gives an unowned window `WS_EX_APPWINDOW`.
  `with_taskbar(false)` only calls `ITaskbarList::DeleteTab`, which removes the taskbar button but
  not the Alt+Tab entry. So each open popup is an extra Alt+Tab entry with no taskbar button.
- **A popup is created topmost.** `popup_window_level(_, arriving)` returns `AlwaysOnTop` on the
  first frame, and on every frame when **Keep popups on top** is on.
- **Every dialog dims and blocks the main window.** `ModalSpec::new` defaults to `modal: true`, so
  Settings, About, Update and the rest paint a scrim over the main window. The scrim is not OS
  modality (there is no `EnableWindow(false)` and no owner), so the popup can sit behind another
  app while the dimmed main window stays inert, and the app looks stuck.
- **egui and eframe 0.37 cannot set an owner.** `ViewportBuilder` has no owner option, and
  eframe's `window_builder` hook applies to the root window only. winit does support
  `with_owner_window`.

## Decision

The owner's rule is: **every popup can be Alt+Tabbed.** One Peeper entry appears in Alt+Tab, and
leaving a popup for another app behaves like leaving the main window.

### P1. Popups are owned, non-topmost windows

- Every native popup window (Settings, About, Update, Add camera, Import, Bridges, Clip export,
  Device sheet, Detection area, Preset schedule, the notification centre and the picture
  lightbox) becomes an
  **owned window of the main window** (`GWLP_HWNDPARENT`).
- `WS_EX_APPWINDOW` is cleared on each popup and **kept cleared** by a `WM_STYLECHANGING` subclass,
  because winit rebuilds the extended style on later changes (a level flip, `set_resizable`) and
  would put the flag back. The helper is `src/camdeck-app/src/popup_owner.rs`; the subclass is
  removed on `WM_NCDESTROY`.
- Result: Alt+Tab lists Peeper once. A popup goes behind other apps when you Alt+Tab away, comes
  back together with the main window, is hidden when the main window is minimized, and is destroyed
  with it. A popup is always above its owner.
- Popups are **not topmost**. The old rule "raise to `AlwaysOnTop` on the first frame, then
  `Normal`" is removed, together with its extra repaint. `popup_window_level` becomes
  `AlwaysOnTop` only when the setting asks for it, otherwise `Normal`.
- **Keep popups on top of other windows** (`[ui] popups_on_top`, off by default) stays as an
  explicit opt-in: the popup is owned and topmost, so it stays above other apps even when you
  switch away. Alt+Tab still lists Peeper once.
- egui does not expose the HWND of a child viewport, so the helper finds it after the frame that
  creates the popup: it enumerates the thread's windows, matches the visible window by title that
  is unowned or already owned by the main window and not adopted for another popup, and adopts
  it. If it finds no unique match it retries for a few frames, logs once at debug level and then
  leaves the popup alone (the pre-ADR behaviour) until its title changes. The popup manager
  keeps an `adopted` flag and the HWND per popup. Switching **Use system title bar** clears the
  flag but keeps the HWND: egui 0.37 sends decorations as a viewport command, so the window
  usually survives, and the manager re-applies and verifies the owner on that HWND (`IsWindow`
  and `GW_OWNER`) before it searches by title again.

### P2. Small confirmations are in-app overlays

Verify code, Save preset, Rename preset and Camera group are no longer OS windows.
They are embedded `egui` windows inside the main window with a dimmed scrim, and they are modal:

- Focus is trapped inside the overlay.
- `Esc` closes it, and focus returns to the control that opened it. The opener is recorded
  before the overlay's body is drawn on its first frame, because some bodies (Verify code, Save
  and Rename preset) take the focus on that frame.
- Each overlay has an accessible name.

They have no OS window, so they cannot interfere with Alt+Tab or the taskbar. The embedded renderer
already exists (`show_embedded_window`); `ModalSpec::embedded(true)` selects it even when native
viewports are available.

### P3. Every other popup is non-modal

Settings, About, Update, Add camera, Import, Bridges, Clip export, Device sheet, Detection area,
Preset schedule (an 880x620 editor, not a small confirmation) and the notification centre stay
native owned windows with **no scrim**; the main window stays usable.
`ModalSpec::new` defaults to `modal: false`. **Only the picture lightbox keeps its scrim and modal
behaviour** (and the embedded confirmations from P2, whose scrim comes from the embedded path).
Dialog state stays global (`state.dialogs.open: Option<Dialog>`), so one dialog is open at a time.

## Consequences

- Good: one Alt+Tab entry; popups never pin over the app you switched to; the main window is not
  dimmed and inert behind a popup that sits behind another app.
- Good: confirmations cannot get lost behind other windows, and keep keyboard and screen-reader
  behaviour through one overlay contract.
- Changed: a popup hides when the main window is minimized, including one parked on a second
  monitor (the notification centre too). It can no longer sit behind the main window and can cover
  the video it is about; the user can still drag it anywhere.
- Changed: the confirmations cannot be dragged out of the main window or resized beyond it. They
  are small and fixed-size, so this is accepted.
- Changed: Settings and the other dialogs no longer block the grid. A user can change a layout while
  a dialog is open.
- Cost: a small Windows-only FFI module (`SetWindowSubclass`, `SetWindowLongPtrW`) that needs
  safety comments as in `snap_layouts.rs`, and an HWND lookup heuristic.
- Risk: winit upgrades may change how it rewrites window styles. A Win32 integration test (create
  two real windows, `adopt`, simulate a winit style write, assert the flag is stripped again, destroy
  the owner and assert the popup goes with it) pins this.
- Docs: `docs/design/popups.md` ("Z-order & modality"), the user guide and the **Keep popups on
  top** hint text change with this ADR.

## Alternatives considered

- **Keep unowned popups, add `WS_EX_TOOLWINDOW`.** Hides the popup from Alt+Tab and the taskbar,
  but it also switches the caption to the thin tool-window style when **Use system title bar** is
  on, and it gives no ownership, so the popup still does not follow the main window's minimize,
  restore or close. Rejected.
- **True OS modality (`EnableWindow(owner, FALSE)`).** Alt+Tab to the owner would activate the
  dialog, the opposite of the owner's rule, and egui never calls it. Rejected.
- **Keep the topmost arrival raise.** Unnecessary for an owned window, which is always above its
  owner, and it puts the popup over whatever the user switched to. Removed.
- **Make every dialog an embedded overlay.** Loses the ADR-0026 goal of moving Settings, the
  notification centre and similar panels to another monitor. Only the small confirmations are
  embedded.
- **Per-popup owner only for some popups.** One rule for all native popups is simpler to explain and
  to test than a list.

## Upstream gap

egui and eframe 0.37 viewports have no owner API: `ViewportBuilder` cannot set one, and eframe's
`window_builder` hook covers the root window only (related upstream tracking issue:
<https://github.com/emilk/egui/issues/3556>). winit has `with_owner_window`, so a
`ViewportBuilder::with_owner` backed by it would remove the HWND-lookup heuristic and the late
`GWLP_HWNDPARENT` call. Until then the helper in `popup_owner.rs` is the workaround. Revisit when
egui adds an owner option.

## Addendum (2026-12-09): a popup that replaces another stays above the main window

Bug: **Settings** -> **Accounts & bridges** -> **Manage** opened the bridges manager behind the
main window. Cause: a popup window is created and activated inside `show_viewport_immediate`, in the
middle of a frame, and `PopupManager::end_frame` then handed the focus to the main window whenever any
popup had closed (the Q-20 fix, "closing a popup keeps the main window"). Settings had just stopped
being drawn, so the handoff ran while the new popup was still unowned, and raised the main window
over it. Setting the owner afterwards (`GWLP_HWNDPARENT`) does not reorder windows, so the popup
stayed behind. Any popup-to-popup switch had it.

Decision, at the shared popup layer so every popup behaves the same:

- **The handoff only happens when no popup is left.** `focus_handoff(closed, hiding, popups_left)` in
  `popup_os.rs` is a pure function; a popup that is still open, or opened in the same frame, keeps
  the focus. Closing the last popup (Q-20) and the tray-hide exception are unchanged.
- **First adoption stacks the popup above its owner and the owner's other popups**
  (`popup_owner::place_above_owner`: walk up from the main window over the run of popups it
  already owns, then `SetWindowPos` after the window directly above the highest of them, or
  `HWND_TOP` when there is none or it is topmost, with
  `SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE`; inserting after the main window itself would put
  the popup below it). A newer popup is so never hidden behind an older one. A popup that is
  already anywhere above its owner is not moved, so the order the user gave the popups stays.
  It does not raise over other applications and gives
  no extra Alt+Tab or taskbar entry. A topmost popup (keep-on-top) is skipped, because inserting it
  after a non-topmost window would drop its topmost state. A popup that is only re-verified (title
  bar change) keeps its place.
- **The window calls sit behind the `PopupOs` trait** (`find_popup`, `set_owner`,
  `place_above_owner`, `reactivate_owner`). `SystemPopupOs` runs the Win32 calls; the manager tests
  use a fake and check that the owner is set with the main handle once per new popup window.

Rejected: sending a `Focus` command to the new popup (the viewport may not exist yet, and the
window is already active); making the new popup topmost for a moment (it would cover other apps).

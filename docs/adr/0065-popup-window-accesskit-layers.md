# ADR-0065: Each popup window gets its own AccessKit layer

- Status: Accepted (owner, decision D13 of the 2026-12 UX audit)
- Date: 2026-12-09
- Relates to: ADR-0026 (floating popups), ADR-0048 (owned popup windows), `docs/reviews/ux-audit-2026-12.md` (UX-01)

## Context

Settings, About, Update, Bridges and the other dialogs are native OS windows opened as egui
viewports (ADR-0026). eframe 0.37 (glow) creates an `accesskit_winit` adapter for the **root
viewport only**. egui still builds an AccessKit tree for every viewport pass, but the tree of a
popup viewport is dropped, and the popup window never answers `WM_GETOBJECT` with a UI Automation
provider. For Narrator, NVDA and JAWS every popup is an empty window: no title, no buttons, no
fields. That is a P0 accessibility defect (UX-01).

## Decision

Give each popup window its own AccessKit adapter, through one code path.

- `popup_a11y` (new module) is an egui `Plugin`. Its input hook enables AccessKit for a popup
  viewport pass once a screen reader asked for it, and feeds screen-reader actions (click, focus)
  back into that viewport's input. Its output hook takes the popup viewport's `TreeUpdate`, names
  the root node with the window title when it has no name, and hands the tree to the platform.
  The root viewport is never touched, so eframe keeps serving it.
- `A11yPlatform` is the OS seam (attach, update, detach by window handle). `popup_a11y::win` is
  the Windows implementation on the low-level `accesskit_windows::Adapter`, one per popup window,
  kept in a thread-local registry. Tests use a recording fake; off Windows nothing is attached.
- `popup_owner`'s existing window subclass (ADR-0048) forwards `WM_GETOBJECT`,
  `WM_SETFOCUS`/`WM_KILLFOCUS` and `WM_NCDESTROY` to that registry, so there is one subclass per
  popup, not two.
- `PopupManager::end_frame` (in `ui/modal.rs`) is the single place that attaches: every frame it
  calls `popup_a11y::sync` for each adopted popup (idempotent, renames on title change,
  re-attaches if the window was replaced) and `popup_a11y::detach` when the popup closes. All popup
  kinds (window, anchored panel, Hearth panel, lightbox) share it, so a new popup gets a layer
  without extra code. Its viewport id comes from one helper, `popup_viewport_id`.
- Activation is lazy. The first `WM_GETOBJECT` returns a placeholder and wakes the popup viewport;
  the next frame enables AccessKit and sends the full tree. Nothing is built while no assistive
  technology is connected.

The only new dependency is `accesskit_windows` (Windows only), already in the lock file through
eframe's winit integration.

## Alternatives considered

- **Show popups inline (embedded `egui::Window`) while a screen reader is on.** The root adapter
  would then see them. Rejected by the owner (D13): popups would stop being separate windows and
  lose Alt+Tab, resizing and placement (ADR-0048) for exactly the users who rely on them, and
  detecting a screen reader up front is unreliable.
- **Use `accesskit_windows::SubclassingAdapter`.** It panics on an already visible window, is not
  `Send`, and would install a second subclass next to ADR-0048's. Rejected.
- **Patch eframe/winit to create one adapter per viewport.** Right in the long run, but a fork to
  maintain. If eframe supports it, remove `popup_a11y::win` and keep the manager hook.

## Consequences

- Narrator and other UIA clients can read and operate each popup. Names come from egui's own
  AccessKit output, so the labels added by the other UX items apply to popups too.
- The adapter attaches one to three frames after the window appears (the window is adopted by its
  title, ADR-0048), so the very first `WM_GETOBJECT` can get the default answer. A popup that is
  never adopted has no layer. Screen readers read the window again on focus, so this should not
  be visible; it needs a manual Narrator check, because no automated test can drive Narrator.
- The registry is thread-local, so adapters live and die on the UI thread, like the subclass.
- Automated coverage: unit tests with a fake platform (`popup_a11y`), manager tests that check
  attach, rename and detach, and AccessKit tree tests of popup content in `tests/`.

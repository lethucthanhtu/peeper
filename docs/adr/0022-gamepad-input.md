# ADR-0022: Gamepad input

- Status: accepted
- Date: 2026-11-26

## Context

v3.1 adds camera control with an Xbox or PlayStation controller: PTZ on the left stick, digital
zoom on the triggers and right stick, tile navigation on the D-pad and bumpers, and the tile
actions on the face buttons. Input must not busy-loop, must not move a camera while the window
is in the background, and must be testable without a controller or a camera.

## Decision outcome

- **Source.** `gamepad::PadSource` yields neutral `PadEvent`s. The real source
  (`gilrs_source.rs`) owns `gilrs` on its own thread and blocks in
  `next_event_blocking(100 ms)`; each event goes through a channel and wakes the UI with a
  repaint. Tests use `FakeSource`, which replays scripted batches.
- **Controller.** `gamepad::controller::Controller` is a pure state machine (no clock, no I/O):
  events plus a `TickCtx` (time, focus, target camera, PTZ capability) in, `Command`s out.
  Deadzone, rate limit, stop on release, focus gating, capability gating, press-to-bind and
  hot-plug are all decided there and unit-tested.
- **PTZ.** Stick magnitude scales the speed (times the PTZ speed setting). A `Move` is sent only
  when the velocity changes, at most every 200 ms (5/s), and repeated every 500 ms while held,
  because each ONVIF/cloud move is bounded. Release, focus loss, a target change, a pad
  unplug or disabling the pad sends `Stop`. A camera without continuous PTZ gets one short
  "no PTZ" notice per push.
- **Zoom.** This build has digital zoom only: triggers zoom and the right stick pans the
  tile's `ZoomState` through a one-frame `GridMemory::pad_nudge`.
- **Focus.** Input acts only while the window is focused; `background` (off by default)
  lifts that.
- **Buttons.** Y / Triangle toggles mute (chosen over talk-hold, which needs a held mic and is
  easy to leave on). Holding it with a D-pad direction recalls presets 1–4 and does not mute.
  While a dialog or playback is open only Back acts; PTZ stops still go through.
- **UI glue.** `ui/pad.rs` maps commands to `Msg`s in a pure `apply`; `ui/pad_settings.rs` is
  the "Tay cầm / Gamepad" settings section. Settings and bindings persist in
  `config.toml` (`[gamepad]`, bindings by stable names).

## Consequences

- Items inside the More menu are not navigable by pad yet (Start only opens and B closes it);
  follow-up.
- Optical zoom on the triggers waits for a PTZ zoom command in `PtzCmd`.

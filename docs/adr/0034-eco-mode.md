# ADR-0034: Eco mode

- Status: accepted
- Date: 2026-12-04

## Context

The owner wants Peeper to use as little CPU, GPU and network as it can while alerts keep
working: cloud alarms from the EZVIZ and Imou bridges, and local detection (ADR-0025, 0027,
0030). Today a 25 fps camera wakes the UI 25 times a second, Auto quality picks the main
stream on a big tile, local detection runs at the saved speed, and a minimised window keeps
every stream decoding.

A finding from reading eframe 0.37 (`glow_integration.rs`, `run.rs`) and egui 0.37
(`run_logic`, `ViewportInfo`): when the window is minimised or fully covered, eframe does not
call `App::ui` at all. It only calls `App::logic`, at most every 100 ms and only after a
repaint was requested. So the `minimized` checks in `ui/grid.rs` and `ui/mod.rs` never see
`true`. Before this ADR a minimised window kept decoding into a frame slot nobody took
(`docs/architecture.md` §4.9 describes the intended pause).

## Decision

One setting, `[performance] eco = false` in `config.toml`, a toggle at the top of **Settings**
-> **Advanced**, and an **Eco** badge in the title bar that is also a quick switch (click to
turn it off). It applies live; nothing restarts. `Settings::eco` is the source of truth, and
`Runtime::eco` (an `Arc<AtomicBool>`) mirrors it for threads that cannot see `AppState`.

With Eco on:

1. **Sub stream for Auto.** `LiveQuality::Auto` resolves to the sub stream whatever the tile
   size (`want_stream` in `ui/grid.rs`). A quality the owner chose per camera is respected.
2. **Repaint cap.** The decoder repaint callback (`eco::throttled`) asks for "a repaint within
   `eco::REPAINT_INTERVAL`" (100 ms) instead of "now". egui keeps the soonest pending delay and
   eframe never moves a scheduled repaint later, so a burst of frame callbacks collapses into
   about 10 repaints a second and the newest frame is still drawn. It is stateless, so it needs
   no timer of its own.
3. **Detection at Saver.** `DetectionConfig::effective(eco)` caps the speed at the Saver preset
   (2 fps, budget 8) for the worker, without touching the saved speed, and the eased box
   glide redraws at the Eco interval instead of every frame. Detection keeps running.
4. **Streams stop when nobody watches.** When the window is minimised, covered or unfocused,
   cameras without local detection are told they are invisible, so their sessions pause after
   the usual 10 s (`eco::idle`, `ui/grid.rs`). Cameras with local detection keep decoding.
   - Window shown but unfocused: `ui` still runs, so `grid::show_with` applies the rule.
   - Window minimised or covered: `ui` does not run, so `CamDeckApp::logic` calls
     `grid::background`. It keeps the on-page detection cameras visible, takes their frames
     and hands them to the detector **without a texture upload**, stops the others, and
     dispatches the detector's messages so notifications and alarms keep flowing. The media
     layer needed no change: `Event::Hidden` and the frame slot already exist.
   - Playback owns the tiles (`ui/mod.rs` hides them itself), so `background` does nothing
     then. When the window returns, `show_with` recomputes visibility and everything resumes.
   - The stream a detection camera uses in the background is the one the grid last chose; in
     Eco that is the sub stream for Auto cameras.
5. **Cloud alarms are untouched.** They arrive over the bridge, not over video, and the bridge
   keeps running.

With Eco off every code path is unchanged; tests pin that.

## Consequences

- An unfocused window stops the video of non-detection cameras after 10 s, even when it is
  fully visible on a second monitor. That is what "minimal resources" asks for, and the badge
  tells the owner why; turn Eco off for a wall display. A tile that has been stopped shows its
  last paused state and reopens within a second of the window being focused again.
- A hidden window repaints at most every 100 ms for the frames of detection cameras and the
  detector hands results back at Saver speed, so alarms are not delayed by more than about one
  detection interval (0.5 s) plus the notification throttle.
- The old claim that a minimised window pauses its tiles is now true only in Eco mode.
  Without Eco, minimised tiles still decode, as before. Fixing that for everyone is a separate
  change with its own risk (notification latency while minimised) and is not made here.

## Not done

- The remaining periodic timers (`STABLE_FOR` 500 ms in the grid, recording chip 500 ms,
  accent refresh 2 s, PTZ drag 33 ms) are left alone: each costs a repaint a few times a
  second at most, and coarsening them would add behaviour to test for a small gain.
- No change to the bridges' polling and no frame-rate cap inside the decoder: a cap there
  would need a media-layer change and the sub stream already carries fewer pixels.

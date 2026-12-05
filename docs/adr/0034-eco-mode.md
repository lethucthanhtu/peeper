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

## Addendum 2026-12-05: memory

The target is under 200 MB for two cameras with Eco on. A fresh install read 413 MB working set
(WS) and 544 MB private bytes 30 s after start, and a long-running one 285 MB, so Eco did not
save RAM. Measured with `perf_memory_matrix_two_streams_informational` (two 2K HEVC streams,
D3D11VA, release build, MiB):

| Scenario | WS 30 s / 60 s | Peak WS | Private bytes 60 s | Peak private bytes |
|---|---|---|---|---|
| Eco off, no detection | 199 / 200 | 200 | 290 | 294 |
| Eco on, no detection (before) | 198 / 198 | 199 | 286 | 288 |
| Objects on Auto, Eco off | 500 / 502 | 533 | 642 | 689 |
| Objects on Auto, Eco on (before) | 498 / 499 | 533 | 640 | 690 |
| Eco on, no detection (after) | 40 / 42 | 198 | 285 | 290 |
| Objects on Auto, Eco on (after) | 50 / 52 | 223 | 295 | 307 |

Findings:

- The large holder is DirectML. With detection on Auto (or GPU) the process loads the WinML
  model next to the tract one, and the self-check and timing run on it. That is about 285 MB of
  working set and 350 MB of committed memory. Without detection, Eco and non-Eco are equal at
  about 199 MB: the frame path (pooled BGRA buffers, D3D11VA surfaces, per-tile textures) is
  small, and Eco's other changes save CPU, not RAM.
- The start-up peak is above the steady state only with detection (533 against 500 MB),
  because both models load and are timed once.

Decisions:

6. **Auto detection runs on the CPU in Eco** (`DetectionConfig::device_for(eco)`, used by the
   detect overlay). It is a real saving: private bytes drop from about 640 MB (Objects on Auto,
   Eco on, before) to about 295 MB, so about 340 MB of commit; the working set saving is of the
   same order (the DirectML model alone holds about 285 MB).
   It costs speed, not alarms: tract at 416 px takes about 43 to 72 ms a frame against 5 to 7 ms
   on the GPU, and Eco runs detection at the Saver speed (2 fps a camera, 8 in total). A
   device the owner chose (**GPU** or **CPU**) is respected, so an explicit GPU choice keeps the
   DirectML cost in Eco. Toggling Eco restarts the detector, as changing the device does.
7. **Working-set trim** (`eco::Trimmer`, `eco::trim_working_set`). Eco calls `EmptyWorkingSet`
   20 s after it starts, and once per spell with the window away for 15 s, never more than once
   a minute. This is not a real reduction: committed private bytes do not change (285 MB). It
   drops the pages that were touched once (decoder and driver start-up, font and model
   loading) and are not used again, and Task Manager's Memory column reports it. The 60 s
   working set stays at 42 MB with video running, so the hot set is small; a page that is used
   again faults back in from the standby list. It is Eco only and never periodic, because it
   costs page faults.

Result for two cameras with Eco on: working set 40 to 52 MB in steady state (under 200 MB with
detection too), private bytes 285 to 295 MB. The start-up peak stays at 198 to 223 MB because
the trim waits until the app has settled. Committed memory stays above 200 MB; lowering it
needs the decoder and the graphics driver to hold less, and is not changed here. With Eco off
and detection on Auto nothing changed: about 500 MB working set, 533 MB at start.

A 10-minute run (`perf_memory_matrix_two_streams_informational` with `CAMDECK_PERF_SAMPLE_SECS=600`) checked that the trim holds:

| Scenario | WS at start / 600 s | Peak WS | Private bytes over the run | Peak private bytes |
|---|---|---|---|---|
| Eco on, no detection | 44 / 54 | 200 | 286 to 289 | 290 |
| Eco on, Objects on CPU | 53 / 70 (57 to 70) | 224 | 295 to 304 | 310 |

The working set grows back slowly as pages fault in again but stays far under 200 MB; private
bytes stay flat, so nothing leaks.

## Not done

- The remaining periodic timers (`STABLE_FOR` 500 ms in the grid, recording chip 500 ms,
  accent refresh 2 s, PTZ drag 33 ms) are left alone: each costs a repaint a few times a
  second at most, and coarsening them would add behaviour to test for a small gain.
- No change to the bridges' polling and no frame-rate cap inside the decoder: a cap there
  would need a media-layer change and the sub stream already carries fewer pixels.

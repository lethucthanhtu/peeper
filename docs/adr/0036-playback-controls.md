# ADR-0036: Playback play bar and clip selection on the timeline

- Status: accepted
- Date: 2026-12-04

## Context

The Hearth mockup (`docs/design/redesign/a-hearth.html#screen=playback`, ADR-0033) puts a play
bar (`.pctl`) between the picture and the timeline: pause, −10 s / +10 s, a speed segment
(0,5×–4×) and a large time readout. It also shows a clip range on the track (`.sel2`). Before
this ADR the timeline could only start a recording at a point, and clip export took its range
from typed `HH:MM:SS` fields.

The bridge playback protocol (`playback.open` / `playback.close`, `docs/bridge-protocol.md`)
has no pause, seek-within-stream or rate control, and `DecodedFrame` carries no presentation timestamp.

## Decision

1. **Pause closes the stream.** `Msg::PlaybackPause(at)` stores `PlaybackState::paused` and
   emits `Effect::PlaybackStop`; the last frame stays on screen with a **Paused** badge.
   `Msg::PlaybackResume` reopens the recording from `at` to the end of the playing range
   (a new `playback.open`). Pausing is refused while a clip is being saved, because the clip
   uses the same stream.
2. **The position is estimated.** With no pts, `PlayClock` measures the UI time between the
   first and the latest decoded frame of the playing range and adds it to the range start,
   capped at the range end. It starts over on every `playback.open`
   (`PlaybackState::open_gen`), also when a resume or a skip back reopens the same range. The
   readout, the pause position and the ±10 s jumps use it. A stall in the stream makes it lag;
   a later protocol pts would replace it.
3. **±10 s is a new open.** `skip_back` / `skip_forward` move by 10 s and play from there to
   the end of that recording, so they stay on recorded time: back inside a recording's first
   seconds goes to its start, back from its start goes to the last 10 s of the recording
   before; forward into a gap goes to the start of the next recording. With nothing recorded
   in that direction the button is disabled.
4. **Speed is greyed.** The chips are drawn disabled with the tooltip "This camera's
   recordings can't change playback speed" whenever the source cannot change rate, which is
   every source today. `play_bar(..., rate_supported)` already takes the flag so a future
   bridge capability only has to set it.
5. **Selection is a drag inside one recording.** `drag_selection` keeps the range inside the
   recording at (or within `SNAP_SECS`, 5 min, of) the anchor and caps it at the clip limit
   (600 s). A press within `HANDLE_GRAB` (6 px) of a selection edge drags that edge instead.
   A press that moves less than egui's drag threshold (about 6 px) is a click and still seeks, as
   before. A drag that starts far from any recording selects nothing and keeps the current
   selection. The range is `PlaybackState::selection`, cleared on a new day or device.
6. **The selection feeds the existing actions.** **Save clip** (`Msg::OpenClipExport`) fills
   the dialog from the selection before the alarm or playing range; **Play from start of
   selection** plays `from..to`. Esc clears the selection first and leaves playback only when
   there is none.
7. **Keys.** Space toggles pause and Left/Right jump 10 s, only when no widget has keyboard
   focus, so typing in the clip dialog is unaffected. Key repeats are ignored, so holding an
   arrow jumps once, and of several presses in one frame only the last opens a stream.
8. **No repaint while paused.** Paused shows a static badge and frame and requests no repaint;
   the spinner only runs while a range is opening. The headless test checks the video status
   area (badge and frame) of a paused view, not the whole playback view.

## Consequences

- Resume and ±10 s cost a new `playback.open` (about a second on a cloud camera) instead of
  an instant in-stream seek.
- The time readout can be a few seconds off when the stream stalls, because it is timed from
  frame arrival.
- The out-of-scope parts of the mockup stay open: the dialog header and top bar (ui-shell
  lane) and a cloud event query for the markers (events lane).
- Tests: the pure functions (`time_at_x`, `drag_selection`, `hit_handle`, `skip_*`,
  `play_bar`, `escape_msg`, `PlayClock`) are unit-tested with fake segments and a fake
  clock. Headless egui tests drag on the strip, press the play keys (also with a text field
  focused) and check the paused video status area's repaint delay.

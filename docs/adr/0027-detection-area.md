# ADR-0027: Detection area

- Status: accepted
- Date: 2026-12-03
- Updated: 2026-12-05 (EZVIZ packed layout confirmed)

## Context

The owner wants to see and edit which part of the picture a camera watches for motion alerts,
like the EZVIZ app does. EZVIZ and Imou expose a cell grid through their clouds; ONVIF has a
cell motion rule that many cameras either lack or ignore. A misread or half-written area would
silently stop alerts, so safety matters more than coverage. Research and the
verified/assumed split are in `docs/recon/detection-area.md`.

## Decision outcome

- **One neutral model.** `camdeck_core::area::DetectionArea` is a grid of up to 32 x 32
  cells with a zone kind. The `DetectionAreas` device trait has whole-area `get` and `set`;
  `ControlCaps.detection_area` advertises it and `detection_area_read_only` marks a
  read-only source.
- **Protocol 1.3.** The area travels as the `detectionArea` setting, reusing
  `settings.get`/`settings.set` instead of a new method. This is a minor version bump, and the
  testkit gets conformance check 17.
- **Fail-safe writes.** Bridges read the current area first, refuse a size change, write the
  whole area, read it back and restore the original on a mismatch. Parsers are strict. The
  host validates both directions.
- **ONVIF is read only.** `ModifyRules` would replace vendor rule parameters we do not model,
  and cameras may not use the ONVIF rule for their own alerts. A LAN tile prefers an editable
  cloud twin (matched by serial) and falls back to its own read-only area.
- **UI.** `src/detection_area.rs` is a pure state machine (overlay toggle, editor, save
  sequence). `ui/detection_area.rs` is its own layer: it paints the overlay through the tile's
  zoom UV mapping, and it holds the More menu section and the editor window. The section is
  shown only when the device offers the area. All text is in English and Vietnamese.

## Consequences

- Editing needs a cloud bridge; a LAN-only camera can only show its area.
- Only the motion zone is edited for now. `Human` exists in the model for cameras that report a
  separate human zone.
- The grid size and capability flags marked "assumed" in the recon note need a check on real
  cameras. The EZVIZ packed bit order is confirmed by static analysis of the vendor client. If one is wrong, the strict parsers fail closed (the area is shown as
  unreadable) rather than writing a wrong area.

## 2026-12-04 Update: EZVIZ area read failures

**Evidence.** The owner's install logged two failed reads at 11:45 UTC on 2026-12-04 from a build
after 0.2.1. Each failed read logged the warn line `unreadable cloud response`, call `motion area`,
HTTP 200, a success result code and the shape
`{data:{area:string,height:int,width:int},resultCode:string,resultDes:string}`. The parser
finds `width`, `height` and `area` in that shape, so it refused the values, not the shape. No
value was logged, so the check that refused them is unknown: a grid size outside 1-32, an
area that is not decimal masks, a mask count other than the height, or a mask wider than the
width. The reply parser did not change in 0.3.0, so 0.3.0 most likely fails the same way. An
earlier fix on this branch assumed the `area` string was JSON-encoded twice. Nothing supports
that; the quote handling stays because it is harmless, but it is not the fix.

**Decisions.**

- **The reason travels to the app.** A refused `detectionArea` reply is −32050 with
  `vendorCode` `area:<check>` (bridge protocol §8.1, additive). The app names the reason
  ("an area row is wider than the grid") instead of "vendor error". The codes live in
  `camdeck_bridge::proto::codes::AreaReadIssue`, the one crate both sides already share.
- **Counts, never values, in the log.** Every EZVIZ area reply logs an info line,
  `motion area reply`, with the width, height, area type, length, character class (`digits`,
  `digitsAndSeparators`, `hex`, `other`), mask count and widest mask in bits. These counts tell
  which check failed without exposing the area.
- **Still fail closed.** The parser does not guess a grid (for example by shifting
  left-aligned masks) until a real reply shows it is needed; a wrong guess would show or write
  a wrong area.
- **Canonical restore.** A failed write-back restores the area as the decimal mask string the
  write call accepts, rebuilt from the parsed rows. Before, it restored the reply's own text,
  which the write call refuses when it is not plain digits and commas.

**To confirm.** On a build with this change, the owner opens **More** -> **Show detection area**
once and sends the `motion area reply` line from `logs/bridge-ezviz.log`. The line holds
counts only, and they name the failing check.

**Update: base64 area.** That line came back with `areaType:string`, `areaLen:96`,
`areaChars:other` and a 22 x 18 grid: 96 base64 characters are 72 bytes, 18 rows of one
4-byte word. The parser reads that form beside the decimal one (`AreaEncoding`), and a
write sends the form the read found. The canonical restore is in the form the camera used.

**Update: the packed layout is confirmed (2026-12-05).** Static analysis of the vendor's desktop
client settled what the first base64 fix had to guess (`docs/recon/detection-area.md`, "How the
packed layout was found"): the area is base64 of exactly `height * 4` bytes, one big-endian
32-bit word per row, the top row first, and cell `j` of a row (0 = leftmost) is bit `j`. The
decoder shifts the word right and takes bit 0 first, the painter draws column `j` at
`cellWidth * j`, and the encoder is the exact inverse. Decisions:

- **One layout, no guessing.** The reader requires `height * 4` bytes (`area:maskCount`),
  refuses a bit at `width` or above (`area:maskTooWide`) and reverses the low `width` bits to
  get Peeper's row mask, whose left column is bit `width - 1`. The write is the inverse.
- **The guessing is removed.** `Packing` and its four variants, the per-camera remembered
  layout, the `packing` log field and the "unverified" area result are gone. `AreaEncoding` is
  `Decimal | Packed`. A packed area is always full confidence.
- **Wire items stay.** `area:notMasks` is still sent for text that is neither form. The
  `unverified` field on a settings result is additive protocol and stays, marked legacy, with no
  bridge setting it for the area. Removing either would change the contract for no gain.
- **Still fail closed.** A reply of the wrong length or with a cell outside the grid is refused,
  never reshaped.

## 2026-12-06 Update: push the preset's area to the camera (P3)

**Context.** Peeper keeps a detection area per preset (P1/P2), but the camera's own area, which
drives its alerts, stayed whatever was set last. The owner confirmed the area read from the real
H8c is correct and asked for the camera's area to follow the preset.

**Decisions.**

- **Opt-in, per camera.** A toggle in the area editor (shown when a preset is selected) turns the
  push on. Off by default, because it writes into the real camera.
- **When.** After a preset move (manual goto or schedule), and when the active preset's area is
  edited, the app waits `SETTLE` (1.5 s) and drops the push if the camera moved again
  (`ptz_moves` changed). Pushes to one camera are at least `COOLDOWN` (30 s) apart and one is in
  flight at a time; a push that is not allowed yet is retried later, not dropped, so the camera
  ends with the area of the preset it rests on. Pacing is the pure `area_sync::AreaSync`.
- **Read, compare, write.** The composition reads the camera's area first and writes only if it
  differs. A different grid size or zone kind is refused (`Protocol`), never resampled. The
  bridge's fail-safe write (read back, restore on mismatch) still applies.
- **Editable devices only.** A read-only (ONVIF) area is never written; the push answers
  `NotSupported`, which is silent.
- **Skipped while Tracking is on.** Tracking already turns the preset area off.
- **Failures are visible once.** Any other error is one notification per camera (a new failure
  replaces the old row), under the kind `preset_area_sync`.
- **Where the flag lives.** The flag is a top-level `preset_area_sync` set of camera ids in the
  config, not a field of `[detection.cameras]`. UI code builds `CameraDetection` values as
  struct literals, and a new field there would be easy to drop on save; a separate set has one
  owner. Removing a camera clears its entry.

## 2026-12-09 Update: the new area applies as soon as the preset is reached

**Context.** The owner saw the detection area change late after a preset move. Measured with fake
clocks (tests in `composition/ptz_observer.rs` and `ui/detect_overlay.rs`):

- *Own goto, before.* The area switched in state when the goto was sent and detection waited
  while travelling. Arrival was confirmed after the travel, up to 1 s of poll phase (`MOVE_POLL`),
  a 1 s confirming read and the read latency. The 2 s settle time then still ran, because it
  started when the move started and only ended 2 s after it.
- *Outside move (EZVIZ app), before.* Up to 5 s until the next idle poll (`IDLE_POLL`), 1 s for
  the confirming read, the read latency, then the full 2 s settle on top: up to about 8 s.
- *Scheduled goto, before.* `ScheduledPresetReached` means the camera accepted the command, not
  that it got there. It ended the travel wait, so the new area could apply mid-swing after 2 s.
  A read of the old preset taken before the camera left could also end the wait.
- *Rapid A→B→C.* A position read taken before the observer learned the newest target could set
  the active preset back to an older one.

**Decisions.**

- **Arrival ends the settle time.** `preset_arrival::Arrivals` keeps, per camera, whether its
  latest preset move is *travelling* or *arrived*. The observer's stable read of the active preset
  marks it arrived, and `DetectView::arrived` lets the next frame use the new area at once. The
  outside-move worst case is now one idle poll plus one confirming read (about 6 s) plus read
  latency; an own goto applies on the frame after the confirming read.
- **Still suppressed while moving.** While travelling, frames are refused as before.
- **A scheduled goto travels until observed.** On `ScheduledPresetReached` an observed camera
  starts travelling again, and reads of other presets are ignored while the schedule waits.
- **The newest move wins.** While travelling, a read of a preset other than the target, or of no
  preset, is ignored, so an older move's result never replaces a newer target. The wait ends at
  the first of: the observer confirms the target (then any later move is news again at once), the
  goto fails (`PtzFailed`, `PresetScheduleFailed`), or the 30 s own-move window
  (`OWN_MOVE_WINDOW`, also the observer's `MOVE_WINDOW`) runs out. After that, if the camera never
  reached the target (rejected goto, or moved in the EZVIZ app meanwhile), a read of another
  preset is taken as the truth.
- **The P3 camera push follows the arrival.** The push stays async, but it no longer waits a
  fixed time after the move (`area_sync`):
  - an arrival the observer confirms pushes at once (delay zero);
  - an own trip the observer is following schedules only a fallback push after
    `OWN_MOVE_WINDOW`, for an arrival that is never seen; the arrival itself pushes at once;
  - with no observer (or an outside move it did not confirm), the push waits `SETTLE` (1.5 s),
    so quick preset hopping pushes only for the preset the camera stops at.
  `COOLDOWN` (30 s) no longer delays a new area: it only skips pushing the area the camera
  already got, and caps a camera flapping between presets at `BURST` (3) pushes per window; a
  push over the cap waits for the oldest one to leave the window. A failed push is retried for
  the same move after 1 s, 3 s and 10 s (`RETRY`), then given up until the camera moves again. One push per camera is in flight at a time. The device forces no extra delay.
- **Not changed.** The tile overlay shows the camera-side area, so it follows only after that
  push (or never, if the push is off); local detection does not wait for it. Frame admission to
  the worker is still rate-limited, which can add one analysis interval.

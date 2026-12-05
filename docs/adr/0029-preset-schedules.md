# ADR-0029: Scheduled PTZ presets

- Status: accepted
- Date: 2026-12-04

## Context

The owner wants to point a PTZ camera at different saved presets at set times of day (for
example, preset 1 at 07:00 and preset 3 at 17:00). Schedules must work across every provider
that supports PTZ presets (LAN ONVIF cameras and cloud bridges) without leaking provider
details into the UI, without moving cameras unexpectedly on app start or after sleep/resume,
and without requiring a background service or new workspace dependencies.

## Decision outcome

- **Persistence (`camdeck-config`).** Per-camera schedules live under
  `Config::preset_schedules: BTreeMap<String, CameraPresetSchedule>` keyed by `device_id`,
  matching `preset_names` and `live_quality` so both LAN and bridge cameras are supported.
  Each `CameraPresetSchedule` holds a master `enabled: bool` (default `true`) and an ordered
  `entries: Vec<PresetScheduleEntry>`. Each entry stores local `time` (`HH:MM`, 24-hour),
  `days` (`mon`..`sun`, default every day), 1-based `preset: u16` (default `1`), and
  `enabled: bool` (default `true`). All fields use `serde(default)` and `preset_schedules` is
  omitted when empty, so older `config.toml` files load unchanged with zero warnings.
- **Pure scheduler (`camdeck-app::preset_schedule`).** `PresetScheduler` is pure logic (no
  `egui`, no I/O) fed by an injectable `Clock` returning `time::OffsetDateTime` in local time:
  - **No retroactive moves at startup:** the first tick only anchors `last_tick` and fires
    nothing. A camera is never moved just because the user opened Peeper after a scheduled
    time.
  - **Once per day per minute:** fired `(device, local_date, HH:MM)` tuples are remembered
    (pruned to ±1 day around today), preventing double-fires on DST fall-back or backward
    NTP/manual clock adjustments.
  - **No burst after sleep/resume or forward jumps:** crossed boundaries older than
    `MAX_LATENESS_SECS` (180 s / 3 minutes) are skipped and logged instead of replaying stale
    moves. If multiple scheduled minutes for one camera are due inside a single tick within
    tolerance, only the latest fires and earlier ones are superseded.
  - **DST spring-forward:** nonexistent local times in the skipped interval are skipped and
    logged. The gap is derived from the actual UTC offsets before and after the jump, so a
    60-minute and a 45-minute shift are both handled (covered by tests); real local
    minutes after the jump fire normally.
  - **Same-minute collision:** when multiple enabled entries for one camera match the same
    `(day, HH:MM)`, the last-defined entry wins.
  - **Manual PTZ guard:** a manual move (a pan/tilt/zoom command, a preset goto, or a
    pointer-aim "Point" move, which is treated as manual too) holds that camera
    until its next scheduled transition (owner decision, 2026-12-05; this replaced a fixed
    5 minute `MANUAL_HOLD_SECS` window). The scheduler only moves a camera at a boundary, so
    the hold needs no timer: nothing fires before the next boundary and that boundary fires
    normally. A boundary crossed in the same tick as the manual move is dropped and never
    fired later. With no boundary to come (nothing enabled) the choice stays until the
    schedule is edited or the app restarts. A schedule never overrides someone who is
    steering the camera.
  - **Local clock failure:** if the system clock cannot provide a local UTC offset, the
    scheduler logs a single warning and skips the tick instead of guessing a time zone.
- **Preset resolution & capability gating.** Cameras without `capabilities.ptz.presets` are
  never offered the schedule editor in the More menu, and runtime dispatch also refuses to
  call `goto_preset` if the capability is absent. A 1-based preset number resolves to a
  provider `PresetId` by an exact token match in the camera's fetched presets (handles sparse
  numeric tokens such as `"1"` and `"3"`). There is no inference: a deleted numeric preset `"2"`
  never aliases onto `"3"`, a list position is never used, and a camera whose tokens are all
  opaque (no number in them) resolves nothing, so scheduled moves for it fail visibly instead of
  moving to a guessed preset. A `PresetId` is never invented.
  If the preset list is not cached yet, the runtime fetches the camera's real list first and
  verifies the number against it. A number that cannot be resolved, or a list that cannot be
  fetched, ends in `Msg::PresetScheduleFailed` and the camera is not moved.
- **Wiring and failure reporting.** A lightweight 5-second tokio ticker in `Runtime` posts
  `Msg::PresetScheduleTick(now)` (with an immediate anchor tick at start-up). The ticker is
  idle, with no message and no repaint, while no camera has an enabled schedule; saving the
  first enabled schedule re-anchors the scheduler so the idle period is never replayed. Due presets
  emit `Effect::ScheduledGotoPreset`, which reuses `Tiles::preset_device` and `Ptz::goto_preset`.
  Failures are logged at `warn` through `ptz_fallback::warn_failed` (no secrets, no serials,
  no raw device IDs) and appended to the Notification Centre as an unread entry. Notifications
  are coalesced per (device, entry): repeated failures of the same row update one unread entry
  instead of adding a new one every day.
- **Config tolerance and editor validation.** A malformed time in `[preset_schedules]` drops
  only that entry (with a warning); it never fails the whole config load. The editor rejects
  a preset number of 0 or above 255 instead of clamping, de-duplicates weekdays, and keeps the
  dialog open until the schedule is valid. A switched-off master flag is kept when all rows are
  deleted.
- **UI.** The camera tile's More menu exposes **Preset schedule** (`Lịch vị trí`) only when
  `ptz.presets` is supported, opening a floating modal (`Dialog::PresetSchedule`) kept thin
  over the unit-tested `ScheduleEditorState` view-model. Every string is in the typed EN + VI
  catalogue (`src/camdeck-app/src/i18n/`).

## Consequences

- **Schedules run only while Peeper is open** (no Windows Task Scheduler or background
  daemon). If the app is closed, nothing moves; times that pass in that period are not replayed
  on the next start. The user guide and the editor hint state this.
- Ticks are drained in `App::logic`, which eframe also calls while the window is hidden or
  minimised, so schedules keep running in that state. If the process is suspended (sleep), a
  boundary missed by more than 3 minutes is skipped cleanly on resume rather than causing a
  surprise move.
- No new crates or bridge protocol changes are required.

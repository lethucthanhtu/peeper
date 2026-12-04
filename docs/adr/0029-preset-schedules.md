# ADR-00XX: Scheduled PTZ presets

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
  - **DST spring-forward:** nonexistent local times in the skipped hour (detected via UTC
    offset increase exceeding elapsed UTC time) are skipped and logged; real local minutes
    after the jump fire normally.
  - **Same-minute collision:** when multiple enabled entries for one camera match the same
    `(day, HH:MM)`, the last-defined entry wins.
- **Preset resolution & capability gating.** Cameras without `capabilities.ptz.presets` are
  never offered the schedule editor in the More menu, and runtime dispatch also refuses to
  call `goto_preset` if the capability is absent. A 1-based preset number resolves to a
  provider `PresetId` by: (1) exact token match in the camera's fetched presets (handles
  sparse numeric tokens such as `"1"` and `"3"`), (2) 1-based positional index only when the
  camera's presets use non-numeric/opaque tokens (so a deleted numeric preset `"2"` never
  silently aliases onto `"3"`), or (3) decimal string fallback when presets are not yet
  cached or use numeric tokens without that number.
- **Wiring and failure reporting.** A lightweight 5-second tokio ticker in `Runtime` posts
  `Msg::PresetScheduleTick(now)` (with an immediate anchor tick at start-up). Due presets
  emit `Effect::ScheduledGotoPreset`, which reuses `Tiles::preset_device` and `Ptz::goto_preset`.
  Failures are logged at `warn` through `ptz_fallback::warn_failed` (no secrets, no serials,
  no raw device IDs) and appended to the Notification Centre as an unread entry.
- **UI.** The camera tile's More menu exposes **Preset schedule** (`Lịch vị trí`) only when
  `ptz.presets` is supported, opening a floating modal (`Dialog::PresetSchedule`) kept thin
  over the unit-tested `ScheduleEditorState` view-model. Every string is in the typed EN + VI
  catalogue (`src/camdeck-app/src/i18n/`).

## Consequences

- Schedules run only while Peeper is running (no Windows Task Scheduler or background daemon);
  the editor and user guide state this clearly.
- Minimised or idle windows still receive 5-second ticks on the tokio runtime; on Windows if
  the UI thread is suspended while minimised, a boundary missed by more than 3 minutes will be
  skipped cleanly on restore rather than causing a surprise move.
- No new crates or bridge protocol changes are required.

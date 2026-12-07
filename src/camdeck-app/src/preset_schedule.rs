//! Scheduled PTZ presets: pure scheduler, preset-number resolution and editor view-model.
//!
//! No `egui` and no I/O live here so every rule (startup, DST, clock jumps, sleep/resume,
//! same-minute collisions, editor validation) is unit-tested deterministically with a fake clock.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use camdeck_config::model::{CameraPresetSchedule, PresetScheduleEntry, ScheduleTime, Weekday};
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::sync::lock;
use camdeck_core::traits::Preset;
use time::{Date, OffsetDateTime, UtcOffset};

/// Maximum lateness (in seconds) still accepted as "on time" for a scheduled boundary.
///
/// Boundaries crossed more than this long ago (for example while the computer slept or after a
/// forward clock jump) are skipped and logged instead of firing a burst of moves.
pub const MAX_LATENESS_SECS: i64 = 180;

/// Maximum preset number accepted by the editor.
pub const MAX_PRESET_NUMBER: u16 = 255;

/// Synthetic [`camdeck_core::caps::EventKind::Other`] tag used for notification-centre
/// entries reported when a scheduled preset move fails.
pub const EVENT_KIND: &str = "preset_schedule";

/// Injectable local clock used by the preset scheduler.
pub trait Clock: Send + Sync {
    /// The current local time, or `None` when the local UTC offset cannot be determined.
    fn now_local(&self) -> Option<OffsetDateTime>;
}

/// Real wall-clock source using the OS local timezone.
///
/// It never falls back to UTC: with an unknown offset every schedule would silently shift by the
/// zone offset, so the reading is reported as unavailable and the tick is skipped instead.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_local(&self) -> Option<OffsetDateTime> {
        OffsetDateTime::now_local().ok()
    }
}

/// Reads `clock`, warning once per outage when the local time is unavailable.
///
/// `warned` is the caller's per-outage flag: set on the first failure, cleared on recovery.
pub fn read_clock(clock: &dyn Clock, warned: &mut bool) -> Option<OffsetDateTime> {
    let now = clock.now_local();
    match (now, *warned) {
        (None, false) => {
            tracing::warn!("local time zone offset unavailable; preset schedules paused");
            *warned = true;
        }
        (Some(_), true) => {
            tracing::info!("local time zone offset available again; preset schedules resumed");
            *warned = false;
        }
        _ => {}
    }
    now
}

/// Deterministic clock for unit and integration tests.
#[derive(Debug)]
pub struct FakeClock {
    now: Mutex<OffsetDateTime>,
    available: AtomicBool,
}

impl FakeClock {
    pub fn new(start: OffsetDateTime) -> Self {
        FakeClock {
            now: Mutex::new(start),
            available: AtomicBool::new(true),
        }
    }

    /// Simulates the OS failing to report the local UTC offset.
    pub fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::Release);
    }

    pub fn set(&self, at: OffsetDateTime) {
        *lock(&self.now) = at;
    }

    /// Advances the instant by `delta`, keeping the current UTC offset.
    pub fn advance(&self, delta: Duration) {
        let mut guard = lock(&self.now);
        *guard += time::Duration::seconds(delta.as_secs() as i64)
            + time::Duration::nanoseconds(i64::from(delta.subsec_nanos()));
    }

    /// Advances the UTC instant by `delta` and switches to `new_offset` (e.g. a DST transition).
    pub fn advance_with_offset(&self, delta: Duration, new_offset: UtcOffset) {
        let mut guard = lock(&self.now);
        let next_utc = *guard
            + time::Duration::seconds(delta.as_secs() as i64)
            + time::Duration::nanoseconds(i64::from(delta.subsec_nanos()));
        *guard = next_utc.to_offset(new_offset);
    }
}

impl Clock for FakeClock {
    fn now_local(&self) -> Option<OffsetDateTime> {
        self.available
            .load(Ordering::Acquire)
            .then(|| *lock(&self.now))
    }
}

/// One preset move that is due to fire now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuePreset {
    pub device: DeviceId,
    pub time: ScheduleTime,
    pub preset: u16,
}

/// Why a crossed schedule boundary was skipped instead of moving the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The user moved the camera by hand in the same tick: the manual choice wins and the move is
    /// dropped for good (it is not fired later). See "Manual PTZ hold" on [`PresetScheduler`].
    ManualHold,
    /// Crossed more than [`MAX_LATENESS_SECS`] ago (sleep/resume or forward clock jump).
    TooLate,
    /// Local wall-clock minute did not exist due to a DST spring-forward jump.
    DstSkipped,
    /// A later minute for the same camera was also due in the same tick.
    Superseded,
}

/// A crossed boundary that was intentionally skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkippedPreset {
    pub device: DeviceId,
    pub time: ScheduleTime,
    pub preset: u16,
    pub late_secs: i64,
    pub reason: SkipReason,
}

/// Output of one scheduler tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickOutcome {
    pub due: Vec<DuePreset>,
    pub skipped: Vec<SkippedPreset>,
}

/// Pure preset scheduler state.
///
/// Design rules:
/// - **No retroactive moves at startup:** the first tick only records `last_tick`.
/// - **Once per day per minute:** fired `(device, local_date, HH:MM)` keys are remembered so
///   DST fall-back or backward clock jumps never double-fire.
/// - **No bursts after sleep/resume:** boundaries older than [`MAX_LATENESS_SECS`] are skipped.
/// - **DST spring-forward:** nonexistent skipped local minutes are skipped while real minutes
///   after the jump fire normally.
/// - **Same-minute collision:** when several enabled entries for a camera share `(day, HH:MM)`,
///   the last-defined entry wins.
/// - **Manual PTZ hold:** when the user moves a camera by hand (UI, gamepad, MCP: anything but the
///   scheduler), that choice holds until the camera's **next scheduled transition** (the next
///   enabled entry boundary on a matching weekday, today, tomorrow, or the following week). The
///   scheduler only ever moves a camera at a boundary, so there is no timer and no "move back
///   after N minutes": nothing fires between the manual move and the next boundary, and that
///   boundary fires normally, which ends the hold and resumes the schedule.
///   - A manual move is timestamped by the next [`Self::tick`] (a few seconds). A boundary crossed
///     in that very tick is ambiguous (before or after the move) and the user may still be steering,
///     so it is dropped ([`SkipReason::ManualHold`]) and never fired later; the hold then lasts
///     until the boundary after it. A move that came due during the hold is therefore never fired
///     when the hold ends.
///   - A schedule with no boundary at all (disabled, or no live entries) never moves the camera,
///     so the manual choice stays until the schedule is edited or the app restarts. An edit needs
///     no special handling: the next boundary of the edited schedule ends the hold.
///   - Holds are per camera: a manual move on one camera never affects another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetScheduler {
    last_tick: Option<OffsetDateTime>,
    fired: HashSet<(DeviceId, Date, ScheduleTime)>,
    /// Cameras the user moved by hand since the previous tick; the next tick consumes them.
    manual_pending: HashSet<DeviceId>,
}

impl PresetScheduler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the current local time from `clock` and runs [`Self::tick`].
    pub fn tick_clock(
        &mut self,
        clock: &dyn Clock,
        schedules: &BTreeMap<String, CameraPresetSchedule>,
    ) -> TickOutcome {
        match clock.now_local() {
            Some(now) => self.tick(now, schedules),
            None => TickOutcome::default(),
        }
    }

    /// Drops remembered fired history and the pending manual move for a removed camera.
    pub fn forget(&mut self, device: &DeviceId) {
        self.fired.retain(|(d, _, _)| d != device);
        self.manual_pending.remove(device);
    }

    /// Forgets the time of the previous tick, so the next tick only anchors and fires nothing.
    ///
    /// Used when the ticker was idle because no schedule was enabled: the gap since the last tick
    /// must not be read as time that passed under a schedule that did not exist yet. A manual
    /// move from before the idle period is dropped with it.
    pub fn reanchor(&mut self) {
        self.last_tick = None;
        self.manual_pending.clear();
    }

    /// Records a manual PTZ move or preset goto by the user on `device` (UI, gamepad or MCP).
    ///
    /// The scheduler will not move that camera again before its next scheduled transition; see
    /// "Manual PTZ hold" on [`PresetScheduler`].
    pub fn note_manual(&mut self, device: &DeviceId) {
        self.manual_pending.insert(device.clone());
    }

    /// Advances the scheduler to `now` and returns every preset due to fire (plus any skipped).
    pub fn tick(
        &mut self,
        now: OffsetDateTime,
        schedules: &BTreeMap<String, CameraPresetSchedule>,
    ) -> TickOutcome {
        let now_utc = now.unix_timestamp();
        // Manual moves since the previous tick count as made at `now`: a boundary crossed in this
        // very tick is not fired (see `SkipReason::ManualHold`). Nothing is stored beyond it.
        let manual_now: HashSet<DeviceId> = std::mem::take(&mut self.manual_pending);
        let Some(prev) = self.last_tick else {
            self.last_tick = Some(now);
            return TickOutcome::default();
        };
        self.last_tick = Some(now);
        self.prune_fired(now.date());

        let mut outcome = TickOutcome::default();

        let prev_local = local_naive_secs(prev);
        let now_local = local_naive_secs(now);
        if now_local <= prev_local {
            // Same second, backward clock jump, or DST fall-back step.
            return outcome;
        }

        let prev_utc = prev.unix_timestamp();
        let prev_offset = i64::from(prev.offset().whole_seconds());
        let now_offset = i64::from(now.offset().whole_seconds());
        let utc_delta = now_utc - prev_utc;
        let offset_delta = now_offset - prev_offset;
        // The offset grew (DST spring-forward or a zone change east): `gap` is the local wall-clock
        // interval that never existed, derived from the actual offsets.
        let gap =
            (offset_delta > 0).then(|| spring_forward_gap(prev_local, utc_delta, offset_delta));
        let dates = candidate_dates(prev.date(), now.date());

        for (dev_str, sched) in schedules {
            if !sched.enabled || sched.entries.is_empty() {
                continue;
            }
            let device = DeviceId::new(dev_str.as_str());

            // Collect last-defined enabled preset per (date, HH:MM) in chronological order.
            let mut candidates: BTreeMap<(Date, ScheduleTime), u16> = BTreeMap::new();
            for &date in &dates {
                let wd = Weekday::from_time(date.weekday());
                for entry in &sched.entries {
                    if !entry.enabled || entry.preset == 0 || !entry.days.contains(&wd) {
                        continue;
                    }
                    candidates.insert((date, entry.time), entry.preset);
                }
            }

            let mut ready: Vec<(Date, ScheduleTime, u16, i64)> = Vec::new();
            for ((date, time), preset) in candidates {
                let Some(boundary) = boundary_naive_secs(date, time) else {
                    continue;
                };
                if boundary <= prev_local || boundary > now_local {
                    continue;
                }
                let late_secs = match gap {
                    Some((gap_start, gap_end)) => {
                        if boundary >= gap_start && boundary < gap_end {
                            outcome.skipped.push(SkippedPreset {
                                device: device.clone(),
                                time,
                                preset,
                                late_secs: now_local - boundary,
                                reason: SkipReason::DstSkipped,
                            });
                            continue;
                        }
                        // A real minute: measure its age on the real (UTC) timeline.
                        let offset = if boundary < gap_start {
                            prev_offset
                        } else {
                            now_offset
                        };
                        now_utc - (boundary - offset)
                    }
                    None => now_local - boundary,
                };
                if late_secs > MAX_LATENESS_SECS {
                    outcome.skipped.push(SkippedPreset {
                        device: device.clone(),
                        time,
                        preset,
                        late_secs,
                        reason: SkipReason::TooLate,
                    });
                    continue;
                }
                if self.fired.contains(&(device.clone(), date, time)) {
                    continue;
                }
                ready.push((date, time, preset, late_secs));
            }

            if let Some((last_date, last_time, last_preset, ready_late_secs)) = ready.pop() {
                for (date, time, preset, late_secs) in ready {
                    self.fired.insert((device.clone(), date, time));
                    outcome.skipped.push(SkippedPreset {
                        device: device.clone(),
                        time,
                        preset,
                        late_secs,
                        reason: SkipReason::Superseded,
                    });
                }
                self.fired.insert((device.clone(), last_date, last_time));
                if manual_now.contains(&device) {
                    outcome.skipped.push(SkippedPreset {
                        device,
                        time: last_time,
                        preset: last_preset,
                        late_secs: ready_late_secs,
                        reason: SkipReason::ManualHold,
                    });
                } else {
                    outcome.due.push(DuePreset {
                        device,
                        time: last_time,
                        preset: last_preset,
                    });
                }
            }
        }

        outcome
    }

    /// Keeps fired records only within ±1 day of `today` so memory stays bounded while still
    /// preventing double-fires across midnight or backward clock adjustments.
    fn prune_fired(&mut self, today: Date) {
        let min_keep = today.previous_day().unwrap_or(today);
        let max_keep = today.next_day().unwrap_or(today);
        self.fired
            .retain(|(_, d, _)| *d >= min_keep && *d <= max_keep);
    }
}

/// The nonexistent local interval `[start, end)` after the UTC offset grew by `offset_delta`
/// seconds somewhere inside a tick that ran from `prev_local` for `utc_delta` real seconds.
///
/// The exact transition instant is unknown, only that it fell inside the tick. Transitions land
/// on whole minutes, so among the whole local minutes the tick covers the roundest one (whole
/// hour, then half hour, quarter hour, 5 minutes, minute; the earliest on a tie) is taken as the
/// jump start. A normal 5 s tick has exactly one candidate, so the gap is exact for any gap
/// length (30, 45, 60 minutes...). After a long stall the choice can only mislabel a skipped
/// minute; a minute is never fired more than [`MAX_LATENESS_SECS`] after it really happened.
fn spring_forward_gap(prev_local: i64, utc_delta: i64, offset_delta: i64) -> (i64, i64) {
    let roundness = |m: i64| {
        [3600, 1800, 900, 300, 60]
            .into_iter()
            .position(|unit| m % unit == 0)
            .map_or(0, |i| 5 - i)
    };
    let first = (prev_local + 1 + 59).div_euclid(60) * 60;
    let start = (first..=prev_local + utc_delta)
        .step_by(60)
        .max_by_key(|&m| (roundness(m), std::cmp::Reverse(m)))
        // Not minute aligned: assume the jump happened at the end of the tick.
        .unwrap_or(prev_local + utc_delta);
    (start, start + offset_delta)
}

/// Resolves a 1-based preset number to a provider [`PresetId`] from the camera's real preset
/// list, or `None` when the camera has no preset with that number as its token. A scheduled move
/// never infers: a missing numeric preset `"2"` does not alias onto `"3"`, and a camera whose
/// tokens are all opaque (no number in them) resolves nothing rather than by list position.
pub fn resolve_preset_id(known: &[Preset], number: u16) -> Option<PresetId> {
    let decimal = number.to_string();
    known
        .iter()
        .find(|p| p.id.as_str() == decimal)
        .map(|p| p.id.clone())
}

fn local_naive_secs(dt: OffsetDateTime) -> i64 {
    dt.unix_timestamp() + i64::from(dt.offset().whole_seconds())
}

fn boundary_naive_secs(date: Date, time: ScheduleTime) -> Option<i64> {
    date.with_hms(time.hour, time.minute, 0)
        .ok()
        .map(|dt| dt.assume_utc().unix_timestamp())
}

/// Bounded set of local dates to inspect between `prev_date` and `now_date`.
fn candidate_dates(prev_date: Date, now_date: Date) -> Vec<Date> {
    let span = (now_date - prev_date).whole_days();
    if span <= 0 {
        return vec![now_date];
    }
    if span <= 7 {
        let mut out = Vec::with_capacity((span + 1) as usize);
        let mut cur = prev_date;
        loop {
            out.push(cur);
            if cur == now_date {
                break;
            }
            match cur.next_day() {
                Some(next) => cur = next,
                None => break,
            }
        }
        return out;
    }
    let mut out = vec![prev_date];
    if let Some(prev_now) = now_date.previous_day()
        && prev_now != prev_date
    {
        out.push(prev_now);
    }
    if now_date != prev_date {
        out.push(now_date);
    }
    out
}

/// Whether a preset number is one the cameras can address (1..=[`MAX_PRESET_NUMBER`]).
pub fn preset_number_in_range(preset: u16) -> bool {
    (1..=MAX_PRESET_NUMBER).contains(&preset)
}

/// Validates a schedule about to be saved and puts it in canonical form: every entry's days are
/// deduplicated and ordered Monday..Sunday. Returns `false` (leaving the schedule unsaved) when an
/// entry has a preset outside 1..=255 or no day at all.
pub fn normalize_schedule(schedule: &mut CameraPresetSchedule) -> bool {
    for entry in &mut schedule.entries {
        if !preset_number_in_range(entry.preset) {
            return false;
        }
        let days: Vec<Weekday> = Weekday::ALL
            .iter()
            .copied()
            .filter(|wd| entry.days.contains(wd))
            .collect();
        if days.is_empty() {
            return false;
        }
        entry.days = days;
    }
    true
}

/// One editable row in the preset schedule editor view-model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorRow {
    pub time_text: String,
    /// Mon..Sun in [`Weekday::ALL`] order.
    pub days: [bool; 7],
    pub preset: u16,
    pub enabled: bool,
}

impl EditorRow {
    pub fn from_entry(entry: &PresetScheduleEntry) -> Self {
        let mut days = [false; 7];
        for (i, wd) in Weekday::ALL.iter().enumerate() {
            days[i] = entry.days.contains(wd);
        }
        EditorRow {
            time_text: entry.time.to_string(),
            days,
            // Never clamp: an out-of-range value stays visible and blocks saving.
            preset: entry.preset,
            enabled: entry.enabled,
        }
    }

    pub fn new_default() -> Self {
        EditorRow {
            time_text: "07:00".to_owned(),
            days: [true; 7],
            preset: 1,
            enabled: true,
        }
    }

    pub fn parsed_time(&self) -> Option<ScheduleTime> {
        ScheduleTime::parse_input(&self.time_text)
    }

    pub fn has_any_day(&self) -> bool {
        self.days.iter().any(|&on| on)
    }

    pub fn preset_in_range(&self) -> bool {
        preset_number_in_range(self.preset)
    }

    pub fn is_valid(&self) -> bool {
        self.parsed_time().is_some() && self.preset_in_range() && self.has_any_day()
    }

    pub fn to_entry(&self) -> Option<PresetScheduleEntry> {
        let time = self.parsed_time()?;
        if !self.preset_in_range() || !self.has_any_day() {
            return None;
        }
        let days: Vec<Weekday> = Weekday::ALL
            .iter()
            .enumerate()
            .filter_map(|(i, &wd)| self.days[i].then_some(wd))
            .collect();
        Some(PresetScheduleEntry {
            time,
            days,
            preset: self.preset,
            enabled: self.enabled,
        })
    }
}

/// Which control in the preset schedule editor should receive keyboard focus next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    /// First interactive control on open: row 0's Time input, or "Add schedule" when empty.
    FirstControl,
    /// The Time input of the row at `usize`.
    RowTime(usize),
    /// The "Add schedule" button.
    AddButton,
}

/// Pure view-model for editing one camera's preset schedule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduleEditorState {
    pub device: Option<DeviceId>,
    pub enabled: bool,
    pub rows: Vec<EditorRow>,
    pub focus_target: Option<FocusTarget>,
    loaded_enabled: bool,
    loaded_rows: Vec<EditorRow>,
}

impl ScheduleEditorState {
    pub fn load(&mut self, device: DeviceId, schedule: &CameraPresetSchedule) {
        self.device = Some(device);
        self.enabled = schedule.enabled;
        self.rows = schedule.entries.iter().map(EditorRow::from_entry).collect();
        self.loaded_enabled = self.enabled;
        self.loaded_rows = self.rows.clone();
        self.focus_target = Some(FocusTarget::FirstControl);
    }

    pub fn clear(&mut self) {
        self.device = None;
        self.enabled = true;
        self.rows.clear();
        self.loaded_enabled = true;
        self.loaded_rows.clear();
        self.focus_target = None;
    }

    /// Whether the user has unsaved edits compared to the schedule that was loaded.
    pub fn is_dirty(&self) -> bool {
        self.device.is_some()
            && (self.enabled != self.loaded_enabled || self.rows != self.loaded_rows)
    }

    pub fn add_row(&mut self) {
        self.rows.push(EditorRow::new_default());
        self.focus_target = Some(FocusTarget::RowTime(self.rows.len() - 1));
    }

    pub fn remove_row(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
            self.focus_target = Some(if self.rows.is_empty() {
                FocusTarget::AddButton
            } else {
                FocusTarget::RowTime(index.min(self.rows.len() - 1))
            });
        }
    }

    pub fn toggle_day(&mut self, row: usize, day_index: usize) {
        if let Some(r) = self.rows.get_mut(row)
            && let Some(slot) = r.days.get_mut(day_index)
        {
            *slot = !*slot;
        }
    }

    pub fn can_save(&self) -> bool {
        self.rows.iter().all(EditorRow::is_valid)
    }

    pub fn to_schedule(&self) -> Option<CameraPresetSchedule> {
        let mut entries = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            entries.push(row.to_entry()?);
        }
        Some(CameraPresetSchedule {
            enabled: self.enabled,
            entries,
        })
    }
}

/// Minutes in a day: the width of the day strip.
pub const DAY_MINUTES: u16 = 24 * 60;

/// The weekday and the minute from midnight of a local time: where "now" is on the day strip.
pub fn day_and_minute(at: OffsetDateTime) -> (Weekday, u16) {
    (
        Weekday::from_time(at.weekday()),
        u16::from(at.hour()) * 60 + u16::from(at.minute()),
    )
}

/// The rows that will really run: enabled and valid. Editor order is kept.
fn live_rows(rows: &[EditorRow]) -> impl Iterator<Item = (usize, u16, &EditorRow)> {
    rows.iter().enumerate().filter_map(|(i, row)| {
        let time = row.parsed_time()?;
        (row.enabled && row.is_valid())
            .then(|| (i, u16::from(time.hour) * 60 + u16::from(time.minute), row))
    })
}

fn day_index(day: Weekday) -> usize {
    Weekday::ALL.iter().position(|&d| d == day).unwrap_or(0)
}

/// The preset that runs at each minute of `day`, the last defined row winning a tie like the
/// scheduler does.
fn runs_on(rows: &[EditorRow], day: Weekday) -> BTreeMap<u16, u16> {
    let at = day_index(day);
    let mut runs = BTreeMap::new();
    for (_, minute, row) in live_rows(rows) {
        if row.days[at] {
            runs.insert(minute, row.preset);
        }
    }
    runs
}

/// One stretch of the day strip: where the camera is parked from `start` to `end` (minutes from
/// midnight). `preset` is `None` before the first run of the day, when this schedule has not moved
/// the camera yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripSegment {
    pub start: u16,
    pub end: u16,
    pub preset: Option<u16>,
}

/// The day strip of `day`: contiguous segments that cover 00:00 to 24:00.
pub fn day_strip(rows: &[EditorRow], day: Weekday) -> Vec<StripSegment> {
    let runs: Vec<(u16, u16)> = runs_on(rows, day).into_iter().collect();
    let mut out = Vec::with_capacity(runs.len() + 1);
    let first = runs.first().map_or(DAY_MINUTES, |&(m, _)| m);
    if first > 0 {
        out.push(StripSegment {
            start: 0,
            end: first,
            preset: None,
        });
    }
    for (i, &(start, preset)) in runs.iter().enumerate() {
        let end = runs.get(i + 1).map_or(DAY_MINUTES, |&(m, _)| m);
        out.push(StripSegment {
            start,
            end,
            preset: Some(preset),
        });
    }
    out
}

/// The next run of a schedule: `days_ahead` days after today (0 is today, up to 7 for the same
/// weekday next week), at `time`, moving to `preset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextRun {
    pub days_ahead: u8,
    pub day: Weekday,
    pub time: ScheduleTime,
    pub preset: u16,
}

/// The next run after `now_minute` (minutes from midnight) on `today`, or `None` when the schedule
/// is off or nothing is left to run.
pub fn next_run(
    rows: &[EditorRow],
    enabled: bool,
    today: Weekday,
    now_minute: u16,
) -> Option<NextRun> {
    if !enabled {
        return None;
    }
    let start = day_index(today);
    for ahead in 0..=7_u8 {
        let day = Weekday::ALL[(start + usize::from(ahead)) % 7];
        let found = runs_on(rows, day)
            .into_iter()
            .find(|&(minute, _)| ahead > 0 || minute > now_minute);
        if let Some((minute, preset)) = found {
            return Some(NextRun {
                days_ahead: ahead,
                day,
                time: ScheduleTime::new((minute / 60) as u8, (minute % 60) as u8)?,
                preset,
            });
        }
    }
    None
}

/// For each row, the days on which a later enabled row at the same time takes over (the scheduler
/// lets the last defined entry win), or `None` when the row is not overridden. Disabled and invalid
/// rows neither override nor are flagged.
pub fn shadowed_days(rows: &[EditorRow]) -> Vec<Option<[bool; 7]>> {
    let live: Vec<(usize, u16, &EditorRow)> = live_rows(rows).collect();
    let mut out = vec![None; rows.len()];
    for &(i, minute, row) in &live {
        let mut shared = [false; 7];
        for &(j, other_minute, other) in &live {
            if j > i && other_minute == minute {
                for d in 0..7 {
                    shared[d] |= row.days[d] && other.days[d];
                }
            }
        }
        if shared.iter().any(|&on| on) {
            out[i] = Some(shared);
        }
    }
    out
}

/// How a set of days reads: all of them, one run of three or more in a row, or a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DaySpan {
    Every,
    Range(Weekday, Weekday),
    List(Vec<Weekday>),
}

/// Groups `days` (Monday first) for display.
pub fn day_span(days: &[bool; 7]) -> DaySpan {
    let on: Vec<usize> = (0..7).filter(|&d| days[d]).collect();
    if on.len() == 7 {
        return DaySpan::Every;
    }
    if on.len() >= 3
        && on
            .last()
            .zip(on.first())
            .is_some_and(|(l, f)| l - f + 1 == on.len())
    {
        return DaySpan::Range(Weekday::ALL[on[0]], Weekday::ALL[on[on.len() - 1]]);
    }
    DaySpan::List(on.into_iter().map(|d| Weekday::ALL[d]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn entry(hour: u8, minute: u8, preset: u16) -> PresetScheduleEntry {
        PresetScheduleEntry {
            time: ScheduleTime::new(hour, minute).unwrap(),
            days: Weekday::ALL.to_vec(),
            preset,
            enabled: true,
        }
    }

    fn schedules_for(
        id: &str,
        enabled: bool,
        entries: Vec<PresetScheduleEntry>,
    ) -> BTreeMap<String, CameraPresetSchedule> {
        let mut map = BTreeMap::new();
        map.insert(id.to_owned(), CameraPresetSchedule { enabled, entries });
        map
    }

    #[test]
    fn startup_does_not_fire_retroactively() {
        // 2026-12-04 is Friday.
        let clock = FakeClock::new(datetime!(2026-12-04 10:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(7, 0, 1), entry(10, 0, 2), entry(17, 0, 3)],
        );

        // First tick at 10:00:00 must not fire 07:00 OR 10:00.
        let out = sched.tick_clock(&clock, &cfg);
        assert!(
            out.due.is_empty(),
            "no retroactive move at startup: {out:?}"
        );
        assert!(out.skipped.is_empty());

        // Subsequent tick in the same minute must also not fire.
        clock.advance(Duration::from_secs(10));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty());
    }

    #[test]
    fn fires_once_per_day_at_boundary() {
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);

        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Cross 07:00:00.
        clock.advance(Duration::from_secs(6)); // 07:00:01
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(
            out.due,
            vec![DuePreset {
                device: DeviceId::lan("cam1"),
                time: ScheduleTime::new(7, 0).unwrap(),
                preset: 1,
            }]
        );

        // Staying in 07:00 does not fire again.
        clock.advance(Duration::from_secs(5));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Advance to 16:59:58, then cross 17:00:00.
        clock.set(datetime!(2026-12-04 16:59:58 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.advance(Duration::from_secs(5)); // 17:00:03
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(
            out.due,
            vec![DuePreset {
                device: DeviceId::lan("cam1"),
                time: ScheduleTime::new(17, 0).unwrap(),
                preset: 3,
            }]
        );

        // Next day at 07:00 fires again.
        clock.set(datetime!(2026-12-05 06:59:55 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.advance(Duration::from_secs(6)); // 07:00:01
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 1);
    }

    #[test]
    fn respects_days_of_week_and_enable_flags() {
        // 2026-12-04 is Friday, 2026-12-05 is Saturday.
        let mut fri_only = entry(7, 0, 1);
        fri_only.days = vec![Weekday::Fri];
        let mut disabled = entry(7, 5, 2);
        disabled.enabled = false;
        let mut sat_only = entry(7, 0, 4);
        sat_only.days = vec![Weekday::Sat];

        let cfg = schedules_for("lan:cam1", true, vec![fri_only, disabled, sat_only]);
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // Friday 07:00 -> fires preset 1 (not sat_only preset 4).
        clock.advance(Duration::from_secs(10));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 1);

        // Friday 07:05 -> disabled entry does not fire.
        clock.set(datetime!(2026-12-04 07:04:55 +07:00));
        sched.tick_clock(&clock, &cfg);
        clock.advance(Duration::from_secs(10));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Master enable = false disables everything on Saturday.
        let mut cfg_off = cfg.clone();
        cfg_off.get_mut("lan:cam1").unwrap().enabled = false;
        clock.set(datetime!(2026-12-05 06:59:55 +07:00));
        sched.tick_clock(&clock, &cfg_off);
        clock.advance(Duration::from_secs(10));
        assert!(sched.tick_clock(&clock, &cfg_off).due.is_empty());

        // Re-enable master before Saturday 07:00 (fresh clock tick): fires preset 4.
        let mut sched2 = PresetScheduler::new();
        clock.set(datetime!(2026-12-05 06:59:55 +07:00));
        sched2.tick_clock(&clock, &cfg);
        clock.advance(Duration::from_secs(10));
        let out = sched2.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 4);
    }

    #[test]
    fn same_minute_collision_last_defined_enabled_wins() {
        let mut disabled_last = entry(7, 0, 9);
        disabled_last.enabled = false;
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(7, 0, 1), entry(7, 0, 3), disabled_last],
        );
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        clock.advance(Duration::from_secs(10)); // 07:00:05
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(
            out.due,
            vec![DuePreset {
                device: DeviceId::lan("cam1"),
                time: ScheduleTime::new(7, 0).unwrap(),
                preset: 3,
            }]
        );
    }

    #[test]
    fn dst_fall_back_does_not_double_fire() {
        // US Eastern fall-back: 2026-11-01 01:59:59 -04:00 -> 01:00:00 -05:00.
        let cfg = schedules_for("lan:cam1", true, vec![entry(1, 30, 2)]);
        let clock = FakeClock::new(datetime!(2026-11-01 01:29:55 -04:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // First 01:30 (EDT) fires once.
        clock.advance(Duration::from_secs(10)); // 01:30:05 -04:00
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 2);

        // Reach 01:59:59 -04:00, then fall back 1h to 01:00:00 -05:00.
        clock.set(datetime!(2026-11-01 01:59:59 -04:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.advance_with_offset(
            Duration::from_secs(1),
            UtcOffset::from_hms(-5, 0, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-11-01 01:00:00 -05:00))
        );
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Second 01:30 (EST) must NOT double-fire.
        clock.set(datetime!(2026-11-01 01:29:55 -05:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.advance(Duration::from_secs(10)); // 01:30:05 -05:00
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
    }

    #[test]
    fn dst_spring_forward_skips_nonexistent_gap_and_fires_real_minute() {
        // US Eastern spring-forward: 2026-03-08 01:59:59 -05:00 -> 03:00:00 -04:00.
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(2, 30, 1), entry(2, 59, 2), entry(3, 0, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-03-08 01:59:59 -05:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        clock.advance_with_offset(
            Duration::from_secs(1),
            UtcOffset::from_hms(-4, 0, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-03-08 03:00:00 -04:00))
        );

        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(
            out.due,
            vec![DuePreset {
                device: DeviceId::lan("cam1"),
                time: ScheduleTime::new(3, 0).unwrap(),
                preset: 3,
            }]
        );
        assert_eq!(out.skipped.len(), 2);
        assert!(
            out.skipped
                .iter()
                .all(|s| s.reason == SkipReason::DstSkipped)
        );
    }

    #[test]
    fn dst_spring_forward_stalled_tick_still_skips_gap_and_measures_real_lateness() {
        // Stalled 150 s tick across spring-forward: 01:58:00 -05:00 -> 03:00:30 -04:00.
        // 01:59 was 90 s ago (real), 02:59 never existed (DstSkipped), 03:00 was 30 s ago (real).
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(1, 59, 1), entry(2, 59, 2), entry(3, 0, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-03-08 01:58:00 -05:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        clock.advance_with_offset(
            Duration::from_secs(150),
            UtcOffset::from_hms(-4, 0, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-03-08 03:00:30 -04:00))
        );

        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(
            out.due,
            vec![DuePreset {
                device: DeviceId::lan("cam1"),
                time: ScheduleTime::new(3, 0).unwrap(),
                preset: 3,
            }]
        );
        assert!(
            out.skipped
                .iter()
                .any(|s| s.preset == 2 && s.reason == SkipReason::DstSkipped),
            "02:59 must be DstSkipped: {:?}",
            out.skipped
        );
        assert!(
            out.skipped
                .iter()
                .any(|s| s.preset == 1 && s.reason == SkipReason::Superseded),
            "01:59 was real and superseded by 03:00: {:?}",
            out.skipped
        );

        // When only 01:59 and 02:59 are scheduled, 01:59 fires and 02:59 is DstSkipped.
        let cfg_before = schedules_for("lan:cam1", true, vec![entry(1, 59, 1), entry(2, 59, 2)]);
        let clock2 = FakeClock::new(datetime!(2026-03-08 01:58:00 -05:00));
        let mut sched2 = PresetScheduler::new();
        sched2.tick_clock(&clock2, &cfg_before);
        clock2.advance_with_offset(
            Duration::from_secs(150),
            UtcOffset::from_hms(-4, 0, 0).unwrap(),
        );
        let out2 = sched2.tick_clock(&clock2, &cfg_before);
        assert_eq!(out2.due.len(), 1);
        assert_eq!(out2.due[0].preset, 1);
        assert_eq!(out2.skipped.len(), 1);
        assert_eq!(out2.skipped[0].preset, 2);
        assert_eq!(out2.skipped[0].reason, SkipReason::DstSkipped);
    }

    #[test]
    fn dst_gap_of_60_minutes_with_regular_ticks() {
        // 01:59:57 -05:00 -> 03:00:02 -04:00 in one 5 s tick (the jump is at 02:00 local).
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(2, 0, 1), entry(2, 30, 2), entry(3, 0, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-03-08 01:59:57 -05:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        clock.advance_with_offset(
            Duration::from_secs(5),
            UtcOffset::from_hms(-4, 0, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-03-08 03:00:02 -04:00))
        );

        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 3);
        let mut skipped: Vec<_> = out.skipped.iter().map(|s| (s.preset, s.reason)).collect();
        skipped.sort_by_key(|(p, _)| *p);
        assert_eq!(
            skipped,
            vec![(1, SkipReason::DstSkipped), (2, SkipReason::DstSkipped)]
        );
    }

    #[test]
    fn dst_gap_of_45_minutes_is_computed_from_the_offsets() {
        // A 45-minute jump (02:00 -> 02:45) whose end is not on a 30-minute boundary.
        // 01:58:00 +05:00 stalls until 02:46:30 +05:45 (210 s later, the jump was at 02:00).
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(1, 59, 1), entry(2, 30, 2), entry(2, 45, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-06-01 01:58:00 +05:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        clock.advance_with_offset(
            Duration::from_secs(210),
            UtcOffset::from_hms(5, 45, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-06-01 02:46:30 +05:45))
        );

        let out = sched.tick_clock(&clock, &cfg);
        // 02:45 is real and 90 s old: it fires. 01:59 was real (150 s old) but is superseded.
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 3);
        let reason = |preset| {
            out.skipped
                .iter()
                .find(|s| s.preset == preset)
                .unwrap()
                .reason
        };
        assert_eq!(reason(1), SkipReason::Superseded);
        // 02:30 never existed.
        assert_eq!(reason(2), SkipReason::DstSkipped);
    }

    #[test]
    fn sleeping_across_a_dst_jump_never_bursts() {
        // Slept from 22:00 -05:00 to 08:30 -04:00 across the spring-forward night.
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(2, 30, 1), entry(7, 0, 2), entry(8, 0, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-03-07 22:00:00 -05:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        clock.advance_with_offset(
            Duration::from_secs(9 * 3600 + 30 * 60),
            UtcOffset::from_hms(-4, 0, 0).unwrap(),
        );
        assert_eq!(
            clock.now_local(),
            Some(datetime!(2026-03-08 08:30:00 -04:00))
        );

        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty(), "no burst after sleep: {out:?}");
        assert_eq!(out.skipped.len(), 3);
        assert!(
            out.skipped
                .iter()
                .all(|s| s.reason != SkipReason::Superseded)
        );
    }

    #[test]
    fn unavailable_local_offset_skips_ticks_instead_of_using_utc() {
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        let mut warned = false;
        assert!(read_clock(&clock, &mut warned).is_some());
        sched.tick_clock(&clock, &cfg);

        clock.set_available(false);
        clock.advance(Duration::from_secs(10)); // 07:00:05, offset unknown
        assert!(read_clock(&clock, &mut warned).is_none());
        assert!(warned, "the outage is flagged (and logged) once");
        assert!(read_clock(&clock, &mut warned).is_none());
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Recovery inside the lateness window still fires the crossed boundary exactly once.
        clock.set_available(true);
        assert!(read_clock(&clock, &mut warned).is_some());
        assert!(!warned, "the flag resets on recovery");
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1, "{out:?}");
    }

    #[test]
    fn backward_clock_jump_does_not_double_fire() {
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        clock.advance(Duration::from_secs(10)); // 07:00:05
        assert_eq!(sched.tick_clock(&clock, &cfg).due.len(), 1);

        // NTP/manual clock jump backward by 5 minutes.
        clock.set(datetime!(2026-12-04 06:55:05 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Passing 07:00 again must not double-fire.
        clock.set(datetime!(2026-12-04 06:59:55 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.advance(Duration::from_secs(10));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
    }

    #[test]
    fn sleep_resume_skips_late_entries_without_burst() {
        let cfg = schedules_for(
            "lan:cam1",
            true,
            vec![entry(7, 0, 1), entry(7, 15, 2), entry(7, 30, 3)],
        );
        let clock = FakeClock::new(datetime!(2026-12-04 06:55:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // Sleep until 07:40:00 (45 minutes later): all three missed by >= 10 min > 3 min.
        clock.set(datetime!(2026-12-04 07:40:00 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty(), "no burst after sleep/resume: {out:?}");
        assert_eq!(out.skipped.len(), 3);
        assert!(out.skipped.iter().all(|s| s.reason == SkipReason::TooLate));
    }

    #[test]
    fn a_clock_jump_of_more_than_a_week_never_replays_the_days_in_between() {
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let clock = FakeClock::new(datetime!(2026-12-04 06:55:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // Sixteen days forward, 30 s after that day's 07:00: only that day's move is still
        // within tolerance; the 07:00 of the start and the day before are stale.
        clock.set(datetime!(2026-12-20 07:00:30 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1, "{out:?}");
        assert_eq!(out.due[0].preset, 1);
        assert_eq!(out.skipped.len(), 2, "{out:?}");
        assert!(out.skipped.iter().all(|s| s.reason == SkipReason::TooLate));

        // Sixteen days back: a backward jump fires nothing and the fired set is not reused.
        clock.set(datetime!(2026-12-04 07:00:30 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty() && out.skipped.is_empty(), "{out:?}");
    }

    #[test]
    fn short_delay_within_tolerance_still_fires_and_supersedes_earlier_in_same_tick() {
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(7, 1, 2)]);
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:50 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // 2-minute UI stall crossing both 07:00 (110s late) and 07:01 (50s late):
        // 07:01 fires and 07:00 is superseded so the motor never gets conflicting commands.
        clock.set(datetime!(2026-12-04 07:01:50 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 2);
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(out.skipped[0].reason, SkipReason::Superseded);
        assert_eq!(out.skipped[0].preset, 1);
    }

    #[test]
    fn midnight_rollover_uses_new_day_weekday() {
        // Friday 23:59:55 -> Saturday 00:00:05.
        let mut sat = entry(0, 0, 4);
        sat.days = vec![Weekday::Sat];
        let mut fri = entry(0, 0, 2);
        fri.days = vec![Weekday::Fri];

        let cfg = schedules_for("lan:cam1", true, vec![fri, sat]);
        let clock = FakeClock::new(datetime!(2026-12-04 23:59:55 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        clock.advance(Duration::from_secs(10)); // Saturday 00:00:05
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due.len(), 1);
        assert_eq!(out.due[0].preset, 4);
    }

    fn skipped_reasons(out: &TickOutcome) -> Vec<SkipReason> {
        out.skipped.iter().map(|s| s.reason).collect()
    }

    fn two_cameras() -> BTreeMap<String, CameraPresetSchedule> {
        let mut cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        cfg.insert(
            "lan:cam2".to_owned(),
            CameraPresetSchedule {
                enabled: true,
                entries: vec![entry(7, 0, 2), entry(12, 0, 4)],
            },
        );
        cfg
    }

    fn due_at(cam: &str, hour: u8, minute: u8, preset: u16) -> DuePreset {
        DuePreset {
            device: DeviceId::lan(cam),
            time: ScheduleTime::new(hour, minute).unwrap(),
            preset,
        }
    }

    #[test]
    fn a_manual_move_holds_until_the_next_boundary_which_then_fires() {
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 07:00:30 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // The user picks a preset by hand at 07:10.
        clock.set(datetime!(2026-12-04 07:10:00 +07:00));
        sched.note_manual(&cam);
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Neither the old 5 minute mark nor hours later bring the camera back.
        for at in [
            datetime!(2026-12-04 07:15:10 +07:00),
            datetime!(2026-12-04 07:15:15 +07:00),
            datetime!(2026-12-04 12:00:00 +07:00),
            datetime!(2026-12-04 16:59:55 +07:00),
        ] {
            clock.set(at);
            let out = sched.tick_clock(&clock, &cfg);
            assert!(
                out.due.is_empty() && out.skipped.is_empty(),
                "{at}: {out:?}"
            );
        }

        // The next boundary ends the hold and fires itself.
        clock.set(datetime!(2026-12-04 17:00:03 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due, vec![due_at("cam1", 17, 0, 3)]);
        assert!(out.skipped.is_empty(), "{out:?}");

        // And the schedule is back to normal afterwards: tomorrow's 07:00 fires.
        clock.set(datetime!(2026-12-05 06:59:55 +07:00));
        sched.tick_clock(&clock, &cfg);
        clock.set(datetime!(2026-12-05 07:00:03 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 7, 0, 1)]
        );
    }

    #[test]
    fn a_boundary_crossed_in_the_tick_of_a_manual_move_is_dropped_and_never_fired_later() {
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // The user steers the camera just before the 07:00 boundary.
        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 07:00:01 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty(), "the manual choice wins: {out:?}");
        assert_eq!(skipped_reasons(&out), vec![SkipReason::ManualHold]);

        // Not when 5 minutes pass, not later; only 17:00 moves the camera.
        for at in [
            datetime!(2026-12-04 07:05:06 +07:00),
            datetime!(2026-12-04 07:07:00 +07:00),
            datetime!(2026-12-04 12:00:00 +07:00),
        ] {
            clock.set(at);
            let out = sched.tick_clock(&clock, &cfg);
            assert!(
                out.due.is_empty() && out.skipped.is_empty(),
                "{at}: {out:?}"
            );
        }
        clock.set(datetime!(2026-12-04 17:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 17, 0, 3)]
        );
    }

    #[test]
    fn a_new_manual_move_keeps_holding_until_the_boundary_after_it() {
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 07:30:00 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        for at in [
            datetime!(2026-12-04 07:31:00 +07:00),
            datetime!(2026-12-04 16:00:00 +07:00),
        ] {
            sched.note_manual(&cam);
            clock.set(at);
            assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        }
        clock.set(datetime!(2026-12-04 17:00:01 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 17, 0, 3)]
        );
    }

    #[test]
    fn a_manual_move_on_the_last_boundary_of_the_day_holds_over_midnight_to_the_next_day() {
        // Friday 2026-12-04, camera with a Friday 17:00 and a Saturday-only 06:00 row.
        let cam = DeviceId::lan("cam1");
        let mut fri = entry(17, 0, 3);
        fri.days = vec![Weekday::Fri];
        let mut sat = entry(6, 0, 5);
        sat.days = vec![Weekday::Sat];
        let cfg = schedules_for("lan:cam1", true, vec![fri, sat]);
        let clock = FakeClock::new(datetime!(2026-12-04 17:30:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 23:50:00 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // Midnight itself changes nothing...
        clock.set(datetime!(2026-12-04 23:59:58 +07:00));
        sched.tick_clock(&clock, &cfg);
        clock.set(datetime!(2026-12-05 00:00:03 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty() && out.skipped.is_empty(), "{out:?}");
        clock.set(datetime!(2026-12-05 05:00:00 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // ...the next day's row (Saturday 06:00) is the next transition and fires.
        clock.set(datetime!(2026-12-05 06:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 6, 0, 5)]
        );
    }

    #[test]
    fn a_hold_wraps_across_the_week_when_the_next_boundary_is_days_away() {
        // Only a Monday 08:00 row. Saturday 2026-12-05 manual move; Monday is 2026-12-07.
        let cam = DeviceId::lan("cam1");
        let mut mon = entry(8, 0, 2);
        mon.days = vec![Weekday::Mon];
        let cfg = schedules_for("lan:cam1", true, vec![mon]);
        let clock = FakeClock::new(datetime!(2026-12-05 10:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-05 10:00:05 +07:00));
        sched.tick_clock(&clock, &cfg);
        for at in [
            datetime!(2026-12-06 08:00:02 +07:00),
            datetime!(2026-12-07 07:59:58 +07:00),
        ] {
            clock.set(at);
            let out = sched.tick_clock(&clock, &cfg);
            assert!(
                out.due.is_empty() && out.skipped.is_empty(),
                "{at}: {out:?}"
            );
        }
        clock.set(datetime!(2026-12-07 08:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 8, 0, 2)]
        );
    }

    #[test]
    fn a_camera_with_one_all_day_slot_stays_where_the_user_put_it() {
        // One 00:00 row every day is the whole schedule: the next transition is tomorrow's 00:00.
        let cam = DeviceId::lan("cam1");
        let cfg = schedules_for("lan:cam1", true, vec![entry(0, 0, 1)]);
        let clock = FakeClock::new(datetime!(2026-12-04 09:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 09:00:05 +07:00));
        sched.tick_clock(&clock, &cfg);

        // Nothing brings it back during the day, however long the app runs.
        for at in [
            datetime!(2026-12-04 09:05:10 +07:00),
            datetime!(2026-12-04 15:00:00 +07:00),
            datetime!(2026-12-04 23:59:50 +07:00),
        ] {
            clock.set(at);
            let out = sched.tick_clock(&clock, &cfg);
            assert!(
                out.due.is_empty() && out.skipped.is_empty(),
                "{at}: {out:?}"
            );
        }
        // The day's own boundary ends the hold.
        clock.set(datetime!(2026-12-05 00:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 0, 0, 1)]
        );
    }

    #[test]
    fn a_schedule_without_any_boundary_never_moves_the_camera_after_a_manual_move() {
        // No future transition at all (every row disabled): the manual choice lasts.
        let cam = DeviceId::lan("cam1");
        let mut off_row = entry(7, 0, 1);
        off_row.enabled = false;
        let cfg = schedules_for("lan:cam1", true, vec![off_row]);
        let clock = FakeClock::new(datetime!(2026-12-04 09:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        for at in [
            datetime!(2026-12-04 09:00:05 +07:00),
            datetime!(2026-12-05 07:00:02 +07:00),
            datetime!(2026-12-12 07:00:02 +07:00),
        ] {
            clock.set(at);
            let out = sched.tick_clock(&clock, &cfg);
            assert!(
                out.due.is_empty() && out.skipped.is_empty(),
                "{at}: {out:?}"
            );
        }
    }

    #[test]
    fn a_schedule_edit_that_adds_a_boundary_ends_the_hold_at_that_boundary() {
        let cam = DeviceId::lan("cam1");
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        let clock = FakeClock::new(datetime!(2026-12-04 08:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 08:00:05 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());

        // The user edits the schedule: a new 09:00 row replaces the 17:00 one. The edited
        // schedule is what counts, so 09:00 (not the old 17:00) is the next transition.
        let edited = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(9, 0, 4)]);
        clock.set(datetime!(2026-12-04 08:59:58 +07:00));
        assert!(sched.tick_clock(&clock, &edited).due.is_empty());
        clock.set(datetime!(2026-12-04 09:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &edited).due,
            vec![due_at("cam1", 9, 0, 4)]
        );
    }

    #[test]
    fn a_schedule_edit_does_not_leave_a_stale_hold_behind() {
        // Hold, then an edit, then the same 07:00 row comes back tomorrow: it fires normally.
        let cam = DeviceId::lan("cam1");
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let clock = FakeClock::new(datetime!(2026-12-04 08:00:00 +07:00));
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 08:00:05 +07:00));
        sched.tick_clock(&clock, &cfg);
        let edited = schedules_for("lan:cam1", true, vec![entry(7, 0, 2)]);
        clock.set(datetime!(2026-12-05 06:59:58 +07:00));
        assert!(sched.tick_clock(&clock, &edited).due.is_empty());
        clock.set(datetime!(2026-12-05 07:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &edited).due,
            vec![due_at("cam1", 7, 0, 2)]
        );
    }

    #[test]
    fn manual_ptz_on_one_camera_does_not_hold_another() {
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let cfg = two_cameras();
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);

        // cam1 is moved by hand; its 07:00 is dropped but cam2's fires.
        sched.note_manual(&DeviceId::lan("cam1"));
        clock.set(datetime!(2026-12-04 07:00:01 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due, vec![due_at("cam2", 7, 0, 2)]);
        assert_eq!(skipped_reasons(&out), vec![SkipReason::ManualHold]);

        // 12:00 belongs to cam2 and is not held back by cam1's hold; cam1 stays put until 17:00.
        clock.set(datetime!(2026-12-04 11:59:55 +07:00));
        sched.tick_clock(&clock, &cfg);
        clock.set(datetime!(2026-12-04 12:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam2", 12, 0, 4)]
        );
        clock.set(datetime!(2026-12-04 17:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 17, 0, 3)]
        );
    }

    #[test]
    fn the_hold_of_each_camera_ends_at_its_own_next_boundary() {
        let clock = FakeClock::new(datetime!(2026-12-04 08:00:00 +07:00));
        let cfg = two_cameras();
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&DeviceId::lan("cam1"));
        sched.note_manual(&DeviceId::lan("cam2"));
        clock.set(datetime!(2026-12-04 08:00:05 +07:00));
        sched.tick_clock(&clock, &cfg);

        // cam2's next boundary is 12:00, cam1's is 17:00.
        clock.set(datetime!(2026-12-04 11:59:58 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.set(datetime!(2026-12-04 12:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam2", 12, 0, 4)]
        );
        clock.set(datetime!(2026-12-04 16:59:58 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.set(datetime!(2026-12-04 17:00:02 +07:00));
        assert_eq!(
            sched.tick_clock(&clock, &cfg).due,
            vec![due_at("cam1", 17, 0, 3)]
        );
    }

    #[test]
    fn a_missed_boundary_after_sleep_during_a_hold_is_not_fired_on_wake() {
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 08:00:00 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1), entry(17, 0, 3)]);
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        clock.set(datetime!(2026-12-04 08:00:05 +07:00));
        sched.tick_clock(&clock, &cfg);

        // Asleep over 17:00, awake at 18:00: the boundary is far too late (existing rule).
        clock.set(datetime!(2026-12-04 18:00:00 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert!(out.due.is_empty(), "{out:?}");
        assert_eq!(skipped_reasons(&out), vec![SkipReason::TooLate]);
    }

    #[test]
    fn a_manual_move_before_the_first_tick_ends_at_the_next_boundary() {
        // The move happened before the scheduler anchored (the tick only records it); the next
        // boundary after it is a normal transition and fires.
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let mut sched = PresetScheduler::new();
        sched.note_manual(&cam);
        sched.tick_clock(&clock, &cfg);

        clock.set(datetime!(2026-12-04 07:00:01 +07:00));
        let out = sched.tick_clock(&clock, &cfg);
        assert_eq!(out.due, vec![due_at("cam1", 7, 0, 1)]);
    }
    #[test]
    fn forget_and_reanchor_drop_a_pending_manual_move() {
        let cam = DeviceId::lan("cam1");
        let clock = FakeClock::new(datetime!(2026-12-04 06:59:55 +07:00));
        let cfg = schedules_for("lan:cam1", true, vec![entry(7, 0, 1)]);
        let mut sched = PresetScheduler::new();
        sched.tick_clock(&clock, &cfg);
        sched.note_manual(&cam);
        sched.forget(&cam);
        clock.set(datetime!(2026-12-04 07:00:01 +07:00));
        assert_eq!(sched.tick_clock(&clock, &cfg).due.len(), 1);

        sched.note_manual(&cam);
        sched.reanchor();
        clock.set(datetime!(2026-12-05 06:59:55 +07:00));
        assert!(sched.tick_clock(&clock, &cfg).due.is_empty());
        clock.set(datetime!(2026-12-05 07:00:02 +07:00));
        assert_eq!(sched.tick_clock(&clock, &cfg).due.len(), 1);
    }
    #[test]
    fn resolve_preset_id_matches_only_an_exact_token_and_never_infers() {
        let numeric = vec![
            Preset {
                id: PresetId::new("1"),
                name: "Gate".into(),
                position: None,
            },
            Preset {
                id: PresetId::new("3"),
                name: "Yard".into(),
                position: None,
            },
        ];
        assert_eq!(resolve_preset_id(&numeric, 3), Some(PresetId::new("3")));
        assert_eq!(resolve_preset_id(&numeric, 1), Some(PresetId::new("1")));
        // Missing numeric preset #2 must NOT alias onto positional index 1 ("3") nor be guessed.
        assert_eq!(resolve_preset_id(&numeric, 2), None);

        let opaque = vec![
            Preset {
                id: PresetId::new("home-tok"),
                name: "Home".into(),
                position: None,
            },
            Preset {
                id: PresetId::new("drive-tok"),
                name: "Driveway".into(),
                position: None,
            },
        ];
        // Opaque tokens carry no number: a list position is inference, so nothing resolves.
        assert_eq!(resolve_preset_id(&opaque, 1), None);
        assert_eq!(resolve_preset_id(&opaque, 2), None);
        assert_eq!(resolve_preset_id(&opaque, 3), None);
        // A token that is exactly the number still matches, mixed with opaque ones.
        let mixed = vec![
            Preset {
                id: PresetId::new("home-tok"),
                name: "Home".into(),
                position: None,
            },
            Preset {
                id: PresetId::new("2"),
                name: "Two".into(),
                position: None,
            },
        ];
        assert_eq!(resolve_preset_id(&mixed, 2), Some(PresetId::new("2")));
        assert_eq!(resolve_preset_id(&mixed, 1), None);

        assert_eq!(resolve_preset_id(&[], 5), None);
    }

    #[test]
    fn editor_view_model_add_remove_validate_and_convert() {
        let mut ed = ScheduleEditorState::default();
        ed.load(DeviceId::lan("cam1"), &CameraPresetSchedule::default());
        assert!(ed.enabled);
        assert!(ed.rows.is_empty());
        assert!(ed.can_save());

        ed.add_row();
        assert_eq!(ed.rows.len(), 1);
        assert!(ed.can_save());

        // Invalid time blocks save.
        ed.rows[0].time_text = "99:00".into();
        assert!(!ed.can_save());
        assert!(ed.to_schedule().is_none());

        // Relaxed single-digit hour is normalized to HH:MM.
        ed.rows[0].time_text = "7:05".into();
        ed.rows[0].preset = 3;
        assert!(ed.can_save());
        let saved = ed.to_schedule().unwrap();
        assert_eq!(saved.entries.len(), 1);
        assert_eq!(saved.entries[0].time, ScheduleTime::new(7, 5).unwrap());
        assert_eq!(saved.entries[0].preset, 3);
        assert_eq!(saved.entries[0].days, Weekday::ALL.to_vec());

        // Clearing all days blocks save.
        for d in 0..7 {
            ed.toggle_day(0, d);
        }
        assert!(!ed.can_save());
        ed.toggle_day(0, 0); // Monday back on
        assert!(ed.can_save());
        let saved = ed.to_schedule().unwrap();
        assert_eq!(saved.entries[0].days, vec![Weekday::Mon]);

        // Removing the row returns to an empty valid schedule.
        ed.remove_row(0);
        assert!(ed.rows.is_empty());
        assert!(ed.can_save());
        assert!(ed.to_schedule().unwrap().entries.is_empty());
    }

    #[test]
    fn loading_an_out_of_range_preset_keeps_it_visible_and_blocks_saving() {
        let mut ed = ScheduleEditorState::default();
        let sched = CameraPresetSchedule {
            enabled: true,
            entries: vec![entry(7, 0, 300), entry(8, 0, 0)],
        };
        ed.load(DeviceId::lan("cam1"), &sched);
        assert_eq!(ed.rows[0].preset, 300);
        assert_eq!(ed.rows[1].preset, 0);
        assert!(!ed.rows[0].preset_in_range());
        assert!(!ed.can_save());
        assert!(ed.to_schedule().is_none());
        ed.rows[0].preset = 255;
        ed.rows[1].preset = 1;
        assert!(ed.can_save());
    }

    #[test]
    fn normalize_dedupes_and_orders_days_and_rejects_bad_entries() {
        let mut ok = CameraPresetSchedule {
            enabled: true,
            entries: vec![PresetScheduleEntry {
                time: ScheduleTime::new(7, 0).unwrap(),
                days: vec![Weekday::Fri, Weekday::Mon, Weekday::Fri],
                preset: 2,
                enabled: true,
            }],
        };
        assert!(normalize_schedule(&mut ok));
        assert_eq!(ok.entries[0].days, vec![Weekday::Mon, Weekday::Fri]);

        for bad in [0u16, 256] {
            let mut s = CameraPresetSchedule {
                enabled: true,
                entries: vec![entry(7, 0, bad)],
            };
            assert!(!normalize_schedule(&mut s), "preset {bad}");
        }
        let mut no_days = CameraPresetSchedule {
            enabled: true,
            entries: vec![PresetScheduleEntry {
                days: Vec::new(),
                ..entry(7, 0, 1)
            }],
        };
        assert!(!normalize_schedule(&mut no_days));
    }

    fn row(time: &str, preset: u16, days: [bool; 7]) -> EditorRow {
        EditorRow {
            time_text: time.to_owned(),
            days,
            preset,
            enabled: true,
        }
    }

    const WEEKDAYS: [bool; 7] = [true, true, true, true, true, false, false];
    const WEEKEND: [bool; 7] = [false, false, false, false, false, true, true];

    #[test]
    fn the_day_strip_covers_the_whole_day_and_the_last_row_wins_a_tie() {
        let rows = vec![
            row("07:00", 1, [true; 7]),
            row("12:30", 2, WEEKDAYS),
            row("07:00", 9, [true; 7]),
            row("18:00", 3, WEEKEND),
        ];
        let mon = day_strip(&rows, Weekday::Mon);
        assert_eq!(
            mon,
            vec![
                StripSegment {
                    start: 0,
                    end: 420,
                    preset: None
                },
                StripSegment {
                    start: 420,
                    end: 750,
                    preset: Some(9)
                },
                StripSegment {
                    start: 750,
                    end: DAY_MINUTES,
                    preset: Some(2)
                },
            ]
        );
        let sat = day_strip(&rows, Weekday::Sat);
        assert_eq!(sat.last().unwrap().preset, Some(3));
        assert_eq!(sat.last().unwrap().end, DAY_MINUTES);
        for seg in [&mon, &sat] {
            assert_eq!(seg.first().unwrap().start, 0);
            assert!(seg.windows(2).all(|w| w[0].end == w[1].start));
        }
    }

    #[test]
    fn the_day_strip_skips_off_invalid_and_other_day_rows() {
        let mut off = row("08:00", 4, [true; 7]);
        off.enabled = false;
        let rows = vec![off, row("nope", 5, [true; 7]), row("09:00", 0, [true; 7])];
        assert_eq!(
            day_strip(&rows, Weekday::Tue),
            vec![StripSegment {
                start: 0,
                end: DAY_MINUTES,
                preset: None
            }]
        );
        assert_eq!(day_strip(&[], Weekday::Tue).len(), 1);
    }

    #[test]
    fn the_next_run_is_today_tomorrow_or_a_week_on() {
        let rows = vec![row("17:00", 3, WEEKDAYS), row("07:00", 1, WEEKDAYS)];
        let t = |h, m| ScheduleTime::new(h, m).unwrap();
        // Monday 10:00: 17:00 today.
        let n = next_run(&rows, true, Weekday::Mon, 600).unwrap();
        assert_eq!(
            (n.days_ahead, n.day, n.time, n.preset),
            (0, Weekday::Mon, t(17, 0), 3)
        );
        // Monday 17:00 sharp is already running: tomorrow 07:00.
        let n = next_run(&rows, true, Weekday::Mon, 1020).unwrap();
        assert_eq!(
            (n.days_ahead, n.day, n.time, n.preset),
            (1, Weekday::Tue, t(7, 0), 1)
        );
        // Friday evening skips the weekend to Monday.
        let n = next_run(&rows, true, Weekday::Fri, 1100).unwrap();
        assert_eq!((n.days_ahead, n.day), (3, Weekday::Mon));
        // A single weekly run that has passed comes back in seven days.
        let weekly = vec![row(
            "06:00",
            2,
            [false, false, true, false, false, false, false],
        )];
        let n = next_run(&weekly, true, Weekday::Wed, 700).unwrap();
        assert_eq!((n.days_ahead, n.day), (7, Weekday::Wed));
    }

    #[test]
    fn no_next_run_when_off_or_nothing_is_live() {
        let rows = vec![row("17:00", 3, WEEKDAYS)];
        assert_eq!(next_run(&rows, false, Weekday::Mon, 0), None);
        assert_eq!(next_run(&[], true, Weekday::Mon, 0), None);
        let mut off = row("17:00", 3, WEEKDAYS);
        off.enabled = false;
        assert_eq!(next_run(&[off], true, Weekday::Mon, 0), None);
    }

    #[test]
    fn a_later_row_at_the_same_time_overrides_the_earlier_one() {
        let rows = vec![
            row("07:00", 1, [true; 7]),
            row("07:00", 2, WEEKDAYS),
            row("08:00", 3, [true; 7]),
        ];
        let shadowed = shadowed_days(&rows);
        assert_eq!(
            shadowed[0],
            Some(WEEKDAYS),
            "overridden Monday to Friday only"
        );
        assert_eq!(shadowed[1], None, "the last row is never overridden");
        assert_eq!(shadowed[2], None, "another time is no conflict");
    }

    #[test]
    fn disjoint_days_off_rows_and_bad_rows_do_not_conflict() {
        let mut off = row("07:00", 2, [true; 7]);
        off.enabled = false;
        let rows = vec![
            row("07:00", 1, WEEKDAYS),
            row("07:00", 2, WEEKEND),
            off,
            row("07:00", 0, [true; 7]),
        ];
        assert!(shadowed_days(&rows).iter().all(Option::is_none));
    }

    #[test]
    fn editor_entries_round_trip_into_the_same_shadow_rule() {
        // Rows loaded from saved entries: the later one wins, as same_minute_collision_last_defined_enabled_wins
        // shows for the scheduler itself.
        let early = entry(7, 0, 1);
        let late = entry(7, 0, 3);
        let rows = vec![EditorRow::from_entry(&early), EditorRow::from_entry(&late)];
        assert_eq!(shadowed_days(&rows)[0], Some([true; 7]));
        assert_eq!(day_strip(&rows, Weekday::Mon)[1].preset, Some(3));
    }

    #[test]
    fn now_maps_onto_the_day_strip() {
        // 2026-12-04 is a Friday.
        assert_eq!(
            day_and_minute(datetime!(2026-12-04 10:05:59 +07:00)),
            (Weekday::Fri, 605)
        );
        assert_eq!(
            day_and_minute(datetime!(2026-12-06 00:00:00 +07:00)),
            (Weekday::Sun, 0)
        );
        assert_eq!(
            day_and_minute(datetime!(2026-12-07 23:59:00 +07:00)),
            (Weekday::Mon, DAY_MINUTES - 1)
        );
    }

    #[test]
    fn days_group_for_display() {
        assert_eq!(day_span(&[true; 7]), DaySpan::Every);
        assert_eq!(
            day_span(&WEEKDAYS),
            DaySpan::Range(Weekday::Mon, Weekday::Fri)
        );
        assert_eq!(
            day_span(&[false, true, true, true, false, false, false]),
            DaySpan::Range(Weekday::Tue, Weekday::Thu)
        );
        assert_eq!(
            day_span(&WEEKEND),
            DaySpan::List(vec![Weekday::Sat, Weekday::Sun])
        );
        assert_eq!(
            day_span(&[true, false, true, true, false, false, false]),
            DaySpan::List(vec![Weekday::Mon, Weekday::Wed, Weekday::Thu])
        );
        assert_eq!(day_span(&[false; 7]), DaySpan::List(vec![]));
    }
}

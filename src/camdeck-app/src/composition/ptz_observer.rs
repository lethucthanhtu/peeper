//! Polls where each live PTZ camera points, so a move made outside Peeper (the vendor app,
//! a remote, a scheduler on the camera) updates the active preset and its detection area
//! (`docs/research/device-bugs-2026-12.md`, item 1).
//!
//! The policy is pure ([`Cadence`], [`eligible`]); the loop ([`run`]) only sleeps, reads and
//! forwards. Only `position()` is ever called: this module never moves a camera.
//!
//! [`PtzObservers`] is the registry: [`PtzObservers::sync`] runs after every dispatch and
//! starts, feeds or aborts one task per camera, so a task never outlives its tile.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::Error;
use camdeck_core::ids::{DeviceId, PresetId};
use camdeck_core::sync::lock;
use camdeck_core::traits::{Preset, PtzPosition};
use camdeck_media::session::StateKind;
use tokio::sync::Notify;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use super::runtime::Runtime;
use super::tiles::TileDevice;
use crate::ptz_observe::{Stabilizer, resolve_preset};
use crate::state::{AppState, Msg, OWN_MOVE_WINDOW, PtzObservation};

/// Poll period while nothing recently moved the camera. A vendor-app move is only noticed at
/// the next poll, so this bounds how late the detection area can follow it.
const IDLE_POLL: Duration = Duration::from_secs(5);
/// Poll period just after Peeper's own move, while the camera is still travelling, and while a
/// read shows the camera moving or a new preset is not confirmed yet: the area follows the
/// arrival within about two of these.
const MOVE_POLL: Duration = Duration::from_secs(1);
/// How long after Peeper's own move [`MOVE_POLL`] applies and reads other than the goto
/// target count as travel. The same window as the reducer's, so both sides agree.
const MOVE_WINDOW: Duration = OWN_MOVE_WINDOW;
/// Waits after consecutive failed reads; the last one repeats.
const BACKOFF: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(300),
];

/// Where a camera's position is read from.
pub(super) trait PositionSource: Send + Sync + 'static {
    fn position(&self) -> impl Future<Output = Result<PtzPosition, Error>> + Send;
}

impl PositionSource for TileDevice {
    async fn position(&self) -> Result<PtzPosition, Error> {
        let dev = self.get().await?;
        let ptz = dev.ptz().ok_or(Error::NotSupported {
            capability: CapabilityKind::Ptz,
        })?;
        ptz.position().await
    }
}

/// How long to wait before the next read, and when to stop reading for good.
#[derive(Debug, Default)]
struct Cadence {
    failures: usize,
    /// The camera cannot report a position, or refuses the account: retrying is pointless.
    stopped: bool,
}

impl Cadence {
    fn record(&mut self, read: &Result<PtzPosition, Error>) {
        match read {
            Ok(_) => self.failures = 0,
            Err(Error::NotSupported { .. } | Error::Auth { .. }) => self.stopped = true,
            Err(_) => self.failures += 1,
        }
    }

    /// Peeper moved the camera: the read-error back-off is over, poll at the fast cadence.
    fn note_own_move(&mut self) {
        self.failures = 0;
    }

    /// `None` once the camera cannot report a position or refuses the account; `since_move` is the time since
    /// Peeper's own last move, if any.
    fn next_delay(&self, since_move: Option<Duration>, hurry: bool) -> Option<Duration> {
        if self.stopped {
            return None;
        }
        if self.failures > 0 {
            return Some(BACKOFF[(self.failures - 1).min(BACKOFF.len() - 1)]);
        }
        if hurry {
            return Some(MOVE_POLL);
        }
        Some(match since_move {
            Some(age) if age < MOVE_WINDOW => MOVE_POLL,
            _ => IDLE_POLL,
        })
    }
}

/// What the running task shares with [`PtzObservers`].
#[derive(Default)]
struct Controls {
    presets: Mutex<Vec<Preset>>,
    /// The preset Peeper last sent the camera to, if any.
    target: Mutex<Option<PresetId>>,
    last_move: Mutex<Option<Instant>>,
    /// Counts own moves, so a read that began before one can be told from one that began after.
    move_generation: AtomicU64,
    wake: Notify,
    gave_up: AtomicBool,
}

impl Controls {
    /// Peeper moved the camera: restart the wait, with the fast cadence and a fresh streak.
    fn note_move(&self) {
        *lock(&self.last_move) = Some(Instant::now());
        self.move_generation.fetch_add(1, Ordering::AcqRel);
        self.wake.notify_one();
    }

    fn move_generation(&self) -> u64 {
        self.move_generation.load(Ordering::Acquire)
    }

    fn since_move(&self) -> Option<Duration> {
        lock(&self.last_move).map(|at| at.elapsed())
    }

    fn set_presets(&self, list: &[Preset]) {
        let mut presets = lock(&self.presets);
        if presets.as_slice() != list {
            *presets = list.to_vec();
        }
    }

    fn set_target(&self, preset: Option<&PresetId>) {
        let mut target = lock(&self.target);
        if target.as_ref() != preset {
            *target = preset.cloned();
        }
    }

    fn gave_up(&self) -> bool {
        self.gave_up.load(Ordering::Acquire)
    }
}

/// Reads the position until the task is aborted or the camera cannot report one.
///
/// `on_active(true)` follows the first successful read and `on_active(false)` giving up, so
/// the reducer knows whether a lost preset can be found again by polling.
async fn run<S: PositionSource>(
    source: Arc<S>,
    ctl: Arc<Controls>,
    emit: impl Fn(PtzObservation, f32) + Send + 'static,
    on_active: impl Fn(bool) + Send + 'static,
) {
    let mut cadence = Cadence::default();
    let mut stabilizer = Stabilizer::default();
    let mut reported = false;
    // The last position read and whether the next read should come soon: the camera moved
    // between reads, or the observation is not confirmed by a second equal read yet.
    let mut last_position: Option<PtzPosition> = None;
    let mut hurry = false;
    let mut fast_polls = 0_u32;
    // The move generation whose goto target was seen stable: the trip is over, and any later
    // read is a real position again, even inside the move window.
    let mut arrived: Option<u64> = None;
    loop {
        let generation = ctl.move_generation();
        let read = source.position().await;
        if ctl.move_generation() != generation {
            // Peeper moved the camera while this read was in flight: it may report the position
            // from before the move, and must not overwrite the destination.
            stabilizer.reset();
            hurry = false;
        } else {
            cadence.record(&read);
            if let Ok(position) = read {
                hurry = last_position.is_some_and(|before| position_changed(before, position));
                last_position = Some(position);
                if !reported {
                    reported = true;
                    on_active(true);
                }
                let target = lock(&ctl.target).clone();
                let mut observed = resolve_preset(position, &lock(&ctl.presets));
                // While the camera travels after our own move, it is between presets or still
                // on the one it left: only the goto target says anything until it is reached.
                let travelling = arrived != Some(generation)
                    && ctl.since_move().is_some_and(|age| age < MOVE_WINDOW);
                if travelling && off_target(&observed, target.as_ref()) {
                    observed = PtzObservation::Unknown;
                }
                let unknown = observed == PtzObservation::Unknown;
                match stabilizer.observe(observed) {
                    Some(stable) => {
                        if !off_target(&stable, target.as_ref())
                            && stable != PtzObservation::Unknown
                        {
                            arrived = Some(generation);
                        }
                        emit(stable, position.pan);
                    }
                    // Seen once: the second read that confirms it should not wait a full period.
                    None => hurry |= !unknown,
                }
            }
        }
        // A camera whose position keeps jittering must not be read every second for ever.
        hurry = cap_hurry(hurry, &mut fast_polls);
        // A move of our own during the wait (or the read) restarts it at the fast cadence and
        // drops the streak: a position seen before the move says nothing about after it.
        loop {
            let Some(delay) = cadence.next_delay(ctl.since_move(), hurry) else {
                ctl.gave_up.store(true, Ordering::Release);
                if reported {
                    on_active(false);
                }
                return;
            };
            tokio::select! {
                () = tokio::time::sleep(delay) => break,
                () = ctl.wake.notified() => {
                    stabilizer.reset();
                    cadence.note_own_move();
                }
            }
        }
    }
}

/// Whether `observed` is a known position other than the goto target.
fn off_target(observed: &PtzObservation, target: Option<&PresetId>) -> bool {
    match observed {
        PtzObservation::Preset(p) => target != Some(p),
        PtzObservation::Elsewhere => true,
        PtzObservation::Unknown => false,
    }
}

/// Most reads in a row that may come at the fast period because of `hurry`, after which the
/// normal period applies until a read asks for no hurry.
const MAX_FAST_POLLS: u32 = 30;

/// Counts consecutive hurried reads in `streak` and drops the hurry once the cap is reached.
fn cap_hurry(hurry: bool, streak: &mut u32) -> bool {
    if !hurry {
        *streak = 0;
        return false;
    }
    *streak += 1;
    if *streak > MAX_FAST_POLLS {
        *streak = 0;
        return false;
    }
    true
}

/// Whether two reads of a camera differ by more than the reading noise on pan or tilt.
fn position_changed(before: PtzPosition, now: PtzPosition) -> bool {
    const NOISE: f32 = 0.005;
    (before.pan - now.pan).abs() > NOISE || (before.tilt - now.tilt).abs() > NOISE
}

/// Whether camera `id` is worth polling now.
fn eligible(state: &AppState, id: &DeviceId) -> bool {
    let live = state
        .tiles
        .get(id)
        .is_some_and(|t| matches!(t.state, StateKind::Live | StateKind::Refreshing));
    let positioned = state
        .presets
        .get(id)
        .is_some_and(|list| list.iter().any(|p| p.position.is_some()));
    let has_areas = state
        .settings
        .preset_areas
        .get(id.as_str())
        .is_some_and(|areas| !areas.is_empty());
    // The ticker runs a physical camera's schedule on its canonical device, even when the
    // schedule is still stored on a linked twin, so that device is the one to watch.
    let has_schedule = state
        .effective_preset_schedules()
        .get(id.as_str())
        .is_some_and(|s| s.enabled && s.entries.iter().any(|e| e.enabled));
    live && positioned && (has_areas || has_schedule)
}

/// One polling task per eligible camera.
#[derive(Default)]
pub(super) struct PtzObservers {
    running: HashMap<DeviceId, Running>,
    /// Cameras that cannot report a position or refuse the account: never polled again this
    /// session.
    given_up: HashSet<DeviceId>,
}

struct Running {
    /// Address of the polled device, to notice a restarted tile.
    source: usize,
    abort: AbortHandle,
    ctl: Arc<Controls>,
    seen_move: Option<std::time::Instant>,
}

impl PtzObservers {
    pub(super) fn sync<S: PositionSource>(
        &mut self,
        state: &AppState,
        handle: &tokio::runtime::Handle,
        source_of: impl Fn(&DeviceId) -> Option<Arc<S>>,
        emit: impl Fn(Msg) + Clone + Send + 'static,
    ) {
        // Stop what is no longer wanted: ended (gave up), offline, or no longer eligible.
        let known: Vec<DeviceId> = self.running.keys().cloned().collect();
        for id in known {
            let gave_up = self.running[&id].ctl.gave_up();
            if gave_up {
                self.given_up.insert(id.clone());
            }
            if gave_up || !eligible(state, &id) {
                self.stop(&id, &emit);
            }
        }
        for id in state.tiles.keys() {
            if self.given_up.contains(id) || !eligible(state, id) {
                continue;
            }
            let Some(source) = source_of(id) else {
                self.stop(id, &emit);
                continue;
            };
            let address = Arc::as_ptr(&source) as usize;
            if self.running.get(id).is_some_and(|r| r.source != address) {
                self.stop(id, &emit); // the tile restarted: a new device
            }
            let own_move = state.last_own_move(id);
            let presets = state.presets.get(id).map_or(&[][..], Vec::as_slice);
            let target = state.active_preset.get(id);
            if let Some(run) = self.running.get_mut(id) {
                run.ctl.set_presets(presets);
                run.ctl.set_target(target);
                if own_move != run.seen_move {
                    run.seen_move = own_move;
                    run.ctl.note_move();
                }
                continue;
            }
            let ctl = Arc::new(Controls::default());
            ctl.set_presets(presets);
            ctl.set_target(target);
            let (send, report) = (emit.clone(), emit.clone());
            let (device, reporter) = (id.clone(), id.clone());
            let task = handle.spawn(run(
                source,
                ctl.clone(),
                move |obs, pan| crate::sitemap::observed(&send, &device, obs, pan),
                move |on| report(Msg::PtzObserverActive(reporter.clone(), on)),
            ));
            self.running.insert(
                id.clone(),
                Running {
                    source: address,
                    abort: task.abort_handle(),
                    ctl,
                    seen_move: own_move,
                },
            );
        }
    }

    /// Aborts the task for `id` and tells the reducer the position is no longer polled.
    fn stop(&mut self, id: &DeviceId, emit: &impl Fn(Msg)) {
        if let Some(run) = self.running.remove(id) {
            run.abort.abort();
            emit(Msg::PtzObserverActive(id.clone(), false));
        }
    }

    /// Aborts every task (app shutdown).
    pub(super) fn shutdown(&mut self) {
        for (_, run) in self.running.drain() {
            run.abort.abort();
        }
    }
}

impl Drop for PtzObservers {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Starts, feeds and stops the observers from the current state. Called after every dispatch.
pub fn sync_ptz_observers(state: &AppState, rt: &mut Runtime) {
    let notifier = rt.notifier();
    let tiles = &rt.tiles;
    rt.ptz_observers.sync(
        state,
        &rt.handle,
        |id| tiles.preset_device(id),
        move |msg| notifier.send(msg),
    );
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::atomic::AtomicUsize;

    use camdeck_config::model::{
        CameraConfig, CameraPresetSchedule, Config, Layout, PresetArea, PresetScheduleEntry,
        ScheduleTime, Weekday,
    };
    use camdeck_config::paths::DataDir;
    use camdeck_core::caps::StreamId;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::path::TileView;

    use super::*;
    use crate::state::{Effect, PtzCmd, update};

    enum Reply {
        At(PtzPosition),
        /// Reports the position only after the delay (a slow network read).
        Slow(PtzPosition, Duration),
        Fail,
        Unsupported,
        /// The camera refuses the account.
        Auth,
    }

    /// A camera whose position follows a script; the last reply repeats.
    struct FakePtz {
        calls: AtomicUsize,
        script: Mutex<VecDeque<Reply>>,
        last: Mutex<Option<Reply>>,
    }

    impl FakePtz {
        fn new(script: Vec<Reply>) -> Arc<Self> {
            Arc::new(FakePtz {
                calls: AtomicUsize::new(0),
                script: Mutex::new(script.into()),
                last: Mutex::new(None),
            })
        }

        fn at(pan: f32) -> Arc<Self> {
            Self::new(vec![Reply::At(pos(pan))])
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }
    }

    impl PositionSource for FakePtz {
        async fn position(&self) -> Result<PtzPosition, Error> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let (reply, delay) = {
                let mut script = lock(&self.script);
                let mut last = lock(&self.last);
                if let Some(next) = script.pop_front() {
                    *last = Some(next);
                }
                match last.as_ref().expect("script is not empty") {
                    Reply::At(p) => (Ok(*p), Duration::ZERO),
                    Reply::Slow(p, delay) => (Ok(*p), *delay),
                    Reply::Fail => (Err(Error::Timeout), Duration::ZERO),
                    Reply::Auth => (Err(Error::Auth { user_action: false }), Duration::ZERO),
                    Reply::Unsupported => (
                        Err(Error::NotSupported {
                            capability: CapabilityKind::Ptz,
                        }),
                        Duration::ZERO,
                    ),
                }
            };
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            reply
        }
    }

    fn pos(pan: f32) -> PtzPosition {
        PtzPosition {
            pan,
            tilt: 0.0,
            zoom: None,
        }
    }

    fn preset(id: &str, pan: f32) -> Preset {
        Preset {
            id: PresetId::new(id),
            name: id.to_owned(),
            position: Some(pos(pan)),
        }
    }

    fn controls(presets: Vec<Preset>) -> Arc<Controls> {
        let ctl = Arc::new(Controls::default());
        ctl.set_presets(&presets);
        ctl
    }

    type Seen = Arc<Mutex<Vec<PtzObservation>>>;
    type Active = Arc<Mutex<Vec<bool>>>;

    fn spawn_run(fake: &Arc<FakePtz>, ctl: &Arc<Controls>) -> (AbortHandle, Seen) {
        let (task, seen, _) = spawn_watched(fake, ctl);
        (task, seen)
    }

    /// Like [`spawn_run`], and also records what the task reports about itself.
    fn spawn_watched(fake: &Arc<FakePtz>, ctl: &Arc<Controls>) -> (AbortHandle, Seen, Active) {
        let seen: Seen = Arc::default();
        let active: Active = Arc::default();
        let (sink, flags) = (seen.clone(), active.clone());
        let task = tokio::spawn(run(
            fake.clone(),
            ctl.clone(),
            move |obs, _| lock(&sink).push(obs),
            move |on| lock(&flags).push(on),
        ));
        (task.abort_handle(), seen, active)
    }

    /// Every message a registry sends.
    type Sent = Arc<Mutex<Vec<Msg>>>;

    fn sink(sent: &Sent) -> impl Fn(Msg) + Clone + Send + 'static {
        let sent = sent.clone();
        move |msg| lock(&sent).push(msg)
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    async fn advance(d: Duration) {
        tokio::time::advance(d).await;
        settle().await;
    }

    /// Advances in one-second steps, so a ticker that re-arms after each wake fires every time.
    async fn run_for(seconds: u64) {
        for _ in 0..seconds {
            advance(Duration::from_secs(1)).await;
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    const MS: Duration = Duration::from_millis(100);

    fn state_with(id: &DeviceId) -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn live_view(kind: StateKind) -> TileView {
        TileView {
            state: kind,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        }
    }

    fn area() -> PresetArea {
        PresetArea {
            kind: "motion".into(),
            rows: 1,
            cols: 2,
            cells: "10".into(),
        }
    }

    /// A live camera with positioned presets and one saved preset area: eligible.
    fn eligible_state(id: &DeviceId) -> AppState {
        let mut st = state_with(id);
        st.tiles.insert(id.clone(), live_view(StateKind::Live));
        st.presets
            .insert(id.clone(), vec![preset("1", 0.0), preset("2", 0.5)]);
        st.settings
            .preset_areas
            .entry(id.as_str().to_owned())
            .or_default()
            .insert("1".into(), area());
        st
    }

    fn enabled_schedule() -> CameraPresetSchedule {
        CameraPresetSchedule {
            enabled: true,
            entries: vec![PresetScheduleEntry {
                time: ScheduleTime::new(7, 0).unwrap(),
                days: Weekday::ALL.to_vec(),
                preset: 1,
                enabled: true,
            }],
        }
    }

    // ---- eligibility -------------------------------------------------------------------

    #[test]
    fn a_jittering_position_is_not_read_every_second_for_ever() {
        let mut streak = 0;
        let fast = (0..100).filter(|_| cap_hurry(true, &mut streak)).count();
        assert_eq!(fast, 97, "30 fast reads, then one normal read, and so on");
        let mut streak = 0;
        assert!((0..30).all(|_| cap_hurry(true, &mut streak)));
        assert!(
            !cap_hurry(true, &mut streak),
            "the 31st goes at the normal period"
        );
        assert!(!cap_hurry(false, &mut streak));
        assert_eq!(streak, 0);
    }

    #[test]
    fn eligibility_needs_a_live_tile_positioned_presets_and_an_area_or_schedule() {
        let id = DeviceId::lan("cam-1");
        assert!(eligible(&eligible_state(&id), &id));

        let mut st = eligible_state(&id);
        st.tiles
            .insert(id.clone(), live_view(StateKind::Reconnecting));
        assert!(!eligible(&st, &id), "offline");
        st.tiles
            .insert(id.clone(), live_view(StateKind::Refreshing));
        assert!(eligible(&st, &id), "refreshing is live");
        st.tiles.remove(&id);
        assert!(!eligible(&st, &id), "no tile");

        let mut st = eligible_state(&id);
        st.presets.remove(&id);
        assert!(!eligible(&st, &id), "no presets");
        let bare = Preset {
            position: None,
            ..preset("1", 0.0)
        };
        st.presets.insert(id.clone(), vec![bare]);
        assert!(!eligible(&st, &id), "no stored position");

        let mut st = eligible_state(&id);
        st.settings.preset_areas.clear();
        assert!(!eligible(&st, &id), "nothing to switch");
        st.settings
            .preset_schedules
            .insert(id.as_str().to_owned(), enabled_schedule());
        assert!(eligible(&st, &id), "a schedule is enough");
        st.settings
            .preset_schedules
            .insert(id.as_str().to_owned(), CameraPresetSchedule::default());
        assert!(!eligible(&st, &id), "an empty schedule is not one");
    }

    #[test]
    fn schedule_saved_on_a_linked_twin_makes_the_canonical_camera_eligible() {
        use crate::names::VendorInfo;
        let lan = DeviceId::lan("gate");
        let cloud = DeviceId::bridge("ezviz", "CLOUD1");
        let mut st = state_with(&lan);
        st.cameras.push(crate::state::CameraView {
            id: cloud.clone(),
            ..st.cameras[0].clone()
        });
        for (id, serial) in [(&lan, "CS-H8c-R100-AB12CD34"), (&cloud, "ab12cd34")] {
            st.names.insert(
                id.clone(),
                VendorInfo {
                    serial: Some(serial.to_owned()),
                    ..VendorInfo::default()
                },
            );
        }
        for id in [&lan, &cloud] {
            st.tiles.insert(id.clone(), live_view(StateKind::Live));
        }
        st.presets
            .insert(lan.clone(), vec![preset("1", 0.0), preset("2", 0.5)]);
        // Saved before the LAN camera was added: stored on the cloud twin only.
        st.settings
            .preset_schedules
            .insert(cloud.as_str().to_owned(), enabled_schedule());
        assert!(
            eligible(&st, &lan),
            "the canonical LAN camera runs the twin's schedule, so it is watched"
        );
        assert!(
            !eligible(&st, &cloud),
            "the cloud twin never runs it, and has no positioned presets"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ineligible_camera_is_never_polled() {
        let id = DeviceId::lan("cam-1");
        let fake = FakePtz::at(0.0);
        let mut observers = PtzObservers::default();
        let mut st = eligible_state(&id);
        st.settings.preset_areas.clear();
        let sync = |observers: &mut PtzObservers, st: &AppState| {
            let fake = fake.clone();
            observers.sync(
                st,
                &tokio::runtime::Handle::current(),
                move |_| Some(fake.clone()),
                |_| {},
            );
        };
        sync(&mut observers, &st);
        advance(secs(120)).await;
        assert_eq!(fake.calls(), 0);

        // Becoming eligible starts it; losing the tile stops it again.
        st.settings
            .preset_areas
            .entry(id.as_str().to_owned())
            .or_default()
            .insert("1".into(), area());
        sync(&mut observers, &st);
        settle().await;
        assert_eq!(fake.calls(), 1);
        st.tiles
            .insert(id.clone(), live_view(StateKind::DeviceOffline));
        sync(&mut observers, &st);
        advance(secs(120)).await;
        assert_eq!(fake.calls(), 1, "an offline tile is not polled");
        assert!(observers.running.is_empty());
    }

    // ---- cadence ----------------------------------------------------------------------

    #[tokio::test(start_paused = true)]
    async fn polls_immediately_confirms_after_a_second_then_every_five_seconds() {
        let fake = FakePtz::at(0.0);
        let (task, _) = spawn_run(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        assert_eq!(fake.calls(), 1, "first read at once");
        advance(secs(1) - MS).await;
        assert_eq!(fake.calls(), 1);
        advance(MS).await;
        assert_eq!(
            fake.calls(),
            2,
            "an unconfirmed preset is read again at once"
        );
        advance(secs(5) - MS).await;
        assert_eq!(fake.calls(), 2, "confirmed: the idle period applies");
        advance(MS).await;
        assert_eq!(fake.calls(), 3);
        advance(secs(5)).await;
        assert_eq!(fake.calls(), 4);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn polls_every_second_after_own_move() {
        let fake = FakePtz::at(0.0);
        let ctl = controls(vec![preset("1", 0.0)]);
        let (task, _) = spawn_run(&fake, &ctl);
        settle().await;
        assert_eq!(fake.calls(), 1);
        advance(secs(1)).await;
        assert_eq!(fake.calls(), 2, "confirmed; now idle");

        ctl.note_move();
        settle().await;
        advance(secs(1) - MS).await;
        assert_eq!(fake.calls(), 2);
        advance(MS).await;
        assert_eq!(fake.calls(), 3);
        advance(secs(1)).await;
        assert_eq!(fake.calls(), 4);
        advance(secs(1)).await;
        assert_eq!(fake.calls(), 5);

        // Past the window the idle period is back.
        run_for(40).await;
        let base = fake.calls();
        run_for(30).await;
        assert_eq!(fake.calls() - base, 6);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn not_supported_stops_polling_for_the_session() {
        let fake = FakePtz::new(vec![Reply::Unsupported]);
        let ctl = controls(vec![preset("1", 0.0)]);
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        advance(secs(3600)).await;
        assert_eq!(fake.calls(), 1);
        assert!(task.is_finished());
        assert!(ctl.gave_up());
        assert!(lock(&seen).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_camera_that_gave_up_is_not_restarted() {
        let id = DeviceId::lan("cam-1");
        let fake = FakePtz::new(vec![Reply::Unsupported]);
        let st = eligible_state(&id);
        let mut observers = PtzObservers::default();
        for _ in 0..3 {
            let fake = fake.clone();
            observers.sync(
                &st,
                &tokio::runtime::Handle::current(),
                move |_| Some(fake.clone()),
                |_| {},
            );
            advance(secs(60)).await;
        }
        assert_eq!(fake.calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn errors_back_off_30s_60s_then_5min() {
        let fake = FakePtz::new(vec![Reply::Fail]);
        let (task, _) = spawn_run(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        assert_eq!(fake.calls(), 1);
        advance(secs(30) - MS).await;
        assert_eq!(fake.calls(), 1);
        advance(MS).await;
        assert_eq!(fake.calls(), 2);
        advance(secs(60) - MS).await;
        assert_eq!(fake.calls(), 2);
        advance(MS).await;
        assert_eq!(fake.calls(), 3);
        advance(secs(300) - MS).await;
        assert_eq!(fake.calls(), 3);
        advance(MS).await;
        assert_eq!(fake.calls(), 4);
        advance(secs(300) - MS).await;
        assert_eq!(fake.calls(), 4, "the back-off stays at 5 minutes");
        advance(MS).await;
        assert_eq!(fake.calls(), 5);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn success_resets_back_off() {
        let fake = FakePtz::new(vec![
            Reply::Fail,
            Reply::Fail,
            Reply::At(pos(0.0)),
            Reply::Fail,
        ]);
        let (task, _) = spawn_run(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        advance(secs(30)).await; // 2nd read fails: 60 s next
        advance(secs(60)).await; // 3rd read succeeds: idle period next
        assert_eq!(fake.calls(), 3);
        advance(secs(10)).await; // 4th read fails: back to 30 s, not 300 s
        assert_eq!(fake.calls(), 4);
        advance(secs(30) - MS).await;
        assert_eq!(fake.calls(), 4);
        advance(MS).await;
        assert_eq!(fake.calls(), 5);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_stops_the_ticker() {
        let fake = FakePtz::at(0.0);
        let (task, _) = spawn_run(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        advance(secs(10)).await;
        assert_eq!(fake.calls(), 2);
        task.abort();
        advance(secs(120)).await;
        assert_eq!(fake.calls(), 2);

        // The registry aborts every task at shutdown.
        let id = DeviceId::lan("cam-1");
        let fake = FakePtz::at(0.0);
        let mut observers = PtzObservers::default();
        let source = fake.clone();
        observers.sync(
            &eligible_state(&id),
            &tokio::runtime::Handle::current(),
            move |_| Some(source.clone()),
            |_| {},
        );
        settle().await;
        assert_eq!(fake.calls(), 1);
        observers.shutdown();
        advance(secs(120)).await;
        assert_eq!(fake.calls(), 1);
    }

    // ---- the position reaches the reducer --------------------------------------------

    /// A camera that sits on preset 1 until `moves_at` (virtual time since it was made), then
    /// on preset 2: a turn made in the vendor app.
    struct TurnsAt {
        born: Instant,
        moves_at: Duration,
    }

    impl PositionSource for TurnsAt {
        async fn position(&self) -> Result<PtzPosition, Error> {
            let pan = if self.born.elapsed() >= self.moves_at {
                0.5
            } else {
                0.0
            };
            Ok(pos(pan))
        }
    }

    fn preset_two_seen(seen: &Seen) -> bool {
        lock(seen).contains(&PtzObservation::Preset(PresetId::new("2")))
    }

    /// Owner bug (2026-12-08): after the camera reached another preset the detection area
    /// followed slowly. Measured on the fake clock: the time from the camera arriving to the
    /// observation reaching the reducer was up to 20 s (10 s poll, two equal reads).
    #[tokio::test(start_paused = true)]
    async fn a_vendor_move_reaches_the_reducer_within_a_few_seconds_of_arriving() {
        let moves_at = secs(11); // just after a poll: the worst case for the idle period
        let source = Arc::new(TurnsAt {
            born: Instant::now(),
            moves_at,
        });
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        let seen: Seen = Arc::default();
        let sink = seen.clone();
        let task = tokio::spawn(run(source, ctl, move |obs, _| lock(&sink).push(obs), |_| {}));
        let mut latency = None;
        for step in 1..=600_u32 {
            advance(MS).await;
            if preset_two_seen(&seen) {
                latency = Some(MS * step - moves_at);
                break;
            }
        }
        task.abort();
        let latency = latency.expect("the new preset is observed");
        assert!(
            latency <= secs(7),
            "the area waited {latency:?} for a camera that had arrived"
        );
    }

    /// After Peeper's own goto the camera is read every second, so the arrival is seen as soon
    /// as two reads agree.
    #[tokio::test(start_paused = true)]
    async fn an_own_goto_is_seen_arriving_within_two_seconds() {
        let source = Arc::new(TurnsAt {
            born: Instant::now(),
            moves_at: secs(13),
        });
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        ctl.set_target(Some(&PresetId::new("2")));
        let seen: Seen = Arc::default();
        let sink = seen.clone();
        let task = tokio::spawn(run(
            source,
            ctl.clone(),
            move |obs, _| lock(&sink).push(obs),
            |_| {},
        ));
        settle().await;
        advance(secs(12)).await;
        ctl.note_move(); // the goto is sent at 12 s; the camera arrives at 13 s
        settle().await;
        advance(secs(1)).await;
        let mut waited = Duration::ZERO;
        while !preset_two_seen(&seen) {
            assert!(waited <= secs(3), "arrival not seen after {waited:?}");
            advance(MS).await;
            waited += MS;
        }
        assert!(waited <= secs(2) + MS, "{waited:?}");
        task.abort();
    }

    /// A read that differs from the one before means the camera is turning: the next read comes
    /// after the fast period, not the idle one.
    #[tokio::test(start_paused = true)]
    async fn a_moving_camera_is_read_again_after_a_second() {
        let fake = FakePtz::new(vec![Reply::At(pos(0.0)), Reply::At(pos(0.2))]);
        let (task, _) = spawn_run(&fake, &controls(vec![preset("1", 0.0), preset("2", 0.5)]));
        settle().await;
        advance(secs(5)).await; // idle period: second read shows it moved
        assert_eq!(fake.calls(), 2);
        advance(secs(1)).await;
        assert_eq!(fake.calls(), 3, "it moved, so the next read is quick");
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn vendor_app_move_updates_active_preset_and_area() {
        let id = DeviceId::lan("cam-1");
        let mut st = eligible_state(&id);
        st.settings
            .preset_areas
            .entry(id.as_str().to_owned())
            .or_default()
            .insert(
                "2".into(),
                PresetArea {
                    cells: "01".into(),
                    ..area()
                },
            );
        let (a, b) = (PresetId::new("1"), PresetId::new("2"));
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(a.clone())));
        let moves = st.detect_view(&id).moves;
        let area_a = st.detect_view(&id).area;
        assert!(area_a.is_some());

        // The vendor app turns the camera from preset 1 to preset 2: no Msg::Ptz is sent.
        let fake = FakePtz::new(vec![
            Reply::At(pos(0.0)),
            Reply::At(pos(0.0)),
            Reply::At(pos(0.5)),
            Reply::At(pos(0.5)),
        ]);
        let ctl = controls(st.presets[&id].clone());
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        advance(secs(10)).await;
        assert_eq!(
            lock(&seen).as_slice(),
            [PtzObservation::Preset(a.clone())],
            "two equal polls on preset 1"
        );
        advance(secs(10)).await;
        assert_eq!(lock(&seen).len(), 1, "one poll on preset 2 is not enough");
        advance(secs(10)).await;
        let observed = lock(&seen).clone();
        assert_eq!(
            observed,
            [
                PtzObservation::Preset(a.clone()),
                PtzObservation::Preset(b.clone())
            ]
        );
        task.abort();

        for obs in observed {
            let fx: Vec<Effect> = update(&mut st, Msg::PtzObserved(id.clone(), obs));
            assert!(
                fx.iter()
                    .all(|e| matches!(e, Effect::CapturePresetThumbAfter { .. })),
                "{fx:?}"
            );
        }
        assert_eq!(st.active_preset.get(&id), Some(&b));
        assert_ne!(
            st.detect_view(&id).area,
            area_a,
            "the area follows the preset"
        );
        assert!(st.detect_view(&id).area.is_some());
        assert_eq!(st.detect_view(&id).moves, moves + 1);
    }

    #[tokio::test(start_paused = true)]
    async fn own_move_in_state_speeds_up_the_ticker() {
        let id = DeviceId::lan("cam-1");
        let mut st = eligible_state(&id);
        let fake = FakePtz::at(0.0);
        let mut observers = PtzObservers::default();
        let sync = |observers: &mut PtzObservers, st: &AppState| {
            let fake = fake.clone();
            observers.sync(
                st,
                &tokio::runtime::Handle::current(),
                move |_| Some(fake.clone()),
                |_| {},
            );
        };
        sync(&mut observers, &st);
        settle().await;
        assert_eq!(fake.calls(), 1);

        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
        );
        sync(&mut observers, &st);
        sync(&mut observers, &st); // the same move is noted once
        settle().await;
        advance(secs(3)).await;
        assert_eq!(fake.calls(), 2);
        advance(secs(3)).await;
        assert_eq!(fake.calls(), 3);
        observers.shutdown();
    }

    #[tokio::test(start_paused = true)]
    async fn stale_read_after_own_move_is_discarded() {
        let fake = FakePtz::new(vec![Reply::At(pos(0.0)), Reply::Slow(pos(0.0), secs(5))]);
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await; // read 1: preset 1, streak 1
        advance(secs(10)).await; // read 2 starts and takes 5 s
        assert_eq!(fake.calls(), 2);
        advance(secs(1)).await;
        ctl.note_move(); // Peeper sends the camera elsewhere while read 2 is in flight
        advance(secs(4)).await; // read 2 completes with the position from before the move
        assert!(
            lock(&seen).is_empty(),
            "a read begun before the move says nothing about after it: {:?}",
            lock(&seen)
        );
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn elsewhere_during_own_move_window_is_not_sent() {
        let fake = FakePtz::at(0.25); // between the presets while the camera travels
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        ctl.note_move();
        settle().await;
        run_for(25).await; // polls every 3 s, all inside the 30 s window
        assert!(fake.calls() >= 8);
        assert!(lock(&seen).is_empty(), "{:?}", lock(&seen));
        // Once the window is over, the camera really is elsewhere.
        run_for(40).await;
        let seen = lock(&seen);
        assert!(!seen.is_empty());
        assert!(seen.iter().all(|obs| *obs == PtzObservation::Elsewhere));
        drop(seen);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn matched_preset_is_sent_inside_the_own_move_window() {
        let fake = FakePtz::at(0.5);
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        ctl.set_target(Some(&PresetId::new("2")));
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        ctl.note_move();
        settle().await;
        run_for(7).await;
        assert_eq!(
            lock(&seen).first(),
            Some(&PtzObservation::Preset(PresetId::new("2")))
        );
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn own_move_resets_error_back_off() {
        let fake = FakePtz::new(vec![Reply::Fail]);
        let ctl = controls(vec![preset("1", 0.0)]);
        let (task, _) = spawn_run(&fake, &ctl);
        settle().await;
        assert_eq!(fake.calls(), 1, "the failed read starts a 30 s back-off");
        advance(secs(5)).await;
        ctl.note_move();
        settle().await;
        advance(secs(3)).await; // the fast cadence applies again, not the rest of the back-off
        assert_eq!(fake.calls(), 2);
        task.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn own_move_resets_the_stabilizer() {
        let fake = FakePtz::at(0.5);
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        ctl.set_target(Some(&PresetId::new("2")));
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await; // poll 1: streak 1
        ctl.note_move(); // forgets the streak
        settle().await;
        advance(secs(3)).await; // poll 2: streak 1 again, nothing emitted
        assert!(lock(&seen).is_empty());
        advance(secs(3)).await; // poll 3: streak 2
        assert_eq!(lock(&seen).len(), 1);
        task.abort();
    }

    /// Regression (QC P3): a camera that has not left the old preset yet must not overwrite
    /// the destination of Peeper's own goto.
    #[tokio::test(start_paused = true)]
    async fn own_move_window_drops_presets_other_than_the_target() {
        let fake = FakePtz::at(0.0); // still on preset 1
        let ctl = controls(vec![preset("1", 0.0), preset("2", 0.5)]);
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        ctl.set_target(Some(&PresetId::new("2")));
        ctl.note_move();
        settle().await;
        run_for(25).await;
        assert!(fake.calls() >= 8);
        assert!(lock(&seen).is_empty(), "{:?}", lock(&seen));
        // Past the window the camera really is on preset 1 (the goto did not happen).
        run_for(40).await;
        assert_eq!(
            lock(&seen).first(),
            Some(&PtzObservation::Preset(PresetId::new("1")))
        );
        task.abort();
    }

    /// Regression (QC P3): a refused account must not be retried every 5 minutes forever.
    #[tokio::test(start_paused = true)]
    async fn auth_error_stops_polling_for_the_session() {
        let fake = FakePtz::new(vec![Reply::Auth]);
        let ctl = controls(vec![preset("1", 0.0)]);
        let (_task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        advance(secs(3600)).await;
        assert_eq!(fake.calls(), 1);
        assert!(ctl.gave_up());
        assert!(lock(&seen).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn the_task_reports_itself_active_after_a_read_and_inactive_when_it_gives_up() {
        let fake = FakePtz::new(vec![Reply::Fail, Reply::At(pos(0.0)), Reply::At(pos(0.0))]);
        let (task, _, active) = spawn_watched(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        assert!(lock(&active).is_empty(), "a failed read proves nothing");
        advance(secs(30)).await;
        advance(secs(10)).await;
        assert_eq!(lock(&active).as_slice(), [true], "reported once");
        task.abort();

        let fake = FakePtz::new(vec![Reply::At(pos(0.0)), Reply::Unsupported]);
        let (_task, _, active) = spawn_watched(&fake, &controls(vec![preset("1", 0.0)]));
        settle().await;
        advance(secs(10)).await;
        assert_eq!(lock(&active).as_slice(), [true, false]);
    }

    #[tokio::test(start_paused = true)]
    async fn registry_reports_the_observer_active_and_stopped() {
        let id = DeviceId::lan("cam-1");
        let mut st = eligible_state(&id);
        let fake = FakePtz::at(0.0);
        let sent: Sent = Arc::default();
        let mut observers = PtzObservers::default();
        let sync = |observers: &mut PtzObservers, st: &AppState| {
            let fake = fake.clone();
            observers.sync(
                st,
                &tokio::runtime::Handle::current(),
                move |_| Some(fake.clone()),
                sink(&sent),
            );
        };
        sync(&mut observers, &st);
        settle().await;
        assert!(
            lock(&sent)
                .iter()
                .any(|m| matches!(m, Msg::PtzObserverActive(d, true) if d == &id)),
            "{:?}",
            lock(&sent)
        );

        // The tile goes offline: the observer stops and says so.
        st.tiles.remove(&id);
        sync(&mut observers, &st);
        assert!(
            matches!(lock(&sent).last(), Some(Msg::PtzObserverActive(d, false)) if d == &id),
            "{:?}",
            lock(&sent)
        );
        observers.shutdown();
    }

    // ---- arrival reaches detection (owner bug 2026-12-09) ----------------------------

    /// Eligible state with a second area on preset 2, observed, and at rest on preset 1.
    fn resting_on_1(id: &DeviceId) -> AppState {
        let mut st = eligible_state(id);
        st.settings
            .preset_areas
            .entry(id.as_str().to_owned())
            .or_default()
            .insert(
                "2".into(),
                PresetArea {
                    cells: "01".into(),
                    ..area()
                },
            );
        update(&mut st, Msg::PtzObserverActive(id.clone(), true));
        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("1"))),
        );
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("1"))),
        );
        st
    }

    /// A vendor-app move is seen one idle poll plus one fast poll after the camera stops, and
    /// the reducer marks it arrived: detection takes the new area on the next frame, with no
    /// second settle time.
    #[tokio::test(start_paused = true)]
    async fn an_outside_move_is_seen_within_one_poll_and_is_arrived_at_once() {
        let id = DeviceId::lan("cam-1");
        let mut st = resting_on_1(&id);
        let area_1 = st.detect_view(&id).area;
        // Reads at 0 s and 5 s on preset 1; the vendor app moves it to preset 2 just after the
        // 5 s read, so the 10 s read is the first on preset 2.
        let fake = FakePtz::new(vec![
            Reply::At(pos(0.0)),
            Reply::At(pos(0.0)),
            Reply::At(pos(0.5)),
        ]);
        let ctl = controls(st.presets[&id].clone());
        ctl.set_target(Some(&PresetId::new("1")));
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        advance(secs(5)).await;
        let stopped = tokio::time::Instant::now();
        advance(secs(5)).await;
        assert_eq!(
            lock(&seen).last(),
            Some(&PtzObservation::Preset(PresetId::new("1")))
        );
        // The first read on preset 2 differs from the one before: the confirming read is fast.
        advance(secs(1)).await;
        assert_eq!(
            lock(&seen).last(),
            Some(&PtzObservation::Preset(PresetId::new("2")))
        );
        assert!(
            stopped.elapsed() <= IDLE_POLL + MOVE_POLL,
            "{:?}",
            stopped.elapsed()
        );
        task.abort();

        let moves = st.detect_view(&id).moves;
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("2"))),
        );
        let view = st.detect_view(&id);
        assert_ne!(view.area, area_1, "the new preset's area");
        assert!(view.area.is_some());
        assert_eq!(view.moves, moves + 1);
        assert!(view.arrived, "seen at rest: no settle time");
        assert!(!view.travelling);
    }

    /// Peeper's own goto switches the area when sent, waits while travelling, and the observed
    /// arrival ends the wait without counting as another move (which would restart the settle).
    #[test]
    fn an_own_goto_arrival_applies_the_new_area_in_the_same_update() {
        let id = DeviceId::lan("cam-1");
        let mut st = resting_on_1(&id);
        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
        );
        let sent = st.detect_view(&id);
        assert!(sent.travelling && !sent.arrived);
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("2"))),
        );
        let here = st.detect_view(&id);
        assert!(here.arrived && !here.travelling);
        assert_eq!(here.area, sent.area);
        assert_eq!(here.moves, sent.moves, "the arrival is not another move");
    }

    /// QC review 1, blocker 1: once the goto target is confirmed, a move made outside Peeper
    /// inside the own-move window is no stale read. It is reported within two fast polls and
    /// the reducer applies its area at once, instead of up to 30 s later.
    #[tokio::test(start_paused = true)]
    async fn an_outside_move_right_after_a_confirmed_arrival_is_not_suppressed() {
        let id = DeviceId::lan("cam-1");
        let mut st = resting_on_1(&id);
        let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
        update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
        // Read before the goto, two reads on preset 2, then the vendor app moves it to 1.
        let fake = FakePtz::new(vec![
            Reply::At(pos(0.5)),
            Reply::At(pos(0.5)),
            Reply::At(pos(0.5)),
            Reply::At(pos(0.0)),
        ]);
        let ctl = controls(st.presets[&id].clone());
        let (task, seen) = spawn_run(&fake, &ctl);
        settle().await;
        ctl.set_target(Some(&p2));
        ctl.note_move();
        settle().await;
        run_for(2).await;
        assert_eq!(
            lock(&seen).last(),
            Some(&PtzObservation::Preset(p2.clone()))
        );
        run_for(2).await;
        assert_eq!(
            lock(&seen).last(),
            Some(&PtzObservation::Preset(p1.clone()))
        );
        assert!(ctl.since_move().is_some_and(|age| age < MOVE_WINDOW));
        task.abort();

        let observed: Vec<PtzObservation> = lock(&seen).clone();
        for obs in observed {
            update(&mut st, Msg::PtzObserved(id.clone(), obs));
        }
        let view = st.detect_view(&id);
        assert_eq!(st.active_preset.get(&id), Some(&p1));
        assert_eq!(view.area, st.preset_area(&id, &p1).map(Arc::new));
        assert!(view.arrived && !view.travelling);
    }

    /// Rapid A -> B -> C: reads of A or B that come in late never replace C.
    #[test]
    fn rapid_gotos_keep_the_last_target() {
        let id = DeviceId::lan("cam-1");
        let mut st = resting_on_1(&id);
        st.presets
            .get_mut(&id)
            .expect("presets")
            .push(preset("3", 0.9));
        let (a, b, c) = (PresetId::new("1"), PresetId::new("2"), PresetId::new("3"));
        for p in [&a, &b, &c] {
            update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p.clone())));
        }
        let moves = st.detect_view(&id).moves;
        for late in [&a, &b] {
            let fx = update(
                &mut st,
                Msg::PtzObserved(id.clone(), PtzObservation::Preset(late.clone())),
            );
            assert!(fx.is_empty(), "{fx:?}");
        }
        assert_eq!(st.active_preset.get(&id), Some(&c));
        assert_eq!(st.detect_view(&id).moves, moves);
        assert!(st.detect_view(&id).travelling);
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(c.clone())),
        );
        assert!(st.detect_view(&id).arrived);
        assert_eq!(st.active_preset.get(&id), Some(&c));
    }

    /// A scheduled goto is "reached" when the camera accepts it, which is when it starts to
    /// turn: detection waits for the observed arrival, and a read of the old preset taken
    /// before the camera left does not end the wait.
    #[test]
    fn a_scheduled_goto_waits_for_the_observed_arrival() {
        use time::macros::datetime;
        let id = DeviceId::lan("cam-1");
        let mut st = resting_on_1(&id);
        update(
            &mut st,
            Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
        );
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("2"))),
        );
        st.settings
            .preset_schedules
            .insert(id.as_str().to_owned(), enabled_schedule());
        update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
        );
        let fx = update(
            &mut st,
            Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
        );
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::ScheduledGotoPreset { .. })),
            "{fx:?}"
        );
        assert!(st.detect_view(&id).travelling);
        // A read from before the camera left.
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("2"))),
        );
        assert!(st.detect_view(&id).travelling, "it has not left yet");
        update(
            &mut st,
            Msg::ScheduledPresetReached(id.clone(), PresetId::new("1")),
        );
        let view = st.detect_view(&id);
        assert!(view.travelling, "accepted is not arrived");
        assert!(!view.arrived);
        update(
            &mut st,
            Msg::PtzObserved(id.clone(), PtzObservation::Preset(PresetId::new("1"))),
        );
        assert!(st.detect_view(&id).arrived);
    }
}

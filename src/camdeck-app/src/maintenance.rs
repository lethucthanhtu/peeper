//! Device sheet state: device info, storage cards and reboot.
//!
//! Opening the sheet reads the storage cards. A reboot needs a confirm step; once the device
//! accepted it the tile shows "Restarting…" until its stream plays again. Reconnecting is
//! nudged on a bounded schedule (first after [`FIRST_WAIT`], then [`RETRY_WAITS`]) so the
//! camera is never hammered; after the last attempt the tile falls back to its normal
//! reconnect state. Pure: `composition/maintenance.rs` runs the commands and the timers.

use std::collections::HashMap;
use std::time::Duration;

use camdeck_core::caps::StorageCard;
use camdeck_core::ids::DeviceId;

/// How long a camera usually needs to come back after a restart.
pub const FIRST_WAIT: Duration = Duration::from_secs(45);
/// Waits between the later reconnect attempts; their count bounds the retries.
pub const RETRY_WAITS: [Duration; 4] = [
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintMsg {
    /// The device sheet of a tile was opened: read its storage.
    Open(DeviceId),
    Close,
    /// The storage cards read from the device; `None` if the read failed.
    Storage(DeviceId, Option<Vec<StorageCard>>),
    /// The user pressed Restart; only asks for confirmation.
    AskReboot,
    CancelReboot,
    ConfirmReboot,
    /// The device accepted (`true`) or refused the restart.
    RebootDone(DeviceId, bool),
    /// Reconnect timer number `u64` of a restarting device elapsed.
    Tick(DeviceId, u64),
}

/// What [`MaintState::update`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaintOut {
    ReadStorage(DeviceId),
    Reboot(DeviceId),
    /// Send `Tick(id, u64)` after `Duration`.
    Schedule(DeviceId, u64, Duration),
    /// Restart the tile's stream.
    RetryTile(DeviceId),
    /// A command failed: tell the user.
    Failed,
}

/// The storage part of the open sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum StorageView {
    #[default]
    Loading,
    Loaded(Vec<StorageCard>),
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The restart request is in flight.
    Sending,
    /// Waiting for the stream; `attempt` reconnects done so far, `seq` tags the live timer.
    Waiting { attempt: usize, seq: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Restart {
    phase: Phase,
    /// The stream went down since the restart was accepted.
    seen_down: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaintState {
    /// The device whose sheet is open.
    pub open: Option<DeviceId>,
    pub storage: StorageView,
    /// The sheet asks "Restart this camera?".
    pub confirm_reboot: bool,
    restarting: HashMap<DeviceId, Restart>,
    seq: u64,
}

impl MaintState {
    /// Whether the tile should show "Restarting…".
    pub fn restarting(&self, id: &DeviceId) -> bool {
        self.restarting.contains_key(id)
    }

    pub fn update(&mut self, msg: MaintMsg) -> Vec<MaintOut> {
        match msg {
            MaintMsg::Open(id) => {
                self.open = Some(id.clone());
                self.storage = StorageView::Loading;
                self.confirm_reboot = false;
                vec![MaintOut::ReadStorage(id)]
            }
            MaintMsg::Close => {
                self.open = None;
                self.confirm_reboot = false;
                Vec::new()
            }
            MaintMsg::Storage(id, cards) => {
                if self.open.as_ref() == Some(&id) {
                    self.storage = cards.map_or(StorageView::Failed, StorageView::Loaded);
                }
                Vec::new()
            }
            MaintMsg::AskReboot => {
                self.confirm_reboot = self
                    .open
                    .as_ref()
                    .is_some_and(|id| !self.restarting.contains_key(id));
                Vec::new()
            }
            MaintMsg::CancelReboot => {
                self.confirm_reboot = false;
                Vec::new()
            }
            MaintMsg::ConfirmReboot => {
                let asked = std::mem::take(&mut self.confirm_reboot);
                let Some(id) = self.open.take().filter(|_| asked) else {
                    return Vec::new();
                };
                self.restarting.insert(
                    id.clone(),
                    Restart {
                        phase: Phase::Sending,
                        seen_down: false,
                    },
                );
                vec![MaintOut::Reboot(id)]
            }
            MaintMsg::RebootDone(id, ok) => {
                let Some(r) = self.restarting.get_mut(&id) else {
                    return Vec::new();
                };
                if r.phase != Phase::Sending {
                    return Vec::new();
                }
                if !ok {
                    self.restarting.remove(&id);
                    return vec![MaintOut::Failed];
                }
                self.seq += 1;
                r.phase = Phase::Waiting {
                    attempt: 0,
                    seq: self.seq,
                };
                vec![MaintOut::Schedule(id, self.seq, FIRST_WAIT)]
            }
            MaintMsg::Tick(id, seq) => self.tick(id, seq),
        }
    }

    fn tick(&mut self, id: DeviceId, seq: u64) -> Vec<MaintOut> {
        let Some(r) = self.restarting.get_mut(&id) else {
            return Vec::new();
        };
        let Phase::Waiting { attempt, seq: live } = r.phase else {
            return Vec::new();
        };
        if live != seq {
            return Vec::new();
        }
        let Some(wait) = RETRY_WAITS.get(attempt).copied() else {
            // Out of attempts: the tile keeps its own reconnect state from here.
            self.restarting.remove(&id);
            return vec![MaintOut::RetryTile(id)];
        };
        self.seq += 1;
        r.phase = Phase::Waiting {
            attempt: attempt + 1,
            seq: self.seq,
        };
        vec![
            MaintOut::RetryTile(id.clone()),
            MaintOut::Schedule(id, self.seq, wait),
        ]
    }

    /// The tile's stream changed. A restarting device is back once it plays again after
    /// going down (or after the first wait, in case the drop was never seen).
    pub fn stream_changed(&mut self, id: &DeviceId, live: bool) {
        let Some(r) = self.restarting.get_mut(id) else {
            return;
        };
        let Phase::Waiting { attempt, .. } = r.phase else {
            return;
        };
        if !live {
            r.seen_down = true;
        } else if r.seen_down || attempt > 0 {
            self.restarting.remove(id);
        }
    }

    /// The device was removed or replaced.
    pub fn forget(&mut self, id: &DeviceId) {
        self.restarting.remove(id);
        if self.open.as_ref() == Some(id) {
            self.open = None;
            self.confirm_reboot = false;
        }
    }
}

/// The serial with all but its last four characters masked, e.g. `•••••1234`.
pub fn mask_serial(serial: &str) -> String {
    let chars: Vec<char> = serial.chars().collect();
    let keep = chars.len().min(4);
    let hidden = chars.len() - keep;
    let mut out = "•".repeat(hidden);
    out.extend(&chars[hidden..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::StorageState;

    fn dev() -> DeviceId {
        DeviceId::new("cam")
    }

    /// A fake clock: collects scheduled ticks and fires those that are due.
    #[derive(Default)]
    struct FakeClock {
        now: Duration,
        timers: Vec<(Duration, DeviceId, u64)>,
    }

    impl FakeClock {
        fn take(&mut self, out: Vec<MaintOut>) -> Vec<MaintOut> {
            let mut rest = Vec::new();
            for o in out {
                match o {
                    MaintOut::Schedule(id, seq, d) => self.timers.push((self.now + d, id, seq)),
                    o => rest.push(o),
                }
            }
            rest
        }

        /// Advances by `d` and fires due timers in order; returns the non-timer outputs.
        fn advance(&mut self, st: &mut MaintState, d: Duration) -> Vec<MaintOut> {
            self.now += d;
            let mut fired = Vec::new();
            loop {
                self.timers.sort_by_key(|t| t.0);
                let Some(pos) = self.timers.iter().position(|t| t.0 <= self.now) else {
                    break;
                };
                let (_, id, seq) = self.timers.remove(pos);
                let out = st.update(MaintMsg::Tick(id, seq));
                fired.extend(self.take(out));
            }
            fired
        }
    }

    fn reboot_accepted(st: &mut MaintState, clock: &mut FakeClock) {
        st.update(MaintMsg::Open(dev()));
        st.update(MaintMsg::AskReboot);
        assert!(st.confirm_reboot);
        assert_eq!(
            st.update(MaintMsg::ConfirmReboot),
            vec![MaintOut::Reboot(dev())]
        );
        assert!(st.restarting(&dev()));
        assert_eq!(st.open, None, "the sheet closes on confirm");
        let out = st.update(MaintMsg::RebootDone(dev(), true));
        assert!(clock.take(out).is_empty());
    }

    #[test]
    fn opening_reads_storage_and_shows_the_result() {
        let mut st = MaintState::default();
        assert_eq!(
            st.update(MaintMsg::Open(dev())),
            vec![MaintOut::ReadStorage(dev())]
        );
        assert_eq!(st.storage, StorageView::Loading);
        let card = StorageCard {
            index: 0,
            name: None,
            state: StorageState::Unformatted,
            total_bytes: None,
            free_bytes: None,
            format_progress: None,
        };
        st.update(MaintMsg::Storage(DeviceId::new("other"), Some(vec![])));
        assert_eq!(
            st.storage,
            StorageView::Loading,
            "another device's result is ignored"
        );
        st.update(MaintMsg::Storage(dev(), Some(vec![card.clone()])));
        assert_eq!(st.storage, StorageView::Loaded(vec![card]));
        st.update(MaintMsg::Open(dev()));
        st.update(MaintMsg::Storage(dev(), None));
        assert_eq!(st.storage, StorageView::Failed);
    }

    #[test]
    fn reboot_needs_confirmation_and_cancel_sends_nothing() {
        let mut st = MaintState::default();
        assert!(
            st.update(MaintMsg::ConfirmReboot).is_empty(),
            "no sheet open"
        );
        st.update(MaintMsg::Open(dev()));
        assert!(
            st.update(MaintMsg::ConfirmReboot).is_empty(),
            "not asked yet"
        );
        st.update(MaintMsg::AskReboot);
        st.update(MaintMsg::CancelReboot);
        assert!(st.update(MaintMsg::ConfirmReboot).is_empty());
        assert!(!st.restarting(&dev()));
    }

    #[test]
    fn a_refused_reboot_clears_restarting_and_reports() {
        let mut st = MaintState::default();
        st.update(MaintMsg::Open(dev()));
        st.update(MaintMsg::AskReboot);
        st.update(MaintMsg::ConfirmReboot);
        assert_eq!(
            st.update(MaintMsg::RebootDone(dev(), false)),
            vec![MaintOut::Failed]
        );
        assert!(!st.restarting(&dev()));
    }

    #[test]
    fn reconnect_follows_the_bounded_schedule_then_gives_up() {
        let mut st = MaintState::default();
        let mut clock = FakeClock::default();
        reboot_accepted(&mut st, &mut clock);
        assert!(
            clock
                .advance(&mut st, FIRST_WAIT - Duration::from_secs(1))
                .is_empty(),
            "nothing before the first wait"
        );
        let mut retries = 0;
        let mut elapsed = FIRST_WAIT - Duration::from_secs(1);
        while st.restarting(&dev()) {
            let out = clock.advance(&mut st, Duration::from_secs(1));
            elapsed += Duration::from_secs(1);
            retries += out
                .iter()
                .filter(|o| matches!(o, MaintOut::RetryTile(_)))
                .count();
            assert!(elapsed < Duration::from_secs(600), "must stop");
        }
        assert_eq!(retries, RETRY_WAITS.len() + 1);
        let total: Duration = FIRST_WAIT + RETRY_WAITS.iter().sum::<Duration>();
        assert_eq!(elapsed, total);
        assert!(clock.timers.is_empty(), "no timer left behind");
        assert!(clock.advance(&mut st, Duration::from_secs(3600)).is_empty());
    }

    #[test]
    fn the_stream_coming_back_ends_restarting_and_stale_ticks_do_nothing() {
        let mut st = MaintState::default();
        let mut clock = FakeClock::default();
        reboot_accepted(&mut st, &mut clock);
        st.stream_changed(&dev(), true);
        assert!(st.restarting(&dev()), "still live from before the drop");
        st.stream_changed(&dev(), false);
        st.stream_changed(&dev(), true);
        assert!(!st.restarting(&dev()));
        assert!(clock.advance(&mut st, Duration::from_secs(600)).is_empty());
    }

    #[test]
    fn a_live_stream_after_the_first_retry_ends_restarting() {
        let mut st = MaintState::default();
        let mut clock = FakeClock::default();
        reboot_accepted(&mut st, &mut clock);
        let out = clock.advance(&mut st, FIRST_WAIT);
        assert_eq!(out, vec![MaintOut::RetryTile(dev())]);
        st.stream_changed(&dev(), true);
        assert!(!st.restarting(&dev()));
    }

    #[test]
    fn forget_drops_the_device() {
        let mut st = MaintState::default();
        let mut clock = FakeClock::default();
        reboot_accepted(&mut st, &mut clock);
        st.update(MaintMsg::Open(dev()));
        st.forget(&dev());
        assert!(!st.restarting(&dev()));
        assert_eq!(st.open, None);
    }

    #[test]
    fn serial_is_masked_but_its_last_four() {
        assert_eq!(mask_serial("BD1234567"), "•••••4567");
        assert_eq!(mask_serial("ABCD"), "ABCD");
        assert_eq!(mask_serial("12"), "12");
        assert_eq!(mask_serial(""), "");
        assert!(!mask_serial("Q12345678").contains("1234"));
    }
}

//! Quick controls state (privacy, tracking, alarm light, flip, siren).
//!
//! The app keeps what it believes each control of each device is set to. A change shows at
//! once (optimistic) and is rolled back if the device refuses it; every change gets a new
//! sequence number and results of an older change are ignored. Turning the siren on needs a
//! confirm step. Pure: `composition/quick.rs` runs the commands and reports back.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use camdeck_core::caps::QuickControl;
use camdeck_core::ids::DeviceId;

/// How long after starting a siren the UI waits before clearing / re-checking its state
/// so the indicator matches cameras whose siren auto-stops.
pub const SIREN_AUTO_STOP: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickMsg {
    /// The quick controls of a tile were opened: read their current state.
    Open(DeviceId),
    /// The state read from the device; `None` if the read failed.
    Read(DeviceId, QuickControl, Option<bool>),
    /// The user flipped a control. Turning the siren on only asks for confirmation.
    Set(DeviceId, QuickControl, bool),
    ConfirmSiren,
    CancelSiren,
    /// Result of change number `u64`: the value now in effect, or `None` if it failed.
    Done(DeviceId, QuickControl, u64, Option<bool>),
    /// The auto-stop timer for siren activation `u64` elapsed.
    SirenElapsed(DeviceId, u64),
}

/// What [`QuickState::update`] asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickOut {
    /// Read one control of a device, or every control it offers.
    Read(DeviceId, Option<QuickControl>),
    /// Set a control; the `u64` tags the result.
    Set(DeviceId, QuickControl, bool, u64),
    /// Schedule a siren auto-stop check for change `u64` after `Duration`.
    WatchSiren(DeviceId, u64, Duration),
    /// Privacy went off: restart the tile's stream.
    Retry(DeviceId),
    /// A change failed and was rolled back: tell the user.
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Slot {
    on: Option<bool>,
    /// The change in flight and the value to roll back to.
    pending: Option<(u64, Option<bool>)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickState {
    slots: HashMap<(DeviceId, QuickControl), Slot>,
    /// The device whose siren waits for the user's confirmation.
    pub confirm_siren: Option<DeviceId>,
    /// Sequence number of the currently sounding siren per device, for auto-stop expiry.
    siren_seq: HashMap<DeviceId, u64>,
    /// Devices whose privacy was read after their stream failed, until it plays again.
    probed: HashSet<DeviceId>,
    /// How often each device's state was forgotten, so a cached "already read" goes stale.
    epochs: HashMap<DeviceId, u64>,
    seq: u64,
}

impl QuickState {
    /// The believed state of a control; `None` until read or set.
    pub fn get(&self, id: &DeviceId, c: QuickControl) -> Option<bool> {
        self.slots.get(&(id.clone(), c)).and_then(|s| s.on)
    }

    /// Bumped each time the device's state is forgotten: a reader that remembers it read the
    /// state compares epochs to know it must read again.
    pub fn epoch(&self, id: &DeviceId) -> u64 {
        self.epochs.get(id).copied().unwrap_or(0)
    }

    /// Whether a change of this control is in flight.
    pub fn busy(&self, id: &DeviceId, c: QuickControl) -> bool {
        self.slots
            .get(&(id.clone(), c))
            .is_some_and(|s| s.pending.is_some())
    }

    pub fn privacy_on(&self, id: &DeviceId) -> bool {
        self.get(id, QuickControl::Privacy) == Some(true)
    }

    pub fn siren_on(&self, id: &DeviceId) -> bool {
        self.get(id, QuickControl::Siren) == Some(true)
    }

    /// Drops everything known about a removed or edited camera.
    pub fn forget(&mut self, id: &DeviceId) {
        *self.epochs.entry(id.clone()).or_default() += 1;
        self.slots.retain(|(d, _), _| d != id);
        self.siren_seq.remove(id);
        self.probed.remove(id);
        if self.confirm_siren.as_ref() == Some(id) {
            self.confirm_siren = None;
        }
    }

    /// The tile's stream started playing (`live`) or failed: after a failure, privacy is
    /// read once so a closed lens shows as "Privacy on" instead of an error.
    pub fn stream_changed(&mut self, id: &DeviceId, live: bool, failed: bool) -> Vec<QuickOut> {
        if live {
            self.probed.remove(id);
        } else if failed && self.probed.insert(id.clone()) {
            return vec![QuickOut::Read(id.clone(), Some(QuickControl::Privacy))];
        }
        Vec::new()
    }

    pub fn update(&mut self, msg: QuickMsg) -> Vec<QuickOut> {
        match msg {
            QuickMsg::Open(id) => vec![QuickOut::Read(id, None)],
            QuickMsg::Read(id, c, value) => {
                let slot = self.slots.entry((id.clone(), c)).or_default();
                if slot.pending.is_none() && value.is_some() {
                    slot.on = value;
                    if c == QuickControl::Siren && value == Some(false) {
                        self.siren_seq.remove(&id);
                    }
                }
                Vec::new()
            }
            QuickMsg::Set(id, QuickControl::Siren, true) => {
                if !self.siren_on(&id) {
                    self.confirm_siren = Some(id);
                }
                Vec::new()
            }
            QuickMsg::Set(id, c, on) => self.change(id, c, on),
            QuickMsg::ConfirmSiren => match self.confirm_siren.take() {
                Some(id) => self.change(id, QuickControl::Siren, true),
                None => Vec::new(),
            },
            QuickMsg::CancelSiren => {
                self.confirm_siren = None;
                Vec::new()
            }
            QuickMsg::Done(id, c, seq, result) => {
                let Some(slot) = self.slots.get_mut(&(id.clone(), c)) else {
                    return Vec::new();
                };
                let Some((_, prev)) = slot.pending.take_if(|(s, _)| *s == seq) else {
                    return Vec::new();
                };
                match result {
                    Some(on) => {
                        slot.on = Some(on);
                        if c == QuickControl::Privacy && !on && prev == Some(true) {
                            return vec![QuickOut::Retry(id)];
                        }
                        if c == QuickControl::Siren {
                            if on {
                                self.siren_seq.insert(id.clone(), seq);
                                return vec![QuickOut::WatchSiren(id, seq, SIREN_AUTO_STOP)];
                            }
                            self.siren_seq.remove(&id);
                        }
                        Vec::new()
                    }
                    None => {
                        slot.on = prev;
                        if c == QuickControl::Siren && prev != Some(true) {
                            self.siren_seq.remove(&id);
                        }
                        vec![QuickOut::Failed]
                    }
                }
            }
            QuickMsg::SirenElapsed(id, seq) => {
                if self.siren_seq.get(&id) != Some(&seq) {
                    return Vec::new();
                }
                self.siren_seq.remove(&id);
                let slot = self
                    .slots
                    .entry((id.clone(), QuickControl::Siren))
                    .or_default();
                if slot.pending.is_none() {
                    slot.on = Some(false);
                }
                vec![QuickOut::Read(id, Some(QuickControl::Siren))]
            }
        }
    }

    fn change(&mut self, id: DeviceId, c: QuickControl, on: bool) -> Vec<QuickOut> {
        self.seq += 1;
        let seq = self.seq;
        let slot = self.slots.entry((id.clone(), c)).or_default();
        // A change on top of one in flight rolls back to the last confirmed value.
        let prev = slot.pending.map_or(slot.on, |(_, p)| p);
        slot.pending = Some((seq, prev));
        slot.on = Some(on);
        vec![QuickOut::Set(id, c, on, seq)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use QuickControl::{Privacy, Siren, Tracking};

    fn a() -> DeviceId {
        DeviceId::lan("a")
    }

    #[test]
    fn open_reads_and_reads_fill_the_state() {
        let mut q = QuickState::default();
        assert_eq!(q.update(QuickMsg::Open(a())), [QuickOut::Read(a(), None)]);
        assert_eq!(q.get(&a(), Tracking), None);
        q.update(QuickMsg::Read(a(), Tracking, Some(true)));
        assert_eq!(q.get(&a(), Tracking), Some(true));
        q.update(QuickMsg::Read(a(), Tracking, None));
        assert_eq!(
            q.get(&a(), Tracking),
            Some(true),
            "a failed read keeps the value"
        );
    }

    #[test]
    fn a_change_is_optimistic_and_rolls_back_on_error() {
        let mut q = QuickState::default();
        q.update(QuickMsg::Read(a(), Tracking, Some(false)));
        let out = q.update(QuickMsg::Set(a(), Tracking, true));
        assert_eq!(out, [QuickOut::Set(a(), Tracking, true, 1)]);
        assert_eq!(q.get(&a(), Tracking), Some(true));
        assert!(q.busy(&a(), Tracking));
        // A read while the change is in flight does not undo it.
        q.update(QuickMsg::Read(a(), Tracking, Some(false)));
        assert_eq!(q.get(&a(), Tracking), Some(true));
        assert_eq!(
            q.update(QuickMsg::Done(a(), Tracking, 1, None)),
            [QuickOut::Failed]
        );
        assert_eq!(q.get(&a(), Tracking), Some(false));
        assert!(!q.busy(&a(), Tracking));
    }

    #[test]
    fn results_of_an_older_change_are_ignored() {
        let mut q = QuickState::default();
        q.update(QuickMsg::Read(a(), Tracking, Some(false)));
        q.update(QuickMsg::Set(a(), Tracking, true));
        q.update(QuickMsg::Set(a(), Tracking, false));
        assert!(q.update(QuickMsg::Done(a(), Tracking, 1, None)).is_empty());
        assert_eq!(q.get(&a(), Tracking), Some(false));
        // The newer change fails: back to the value before both.
        q.update(QuickMsg::Done(a(), Tracking, 2, None));
        assert_eq!(q.get(&a(), Tracking), Some(false));
        q.update(QuickMsg::Set(a(), Tracking, true));
        q.update(QuickMsg::Done(a(), Tracking, 3, Some(true)));
        assert_eq!(q.get(&a(), Tracking), Some(true));
    }

    #[test]
    fn the_siren_needs_a_confirm_and_stops_without_one() {
        let mut q = QuickState::default();
        assert!(q.update(QuickMsg::Set(a(), Siren, true)).is_empty());
        assert_eq!(q.confirm_siren, Some(a()));
        assert!(!q.siren_on(&a()));
        q.update(QuickMsg::CancelSiren);
        assert_eq!(q.confirm_siren, None);
        assert!(q.update(QuickMsg::ConfirmSiren).is_empty());

        q.update(QuickMsg::Set(a(), Siren, true));
        assert_eq!(
            q.update(QuickMsg::ConfirmSiren),
            [QuickOut::Set(a(), Siren, true, 1)]
        );
        assert!(q.siren_on(&a()));
        assert_eq!(
            q.update(QuickMsg::Set(a(), Siren, false)),
            [QuickOut::Set(a(), Siren, false, 2)]
        );
        assert!(!q.siren_on(&a()));
    }

    #[test]
    fn privacy_off_restarts_the_stream() {
        let mut q = QuickState::default();
        q.update(QuickMsg::Read(a(), Privacy, Some(true)));
        assert!(q.privacy_on(&a()));
        q.update(QuickMsg::Set(a(), Privacy, false));
        assert_eq!(
            q.update(QuickMsg::Done(a(), Privacy, 1, Some(false))),
            [QuickOut::Retry(a())]
        );
        q.update(QuickMsg::Set(a(), Privacy, true));
        assert!(
            q.update(QuickMsg::Done(a(), Privacy, 2, Some(true)))
                .is_empty()
        );
    }

    #[test]
    fn a_failed_stream_reads_privacy_once_until_it_plays() {
        let mut q = QuickState::default();
        let read = [QuickOut::Read(a(), Some(Privacy))];
        assert_eq!(q.stream_changed(&a(), false, true), read);
        assert!(q.stream_changed(&a(), false, true).is_empty());
        assert!(q.stream_changed(&a(), false, false).is_empty());
        q.stream_changed(&a(), true, false);
        assert_eq!(q.stream_changed(&a(), false, true), read);
    }

    #[test]
    fn forget_drops_a_camera() {
        let mut q = QuickState::default();
        q.update(QuickMsg::Read(a(), Privacy, Some(true)));
        q.update(QuickMsg::Set(a(), Siren, true));
        assert_eq!(q.epoch(&a()), 0);
        q.forget(&a());
        assert!(!q.privacy_on(&a()));
        assert_eq!(q.get(&a(), Privacy), None);
        assert_eq!(q.confirm_siren, None);
        // The epoch moves on, so the hover bar reads the forgotten state again.
        assert_eq!(q.epoch(&a()), 1);
    }

    #[test]
    fn siren_auto_stop_watches_and_clears_indicator() {
        let mut q = QuickState::default();
        q.update(QuickMsg::Set(a(), Siren, true));
        assert_eq!(
            q.update(QuickMsg::ConfirmSiren),
            [QuickOut::Set(a(), Siren, true, 1)]
        );
        assert_eq!(
            q.update(QuickMsg::Done(a(), Siren, 1, Some(true))),
            [QuickOut::WatchSiren(a(), 1, SIREN_AUTO_STOP)]
        );
        assert!(q.siren_on(&a()));

        // A stale timer id does nothing.
        assert!(q.update(QuickMsg::SirenElapsed(a(), 99)).is_empty());
        assert!(q.siren_on(&a()));

        // When the matching timer fires, the indicator clears and verifies with the device.
        assert_eq!(
            q.update(QuickMsg::SirenElapsed(a(), 1)),
            [QuickOut::Read(a(), Some(Siren))]
        );
        assert!(!q.siren_on(&a()));
    }
}

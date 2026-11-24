//! Push-to-talk state (ADR-0017).
//!
//! The UI reports each frame which tile the user holds talk on (mouse on a mic button or
//! Space on the focused tile). [`TalkState::hold`] turns changes of that hold into start and
//! stop commands, so only one tile talks at a time and releasing the hold, losing window
//! focus or hiding the tile always stops the talk. Every start gets a new sequence number;
//! updates of an older talk are ignored. A talk that failed restarts only when the hold
//! changes, so a button held down does not retry in a loop.

use camdeck_core::ids::DeviceId;

/// Why a talk ended with an error, as shown to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkFailure {
    MicMissing,
    MicDenied,
    Unsupported,
    Auth,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkPhase {
    /// Microphone opening and RTSP setup in progress.
    Connecting,
    /// Packets are being sent.
    Talking,
}

/// A status change of the running talk, sent back by the composition root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TalkUpdate {
    Talking,
    Ended,
    Failed(TalkFailure),
}

/// What [`TalkState`] asks the composition root to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkCmd {
    Start(DeviceId, u64),
    Stop(DeviceId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkState {
    /// The tile the user holds talk on, as last reported by the UI.
    pub held: Option<DeviceId>,
    on: Option<(DeviceId, u64, TalkPhase)>,
    seq: u64,
}

impl TalkState {
    /// Whether `id` is talking or connecting.
    pub fn is_on(&self, id: &DeviceId) -> bool {
        self.phase(id).is_some()
    }

    pub fn phase(&self, id: &DeviceId) -> Option<TalkPhase> {
        self.on
            .as_ref()
            .filter(|(on, _, _)| on == id)
            .map(|(_, _, p)| *p)
    }

    /// The tile that talks now, if any.
    pub fn active(&self) -> Option<&DeviceId> {
        self.on.as_ref().map(|(id, _, _)| id)
    }

    /// Records the new hold and returns the commands it needs.
    pub fn hold(&mut self, new: Option<DeviceId>) -> Vec<TalkCmd> {
        if self.held == new {
            return Vec::new();
        }
        self.held = new.clone();
        let mut out = Vec::new();
        if let Some((id, _, _)) = self.on.take_if(|(id, _, _)| Some(&*id) != new.as_ref()) {
            out.push(TalkCmd::Stop(id));
        }
        if let Some(id) = new
            && self.on.is_none()
        {
            self.seq += 1;
            self.on = Some((id.clone(), self.seq, TalkPhase::Connecting));
            out.push(TalkCmd::Start(id, self.seq));
        }
        out
    }

    /// Applies an update of talk `seq` on `id`. Returns the failure to show, if any.
    pub fn update(&mut self, id: &DeviceId, seq: u64, up: TalkUpdate) -> Option<TalkFailure> {
        let (on, s, phase) = self.on.as_mut()?;
        if on != id || *s != seq {
            return None;
        }
        match up {
            TalkUpdate::Talking => {
                *phase = TalkPhase::Talking;
                None
            }
            TalkUpdate::Ended => {
                self.on = None;
                None
            }
            TalkUpdate::Failed(f) => {
                self.on = None;
                Some(f)
            }
        }
    }

    /// Forgets a talk on a removed camera without a stop command (the tile teardown stops
    /// it). Returns whether one was on.
    pub fn forget(&mut self, id: &DeviceId) -> bool {
        if self.held.as_ref() == Some(id) {
            self.held = None;
        }
        self.on.take_if(|(on, _, _)| on == id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a() -> DeviceId {
        DeviceId::lan("a")
    }

    fn b() -> DeviceId {
        DeviceId::lan("b")
    }

    #[test]
    fn hold_starts_and_release_stops() {
        let mut t = TalkState::default();
        assert_eq!(t.hold(Some(a())), vec![TalkCmd::Start(a(), 1)]);
        assert_eq!(t.phase(&a()), Some(TalkPhase::Connecting));
        assert!(t.hold(Some(a())).is_empty(), "same hold is a no-op");
        assert_eq!(t.hold(None), vec![TalkCmd::Stop(a())]);
        assert!(!t.is_on(&a()));
        assert!(t.hold(None).is_empty());
    }

    #[test]
    fn only_one_tile_talks_at_a_time() {
        let mut t = TalkState::default();
        t.hold(Some(a()));
        assert_eq!(
            t.hold(Some(b())),
            vec![TalkCmd::Stop(a()), TalkCmd::Start(b(), 2)]
        );
        assert!(!t.is_on(&a()));
        assert_eq!(t.active(), Some(&b()));
    }

    #[test]
    fn updates_of_an_old_talk_are_ignored() {
        let mut t = TalkState::default();
        t.hold(Some(a()));
        t.hold(None);
        t.hold(Some(a()));
        assert_eq!(
            t.update(&a(), 1, TalkUpdate::Failed(TalkFailure::Auth)),
            None
        );
        assert_eq!(t.phase(&a()), Some(TalkPhase::Connecting));
        assert_eq!(t.update(&a(), 2, TalkUpdate::Talking), None);
        assert_eq!(t.phase(&a()), Some(TalkPhase::Talking));
        assert_eq!(t.update(&b(), 2, TalkUpdate::Ended), None);
        assert!(t.is_on(&a()));
    }

    #[test]
    fn failure_clears_the_talk_and_does_not_retry_while_held() {
        let mut t = TalkState::default();
        t.hold(Some(a()));
        assert_eq!(
            t.update(&a(), 1, TalkUpdate::Failed(TalkFailure::MicDenied)),
            Some(TalkFailure::MicDenied)
        );
        assert!(!t.is_on(&a()));
        assert!(t.hold(Some(a())).is_empty(), "still held: no retry loop");
        assert!(t.hold(None).is_empty(), "nothing to stop");
        assert_eq!(t.hold(Some(a())), vec![TalkCmd::Start(a(), 2)]);
    }

    #[test]
    fn ended_clears_without_a_failure() {
        let mut t = TalkState::default();
        t.hold(Some(a()));
        assert_eq!(t.update(&a(), 1, TalkUpdate::Ended), None);
        assert!(!t.is_on(&a()));
    }

    #[test]
    fn forget_drops_the_talk_of_a_removed_camera() {
        let mut t = TalkState::default();
        t.hold(Some(a()));
        assert!(!t.forget(&b()));
        assert!(t.forget(&a()));
        assert_eq!(t.held, None);
        assert_eq!(t.hold(Some(a())), vec![TalkCmd::Start(a(), 2)]);
    }
}

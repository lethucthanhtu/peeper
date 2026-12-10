//! A PTZ command that did not work: what the user is told once, whether the camera's PTZ pad
//! shows it is failing, and which command a Retry sends again (audit UX-04).
//!
//! The composition root reports each failure with [`Msg::PtzFailed`], and a success with
//! [`Msg::PtzOk`] only while the camera is failing; a held move fails many times a second, so
//! only the first failure of a streak raises a toast.

use std::collections::HashMap;

use camdeck_core::error::Error;
use camdeck_core::ids::DeviceId;

use crate::i18n::{self, Key};
use crate::state::{AppState, Effect, PtzCmd};

/// Why a PTZ command failed, in the few classes that need different advice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PtzFailReason {
    /// Offline, timed out or the network broke: the command may not have reached the camera.
    Unreachable,
    /// The camera did not accept the login.
    Auth,
    /// The camera answered and refused: it may not support this move.
    Refused,
    /// Anything else.
    Other,
}

impl PtzFailReason {
    pub fn of(e: &Error) -> Self {
        match e {
            Error::Offline { .. } | Error::Timeout | Error::Io(_) => Self::Unreachable,
            Error::Auth { .. } => Self::Auth,
            Error::NotSupported { .. }
            | Error::Vendor { .. }
            | Error::Protocol(_)
            | Error::Incompatible { .. } => Self::Refused,
            Error::RateLimited { .. }
            | Error::SecretStoreUnavailable(_)
            | Error::Media(_)
            | Error::Internal(_) => Self::Other,
        }
    }

    fn key(self) -> Key {
        match self {
            Self::Unreachable => Key::PtzFailedUnreachable,
            Self::Auth => Key::PtzFailedAuth,
            Self::Refused => Key::PtzFailedRefused,
            Self::Other => Key::PtzFailedOther,
        }
    }
}

/// The plain reason and next step for the toast of `camera`.
pub(crate) fn notice_text(camera: &str, reason: PtzFailReason) -> String {
    i18n::t(reason.key()).replace("{camera}", camera)
}

/// Whether the toast for a failure streak was shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Announce {
    /// The user was not told yet.
    Due,
    Shown,
    /// Retry sent the command again; its failure, if any, is told again.
    Retrying,
}

#[derive(Clone, Debug)]
struct Failure {
    /// The command that failed last; Retry sends it again.
    cmd: PtzCmd,
    reason: PtzFailReason,
    announce: Announce,
}

/// The cameras whose PTZ commands are failing right now.
#[derive(Clone, Debug, Default)]
pub struct PtzFailures(HashMap<DeviceId, Failure>);

impl PtzFailures {
    /// Drops what is known about `device`, for a camera that was removed.
    pub fn forget(&mut self, device: &DeviceId) {
        self.0.remove(device);
    }

    /// Whether the last command to `device` failed and none has worked since.
    pub fn is_failing(&self, device: &DeviceId) -> bool {
        self.0.contains_key(device)
    }

    /// The reason to tell the user, once per streak. Stays `Some` until [`Self::announced`].
    pub fn due(&self, device: &DeviceId) -> Option<PtzFailReason> {
        let f = self.0.get(device)?;
        (f.announce == Announce::Due).then_some(f.reason)
    }

    /// Notes a failed `cmd`. A held move fails many times a second, so only the first failure of
    /// a streak (or the first after a Retry) becomes due.
    fn record(&mut self, device: DeviceId, cmd: PtzCmd, reason: PtzFailReason) {
        let f = self.0.entry(device).or_insert(Failure {
            cmd: cmd.clone(),
            reason,
            announce: Announce::Due,
        });
        if f.announce == Announce::Retrying {
            f.announce = Announce::Due;
        }
        f.cmd = cmd;
        f.reason = reason;
    }

    fn announced(&mut self, device: &DeviceId) {
        if let Some(f) = self.0.get_mut(device) {
            f.announce = Announce::Shown;
        }
    }

    fn clear(&mut self, device: &DeviceId) {
        self.0.remove(device);
    }

    /// The command to send again (see [`replay`]). It stays failing until a command works.
    fn retry(&mut self, device: &DeviceId) -> Option<PtzCmd> {
        let f = self.0.get_mut(device)?;
        f.announce = Announce::Retrying;
        Some(replay(&f.cmd))
    }
}

/// What Retry sends for a failed `cmd`. A move is never replayed: the user let go of the
/// control long ago, so a replayed velocity would turn the camera with nobody holding it. A
/// stop checks the camera answers without moving it. Discrete commands are sent again as is.
fn replay(cmd: &PtzCmd) -> PtzCmd {
    match cmd {
        PtzCmd::Move(_) => PtzCmd::Stop,
        other => other.clone(),
    }
}

/// [`Msg::PtzFailed`](crate::state::Msg::PtzFailed): marks the camera failing. The camera's tile
/// shows the toast with Retry (`ui::ptz`), once per streak.
pub(crate) fn failed(
    state: &mut AppState,
    device: DeviceId,
    cmd: PtzCmd,
    reason: PtzFailReason,
) -> Vec<Effect> {
    state.ptz_failures.record(device, cmd, reason);
    Vec::new()
}

/// [`Msg::PtzFailureAnnounced`](crate::state::Msg::PtzFailureAnnounced): the toast was shown.
pub(crate) fn announced(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    state.ptz_failures.announced(device);
    Vec::new()
}

/// [`Msg::PtzOk`](crate::state::Msg::PtzOk): a command worked, so the camera is no longer failing.
pub(crate) fn succeeded(state: &mut AppState, device: &DeviceId) -> Vec<Effect> {
    state.ptz_failures.clear(device);
    Vec::new()
}

/// [`Msg::RetryPtz`](crate::state::Msg::RetryPtz): sends the last failed command again, or a
/// stop when it was a move.
pub(crate) fn retry(state: &mut AppState, device: DeviceId) -> Vec<Effect> {
    state
        .ptz_failures
        .retry(&device)
        .map(|cmd| Effect::Ptz(device, cmd))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetId, PresetKey, ProviderId};
    use camdeck_core::traits::PtzVelocity;

    use super::*;
    use crate::state::{Msg, update};

    fn cam() -> DeviceId {
        DeviceId::new("lan:fake-ptz")
    }

    fn state() -> AppState {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cam(),
            "Porch",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn failed_msg(cmd: PtzCmd) -> Msg {
        Msg::PtzFailed(cam(), cmd, PtzFailReason::Unreachable)
    }

    fn mv() -> PtzCmd {
        PtzCmd::Move(PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        })
    }

    #[test]
    fn every_error_class_gets_advice() {
        let io = Error::Io("x".into());
        let cases = [
            (Error::Timeout, PtzFailReason::Unreachable),
            (io, PtzFailReason::Unreachable),
            (Error::Auth { user_action: true }, PtzFailReason::Auth),
            (
                Error::Vendor {
                    code: "c".into(),
                    message: "m".into(),
                },
                PtzFailReason::Refused,
            ),
            (Error::Internal("x".into()), PtzFailReason::Other),
        ];
        for (e, want) in cases {
            assert_eq!(PtzFailReason::of(&e), want, "{e:?}");
        }
    }

    #[test]
    fn the_notice_names_the_camera_and_gives_a_next_step() {
        for reason in [
            PtzFailReason::Unreachable,
            PtzFailReason::Auth,
            PtzFailReason::Refused,
            PtzFailReason::Other,
        ] {
            let text = notice_text("Porch", reason);
            assert!(text.contains("Porch"), "{text}");
            assert!(!text.contains('{'), "no placeholder is left: {text}");
        }
    }

    fn fail(f: &mut PtzFailures, cmd: PtzCmd) {
        f.record(cam(), cmd, PtzFailReason::Unreachable);
    }

    #[test]
    fn a_streak_is_due_until_the_toast_is_shown_and_then_stays_quiet() {
        let mut f = PtzFailures::default();
        assert_eq!(f.due(&cam()), None);
        fail(&mut f, mv());
        assert_eq!(f.due(&cam()), Some(PtzFailReason::Unreachable));
        f.announced(&cam());
        fail(&mut f, mv());
        assert_eq!(f.due(&cam()), None, "a held move fails again and again");
        assert!(f.is_failing(&cam()));
    }

    #[test]
    fn a_success_clears_the_failure_and_the_next_streak_is_due_again() {
        let mut f = PtzFailures::default();
        fail(&mut f, mv());
        f.announced(&cam());
        f.clear(&cam());
        assert!(!f.is_failing(&cam()));
        fail(&mut f, mv());
        assert!(f.due(&cam()).is_some());
    }

    #[test]
    fn retry_returns_the_last_failed_command_and_a_second_failure_is_due() {
        let mut f = PtzFailures::default();
        assert_eq!(f.retry(&cam()), None, "nothing failed, nothing to retry");
        fail(&mut f, mv());
        fail(&mut f, PtzCmd::Stop);
        f.announced(&cam());
        assert_eq!(f.retry(&cam()), Some(PtzCmd::Stop));
        assert!(f.is_failing(&cam()), "still failing until a command works");
        assert_eq!(f.due(&cam()), None, "the old failure is not told twice");
        fail(&mut f, PtzCmd::Stop);
        assert!(f.due(&cam()).is_some(), "the failed retry is told");
    }

    #[test]
    fn a_failed_move_is_due_once_with_a_reason() {
        let mut st = state();
        update(&mut st, failed_msg(mv()));
        assert!(st.ptz_failures.is_failing(&cam()));
        assert_eq!(
            st.ptz_failures.due(&cam()),
            Some(PtzFailReason::Unreachable)
        );
        update(&mut st, Msg::PtzFailureAnnounced(cam()));
        update(&mut st, failed_msg(mv()));
        assert_eq!(st.ptz_failures.due(&cam()), None);
        assert!(st.banners.is_empty(), "the toast is raised by the tile");
    }

    #[test]
    fn a_success_clears_the_failing_state() {
        let mut st = state();
        update(&mut st, failed_msg(mv()));
        update(&mut st, Msg::PtzOk(cam()));
        assert!(!st.ptz_failures.is_failing(&cam()));
    }

    #[test]
    fn retry_sends_the_last_failed_command_again() {
        let mut st = state();
        update(&mut st, failed_msg(PtzCmd::Goto(PresetId::new("3"))));
        let fx = update(&mut st, Msg::RetryPtz(cam()));
        assert!(
            matches!(fx.as_slice(), [Effect::Ptz(d, PtzCmd::Goto(p))] if *d == cam() && p.as_str() == "3"),
            "{fx:?}"
        );
    }

    #[test]
    fn retry_after_a_failed_move_sends_a_stop_not_the_old_velocity() {
        let mut st = state();
        update(&mut st, failed_msg(mv()));
        let fx = update(&mut st, Msg::RetryPtz(cam()));
        assert!(
            matches!(fx.as_slice(), [Effect::Ptz(d, PtzCmd::Stop)] if *d == cam()),
            "{fx:?}"
        );
        assert!(
            st.ptz_failures.is_failing(&cam()),
            "failing until the stop works"
        );
    }

    #[test]
    fn discrete_commands_are_replayed_as_they_were() {
        let point = PtzCmd::Point { x: 0.25, y: 0.75 };
        assert_eq!(replay(&point), point);
        assert_eq!(replay(&PtzCmd::Stop), PtzCmd::Stop);
        let goto = PtzCmd::Goto(PresetId::new("2"));
        assert_eq!(replay(&goto), goto);
    }

    #[test]
    fn retry_with_nothing_failed_does_nothing() {
        let mut st = state();
        assert!(update(&mut st, Msg::RetryPtz(cam())).is_empty());
    }

    #[test]
    fn failures_are_per_camera() {
        let mut f = PtzFailures::default();
        fail(&mut f, mv());
        assert!(!f.is_failing(&DeviceId::new("lan:other")));
    }
}

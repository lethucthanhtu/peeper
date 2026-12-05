//! Tile session state machine (arch section 4.9) with reconnect backoff (4.5).
//!
//! [`Machine::next`] is a pure transition function: it never reads the clock and never does
//! I/O. The runner feeds it events with the current time and a random number for
//! jitter, and executes the returned [`Action`]s.

use std::time::{Duration, Instant};

use camdeck_core::backoff::Backoff;
use camdeck_core::caps::CapabilityKind;
use camdeck_core::error::{Error, MediaError};
use camdeck_core::traits::StreamEndReason;

/// Live/Opening stall threshold.
pub const STALL: Duration = Duration::from_secs(10);
/// Healthy playback for this long resets the reconnect backoff.
pub const HEALTHY_RESET: Duration = Duration::from_secs(60);
/// A refresh starts this long before the source's `expires_at`.
pub const REFRESH_LEAD: Duration = Duration::from_secs(30);
/// A make-before-break refresh that shows no first frame within this time is abandoned.
pub const REFRESH_TIMEOUT: Duration = Duration::from_secs(10);
/// A tile hidden for this long pauses its stream.
pub const HIDDEN_PAUSE: Duration = Duration::from_secs(10);
/// Retry interval while the secret store is unavailable.
pub const SECRET_RETRY: Duration = Duration::from_secs(60);
/// Consecutive invalid-data decode errors before the Image Encryption hint.
pub const INVALID_DATA_HINT: u32 = 5;
/// Upper limit for a server-supplied `RateLimited.retry_after`. A bridge passes the value
/// through from its JSON unchecked, so an absurd one (even `u64::MAX` ms) must not park the
/// tile for ages. Five minutes is enough for real server rate limits.
pub const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);
/// Identical consecutive failures before the tile says it cannot connect (ADR-0021). It keeps
/// retrying on the shared schedule (ADR-0035) while it is shown.
pub const GIVE_UP_AFTER: u32 = 3;

/// How long a tile that has never shown a frame keeps treating "the camera is offline" from
/// the provider as "waking up" (ADR-0028). Such failures still add to the streak, but inside
/// this window they are exempt from [`GIVE_UP_AFTER`]; after it the streak gives up as usual.
pub const WAKE_GRACE: Duration = Duration::from_secs(45);
/// Longest pause between two tries while the camera is waking up.
pub const WAKE_RETRY: Duration = Duration::from_secs(5);

/// The reconnect backoff every tile uses: 2 s, 5 s, 15 s, 30 s, then every 60 s, ±20 %
/// (ADR-0035).
pub fn default_backoff() -> Backoff {
    Backoff::retry()
}

/// The timing constants a [`Machine`] and its `TileRunner` use. Production
/// code always gets [`SessionTuning::default`] (the module constants above); tests inject
/// millisecond values so wall-clock sleeps do not dominate the suite (ADR-U04).
#[derive(Clone, Copy, Debug)]
pub struct SessionTuning {
    pub hidden_pause: Duration,
    pub stall: Duration,
    pub healthy_reset: Duration,
    pub refresh_lead: Duration,
    pub refresh_timeout: Duration,
}

impl Default for SessionTuning {
    fn default() -> Self {
        Self {
            hidden_pause: HIDDEN_PAUSE,
            stall: STALL,
            healthy_reset: HEALTHY_RESET,
            refresh_lead: REFRESH_LEAD,
            refresh_timeout: REFRESH_TIMEOUT,
        }
    }
}

/// Tile session state (arch section 4.9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Opening {
        since: Instant,
    },
    Live {
        since: Instant,
        healthy_since: Instant,
    },
    Refreshing {
        deadline: Instant,
        /// Carried over from `Live`: the old session keeps playing during a refresh.
        healthy_since: Instant,
    },
    Reconnecting {
        attempt: u32,
        next_at: Instant,
    },
    AuthFailed,
    SecretStoreUnavailable {
        retry_at: Instant,
    },
    ProviderUnavailable,
    /// The provider or its cloud says the camera itself is offline: no retries until the device
    /// list reports it online again or the user retries.
    DeviceOffline,
    DeviceLost,
    Paused,
    Closed,
}

/// A data-free copy of [`State`] for the UI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StateKind {
    Opening,
    Live,
    Refreshing,
    Reconnecting,
    AuthFailed,
    SecretStoreUnavailable,
    ProviderUnavailable,
    DeviceOffline,
    DeviceLost,
    Paused,
    Closed,
}

impl State {
    pub fn kind(&self) -> StateKind {
        match self {
            State::Opening { .. } => StateKind::Opening,
            State::Live { .. } => StateKind::Live,
            State::Refreshing { .. } => StateKind::Refreshing,
            State::Reconnecting { .. } => StateKind::Reconnecting,
            State::AuthFailed => StateKind::AuthFailed,
            State::SecretStoreUnavailable { .. } => StateKind::SecretStoreUnavailable,
            State::ProviderUnavailable => StateKind::ProviderUnavailable,
            State::DeviceOffline => StateKind::DeviceOffline,
            State::DeviceLost => StateKind::DeviceLost,
            State::Paused => StateKind::Paused,
            State::Closed => StateKind::Closed,
        }
    }
}

/// Inputs to the machine (arch section 4.9). `Tick` is sent for every `ScheduleTick`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    OpenOk,
    OpenErr(Error),
    FirstFrame,
    MediaError(MediaError),
    Stall,
    /// The provider or the pipeline ended the stream; the reason, when the provider gave one,
    /// is what the tile shows while it retries (else [`Reason::Stream`]).
    StreamEnded(Option<Reason>),
    ExpiresSoon,
    ProviderDown,
    ProviderUp,
    /// The provider reports the camera offline: stop retrying until [`Event::DeviceOnline`].
    DeviceOffline,
    /// The provider reports the camera online again: reopen now.
    DeviceOnline,
    GpuLost,
    GpuRestored,
    Hidden,
    Visible,
    UserRetry,
    Resume,
    Close,
    Tick,
}

impl Event {
    /// A failure that a tile retries on a timer; when the provider says the camera is offline,
    /// the runner turns it into [`Event::DeviceOffline`] instead.
    pub fn is_retryable_failure(&self) -> bool {
        match self {
            Event::OpenErr(e) => Reason::of(e).is_some(),
            Event::Stall | Event::StreamEnded(_) => true,
            _ => false,
        }
    }
}

/// User-facing hints the tile shows next to its state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hint {
    ImageEncryption,
    /// Stream decryption failed: per-camera verification code / encryption key wrong or missing.
    EncryptionKey,
    EnterPassword,
    SecretStoreUnavailable,
    ProviderUnavailable,
    /// The provider says the camera is offline; the tile waits instead of retrying.
    DeviceOffline,
    /// The provider cannot stream live video at all (e.g. a cloud bridge without remote live).
    LiveNotSupported,
    FfmpegMissing,
    /// A retryable failure; the tile keeps retrying fast and shows why.
    Retrying(Reason),
    /// The provider said the camera is offline or asleep on a tile that never showed a frame:
    /// it may be waking up, so the tile keeps connecting without a failure message for
    /// [`WAKE_GRACE`] (ADR-0028).
    Waking,
    /// [`GIVE_UP_AFTER`] identical failures in a row: the tile says it cannot connect, the
    /// retries go on at the schedule's pace (ADR-0035) and the user can retry now.
    Unreachable(Reason),
}

/// Why a retryable open or stream failed, in words the user understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    /// The camera or the network did not answer.
    Offline,
    /// The vendor cloud refused or failed the request.
    Cloud,
    /// The stream opened but broke, ended or never delivered a frame.
    Stream,
    /// Another client or login took the stream over.
    Kicked,
}

impl Reason {
    /// The reason a provider's `stream.ended` is shown with; `None` when it gave none that
    /// says more than "the stream ended".
    pub fn of_end(why: StreamEndReason) -> Option<Self> {
        match why {
            StreamEndReason::Offline => Some(Self::Offline),
            StreamEndReason::Kicked => Some(Self::Kicked),
            StreamEndReason::Other => None,
        }
    }

    /// The reason a retryable error is shown with; `None` for errors that carry their own hint.
    fn of(e: &Error) -> Option<Self> {
        match e {
            Error::Offline { .. } | Error::Timeout => Some(Self::Offline),
            Error::Vendor { .. } | Error::RateLimited { .. } => Some(Self::Cloud),
            Error::Media(MediaError::InvalidData) => None,
            Error::Media(_) | Error::Io(_) | Error::Internal(_) => Some(Self::Stream),
            _ => None,
        }
    }
}

/// Work for the runner. `CloseSession` closes every session of the tile (also a pending
/// refresh) and is a no-op when none is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    CloseSession,
    StartRefresh,
    CommitRefresh,
    AbortRefresh,
    ScheduleTick(Instant),
    ShowHint(Hint),
    StopDecoder,
    ResumeDecoder,
}

/// The per-tile machine: holds the backoff, the invalid-data streak and the hidden-since time.
#[derive(Clone, Debug)]
pub struct Machine {
    backoff: Backoff,
    invalid_streak: u32,
    /// The reason of the last retryable failure and how often it repeated in a row.
    streak: Option<(Reason, u32)>,
    /// A first frame was shown since the last user retry, resume or reopen after a pause, so
    /// an offline stream end is a lost camera, not one that is still waking up.
    lived: bool,
    /// When the first wake end (an offline end on a tile that has not lived) of the current
    /// streak arrived; the wake grace runs from it. Non-wake failures never set it.
    wake_since: Option<Instant>,
    hidden_since: Option<Instant>,
    /// `DeviceLost` was entered from `Live`, so `GpuRestored` resumes instead of reopening.
    lost_from_live: bool,
    /// An active recording needs the demux kept open when the view pauses.
    keep_stream: bool,
    /// `Paused` stopped only the decoder so an active recording could keep running.
    paused_with_stream: bool,
    tuning: SessionTuning,
}

impl Machine {
    pub fn new(backoff: Backoff) -> Self {
        Self::new_with_tuning(backoff, SessionTuning::default())
    }

    pub fn new_with_tuning(backoff: Backoff, tuning: SessionTuning) -> Self {
        Self {
            backoff,
            invalid_streak: 0,
            streak: None,
            lived: false,
            wake_since: None,
            hidden_since: None,
            lost_from_live: false,
            keep_stream: false,
            paused_with_stream: false,
            tuning,
        }
    }

    /// Updates whether an active recording needs the stream kept open while paused.
    /// Returns [`Action::CloseSession`] when a paused tile was only holding its stream for it.
    pub fn set_keep_stream(&mut self, keep: bool, state: &State) -> Option<Action> {
        self.keep_stream = keep;
        if !keep && *state == State::Paused && self.paused_with_stream {
            self.paused_with_stream = false;
            return Some(Action::CloseSession);
        }
        None
    }

    /// One transition. `rnd` in `0.0..=1.0` is the backoff jitter input (0.5 = none).
    pub fn next(
        &mut self,
        state: State,
        ev: Event,
        now: Instant,
        rnd: f64,
    ) -> (State, Vec<Action>) {
        // A tile in Live or Refreshing has shown a frame, however it got there.
        if matches!(state, State::Live { .. } | State::Refreshing { .. }) {
            self.lived = true;
        }
        // Visibility is tracked in every state; only the pausable ones arm the pause timer.
        match ev {
            Event::Hidden => {
                if self.hidden_since.is_some() {
                    return (state, vec![]);
                }
                self.hidden_since = Some(now);
                let actions = if pausable(&state) {
                    vec![Action::ScheduleTick(now + self.tuning.hidden_pause)]
                } else {
                    vec![]
                };
                return (state, actions);
            }
            Event::Visible => {
                let was_hidden = self.hidden_since.take().is_some();
                // A failed tile coming back into view (playback closed, window restored) is
                // what the user looks at now: retry at once rather than when the backoff is due.
                if was_hidden
                    && matches!(
                        state,
                        State::Reconnecting { .. } | State::SecretStoreUnavailable { .. }
                    )
                {
                    return self.retry(now);
                }
                if state == State::Paused {
                    if self.paused_with_stream {
                        self.paused_with_stream = false;
                        return (
                            State::Live {
                                since: now,
                                healthy_since: now,
                            },
                            vec![Action::ResumeDecoder],
                        );
                    }
                    // A new open after a pause is a fresh start: the camera may have gone to
                    // sleep meanwhile, and an old wake window must not eat its grace.
                    self.clear_streak();
                    self.lived = false;
                    return self.open(now);
                }
                return (state, vec![]);
            }
            Event::Tick if pausable(&state) => {
                if let Some(h) = self.hidden_since
                    && now >= h + self.tuning.hidden_pause
                {
                    let actions = match &state {
                        State::Opening { .. } => vec![Action::CloseSession],
                        State::Live { healthy_since, .. } => {
                            self.leave_live(*healthy_since, now);
                            if self.keep_stream {
                                self.paused_with_stream = true;
                                vec![Action::StopDecoder]
                            } else {
                                vec![Action::CloseSession]
                            }
                        }
                        State::Refreshing { healthy_since, .. } => {
                            self.leave_live(*healthy_since, now);
                            if self.keep_stream {
                                self.paused_with_stream = true;
                                vec![Action::AbortRefresh, Action::StopDecoder]
                            } else {
                                vec![Action::AbortRefresh, Action::CloseSession]
                            }
                        }
                        _ => vec![],
                    };
                    return (State::Paused, actions);
                }
            }
            _ => {}
        }

        // A camera the provider reports offline is not retried on a timer. Only the states that
        // can fail or sit in backoff take it; a live tile ends by its own stream failure.
        if ev == Event::DeviceOffline
            && matches!(
                state,
                State::Opening { .. }
                    | State::Live { .. }
                    | State::Refreshing { .. }
                    | State::Reconnecting { .. }
            )
        {
            return self.device_offline(&state, now);
        }

        match state {
            State::Opening { .. } => match ev {
                Event::OpenErr(e) => self.fail(&e, false, now, rnd),
                Event::FirstFrame => {
                    self.invalid_streak = 0;
                    self.clear_streak();
                    self.lived = true;
                    (
                        State::Live {
                            since: now,
                            healthy_since: now,
                        },
                        vec![],
                    )
                }
                Event::MediaError(e) => self.fail(&Error::Media(e), true, now, rnd),
                Event::Stall => self.stream_lost(None, now, rnd),
                Event::StreamEnded(why) => self.stream_lost(why, now, rnd),
                Event::ProviderDown => (
                    State::ProviderUnavailable,
                    vec![
                        Action::CloseSession,
                        Action::ShowHint(Hint::ProviderUnavailable),
                    ],
                ),
                Event::GpuLost => {
                    self.lost_from_live = false;
                    (State::DeviceLost, vec![Action::StopDecoder])
                }
                Event::Resume => {
                    self.backoff.reset();
                    self.clear_streak();
                    self.lived = false;
                    (state, vec![])
                }
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::Live { healthy_since, .. } => match ev {
                Event::MediaError(e) => {
                    self.leave_live(healthy_since, now);
                    self.fail(&Error::Media(e), true, now, rnd)
                }
                Event::Stall => {
                    self.leave_live(healthy_since, now);
                    self.stream_lost(None, now, rnd)
                }
                Event::StreamEnded(why) => {
                    self.leave_live(healthy_since, now);
                    self.stream_lost(why, now, rnd)
                }
                Event::ExpiresSoon => {
                    let deadline = now + self.tuning.refresh_timeout;
                    (
                        State::Refreshing {
                            deadline,
                            healthy_since,
                        },
                        vec![Action::StartRefresh, Action::ScheduleTick(deadline)],
                    )
                }
                Event::GpuLost => {
                    self.leave_live(healthy_since, now);
                    self.lost_from_live = true;
                    (State::DeviceLost, vec![Action::StopDecoder])
                }
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::Refreshing {
                deadline,
                healthy_since,
            } => {
                // The old session kept showing frames throughout, so `healthy_since` survives
                // both a commit and an abort.
                let back_to_live = State::Live {
                    since: now,
                    healthy_since,
                };
                match ev {
                    Event::FirstFrame => {
                        self.invalid_streak = 0;
                        self.clear_streak();
                        (back_to_live, vec![Action::CommitRefresh])
                    }
                    Event::Tick if now >= deadline => (back_to_live, vec![Action::AbortRefresh]),
                    Event::OpenErr(_) | Event::ProviderDown => {
                        (back_to_live, vec![Action::AbortRefresh])
                    }
                    Event::MediaError(e) => {
                        self.leave_live(healthy_since, now);
                        let (s, mut a) = self.fail(&Error::Media(e), true, now, rnd);
                        a.insert(0, Action::AbortRefresh);
                        (s, a)
                    }
                    ev @ (Event::Stall | Event::StreamEnded(_)) => {
                        let why = match ev {
                            Event::StreamEnded(why) => why,
                            _ => None,
                        };
                        self.leave_live(healthy_since, now);
                        let (s, mut a) = self.stream_lost(why, now, rnd);
                        a.insert(0, Action::AbortRefresh);
                        (s, a)
                    }
                    Event::GpuLost => {
                        self.leave_live(healthy_since, now);
                        self.lost_from_live = false;
                        (
                            State::DeviceLost,
                            vec![Action::AbortRefresh, Action::StopDecoder],
                        )
                    }
                    Event::Close => (State::Closed, vec![Action::CloseSession]),
                    _ => (state, vec![]),
                }
            }
            State::Reconnecting { next_at, .. } => match ev {
                Event::Tick if now >= next_at => self.open(now),
                Event::UserRetry | Event::Resume => self.retry(now),
                Event::ProviderDown => (
                    State::ProviderUnavailable,
                    vec![Action::ShowHint(Hint::ProviderUnavailable)],
                ),
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::DeviceOffline => match ev {
                Event::DeviceOnline | Event::UserRetry | Event::Resume => self.retry(now),
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::AuthFailed => match ev {
                Event::UserRetry => self.retry(now),
                Event::Close => (State::Closed, vec![]),
                _ => (state, vec![]),
            },
            State::SecretStoreUnavailable { retry_at } => match ev {
                Event::Tick if now >= retry_at => self.open(now),
                Event::UserRetry | Event::Resume => self.retry(now),
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::ProviderUnavailable => match ev {
                Event::ProviderUp | Event::UserRetry => self.retry(now),
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::DeviceLost => match ev {
                Event::GpuRestored if self.lost_from_live => {
                    self.lost_from_live = false;
                    let mut actions = vec![Action::ResumeDecoder];
                    // The pause tick armed before the reset was ignored in `DeviceLost`;
                    // re-arm it so a tile that is still hidden is not left decoding.
                    if let Some(h) = self.hidden_since {
                        actions.push(Action::ScheduleTick(
                            (h + self.tuning.hidden_pause).max(now),
                        ));
                    }
                    (
                        State::Live {
                            since: now,
                            healthy_since: now,
                        },
                        actions,
                    )
                }
                Event::GpuRestored => self.open(now),
                Event::Close => (State::Closed, vec![Action::CloseSession]),
                _ => (state, vec![]),
            },
            State::Paused => match ev {
                Event::Close => {
                    let actions = if self.paused_with_stream {
                        self.paused_with_stream = false;
                        vec![Action::CloseSession]
                    } else {
                        vec![]
                    };
                    (State::Closed, actions)
                }
                Event::StreamEnded(_) | Event::MediaError(_) | Event::ProviderDown
                    if self.paused_with_stream =>
                {
                    self.paused_with_stream = false;
                    (State::Paused, vec![Action::CloseSession])
                }
                _ => (state, vec![]),
            },
            State::Closed => (state, vec![]),
        }
    }

    /// Leaving `Live`: playback that stayed healthy long enough resets the backoff.
    fn leave_live(&mut self, healthy_since: Instant, now: Instant) {
        if now.saturating_duration_since(healthy_since) >= self.tuning.healthy_reset {
            self.backoff.reset();
        }
    }

    /// Reopen now. While hidden, re-arm the pause timer so a hidden tile does not stay open.
    fn open(&mut self, now: Instant) -> (State, Vec<Action>) {
        let mut actions = vec![Action::Open];
        if let Some(h) = self.hidden_since {
            actions.push(Action::ScheduleTick(
                (h + self.tuning.hidden_pause).max(now),
            ));
        }
        (State::Opening { since: now }, actions)
    }

    /// A user- or system-driven retry: fresh backoff and streak, reopen now.
    fn retry(&mut self, now: Instant) -> (State, Vec<Action>) {
        self.backoff.reset();
        self.invalid_streak = 0;
        self.clear_streak();
        self.lived = false;
        self.open(now)
    }

    /// The provider says the camera is offline: close what is open, say so and wait.
    fn device_offline(&mut self, from: &State, now: Instant) -> (State, Vec<Action>) {
        let mut actions = vec![];
        match from {
            State::Refreshing { healthy_since, .. } => {
                self.leave_live(*healthy_since, now);
                actions.push(Action::AbortRefresh);
            }
            State::Live { healthy_since, .. } => self.leave_live(*healthy_since, now),
            _ => {}
        }
        self.clear_streak();
        actions.push(Action::CloseSession);
        actions.push(Action::ShowHint(Hint::DeviceOffline));
        (State::DeviceOffline, actions)
    }

    fn clear_streak(&mut self) {
        self.streak = None;
        self.wake_since = None;
    }

    /// A stall or an ended stream: retried like a timeout, shown with the provider's reason
    /// or as a stream failure.
    fn stream_lost(&mut self, why: Option<Reason>, now: Instant, rnd: f64) -> (State, Vec<Action>) {
        let reason = why.unwrap_or(Reason::Stream);
        // A camera that never showed a frame and now reports offline may still be waking up.
        let wake = reason == Reason::Offline && !self.lived;
        self.fail_as(&Error::Timeout, Some(reason), wake, true, now, rnd)
    }

    /// Classify a failure. `had_session` adds `CloseSession` before the other actions.
    fn fail(
        &mut self,
        e: &Error,
        had_session: bool,
        now: Instant,
        rnd: f64,
    ) -> (State, Vec<Action>) {
        self.fail_as(e, Reason::of(e), false, had_session, now, rnd)
    }

    /// [`Self::fail`] with the reason a retry is shown with. The same reason
    /// [`GIVE_UP_AFTER`] times in a row shows [`Hint::Unreachable`]; the retries go on at the
    /// schedule's pace. `wake` marks an
    /// offline end that may be a camera waking up: it still counts in the streak, but for
    /// [`WAKE_GRACE`] it retries every [`WAKE_RETRY`] at most, shows [`Hint::Waking`] and is
    /// exempt from the give-up.
    fn fail_as(
        &mut self,
        e: &Error,
        reason: Option<Reason>,
        wake: bool,
        had_session: bool,
        now: Instant,
        rnd: f64,
    ) -> (State, Vec<Action>) {
        let mut actions = if had_session {
            vec![Action::CloseSession]
        } else {
            vec![]
        };
        let mut min_delay = Duration::ZERO;
        match e {
            Error::Auth { .. } | Error::Media(MediaError::RtspStatus(401 | 403)) => {
                actions.push(Action::ShowHint(Hint::EnterPassword));
                return (State::AuthFailed, actions);
            }
            Error::Media(MediaError::EncryptionKey) => {
                actions.push(Action::ShowHint(Hint::EncryptionKey));
                return (State::AuthFailed, actions);
            }
            Error::SecretStoreUnavailable(_) => {
                let retry_at = now + SECRET_RETRY;
                actions.push(Action::ShowHint(Hint::SecretStoreUnavailable));
                actions.push(Action::ScheduleTick(retry_at));
                return (State::SecretStoreUnavailable { retry_at }, actions);
            }
            // Retrying cannot help: stop and say why instead of spinning.
            Error::NotSupported {
                capability: CapabilityKind::Live,
            } => {
                actions.push(Action::ShowHint(Hint::LiveNotSupported));
                return (State::ProviderUnavailable, actions);
            }
            Error::NotSupported { .. }
            | Error::Incompatible { .. }
            | Error::Protocol(_)
            | Error::Media(MediaError::Unsupported) => {
                actions.push(Action::ShowHint(Hint::ProviderUnavailable));
                return (State::ProviderUnavailable, actions);
            }
            Error::Media(MediaError::FfmpegMissing) => {
                actions.push(Action::ShowHint(Hint::FfmpegMissing));
                return (State::ProviderUnavailable, actions);
            }
            Error::RateLimited { retry_after } => {
                min_delay = (*retry_after).min(MAX_RETRY_AFTER);
            }
            Error::Media(MediaError::InvalidData) => {
                self.invalid_streak = self.invalid_streak.saturating_add(1);
                if self.invalid_streak == INVALID_DATA_HINT {
                    actions.push(Action::ShowHint(Hint::ImageEncryption));
                }
            }
            Error::Media(_) => self.invalid_streak = 0,
            Error::Offline { .. }
            | Error::Timeout
            | Error::Vendor { .. }
            | Error::Io(_)
            | Error::Internal(_) => {}
        }
        let mut delay = self.backoff.next_delay(rnd).max(min_delay);
        if let Some(reason) = reason {
            let count = match self.streak {
                Some((r, n)) if r == reason => n.saturating_add(1),
                _ => 1,
            };
            self.streak = Some((reason, count));
            if count == 1 {
                self.wake_since = None;
            }
            // Only a wake end starts the window, so earlier non-wake failures cannot shorten it.
            let in_grace = wake && {
                let wake_start = *self.wake_since.get_or_insert(now);
                now < wake_start + WAKE_GRACE
            };
            if in_grace {
                delay = delay.min(WAKE_RETRY);
                actions.push(Action::ShowHint(Hint::Waking));
            } else if count >= GIVE_UP_AFTER {
                actions.push(Action::ShowHint(Hint::Unreachable(reason)));
            } else {
                actions.push(Action::ShowHint(Hint::Retrying(reason)));
            }
        }
        // `delay` is bounded (backoff max or `MAX_RETRY_AFTER`), so the add cannot overflow in
        // practice; the guard only keeps this pure function from ever panicking.
        let next_at = now.checked_add(delay).unwrap_or(now);
        actions.push(Action::ScheduleTick(next_at));
        (
            State::Reconnecting {
                attempt: self.backoff.attempt(),
                next_at,
            },
            actions,
        )
    }
}

/// States in which a hidden tile is paused after [`HIDDEN_PAUSE`].
fn pausable(state: &State) -> bool {
    matches!(
        state,
        State::Opening { .. }
            | State::Live { .. }
            | State::Refreshing { .. }
            | State::Reconnecting { .. }
            | State::SecretStoreUnavailable { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::*;

    const S: Duration = Duration::from_secs(2);
    /// The schedule's last step: every retry after the fourth.
    const SLOW: Duration = Duration::from_secs(60);

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn m() -> Machine {
        Machine::new(default_backoff())
    }

    fn reconnecting_1(t0: Instant) -> State {
        State::Reconnecting {
            attempt: 1,
            next_at: t0 + S,
        }
    }

    fn all_states(t0: Instant) -> Vec<State> {
        vec![
            State::Opening { since: t0 },
            State::Live {
                since: t0,
                healthy_since: t0,
            },
            State::Refreshing {
                deadline: t0 + REFRESH_TIMEOUT,
                healthy_since: t0,
            },
            reconnecting_1(t0),
            State::AuthFailed,
            State::SecretStoreUnavailable {
                retry_at: t0 + SECRET_RETRY,
            },
            State::ProviderUnavailable,
            State::DeviceOffline,
            State::DeviceLost,
            State::Paused,
            State::Closed,
        ]
    }

    fn all_events() -> Vec<Event> {
        vec![
            Event::OpenOk,
            Event::OpenErr(Error::Offline { device: None }),
            Event::FirstFrame,
            Event::MediaError(MediaError::Decoder("eof".into())),
            Event::Stall,
            Event::StreamEnded(None),
            Event::ExpiresSoon,
            Event::ProviderDown,
            Event::ProviderUp,
            Event::DeviceOffline,
            Event::DeviceOnline,
            Event::GpuLost,
            Event::GpuRestored,
            Event::Hidden,
            Event::Visible,
            Event::UserRetry,
            Event::Resume,
            Event::Close,
            Event::Tick,
        ]
    }

    fn ev_name(ev: &Event) -> &'static str {
        match ev {
            Event::OpenOk => "OpenOk",
            Event::OpenErr(_) => "OpenErr",
            Event::FirstFrame => "FirstFrame",
            Event::MediaError(_) => "MediaError",
            Event::Stall => "Stall",
            Event::StreamEnded(_) => "StreamEnded",
            Event::ExpiresSoon => "ExpiresSoon",
            Event::ProviderDown => "ProviderDown",
            Event::ProviderUp => "ProviderUp",
            Event::DeviceOffline => "DeviceOffline",
            Event::DeviceOnline => "DeviceOnline",
            Event::GpuLost => "GpuLost",
            Event::GpuRestored => "GpuRestored",
            Event::Hidden => "Hidden",
            Event::Visible => "Visible",
            Event::UserRetry => "UserRetry",
            Event::Resume => "Resume",
            Event::Close => "Close",
            Event::Tick => "Tick",
        }
    }

    /// Every listed (state, event) pair with its expected result for a fresh machine at
    /// `t0`, `rnd = 0.5`, no timer due. Every other pair must leave the state unchanged.
    fn listed(t0: Instant) -> Vec<(StateKind, &'static str, State, Vec<Action>)> {
        use StateKind as K;
        let opening = State::Opening { since: t0 };
        let live = State::Live {
            since: t0,
            healthy_since: t0,
        };
        let refreshing = State::Refreshing {
            deadline: t0 + REFRESH_TIMEOUT,
            healthy_since: t0,
        };
        let rc = reconnecting_1(t0);
        let ssu = State::SecretStoreUnavailable {
            retry_at: t0 + SECRET_RETRY,
        };
        let sched = ScheduleTick(t0 + S);
        let hide = ScheduleTick(t0 + HIDDEN_PAUSE);
        let pu = ShowHint(Hint::ProviderUnavailable);
        let offline = ShowHint(Hint::Retrying(Reason::Offline));
        let broke = ShowHint(Hint::Retrying(Reason::Stream));
        let off = State::DeviceOffline;
        let gone = ShowHint(Hint::DeviceOffline);
        vec![
            (
                K::Opening,
                "DeviceOffline",
                off.clone(),
                vec![CloseSession, gone.clone()],
            ),
            (
                K::Live,
                "DeviceOffline",
                off.clone(),
                vec![CloseSession, gone.clone()],
            ),
            (
                K::Refreshing,
                "DeviceOffline",
                off.clone(),
                vec![AbortRefresh, CloseSession, gone.clone()],
            ),
            (
                K::Reconnecting,
                "DeviceOffline",
                off.clone(),
                vec![CloseSession, gone.clone()],
            ),
            (
                K::DeviceOffline,
                "DeviceOnline",
                opening.clone(),
                vec![Open],
            ),
            (K::DeviceOffline, "UserRetry", opening.clone(), vec![Open]),
            (K::DeviceOffline, "Resume", opening.clone(), vec![Open]),
            (K::DeviceOffline, "Close", State::Closed, vec![CloseSession]),
            (
                K::Opening,
                "OpenErr",
                rc.clone(),
                vec![offline.clone(), sched.clone()],
            ),
            (K::Opening, "FirstFrame", live.clone(), vec![]),
            (
                K::Opening,
                "MediaError",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Opening,
                "Stall",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Opening,
                "StreamEnded",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Opening,
                "ProviderDown",
                State::ProviderUnavailable,
                vec![CloseSession, pu.clone()],
            ),
            (K::Opening, "GpuLost", State::DeviceLost, vec![StopDecoder]),
            (K::Opening, "Hidden", opening.clone(), vec![hide.clone()]),
            (K::Opening, "Close", State::Closed, vec![CloseSession]),
            (
                K::Live,
                "MediaError",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Live,
                "Stall",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Live,
                "StreamEnded",
                rc.clone(),
                vec![CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Live,
                "ExpiresSoon",
                refreshing.clone(),
                vec![StartRefresh, ScheduleTick(t0 + REFRESH_TIMEOUT)],
            ),
            (K::Live, "GpuLost", State::DeviceLost, vec![StopDecoder]),
            (K::Live, "Hidden", live.clone(), vec![hide.clone()]),
            (K::Live, "Close", State::Closed, vec![CloseSession]),
            (K::Refreshing, "OpenErr", live.clone(), vec![AbortRefresh]),
            (
                K::Refreshing,
                "FirstFrame",
                live.clone(),
                vec![CommitRefresh],
            ),
            (
                K::Refreshing,
                "MediaError",
                rc.clone(),
                vec![AbortRefresh, CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Refreshing,
                "Stall",
                rc.clone(),
                vec![AbortRefresh, CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Refreshing,
                "StreamEnded",
                rc.clone(),
                vec![AbortRefresh, CloseSession, broke.clone(), sched.clone()],
            ),
            (
                K::Refreshing,
                "ProviderDown",
                live.clone(),
                vec![AbortRefresh],
            ),
            (
                K::Refreshing,
                "GpuLost",
                State::DeviceLost,
                vec![AbortRefresh, StopDecoder],
            ),
            (
                K::Refreshing,
                "Hidden",
                refreshing.clone(),
                vec![hide.clone()],
            ),
            (K::Refreshing, "Close", State::Closed, vec![CloseSession]),
            (
                K::Reconnecting,
                "ProviderDown",
                State::ProviderUnavailable,
                vec![pu.clone()],
            ),
            (K::Reconnecting, "Hidden", rc.clone(), vec![hide.clone()]),
            (K::Reconnecting, "UserRetry", opening.clone(), vec![Open]),
            (K::Reconnecting, "Resume", opening.clone(), vec![Open]),
            (K::Reconnecting, "Close", State::Closed, vec![CloseSession]),
            (K::AuthFailed, "UserRetry", opening.clone(), vec![Open]),
            (K::AuthFailed, "Close", State::Closed, vec![]),
            (
                K::SecretStoreUnavailable,
                "Hidden",
                ssu.clone(),
                vec![hide.clone()],
            ),
            (
                K::SecretStoreUnavailable,
                "UserRetry",
                opening.clone(),
                vec![Open],
            ),
            (
                K::SecretStoreUnavailable,
                "Resume",
                opening.clone(),
                vec![Open],
            ),
            (
                K::SecretStoreUnavailable,
                "Close",
                State::Closed,
                vec![CloseSession],
            ),
            (
                K::ProviderUnavailable,
                "ProviderUp",
                opening.clone(),
                vec![Open],
            ),
            (
                K::ProviderUnavailable,
                "UserRetry",
                opening.clone(),
                vec![Open],
            ),
            (
                K::ProviderUnavailable,
                "Close",
                State::Closed,
                vec![CloseSession],
            ),
            (K::DeviceLost, "GpuRestored", opening.clone(), vec![Open]),
            (K::DeviceLost, "Close", State::Closed, vec![CloseSession]),
            (K::Paused, "Visible", opening.clone(), vec![Open]),
            (K::Paused, "Close", State::Closed, vec![]),
        ]
    }

    #[test]
    fn transition_table_covers_every_event_in_every_state() {
        let t0 = Instant::now();
        let table = listed(t0);
        let mut used = 0;
        for state in all_states(t0) {
            for ev in all_events() {
                let name = ev_name(&ev);
                let got = m().next(state.clone(), ev, t0, 0.5);
                let want = match table
                    .iter()
                    .find(|(k, e, _, _)| *k == state.kind() && *e == name)
                {
                    Some((_, _, s, a)) => {
                        used += 1;
                        (s.clone(), a.clone())
                    }
                    None => (state.clone(), vec![]),
                };
                assert_eq!(got, want, "{:?} + {name}", state.kind());
            }
        }
        assert_eq!(used, table.len(), "table has an entry for an unknown pair");
    }

    fn live(t: Instant) -> State {
        State::Live {
            since: t,
            healthy_since: t,
        }
    }

    #[test]
    fn a_device_offline_tile_schedules_no_retry_and_ignores_ticks() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(State::Opening { since: t0 }, Event::DeviceOffline, t0, 0.5);
        assert_eq!(s, State::DeviceOffline);
        assert!(!a.iter().any(|x| matches!(x, ScheduleTick(_))));
        // However late a stale tick arrives, it does not reopen.
        let (s, a) = mc.next(s, Event::Tick, t0 + secs(3600), 0.5);
        assert_eq!(s, State::DeviceOffline);
        assert!(a.is_empty());
    }

    #[test]
    fn device_online_after_offline_restarts_the_backoff() {
        let t0 = Instant::now();
        let mut mc = m();
        // Run the schedule up so that a leftover backoff would show.
        let mut st = State::Opening { since: t0 };
        for _ in 0..4 {
            let (s, _) = mc.next(st, Event::OpenErr(Error::Offline { device: None }), t0, 0.5);
            st = State::Opening { since: t0 };
            let _ = s;
        }
        let (s, _) = mc.next(st, Event::DeviceOffline, t0, 0.5);
        let (s, a) = mc.next(s, Event::DeviceOnline, t0, 0.5);
        assert_eq!(s, State::Opening { since: t0 });
        assert_eq!(a, vec![Open]);
        let (_, a) = mc.next(s, Event::OpenErr(Error::Offline { device: None }), t0, 0.5);
        assert!(a.contains(&ScheduleTick(t0 + S)), "{a:?}");
        assert!(
            a.contains(&ShowHint(Hint::Retrying(Reason::Offline))),
            "{a:?}"
        );
    }

    #[test]
    fn only_timer_retried_failures_can_become_device_offline() {
        assert!(Event::OpenErr(Error::Offline { device: None }).is_retryable_failure());
        assert!(Event::OpenErr(Error::Timeout).is_retryable_failure());
        assert!(Event::Stall.is_retryable_failure());
        assert!(Event::StreamEnded(Some(Reason::Offline)).is_retryable_failure());
        assert!(!Event::OpenErr(Error::Auth { user_action: true }).is_retryable_failure());
        assert!(!Event::OpenErr(Error::Media(MediaError::InvalidData)).is_retryable_failure());
        assert!(!Event::Tick.is_retryable_failure());
    }

    #[test]
    fn open_err_auth_goes_auth_failed() {
        let t0 = Instant::now();
        let (s, a) = m().next(
            State::Opening { since: t0 },
            Event::OpenErr(Error::Auth { user_action: true }),
            t0,
            0.5,
        );
        assert_eq!(s, State::AuthFailed);
        assert_eq!(a, vec![ShowHint(Hint::EnterPassword)]);
    }

    #[test]
    fn secret_not_found_is_auth_failed_and_unavailable_retries_60s() {
        let t0 = Instant::now();
        let mut mc = m();
        // The provider maps SecretError::NotFound to Error::Auth { user_action: true }.
        let (s, _) = mc.next(
            State::Opening { since: t0 },
            Event::OpenErr(Error::Auth { user_action: true }),
            t0,
            0.5,
        );
        assert_eq!(s.kind(), StateKind::AuthFailed);

        let (s, a) = mc.next(
            State::Opening { since: t0 },
            Event::OpenErr(Error::SecretStoreUnavailable("0x5".into())),
            t0,
            0.5,
        );
        assert_eq!(
            s,
            State::SecretStoreUnavailable {
                retry_at: t0 + secs(60)
            }
        );
        assert_eq!(
            a,
            vec![
                ShowHint(Hint::SecretStoreUnavailable),
                ScheduleTick(t0 + secs(60))
            ]
        );
        let (s2, a2) = mc.next(s.clone(), Event::Tick, t0 + secs(59), 0.5);
        assert_eq!((s2, a2), (s.clone(), vec![]));
        let (s3, a3) = mc.next(s, Event::Tick, t0 + secs(60), 0.5);
        assert_eq!(
            s3,
            State::Opening {
                since: t0 + secs(60)
            }
        );
        assert_eq!(a3, vec![Open]);
    }

    /// Drives `Live → MediaError → Reconnecting → Tick → Opening → OpenOk → FirstFrame`
    /// once and returns the `Reconnecting` state it passed through.
    fn fail_once(mc: &mut Machine, t: Instant, rnd: f64) -> State {
        let (s, _) = mc.next(
            live(t),
            Event::MediaError(MediaError::Decoder("x".into())),
            t,
            rnd,
        );
        s
    }

    #[test]
    fn media_error_from_live_backs_off_on_the_retry_schedule() {
        let t = Instant::now();
        let mut mc = m();
        let mut got = vec![];
        for i in 0..7 {
            // Alternate the reason so the give-up rule stays out of the way.
            let s = if i % 2 == 0 {
                fail_once(&mut mc, t, 0.5)
            } else {
                let opening = State::Opening { since: t };
                mc.next(opening, Event::OpenErr(Error::Timeout), t, 0.5).0
            };
            match s {
                State::Reconnecting { attempt, next_at } => got.push((attempt, next_at - t)),
                s => panic!("{s:?}"),
            }
        }
        assert_eq!(
            got,
            vec![
                (1, secs(2)),
                (2, secs(5)),
                (3, secs(15)),
                (4, secs(30)),
                (5, secs(60)),
                (6, secs(60)),
                (7, secs(60)),
            ]
        );
        let mut mc = m();
        let State::Reconnecting { next_at, .. } = fail_once(&mut mc, t, 1.0) else {
            panic!()
        };
        assert_eq!(next_at - t, Duration::from_millis(2400));
    }

    #[test]
    fn healthy_60s_resets_backoff() {
        let t0 = Instant::now();
        let mut mc = m();
        for _ in 0..4 {
            fail_once(&mut mc, t0, 0.5);
        }
        let (s, _) = mc.next(
            State::Opening { since: t0 },
            Event::FirstFrame,
            t0 + secs(1),
            0.5,
        );
        let t1 = t0 + secs(62);
        let (s, _) = mc.next(
            s,
            Event::MediaError(MediaError::Decoder("x".into())),
            t1,
            0.5,
        );
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t1 + S
            }
        );
        // Less than 60 s healthy keeps counting.
        let (s, _) = mc.next(State::Opening { since: t1 }, Event::FirstFrame, t1, 0.5);
        let t2 = t1 + secs(59);
        let (s, _) = mc.next(s, Event::Stall, t2, 0.5);
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 2,
                next_at: t2 + secs(5)
            }
        );
    }

    #[test]
    fn resume_resets_backoff_and_reopens_now() {
        let t0 = Instant::now();
        let mut mc = m();
        let mut s = State::Opening { since: t0 };
        for _ in 0..6 {
            s = fail_once(&mut mc, t0, 0.5);
        }
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 6,
                next_at: t0 + SLOW
            }
        );
        let t1 = t0 + secs(2);
        let (s, a) = mc.next(s, Event::Resume, t1, 0.5);
        assert_eq!(s, State::Opening { since: t1 });
        assert_eq!(a, vec![Open]);
        let (s, _) = mc.next(s, Event::OpenErr(Error::Timeout), t1, 0.5);
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t1 + S
            }
        );
    }

    #[test]
    fn five_invalid_data_shows_encryption_hint_and_keeps_retrying() {
        let t = Instant::now();
        let mut mc = m();
        let mut s = State::Opening { since: t };
        for i in 1..=6 {
            let (s1, _) = mc.next(s, Event::OpenOk, t, 0.5);
            let (s2, a) = mc.next(s1, Event::MediaError(MediaError::InvalidData), t, 0.5);
            assert_eq!(s2.kind(), StateKind::Reconnecting, "round {i}");
            assert_eq!(
                a.contains(&ShowHint(Hint::ImageEncryption)),
                i == 5,
                "round {i}: {a:?}"
            );
            assert!(a.iter().any(|x| matches!(x, ScheduleTick(_))));
            let State::Reconnecting { next_at, .. } = s2 else {
                unreachable!()
            };
            let (s3, a) = mc.next(s2, Event::Tick, next_at, 0.5);
            assert_eq!(a, vec![Open]);
            s = s3;
        }
        // A good frame breaks the streak.
        let mut mc = m();
        for _ in 0..4 {
            mc.next(
                State::Opening { since: t },
                Event::MediaError(MediaError::InvalidData),
                t,
                0.5,
            );
        }
        mc.next(State::Opening { since: t }, Event::FirstFrame, t, 0.5);
        let (_, a) = mc.next(live(t), Event::MediaError(MediaError::InvalidData), t, 0.5);
        assert!(!a.contains(&ShowHint(Hint::ImageEncryption)));
    }

    #[test]
    fn rtsp_401_is_auth_failed() {
        let t = Instant::now();
        for code in [401, 403] {
            let (s, a) = m().next(
                live(t),
                Event::MediaError(MediaError::RtspStatus(code)),
                t,
                0.5,
            );
            assert_eq!(s, State::AuthFailed);
            assert_eq!(a, vec![CloseSession, ShowHint(Hint::EnterPassword)]);
            let (s, a) = m().next(
                State::Opening { since: t },
                Event::OpenErr(Error::Media(MediaError::RtspStatus(code))),
                t,
                0.5,
            );
            assert_eq!(s, State::AuthFailed);
            assert_eq!(a, vec![ShowHint(Hint::EnterPassword)]);
            // No retry on time alone.
            let (s, a) = m().next(State::AuthFailed, Event::Tick, t + secs(3600), 0.5);
            assert_eq!((s, a), (State::AuthFailed, vec![]));
        }
        // Other RTSP statuses retry.
        let (s, _) = m().next(
            live(t),
            Event::MediaError(MediaError::RtspStatus(503)),
            t,
            0.5,
        );
        assert_eq!(s.kind(), StateKind::Reconnecting);
    }

    #[test]
    fn provider_down_open_err_then_up() {
        let t = Instant::now();
        let mut mc = m();
        // The runner maps an open() error during ProviderHealth::Unavailable to ProviderDown.
        let (s, a) = mc.next(State::Opening { since: t }, Event::ProviderDown, t, 0.5);
        assert_eq!(s, State::ProviderUnavailable);
        assert!(a.contains(&ShowHint(Hint::ProviderUnavailable)));
        let (s, a) = mc.next(s, Event::Tick, t + secs(600), 0.5);
        assert_eq!((s.clone(), a), (State::ProviderUnavailable, vec![]));
        let t1 = t + secs(700);
        let (s, a) = mc.next(s, Event::ProviderUp, t1, 0.5);
        assert_eq!(s, State::Opening { since: t1 });
        assert_eq!(a, vec![Open]);
    }

    #[test]
    fn expires_soon_refresh_make_before_break() {
        let t = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(live(t), Event::ExpiresSoon, t, 0.5);
        assert_eq!(
            s,
            State::Refreshing {
                deadline: t + REFRESH_TIMEOUT,
                healthy_since: t
            }
        );
        assert_eq!(a, vec![StartRefresh, ScheduleTick(t + REFRESH_TIMEOUT)]);

        // New session shows its first frame: commit.
        let t1 = t + secs(2);
        let (s1, a) = mc.next(s.clone(), Event::FirstFrame, t1, 0.5);
        // The original `healthy_since` survives a commit and an abort.
        let kept = |since| State::Live {
            since,
            healthy_since: t,
        };
        assert_eq!((s1, a), (kept(t1), vec![CommitRefresh]));

        // Tick before the deadline: nothing; at the deadline: abort, old session keeps playing.
        let (s2, a) = mc.next(s.clone(), Event::Tick, t + secs(9), 0.5);
        assert_eq!((s2, a), (s.clone(), vec![]));
        let t2 = t + REFRESH_TIMEOUT;
        let (s2, a) = mc.next(s.clone(), Event::Tick, t2, 0.5);
        assert_eq!((s2, a), (kept(t2), vec![AbortRefresh]));

        // The old session ends during the refresh.
        let (s3, a) = mc.next(s, Event::StreamEnded(None), t1, 0.5);
        assert_eq!(s3.kind(), StateKind::Reconnecting);
        assert_eq!(&a[..2], &[AbortRefresh, CloseSession]);
    }

    #[test]
    fn hidden_ten_seconds_pauses() {
        let t = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(live(t), Event::Hidden, t, 0.5);
        assert_eq!(a, vec![ScheduleTick(t + HIDDEN_PAUSE)]);
        let (s, a) = mc.next(s, Event::Tick, t + secs(9), 0.5);
        assert_eq!((s.clone(), a), (live(t), vec![]));
        let (s, a) = mc.next(s, Event::Tick, t + secs(10), 0.5);
        assert_eq!((s.clone(), a), (State::Paused, vec![CloseSession]));
        let t1 = t + secs(20);
        let (s, a) = mc.next(s, Event::Visible, t1, 0.5);
        assert_eq!((s, a), (State::Opening { since: t1 }, vec![Open]));
    }

    #[test]
    fn hidden_pauses_from_reconnecting_and_refreshing() {
        let t = Instant::now();
        let mut mc = m();
        let rc = State::Reconnecting {
            attempt: 3,
            next_at: t + secs(30),
        };
        let (s, _) = mc.next(rc, Event::Hidden, t, 0.5);
        let (s, a) = mc.next(s, Event::Tick, t + secs(10), 0.5);
        assert_eq!((s, a), (State::Paused, vec![]));

        let mut mc = m();
        let rf = State::Refreshing {
            deadline: t + secs(20),
            healthy_since: t,
        };
        let (s, _) = mc.next(rf, Event::Hidden, t, 0.5);
        let (s, a) = mc.next(s, Event::Tick, t + secs(10), 0.5);
        assert_eq!((s, a), (State::Paused, vec![AbortRefresh, CloseSession]));
    }

    #[test]
    fn hidden_then_visible_within_10s_stays_live() {
        let t = Instant::now();
        let mut mc = m();
        let (s, _) = mc.next(live(t), Event::Hidden, t, 0.5);
        let (s, a) = mc.next(s, Event::Visible, t + secs(5), 0.5);
        assert_eq!((s.clone(), a), (live(t), vec![]));
        let (s, a) = mc.next(s, Event::Tick, t + secs(15), 0.5);
        assert_eq!((s, a), (live(t), vec![]));
    }

    #[test]
    fn gpu_lost_and_restored() {
        let t = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(live(t), Event::GpuLost, t, 0.5);
        assert_eq!((s.clone(), a), (State::DeviceLost, vec![StopDecoder]));
        let t1 = t + secs(3);
        let (s, a) = mc.next(s, Event::GpuRestored, t1, 0.5);
        assert_eq!((s, a), (live(t1), vec![ResumeDecoder]));
    }

    #[test]
    fn gpu_lost_while_opening_or_refreshing() {
        let t = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(State::Opening { since: t }, Event::GpuLost, t, 0.5);
        assert_eq!((s.clone(), a), (State::DeviceLost, vec![StopDecoder]));
        let (s, a) = mc.next(s, Event::GpuRestored, t, 0.5);
        assert_eq!((s, a), (State::Opening { since: t }, vec![Open]));

        let mut mc = m();
        let (s, a) = mc.next(
            State::Refreshing {
                deadline: t + secs(10),
                healthy_since: t,
            },
            Event::GpuLost,
            t,
            0.5,
        );
        assert_eq!(
            (s.clone(), a),
            (State::DeviceLost, vec![AbortRefresh, StopDecoder])
        );
        let (s, a) = mc.next(s, Event::GpuRestored, t, 0.5);
        assert_eq!((s, a), (State::Opening { since: t }, vec![Open]));
    }

    #[test]
    fn close_from_any_state() {
        let t = Instant::now();
        for state in all_states(t) {
            let kind = state.kind();
            let (s, a) = m().next(state, Event::Close, t, 0.5);
            assert_eq!(s, State::Closed, "{kind:?}");
            let no_session = matches!(
                kind,
                StateKind::Closed | StateKind::Paused | StateKind::AuthFailed
            );
            let want = if no_session {
                vec![]
            } else {
                vec![CloseSession]
            };
            assert_eq!(a, want, "{kind:?}");
        }
    }

    #[test]
    fn user_retry_from_terminal_states() {
        let t = Instant::now();
        for state in [
            State::AuthFailed,
            State::SecretStoreUnavailable {
                retry_at: t + secs(60),
            },
            State::ProviderUnavailable,
        ] {
            let mut mc = m();
            for _ in 0..5 {
                fail_once(&mut mc, t, 0.5);
            }
            let kind = state.kind();
            let (s, a) = mc.next(state, Event::UserRetry, t, 0.5);
            assert_eq!(
                (s.clone(), a),
                (State::Opening { since: t }, vec![Open]),
                "{kind:?}"
            );
            let (s, _) = mc.next(s, Event::OpenErr(Error::Timeout), t, 0.5);
            assert_eq!(
                s,
                State::Reconnecting {
                    attempt: 1,
                    next_at: t + S
                },
                "{kind:?}: backoff was not reset"
            );
        }
    }

    #[test]
    fn kind_matches_variant() {
        let t = Instant::now();
        for state in all_states(t) {
            let dbg = format!("{state:?}");
            let kind = format!("{:?}", state.kind());
            assert!(
                dbg == kind || dbg.starts_with(&format!("{kind} {{")),
                "{dbg} vs {kind}"
            );
        }
    }

    #[test]
    fn not_supported_does_not_spin() {
        let t = Instant::now();
        let cases = [
            (
                Event::OpenErr(Error::NotSupported {
                    capability: CapabilityKind::Live,
                }),
                Hint::LiveNotSupported,
            ),
            (
                Event::OpenErr(Error::Incompatible { supported: vec![] }),
                Hint::ProviderUnavailable,
            ),
            (
                Event::MediaError(MediaError::Unsupported),
                Hint::ProviderUnavailable,
            ),
            (
                Event::MediaError(MediaError::FfmpegMissing),
                Hint::FfmpegMissing,
            ),
            (
                Event::OpenErr(Error::Media(MediaError::FfmpegMissing)),
                Hint::FfmpegMissing,
            ),
        ];
        for (ev, hint) in cases {
            let dbg = format!("{ev:?}");
            // `OpenErr` only arrives while opening; media errors also from `Live`.
            let starts = if matches!(ev, Event::OpenErr(_)) {
                vec![State::Opening { since: t }]
            } else {
                vec![State::Opening { since: t }, live(t)]
            };
            for start in starts {
                let mut mc = m();
                let (s, a) = mc.next(start, ev.clone(), t, 0.5);
                assert_ne!(s.kind(), StateKind::Reconnecting, "{dbg}");
                assert!(a.contains(&ShowHint(hint)), "{dbg}: {a:?}");
                assert!(!a.contains(&Open), "{dbg}");
                for dt in [1, 30, 3600] {
                    let (s2, a2) = mc.next(s.clone(), Event::Tick, t + secs(dt), 0.5);
                    assert_eq!((s2, a2), (s.clone(), vec![]), "{dbg}");
                }
            }
        }
    }

    #[test]
    fn live_provider_down_stays_live() {
        let t = Instant::now();
        let (s, a) = m().next(live(t), Event::ProviderDown, t, 0.5);
        assert_eq!((s, a), (live(t), vec![]));
    }

    #[test]
    fn rate_limited_waits_at_least_retry_after() {
        let t = Instant::now();
        let (s, a) = m().next(
            State::Opening { since: t },
            Event::OpenErr(Error::RateLimited {
                retry_after: secs(7),
            }),
            t,
            0.5,
        );
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t + secs(7)
            }
        );
        assert_eq!(
            a,
            vec![
                ShowHint(Hint::Retrying(Reason::Cloud)),
                ScheduleTick(t + secs(7))
            ]
        );
    }

    #[test]
    fn reconnect_tick_reopens_only_when_due() {
        let t = Instant::now();
        let mut mc = m();
        let rc = State::Reconnecting {
            attempt: 2,
            next_at: t + secs(2),
        };
        let (s, a) = mc.next(rc.clone(), Event::Tick, t + secs(1), 0.5);
        assert_eq!((s, a), (rc.clone(), vec![]));
        let (s, a) = mc.next(rc, Event::Tick, t + secs(2), 0.5);
        assert_eq!((s, a), (State::Opening { since: t + secs(2) }, vec![Open]));
    }

    /// Four failures, then a fresh session that shows its first frame at `t0`.
    fn live_after_four_failures(mc: &mut Machine, t0: Instant) -> State {
        for _ in 0..4 {
            fail_once(mc, t0, 0.5);
        }
        let (s, _) = mc.next(State::Opening { since: t0 }, Event::FirstFrame, t0, 0.5);
        s
    }

    #[test]
    fn healthy_reset_survives_refresh_failure_exits() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live_after_four_failures(&mut mc, t0);
        let (s, _) = mc.next(s, Event::ExpiresSoon, t0 + secs(100), 0.5);
        assert_eq!(s.kind(), StateKind::Refreshing);
        let t1 = t0 + secs(101);
        for ev in [
            Event::StreamEnded(None),
            Event::Stall,
            Event::MediaError(MediaError::Decoder("x".into())),
        ] {
            let name = ev_name(&ev);
            let (s2, _) = mc.clone().next(s.clone(), ev, t1, 0.5);
            assert_eq!(
                s2,
                State::Reconnecting {
                    attempt: 1,
                    next_at: t1 + S
                },
                "{name}"
            );
        }
    }

    #[test]
    fn refresh_abort_keeps_healthy_since() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live_after_four_failures(&mut mc, t0);
        let (s, _) = mc.next(s, Event::ExpiresSoon, t0 + secs(5), 0.5);
        let t1 = t0 + secs(5) + REFRESH_TIMEOUT;
        let (s, a) = mc.next(s, Event::Tick, t1, 0.5);
        assert_eq!(
            (s.clone(), a),
            (
                State::Live {
                    since: t1,
                    healthy_since: t0
                },
                vec![AbortRefresh]
            )
        );
        // Healthy since t0 (61 s ago), not since the abort (46 s ago): the backoff resets.
        let t2 = t0 + secs(61);
        let (s, _) = mc.next(s, Event::Stall, t2, 0.5);
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t2 + S
            }
        );
    }

    #[test]
    fn refresh_commit_keeps_healthy_since() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live_after_four_failures(&mut mc, t0);
        let (s, _) = mc.next(s, Event::ExpiresSoon, t0 + secs(5), 0.5);
        let t1 = t0 + secs(7);
        let (s, a) = mc.next(s, Event::FirstFrame, t1, 0.5);
        assert_eq!(
            (s.clone(), a),
            (
                State::Live {
                    since: t1,
                    healthy_since: t0
                },
                vec![CommitRefresh]
            )
        );
        let t2 = t0 + secs(61);
        let (s, _) = mc.next(s, Event::StreamEnded(None), t2, 0.5);
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t2 + S
            }
        );
    }

    #[test]
    fn short_healthy_refresh_failure_keeps_counting() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live_after_four_failures(&mut mc, t0);
        let (s, _) = mc.next(s, Event::ExpiresSoon, t0 + secs(20), 0.5);
        let (s, _) = mc.next(s, Event::StreamEnded(None), t0 + secs(21), 0.5);
        let State::Reconnecting { attempt, .. } = s else {
            panic!("{s:?}")
        };
        assert_eq!(attempt, 5);
    }

    #[test]
    fn hidden_pause_rearmed_after_gpu_restore() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, a) = mc.next(live(t0), Event::Hidden, t0, 0.5);
        assert_eq!(a, vec![ScheduleTick(t0 + HIDDEN_PAUSE)]);
        let (s, _) = mc.next(s, Event::GpuLost, t0 + secs(5), 0.5);
        // The pause tick fires while the device is lost and is ignored.
        let (s, a) = mc.next(s, Event::Tick, t0 + secs(10), 0.5);
        assert_eq!((s.clone(), a), (State::DeviceLost, vec![]));
        let t1 = t0 + secs(12);
        let (s, a) = mc.next(s, Event::GpuRestored, t1, 0.5);
        assert_eq!(s, live(t1));
        assert_eq!(a, vec![ResumeDecoder, ScheduleTick(t1)]);
        // That tick pauses the tile.
        let (s, a) = mc.next(s, Event::Tick, t1, 0.5);
        assert_eq!((s, a), (State::Paused, vec![CloseSession]));
    }

    #[test]
    fn gpu_restore_before_pause_due_keeps_original_deadline() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, _) = mc.next(live(t0), Event::Hidden, t0, 0.5);
        let (s, _) = mc.next(s, Event::GpuLost, t0 + secs(2), 0.5);
        let (_, a) = mc.next(s, Event::GpuRestored, t0 + secs(4), 0.5);
        assert_eq!(a, vec![ResumeDecoder, ScheduleTick(t0 + HIDDEN_PAUSE)]);
    }

    #[test]
    fn rate_limited_retry_after_is_capped() {
        let t = Instant::now();
        let (s, a) = m().next(
            State::Opening { since: t },
            Event::OpenErr(Error::RateLimited {
                retry_after: Duration::from_millis(u64::MAX),
            }),
            t,
            0.5,
        );
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 1,
                next_at: t + MAX_RETRY_AFTER
            }
        );
        assert_eq!(
            a,
            vec![
                ShowHint(Hint::Retrying(Reason::Cloud)),
                ScheduleTick(t + MAX_RETRY_AFTER)
            ]
        );
    }

    #[test]
    fn encryption_key_error_enters_auth_failed_with_hint() {
        let t = Instant::now();
        let (s, a) = m().next(
            State::Opening { since: t },
            Event::MediaError(MediaError::EncryptionKey),
            t,
            0.5,
        );
        assert_eq!(s, State::AuthFailed);
        assert_eq!(a, vec![CloseSession, ShowHint(Hint::EncryptionKey)]);

        let (s, a) = m().next(
            State::Opening { since: t },
            Event::OpenErr(Error::Media(MediaError::EncryptionKey)),
            t,
            0.5,
        );
        assert_eq!(s, State::AuthFailed);
        assert_eq!(a, vec![ShowHint(Hint::EncryptionKey)]);

        let (s, a) = m().next(
            live(t),
            Event::MediaError(MediaError::EncryptionKey),
            t,
            0.5,
        );
        assert_eq!(s, State::AuthFailed);
        assert_eq!(a, vec![CloseSession, ShowHint(Hint::EncryptionKey)]);

        let (s, a) = m().next(State::AuthFailed, Event::Tick, t + secs(3600), 0.5);
        assert_eq!((s, a), (State::AuthFailed, vec![]));
    }

    #[test]
    fn live_not_supported_only_for_live_capability() {
        let t = Instant::now();
        let (s, a) = m().next(
            State::Opening { since: t },
            Event::OpenErr(Error::NotSupported {
                capability: CapabilityKind::Live,
            }),
            t,
            0.5,
        );
        assert_eq!(s, State::ProviderUnavailable);
        assert_eq!(a, vec![ShowHint(Hint::LiveNotSupported)]);

        for cap in [CapabilityKind::Playback, CapabilityKind::Other] {
            let (s, a) = m().next(
                State::Opening { since: t },
                Event::OpenErr(Error::NotSupported { capability: cap }),
                t,
                0.5,
            );
            assert_eq!(s, State::ProviderUnavailable, "{cap:?}");
            assert_eq!(a, vec![ShowHint(Hint::ProviderUnavailable)], "{cap:?}");
            assert!(!a.contains(&ShowHint(Hint::LiveNotSupported)), "{cap:?}");
        }
    }

    #[test]
    fn hidden_with_keep_stream_stops_decoder_and_visible_resumes() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live(t0);
        assert_eq!(mc.set_keep_stream(true, &s), None);

        let (s, a) = mc.next(s, Event::Hidden, t0, 0.5);
        assert_eq!(s, live(t0));
        assert_eq!(a, vec![ScheduleTick(t0 + HIDDEN_PAUSE)]);

        // After hidden_pause, view enters Paused with StopDecoder instead of CloseSession.
        let t1 = t0 + HIDDEN_PAUSE;
        let (s, a) = mc.next(s, Event::Tick, t1, 0.5);
        assert_eq!(s, State::Paused);
        assert_eq!(a, vec![StopDecoder]);

        // Showing again resumes decoding directly into Live without reopening.
        let t2 = t1 + secs(5);
        let (s, a) = mc.next(s, Event::Visible, t2, 0.5);
        assert_eq!(s, live(t2));
        assert_eq!(a, vec![ResumeDecoder]);
    }

    #[test]
    fn hidden_refreshing_with_keep_stream_aborts_refresh_and_stops_decoder() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = State::Refreshing {
            deadline: t0 + REFRESH_TIMEOUT,
            healthy_since: t0,
        };
        assert_eq!(mc.set_keep_stream(true, &s), None);
        let (s, _) = mc.next(s, Event::Hidden, t0, 0.5);
        let (s, a) = mc.next(s, Event::Tick, t0 + HIDDEN_PAUSE, 0.5);
        assert_eq!(s, State::Paused);
        assert_eq!(a, vec![AbortRefresh, StopDecoder]);
    }

    #[test]
    fn releasing_keep_stream_while_paused_closes_session() {
        let t0 = Instant::now();
        let mut mc = m();
        let s = live(t0);
        mc.set_keep_stream(true, &s);
        let (s, _) = mc.next(s, Event::Hidden, t0, 0.5);
        let (s, a) = mc.next(s, Event::Tick, t0 + HIDDEN_PAUSE, 0.5);
        assert_eq!(s, State::Paused);
        assert_eq!(a, vec![StopDecoder]);

        assert_eq!(mc.set_keep_stream(false, &s), Some(CloseSession));
        assert_eq!(mc.set_keep_stream(false, &s), None);

        // Once the kept stream is released, Visible opens a fresh session.
        let t2 = t0 + HIDDEN_PAUSE + secs(2);
        let (s, a) = mc.next(s, Event::Visible, t2, 0.5);
        assert_eq!(s, State::Opening { since: t2 });
        assert_eq!(a, vec![Open]);
    }

    #[test]
    fn stream_end_and_close_while_paused_with_stream_close_session() {
        for ev in [
            Event::StreamEnded(None),
            Event::MediaError(MediaError::Decoder("eof".into())),
            Event::ProviderDown,
        ] {
            let t0 = Instant::now();
            let mut mc = m();
            let s = live(t0);
            mc.set_keep_stream(true, &s);
            let (s, _) = mc.next(s, Event::Hidden, t0, 0.5);
            let (s, _) = mc.next(s, Event::Tick, t0 + HIDDEN_PAUSE, 0.5);
            let (s, a) = mc.next(s, ev, t0 + HIDDEN_PAUSE + secs(1), 0.5);
            assert_eq!(s, State::Paused);
            assert_eq!(a, vec![CloseSession]);
            // Next Visible opens a new session rather than trying to resume a dead one.
            let t2 = t0 + HIDDEN_PAUSE + secs(2);
            let (s, a) = mc.next(s, Event::Visible, t2, 0.5);
            assert_eq!(s, State::Opening { since: t2 });
            assert_eq!(a, vec![Open]);
        }

        let t0 = Instant::now();
        let mut mc = m();
        let s = live(t0);
        mc.set_keep_stream(true, &s);
        let (s, _) = mc.next(s, Event::Hidden, t0, 0.5);
        let (s, _) = mc.next(s, Event::Tick, t0 + HIDDEN_PAUSE, 0.5);
        let (s, a) = mc.next(s, Event::Close, t0 + HIDDEN_PAUSE + secs(1), 0.5);
        assert_eq!(s, State::Closed);
        assert_eq!(a, vec![CloseSession]);
    }

    /// The hint a failure pushes, if any.
    fn hint_of(a: &[Action]) -> Option<Hint> {
        a.iter().find_map(|x| match x {
            ShowHint(h) => Some(*h),
            _ => None,
        })
    }

    fn offline() -> Event {
        Event::OpenErr(Error::Offline { device: None })
    }

    #[test]
    fn first_failure_says_why() {
        let t = Instant::now();
        let opening = || State::Opening { since: t };
        let vendor = Error::Vendor {
            code: "x".into(),
            message: "y".into(),
        };
        let cases = [
            (opening(), offline(), Reason::Offline),
            (opening(), Event::OpenErr(Error::Timeout), Reason::Offline),
            (opening(), Event::OpenErr(vendor), Reason::Cloud),
            (
                opening(),
                Event::OpenErr(Error::Io("x".into())),
                Reason::Stream,
            ),
            (
                opening(),
                Event::OpenErr(Error::Internal("x".into())),
                Reason::Stream,
            ),
            (opening(), Event::StreamEnded(None), Reason::Stream),
            (opening(), Event::Stall, Reason::Stream),
            (live(t), Event::StreamEnded(None), Reason::Stream),
            // The bridge's stream.ended reason is what the tile shows.
            (
                live(t),
                Event::StreamEnded(Some(Reason::Kicked)),
                Reason::Kicked,
            ),
            (
                opening(),
                Event::StreamEnded(Some(Reason::Kicked)),
                Reason::Kicked,
            ),
            (
                live(t),
                Event::MediaError(MediaError::RtspStatus(503)),
                Reason::Stream,
            ),
        ];
        for (start, ev, reason) in cases {
            let dbg = format!("{ev:?}");
            let (s, a) = m().next(start, ev, t, 0.5);
            assert_eq!(s.kind(), StateKind::Reconnecting, "{dbg}");
            assert_eq!(hint_of(&a), Some(Hint::Retrying(reason)), "{dbg}");
        }
        // Invalid data keeps its own hint rule and adds no reason.
        let (_, a) = m().next(live(t), Event::MediaError(MediaError::InvalidData), t, 0.5);
        assert_eq!(hint_of(&a), None);
    }

    /// Opens from `Reconnecting` when due and fails the new session with `ev`.
    fn fail_again(mc: &mut Machine, s: State, ev: Event) -> (State, Vec<Action>, Instant) {
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let (s, a) = mc.next(s, Event::Tick, next_at, 0.5);
        assert_eq!((s.kind(), a), (StateKind::Opening, vec![Open]));
        let (s, a) = mc.next(s, ev, next_at, 0.5);
        (s, a, next_at)
    }

    /// Three offline failures in a row: the tile has given up on fast retries.
    fn given_up(mc: &mut Machine, t0: Instant) -> (State, Instant) {
        let (s, a) = mc.next(State::Opening { since: t0 }, offline(), t0, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
        let (s, a, _) = fail_again(mc, s, offline());
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
        let (s, a, t) = fail_again(mc, s, offline());
        assert_eq!(hint_of(&a), Some(Hint::Unreachable(Reason::Offline)));
        (s, t)
    }

    #[test]
    fn same_failure_three_times_gives_up_and_keeps_retrying() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, t) = given_up(&mut mc, t0);
        // The hint gives up; the retries keep the schedule: 2 s, 5 s, then 15 s.
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 3,
                next_at: t + secs(15)
            }
        );
        let (s2, a2) = mc.next(s.clone(), Event::Tick, t + secs(14), 0.5);
        assert_eq!((s2, a2), (s.clone(), vec![]));
        // Then 30 s and every 60 s, keeping the give-up hint.
        let (s, a, t) = fail_again(&mut mc, s, offline());
        assert_eq!(hint_of(&a), Some(Hint::Unreachable(Reason::Offline)));
        assert_eq!(
            s,
            State::Reconnecting {
                attempt: 4,
                next_at: t + secs(30)
            }
        );
        let mut s = s;
        for n in 5..9 {
            let (s2, a, t) = fail_again(&mut mc, s, offline());
            assert_eq!(hint_of(&a), Some(Hint::Unreachable(Reason::Offline)));
            let want = State::Reconnecting {
                attempt: n,
                next_at: t + SLOW,
            };
            assert_eq!(s2, want);
            s = s2;
        }
    }

    #[test]
    fn a_different_reason_restarts_the_count() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, _) = mc.next(State::Opening { since: t0 }, offline(), t0, 0.5);
        let (s, _, _) = fail_again(&mut mc, s, offline());
        let (s, a, _) = fail_again(&mut mc, s, Event::StreamEnded(None));
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Stream)));
        let (_, a, t) = fail_again(&mut mc, s, Event::StreamEnded(None));
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Stream)));
        assert!(a.contains(&ScheduleTick(t + secs(30))), "{a:?}");
    }

    #[test]
    fn first_frame_clears_the_count() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, _) = mc.next(live(t0), Event::StreamEnded(None), t0, 0.5);
        let (s, _, _) = fail_again(&mut mc, s, Event::StreamEnded(None));
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let (s, _) = mc.next(s, Event::Tick, next_at, 0.5);
        let (s, _) = mc.next(s, Event::FirstFrame, next_at, 0.5);
        let (_, a) = mc.next(s, Event::StreamEnded(None), next_at + secs(5), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Stream)));
    }

    #[test]
    fn retry_and_resume_leave_the_slow_retry_at_once() {
        let t0 = Instant::now();
        for ev in [Event::UserRetry, Event::Resume] {
            let dbg = format!("{ev:?}");
            let mut mc = m();
            let (s, t) = given_up(&mut mc, t0);
            // Network back or the user taps Retry: reopen now, not in a minute.
            let t1 = t + secs(1);
            let (s, a) = mc.next(s, ev, t1, 0.5);
            let want = (State::Opening { since: t1 }, vec![Open]);
            assert_eq!((s.clone(), a), want, "{dbg}");
            // A new failure retries fast again.
            let (s, a) = mc.next(s, offline(), t1, 0.5);
            assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)), "{dbg}");
            let want = State::Reconnecting {
                attempt: 1,
                next_at: t1 + S,
            };
            assert_eq!(s, want, "{dbg}");
        }
        // Resume while the slow retry is already opening also clears the count.
        let mut mc = m();
        let (s, _) = given_up(&mut mc, t0);
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let (s, _) = mc.next(s, Event::Tick, next_at, 0.5);
        let (s, _) = mc.next(s, Event::Resume, next_at, 0.5);
        let (_, a) = mc.next(s, offline(), next_at, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
    }

    /// Regression: back from playback (tile hidden for a few seconds) a failed tile showed
    /// "Can't connect" until its slow retry came due, up to a minute later.
    #[test]
    fn a_failed_tile_shown_again_retries_at_once() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, t) = given_up(&mut mc, t0);
        let (s, _) = mc.next(s, Event::Hidden, t + secs(1), 0.5);
        let t1 = t + secs(5);
        let (s, a) = mc.next(s, Event::Visible, t1, 0.5);
        assert_eq!((s, a), (State::Opening { since: t1 }, vec![Open]));
        // Visible without a hide first (a repeated signal) changes nothing.
        let mut mc = m();
        let (s, t) = given_up(&mut mc, t0);
        let (s2, a) = mc.next(s.clone(), Event::Visible, t + secs(1), 0.5);
        assert_eq!((s2, a), (s, vec![]));
    }

    /// An offline `stream.ended` for a stream opened from `Reconnecting` (the VTM 5404 case).
    fn offline_end() -> Event {
        Event::StreamEnded(Some(Reason::Offline))
    }

    #[test]
    fn an_offline_end_before_any_frame_is_waking_not_a_failure() {
        let t0 = Instant::now();
        let mut mc = m();
        let (mut s, a) = mc.next(State::Opening { since: t0 }, offline_end(), t0, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
        let mut t = t0;
        // Many more offline ends inside the grace window: still waking, retried every few
        // seconds, never "can't connect".
        for _ in 0..4 {
            let State::Reconnecting { next_at, .. } = s else {
                panic!("{s:?}")
            };
            assert!(next_at <= t + WAKE_RETRY, "{next_at:?} after {t:?}");
            let (s2, a, t2) = fail_again(&mut mc, s, offline_end());
            assert_eq!(hint_of(&a), Some(Hint::Waking));
            (s, t) = (s2, t2);
            assert!(t < t0 + WAKE_GRACE);
        }
        // Then the camera answers: the tile is live and the streak is gone.
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let (s, _) = mc.next(s, Event::Tick, next_at, 0.5);
        let (s, _) = mc.next(s, Event::FirstFrame, next_at, 0.5);
        assert_eq!(s.kind(), StateKind::Live);
    }

    #[test]
    fn a_camera_that_stays_offline_gives_up_after_the_wake_grace() {
        let t0 = Instant::now();
        let mut mc = m();
        let (mut s, _) = mc.next(State::Opening { since: t0 }, offline_end(), t0, 0.5);
        let mut t;
        let mut waking = 1;
        let hint = loop {
            let (s2, a, t2) = fail_again(&mut mc, s, offline_end());
            (s, t) = (s2, t2);
            match hint_of(&a) {
                Some(Hint::Waking) => waking += 1,
                other => break other,
            }
            assert!(waking < 50, "never gave up");
        };
        assert_eq!(hint, Some(Hint::Unreachable(Reason::Offline)));
        assert!(
            t >= t0 + WAKE_GRACE && t < t0 + WAKE_GRACE + secs(10),
            "{:?}",
            t - t0
        );
        let State::Reconnecting { attempt, next_at } = s else {
            panic!("{s:?}")
        };
        assert_eq!(attempt, mc.backoff.attempt());
        assert!(next_at > t && next_at <= t + SLOW, "{:?}", next_at - t);
    }

    #[test]
    fn an_offline_end_after_a_frame_is_a_lost_camera() {
        let t0 = Instant::now();
        let mut mc = m();
        let (s, _) = mc.next(State::Opening { since: t0 }, Event::FirstFrame, t0, 0.5);
        let (_, a) = mc.next(s, offline_end(), t0 + secs(30), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
        // A user retry starts over: the camera may be asleep again.
        let (s, _) = mc.next(
            State::Reconnecting {
                attempt: 1,
                next_at: t0 + secs(99),
            },
            Event::UserRetry,
            t0 + secs(40),
            0.5,
        );
        let (_, a) = mc.next(s, offline_end(), t0 + secs(41), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
    }

    #[test]
    fn a_plain_offline_open_error_is_not_waking() {
        let t0 = Instant::now();
        let (_, a) = m().next(State::Opening { since: t0 }, offline(), t0, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
    }

    /// Ticks a `Reconnecting` tile at `at` (never before it is due) and ends the new session.
    fn end_at(mc: &mut Machine, s: State, at: Instant, ev: Event) -> (State, Option<Hint>) {
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let at = at.max(next_at);
        let (s, a) = mc.next(s, Event::Tick, at, 0.5);
        assert_eq!((s.kind(), a), (StateKind::Opening, vec![Open]));
        let (s, a) = mc.next(s, ev, at, 0.5);
        (s, hint_of(&a))
    }

    #[test]
    fn a_tile_paused_mid_wake_gets_a_fresh_grace_when_shown_again() {
        let t0 = Instant::now();
        let mut mc = m();
        // A startup tile starts the wake window, is hidden, and pauses.
        let (s, a) = mc.next(State::Opening { since: t0 }, offline_end(), t0, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
        let (s, _) = mc.next(s, Event::Hidden, t0 + secs(1), 0.5);
        let (s, _) = mc.next(s, Event::Tick, t0 + secs(1) + HIDDEN_PAUSE, 0.5);
        assert_eq!(s, State::Paused);
        // Shown two minutes later while the camera still sleeps: the old window is long over,
        // but this is a new open, so it gets the full grace again.
        let t1 = t0 + secs(120);
        let (s, a) = mc.next(s, Event::Visible, t1, 0.5);
        assert_eq!((s.kind(), a), (StateKind::Opening, vec![Open]));
        let (s, a) = mc.next(s, offline_end(), t1, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
        let (_, hint) = end_at(&mut mc, s, t1 + secs(30), offline_end());
        assert_eq!(hint, Some(Hint::Waking));
    }

    #[test]
    fn a_non_wake_failure_does_not_start_the_wake_clock() {
        let t0 = Instant::now();
        let mut mc = m();
        // Two plain offline open errors: reason Offline, but not a waking camera.
        let (s, a) = mc.next(State::Opening { since: t0 }, offline(), t0, 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
        let (s, hint) = end_at(&mut mc, s, t0 + secs(1), Event::OpenErr(Error::Timeout));
        assert_eq!(hint, Some(Hint::Retrying(Reason::Offline)));
        // The first wake end comes long after the first failure; the full grace runs from it.
        let t1 = t0 + secs(50);
        let (mut s, hint) = end_at(&mut mc, s, t1, offline_end());
        assert_eq!(hint, Some(Hint::Waking));
        let mut t = t1;
        while t < t1 + secs(40) {
            let State::Reconnecting { next_at, .. } = s else {
                panic!("{s:?}")
            };
            t = next_at;
            let hint;
            (s, hint) = end_at(&mut mc, s, t, offline_end());
            if t < t1 + WAKE_GRACE {
                assert_eq!(hint, Some(Hint::Waking), "{:?} into the wake", t - t1);
            }
        }
        let (_, hint) = end_at(&mut mc, s, t1 + WAKE_GRACE, offline_end());
        assert_eq!(hint, Some(Hint::Unreachable(Reason::Offline)));
    }

    #[test]
    fn resume_in_opening_starts_over_as_not_yet_lived() {
        let t0 = Instant::now();
        let mut mc = m();
        // The tile had a frame, so an offline end is a lost camera, not a waking one.
        let (s, _) = mc.next(State::Opening { since: t0 }, Event::FirstFrame, t0, 0.5);
        let (s, a) = mc.next(s, offline_end(), t0 + secs(30), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Retrying(Reason::Offline)));
        // Reopen (a due retry), then Resume while still Opening: same state, no action.
        let State::Reconnecting { next_at, .. } = s else {
            panic!("{s:?}")
        };
        let (s, _) = mc.next(s, Event::Tick, next_at, 0.5);
        assert_eq!(s.kind(), StateKind::Opening);
        let (s, a) = mc.next(s, Event::Resume, next_at + secs(1), 0.5);
        assert_eq!((s.kind(), a), (StateKind::Opening, vec![]));
        // Now a fresh start: the camera may be asleep, so an offline end is waking again.
        let (_, a) = mc.next(s, offline_end(), next_at + secs(2), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
    }

    #[test]
    fn resume_in_reconnecting_clears_a_spent_wake_window() {
        let t0 = Instant::now();
        let mut mc = m();
        let (mut s, _) = mc.next(State::Opening { since: t0 }, offline_end(), t0, 0.5);
        // Spend the grace until the tile gives up.
        let t = loop {
            let (s2, a, t) = fail_again(&mut mc, s, offline_end());
            s = s2;
            if hint_of(&a) != Some(Hint::Waking) {
                break t;
            }
        };
        let (s, a) = mc.next(s, Event::Resume, t + secs(1), 0.5);
        assert_eq!((s.kind(), a), (StateKind::Opening, vec![Open]));
        let (_, a) = mc.next(s, offline_end(), t + secs(2), 0.5);
        assert_eq!(hint_of(&a), Some(Hint::Waking));
    }
}

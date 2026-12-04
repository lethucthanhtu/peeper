//! Tile state shown for each camera. The mapping mirrors the desktop's `TileState::of`
//! (`camdeck-app/src/ui/tile.rs`) so both apps tell the same story; it is reimplemented here
//! because the mobile engine must not depend on `camdeck-app` or `camdeck-media`.

/// Mirrors the desktop tile states.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    Live,
    Connecting,
    Waking,
    Failed,
    Alarm,
    Offline,
    Paused,
}

/// Lifecycle of the view of one camera (the desktop `ViewState`, trimmed to what mobile reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewState {
    Opening,
    Live,
    Refreshing,
    Reconnecting,
    DeviceLost,
    AuthFailed,
    SecretStoreUnavailable,
    ProviderUnavailable,
    Paused,
    Closed,
}

/// Extra reason attached to a view state (the desktop `Hint`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Waking,
    EncryptionKey,
    ImageEncryption,
    EnterPassword,
    SecretStoreUnavailable,
    ProviderUnavailable,
    FfmpegMissing,
}

/// A camera's view: state plus optional hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub state: ViewState,
    pub hint: Option<Hint>,
}

/// What the engine knows about one camera's reachability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// A probe is running or has not run yet.
    Probing,
    Online,
    Offline,
    AuthFailed,
}

impl Reach {
    /// The view the engine reports for a camera in this reachability state.
    pub fn view(self, needs_secret: bool) -> View {
        if needs_secret {
            return View {
                state: ViewState::AuthFailed,
                hint: Some(Hint::EnterPassword),
            };
        }
        let state = match self {
            Reach::Probing => ViewState::Opening,
            Reach::Online => ViewState::Live,
            Reach::Offline => ViewState::Closed,
            Reach::AuthFailed => ViewState::AuthFailed,
        };
        View { state, hint: None }
    }
}

impl TileState {
    /// The tile state for a camera's view. `alarm` wins over everything else.
    pub fn of(view: Option<View>, alarm: bool) -> TileState {
        if alarm {
            return TileState::Alarm;
        }
        let Some(view) = view else {
            return TileState::Offline;
        };
        if matches!(
            view.hint,
            Some(
                Hint::EncryptionKey
                    | Hint::ImageEncryption
                    | Hint::EnterPassword
                    | Hint::SecretStoreUnavailable
                    | Hint::ProviderUnavailable
                    | Hint::FfmpegMissing
            )
        ) {
            return TileState::Failed;
        }
        match view.state {
            ViewState::Live | ViewState::Refreshing => TileState::Live,
            ViewState::Opening | ViewState::Reconnecting | ViewState::DeviceLost => {
                if view.hint == Some(Hint::Waking) {
                    TileState::Waking
                } else {
                    TileState::Connecting
                }
            }
            ViewState::AuthFailed
            | ViewState::SecretStoreUnavailable
            | ViewState::ProviderUnavailable => TileState::Failed,
            ViewState::Paused => TileState::Paused,
            ViewState::Closed => TileState::Offline,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(state: ViewState, hint: Option<Hint>) -> Option<View> {
        Some(View { state, hint })
    }

    #[test]
    fn alarm_wins() {
        assert_eq!(
            TileState::of(view(ViewState::Closed, None), true),
            TileState::Alarm
        );
        assert_eq!(TileState::of(None, true), TileState::Alarm);
    }

    #[test]
    fn no_view_is_offline() {
        assert_eq!(TileState::of(None, false), TileState::Offline);
    }

    #[test]
    fn mapping_table() {
        let cases = [
            (ViewState::Live, None, TileState::Live),
            (ViewState::Refreshing, None, TileState::Live),
            (ViewState::Opening, None, TileState::Connecting),
            (ViewState::Reconnecting, None, TileState::Connecting),
            (ViewState::DeviceLost, None, TileState::Connecting),
            (ViewState::Opening, Some(Hint::Waking), TileState::Waking),
            (
                ViewState::Reconnecting,
                Some(Hint::Waking),
                TileState::Waking,
            ),
            (ViewState::AuthFailed, None, TileState::Failed),
            (ViewState::SecretStoreUnavailable, None, TileState::Failed),
            (ViewState::ProviderUnavailable, None, TileState::Failed),
            (ViewState::Paused, None, TileState::Paused),
            (ViewState::Closed, None, TileState::Offline),
            (
                ViewState::Live,
                Some(Hint::EnterPassword),
                TileState::Failed,
            ),
            (
                ViewState::Opening,
                Some(Hint::EncryptionKey),
                TileState::Failed,
            ),
            (
                ViewState::Live,
                Some(Hint::ImageEncryption),
                TileState::Failed,
            ),
            (
                ViewState::Live,
                Some(Hint::SecretStoreUnavailable),
                TileState::Failed,
            ),
            (
                ViewState::Live,
                Some(Hint::ProviderUnavailable),
                TileState::Failed,
            ),
            (
                ViewState::Live,
                Some(Hint::FfmpegMissing),
                TileState::Failed,
            ),
        ];
        for (state, hint, want) in cases {
            assert_eq!(
                TileState::of(view(state, hint), false),
                want,
                "{state:?} {hint:?}"
            );
        }
    }

    #[test]
    fn reach_maps_to_tiles() {
        let of = |reach: Reach, needs_secret| TileState::of(Some(reach.view(needs_secret)), false);
        assert_eq!(of(Reach::Probing, false), TileState::Connecting);
        assert_eq!(of(Reach::Online, false), TileState::Live);
        assert_eq!(of(Reach::Offline, false), TileState::Offline);
        assert_eq!(of(Reach::AuthFailed, false), TileState::Failed);
        assert_eq!(of(Reach::Online, true), TileState::Failed);
    }
}

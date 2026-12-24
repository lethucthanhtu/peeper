//! The keys each action starts with, and the chords the app, egui or Windows already own. The
//! user's own bindings are in [`super::keymap`].

use eframe::egui::Key as K;

use super::{ActionId, Chord};

impl ActionId {
    /// The keys an action has before the user changes them. Talk holds Space.
    pub fn defaults(self) -> &'static [Chord] {
        match self {
            ActionId::Fullscreen => const { &[Chord::key(K::F)] },
            ActionId::FocusNext => const { &[Chord::key(K::Period)] },
            ActionId::FocusPrev => const { &[Chord::key(K::Comma)] },
            ActionId::Search => const { &[Chord::ctrl(K::K)] },
            ActionId::Notifications => const { &[Chord::key(K::N)] },
            ActionId::Layout1 => const { &[Chord::key(K::Num1)] },
            ActionId::Layout4 => const { &[Chord::key(K::Num2)] },
            ActionId::Layout9 => const { &[Chord::key(K::Num3)] },
            ActionId::Layout16 => const { &[Chord::key(K::Num4)] },
            ActionId::Snapshot => const { &[Chord::key(K::S)] },
            ActionId::Record => const { &[Chord::key(K::R)] },
            ActionId::Mute => const { &[Chord::key(K::M)] },
            ActionId::Talk => const { &[Chord::key(K::Space)] },
            ActionId::QuickPrivacy
            | ActionId::QuickTracking
            | ActionId::QuickAlarmLight
            | ActionId::QuickImageFlip
            | ActionId::QuickStatusLed
            | ActionId::QuickSiren
            | ActionId::PresetSchedule
            | ActionId::DeviceSheet => &[],
            ActionId::PtzUp => const { &[Chord::key(K::ArrowUp)] },
            ActionId::PtzDown => const { &[Chord::key(K::ArrowDown)] },
            ActionId::PtzLeft => const { &[Chord::key(K::ArrowLeft)] },
            ActionId::PtzRight => const { &[Chord::key(K::ArrowRight)] },
            ActionId::PtzZoomIn => const { &[Chord::key(K::Plus), Chord::key(K::Equals)] },
            ActionId::PtzZoomOut => const { &[Chord::key(K::Minus)] },
            ActionId::Eco => const { &[Chord::ctrl(K::E)] },
            ActionId::Settings => const { &[Chord::ctrl(K::Comma)] },
            ActionId::ShowShortcuts => const { &[Chord::key(K::Questionmark)] },
        }
    }
}

/// Chords the app, egui or Windows already own. They can't be bound, except Space for Talk (see
/// [`is_reserved_for`]).
pub const RESERVED: [Chord; 18] = [
    Chord::key(K::Escape),
    Chord::ctrl(K::Escape),
    Chord::shift(K::Escape),
    Chord::key(K::Tab),
    Chord::shift(K::Tab),
    Chord::alt(K::Tab),
    Chord::key(K::Enter),
    Chord::key(K::Space),
    Chord::key(K::F3),
    Chord::key(K::F10),
    Chord::shift(K::F10),
    Chord::alt(K::F4),
    Chord::ctrl(K::C),
    Chord::ctrl(K::V),
    Chord::ctrl(K::X),
    Chord::ctrl(K::A),
    Chord::ctrl(K::Z),
    Chord::ctrl(K::Y),
];

pub fn is_reserved(c: Chord) -> bool {
    RESERVED.contains(&c)
}

/// Whether `c` can't be bound to `a`: [`is_reserved`], except that Space is Talk's own key (it
/// activates the focused button for every other action).
pub fn is_reserved_for(c: Chord, a: ActionId) -> bool {
    is_reserved(c) && !(a == ActionId::Talk && c == Chord::key(K::Space))
}

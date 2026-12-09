//! The action registry: every command a user can run in the main window, with a stable id, a
//! label, a category, default keys and what it needs to act. Keyboard shortcuts use it now; the
//! gamepad remap, the command palette and the pinned hover-bar buttons ([`pins`]) read the same
//! list.
//! See `docs/superpowers/specs/2026-12-06-action-registry.md`.

pub mod chord;
pub mod dispatch;
pub mod keymap;
pub mod pins;
pub mod single_key;

use camdeck_core::caps::QuickControl;
use eframe::egui::Key as K;

use crate::i18n::Key;
pub use chord::Chord;
pub use keymap::Keymap;

/// One action. The order here is the order on the Settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActionId {
    Fullscreen,
    FocusNext,
    FocusPrev,
    Search,
    Notifications,
    Layout1,
    Layout4,
    Layout9,
    Layout16,
    Snapshot,
    Record,
    Mute,
    Talk,
    /// The quick controls and sheets of a camera's More menu. Unbound until the user picks a
    /// key; they can also be pinned to the hover bar ([`pins`]).
    QuickPrivacy,
    QuickTracking,
    QuickAlarmLight,
    QuickImageFlip,
    QuickStatusLed,
    QuickSiren,
    PresetSchedule,
    DeviceSheet,
    PtzUp,
    PtzDown,
    PtzLeft,
    PtzRight,
    PtzZoomIn,
    PtzZoomOut,
    Eco,
    Settings,
    /// Opens the keyboard shortcut sheet (`?`).
    ShowShortcuts,
}

/// Groups on the Settings page and, later, in the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    View,
    Layout,
    Camera,
    Ptz,
    App,
}

impl Category {
    pub const ALL: [Category; 5] = [
        Category::View,
        Category::Layout,
        Category::Camera,
        Category::Ptz,
        Category::App,
    ];

    pub fn label(self) -> Key {
        match self {
            Category::View => Key::ShortcutCatView,
            Category::Layout => Key::ShortcutCatLayout,
            Category::Camera => Key::ShortcutCatCamera,
            Category::Ptz => Key::ShortcutCatPtz,
            Category::App => Key::ShortcutCatApp,
        }
    }
}

/// What an action needs before it does anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    Nothing,
    /// A focused camera: the fullscreen tile, else the selected tile on this page.
    Camera,
    /// A focused camera that has PTZ arrows.
    Ptz,
}

/// How a chord drives the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// Once per key press.
    Press,
    /// Active while the chord is held.
    Hold,
}

impl ActionId {
    pub const ALL: [ActionId; 30] = [
        ActionId::Fullscreen,
        ActionId::FocusNext,
        ActionId::FocusPrev,
        ActionId::Search,
        ActionId::Notifications,
        ActionId::Layout1,
        ActionId::Layout4,
        ActionId::Layout9,
        ActionId::Layout16,
        ActionId::Snapshot,
        ActionId::Record,
        ActionId::Mute,
        ActionId::Talk,
        ActionId::QuickPrivacy,
        ActionId::QuickTracking,
        ActionId::QuickAlarmLight,
        ActionId::QuickImageFlip,
        ActionId::QuickStatusLed,
        ActionId::QuickSiren,
        ActionId::PresetSchedule,
        ActionId::DeviceSheet,
        ActionId::PtzUp,
        ActionId::PtzDown,
        ActionId::PtzLeft,
        ActionId::PtzRight,
        ActionId::PtzZoomIn,
        ActionId::PtzZoomOut,
        ActionId::Eco,
        ActionId::Settings,
        ActionId::ShowShortcuts,
    ];

    /// The stable id saved in `config.toml`. Never rename one.
    pub fn id(self) -> &'static str {
        match self {
            ActionId::Fullscreen => "view.fullscreen",
            ActionId::FocusNext => "view.focus_next",
            ActionId::FocusPrev => "view.focus_prev",
            ActionId::Search => "view.search",
            ActionId::Notifications => "view.notifications",
            ActionId::Layout1 => "layout.1",
            ActionId::Layout4 => "layout.4",
            ActionId::Layout9 => "layout.9",
            ActionId::Layout16 => "layout.16",
            ActionId::Snapshot => "camera.snapshot",
            ActionId::Record => "camera.record",
            ActionId::Mute => "camera.mute",
            ActionId::Talk => "camera.talk",
            ActionId::QuickPrivacy => "camera.privacy",
            ActionId::QuickTracking => "camera.tracking",
            ActionId::QuickAlarmLight => "camera.alarm_light",
            ActionId::QuickImageFlip => "camera.image_flip",
            ActionId::QuickStatusLed => "camera.status_led",
            ActionId::QuickSiren => "camera.siren",
            ActionId::PresetSchedule => "camera.preset_schedule",
            ActionId::DeviceSheet => "camera.device_sheet",
            ActionId::PtzUp => "ptz.up",
            ActionId::PtzDown => "ptz.down",
            ActionId::PtzLeft => "ptz.left",
            ActionId::PtzRight => "ptz.right",
            ActionId::PtzZoomIn => "ptz.zoom_in",
            ActionId::PtzZoomOut => "ptz.zoom_out",
            ActionId::Eco => "app.eco",
            ActionId::Settings => "app.settings",
            ActionId::ShowShortcuts => "app.shortcuts",
        }
    }

    pub fn from_id(s: &str) -> Option<ActionId> {
        ActionId::ALL.into_iter().find(|a| a.id() == s)
    }

    pub fn label(self) -> Key {
        match self {
            ActionId::Fullscreen => Key::ActFullscreen,
            ActionId::FocusNext => Key::ActFocusNext,
            ActionId::FocusPrev => Key::ActFocusPrev,
            ActionId::Search => Key::ActSearch,
            ActionId::Notifications => Key::ActNotifications,
            ActionId::Layout1 => Key::ActLayout1,
            ActionId::Layout4 => Key::ActLayout4,
            ActionId::Layout9 => Key::ActLayout9,
            ActionId::Layout16 => Key::ActLayout16,
            ActionId::Snapshot => Key::ActSnapshot,
            ActionId::Record => Key::ActRecord,
            ActionId::Mute => Key::ActMute,
            ActionId::Talk => Key::ActTalk,
            ActionId::QuickPrivacy => Key::ActQuickPrivacy,
            ActionId::QuickTracking => Key::ActQuickTracking,
            ActionId::QuickAlarmLight => Key::ActQuickAlarmLight,
            ActionId::QuickImageFlip => Key::ActQuickImageFlip,
            ActionId::QuickStatusLed => Key::ActQuickStatusLed,
            ActionId::QuickSiren => Key::ActQuickSiren,
            ActionId::PresetSchedule => Key::ActPresetSchedule,
            ActionId::DeviceSheet => Key::ActDeviceSheet,
            ActionId::PtzUp => Key::ActPtzUp,
            ActionId::PtzDown => Key::ActPtzDown,
            ActionId::PtzLeft => Key::ActPtzLeft,
            ActionId::PtzRight => Key::ActPtzRight,
            ActionId::PtzZoomIn => Key::ActPtzZoomIn,
            ActionId::PtzZoomOut => Key::ActPtzZoomOut,
            ActionId::Eco => Key::ActEco,
            ActionId::Settings => Key::ActSettings,
            ActionId::ShowShortcuts => Key::ActShowShortcuts,
        }
    }

    pub fn category(self) -> Category {
        use ActionId::*;
        match self {
            Fullscreen | FocusNext | FocusPrev | Search | Notifications => Category::View,
            Layout1 | Layout4 | Layout9 | Layout16 => Category::Layout,
            Snapshot | Record | Mute | Talk | QuickPrivacy | QuickTracking | QuickAlarmLight
            | QuickImageFlip | QuickStatusLed | QuickSiren | PresetSchedule | DeviceSheet => {
                Category::Camera
            }
            PtzUp | PtzDown | PtzLeft | PtzRight | PtzZoomIn | PtzZoomOut => Category::Ptz,
            Eco | Settings | ShowShortcuts => Category::App,
        }
    }

    pub fn needs(self) -> Needs {
        match self.category() {
            Category::Camera => Needs::Camera,
            Category::Ptz => Needs::Ptz,
            _ => Needs::Nothing,
        }
    }

    pub fn trigger(self) -> Trigger {
        match self {
            ActionId::Talk => Trigger::Hold,
            a if a.category() == Category::Ptz => Trigger::Hold,
            _ => Trigger::Press,
        }
    }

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

impl ActionId {
    /// The quick control this action switches, if it is one.
    pub fn quick_control(self) -> Option<QuickControl> {
        match self {
            ActionId::QuickPrivacy => Some(QuickControl::Privacy),
            ActionId::QuickTracking => Some(QuickControl::Tracking),
            ActionId::QuickAlarmLight => Some(QuickControl::AlarmLight),
            ActionId::QuickImageFlip => Some(QuickControl::ImageFlip),
            ActionId::QuickStatusLed => Some(QuickControl::StatusLed),
            ActionId::QuickSiren => Some(QuickControl::Siren),
            _ => None,
        }
    }

    /// The action that switches quick control `c`.
    pub fn of_quick(c: QuickControl) -> ActionId {
        match c {
            QuickControl::Privacy => ActionId::QuickPrivacy,
            QuickControl::Tracking => ActionId::QuickTracking,
            QuickControl::AlarmLight => ActionId::QuickAlarmLight,
            QuickControl::ImageFlip => ActionId::QuickImageFlip,
            QuickControl::StatusLed => ActionId::QuickStatusLed,
            QuickControl::Siren => ActionId::QuickSiren,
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

/// The start of a toast launch string that runs an action when the toast is clicked.
pub const TOAST_LAUNCH_PREFIX: &str = "peeper:action:";

/// The launch string of a toast whose click runs `a`, such as `peeper:action:view.notifications`.
pub fn toast_launch(a: ActionId) -> String {
    format!("{TOAST_LAUNCH_PREFIX}{}", a.id())
}

/// The action a toast launch string names, if it is one from [`toast_launch`].
pub fn from_toast_launch(launch: &str) -> Option<ActionId> {
    ActionId::from_id(launch.strip_prefix(TOAST_LAUNCH_PREFIX)?)
}

pub fn is_reserved(c: Chord) -> bool {
    RESERVED.contains(&c)
}

/// Whether `c` can't be bound to `a`: [`is_reserved`], except that Space is Talk's own key (it
/// activates the focused button for every other action).
pub fn is_reserved_for(c: Chord, a: ActionId) -> bool {
    is_reserved(c) && !(a == ActionId::Talk && c == Chord::key(K::Space))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ids_are_unique_and_parse_back() {
        let ids: HashSet<_> = ActionId::ALL.iter().map(|a| a.id()).collect();
        assert_eq!(ids.len(), ActionId::ALL.len());
        for a in ActionId::ALL {
            assert_eq!(ActionId::from_id(a.id()), Some(a));
        }
        assert_eq!(ActionId::from_id("camera.jump"), None);
    }

    #[test]
    fn defaults_have_no_conflict_and_no_reserved_chord() {
        let mut seen = HashSet::new();
        for a in ActionId::ALL {
            for c in a.defaults() {
                assert!(seen.insert(*c), "{c} is a default of two actions");
                assert!(!is_reserved_for(*c, a), "{c} of {} is reserved", a.id());
            }
        }
        assert_eq!(ActionId::Talk.defaults(), &[Chord::key(K::Space)]);
    }

    #[test]
    fn space_is_reserved_for_every_action_but_talk() {
        let space = Chord::key(K::Space);
        assert!(is_reserved(space));
        assert!(!is_reserved_for(space, ActionId::Talk));
        for a in ActionId::ALL.into_iter().filter(|a| *a != ActionId::Talk) {
            assert!(is_reserved_for(space, a), "{a:?}");
        }
        // Only Space is let through, and only for Talk.
        assert!(is_reserved_for(Chord::key(K::Escape), ActionId::Talk));
        for c in [
            Chord::alt(K::Tab),
            Chord::ctrl(K::Escape),
            Chord::shift(K::Escape),
        ] {
            assert!(is_reserved(c), "{c}");
        }
    }

    #[test]
    fn toast_launch_names_the_action_and_nothing_else() {
        for a in ActionId::ALL {
            assert_eq!(from_toast_launch(&toast_launch(a)), Some(a));
        }
        // A camera id or the update toast is not an action.
        for other in [
            "",
            "peeper:update",
            "view.notifications",
            "peeper:action:nope",
        ] {
            assert_eq!(from_toast_launch(other), None, "{other:?}");
        }
    }

    #[test]
    fn every_quick_control_has_its_own_action() {
        for c in QuickControl::ALL {
            let a = ActionId::of_quick(c);
            assert_eq!(a.quick_control(), Some(c));
            assert_eq!(a.category(), Category::Camera);
            assert_eq!(a.trigger(), Trigger::Press);
            assert!(a.defaults().is_empty(), "{a:?} starts unbound");
        }
        assert_eq!(ActionId::Mute.quick_control(), None);
    }

    #[test]
    fn every_action_has_a_label_in_both_languages() {
        use crate::i18n::{Lang, tr};
        for lang in [Lang::En, Lang::Vi] {
            let labels: HashSet<_> = ActionId::ALL.iter().map(|a| tr(lang, a.label())).collect();
            assert_eq!(labels.len(), ActionId::ALL.len(), "{lang:?}");
        }
    }
}

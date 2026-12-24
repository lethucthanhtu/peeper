//! What an action is: its stable id, label, category, needs and trigger, and the toast launch
//! string that names one. No UI toolkit type here, so code without a window can use it; the
//! keys are in [`super::defaults`].

use camdeck_core::caps::QuickControl;

use crate::i18n::Key;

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
    /// key; they can also be pinned to the hover bar ([`super::pins`]).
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

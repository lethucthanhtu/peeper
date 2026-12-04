//! Button actions and their bindings. Sticks and triggers are fixed: left stick PTZ, right
//! stick pans the zoomed view, triggers zoom.

use std::collections::BTreeMap;

use super::PadButton;

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    Fullscreen,
    Back,
    Snapshot,
    /// Mute toggle on tap; held with a D-pad direction it recalls preset 1–4.
    Audio,
    More,
    Layout,
    Prev,
    Next,
    Up,
    Down,
    Left,
    Right,
    /// Turns Eco mode on or off (ADR-0035), like the leaf in the content header.
    Eco,
}

impl Action {
    pub const ALL: [Action; 13] = [
        Action::Fullscreen,
        Action::Back,
        Action::Snapshot,
        Action::Audio,
        Action::More,
        Action::Layout,
        Action::Prev,
        Action::Next,
        Action::Up,
        Action::Down,
        Action::Left,
        Action::Right,
        Action::Eco,
    ];

    /// The stable name saved in `config.toml`.
    pub fn name(self) -> &'static str {
        match self {
            Action::Fullscreen => "fullscreen",
            Action::Back => "back",
            Action::Snapshot => "snapshot",
            Action::Audio => "audio",
            Action::More => "more",
            Action::Layout => "layout",
            Action::Prev => "prev",
            Action::Next => "next",
            Action::Up => "up",
            Action::Down => "down",
            Action::Left => "left",
            Action::Right => "right",
            Action::Eco => "eco",
        }
    }

    pub fn from_name(s: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.name() == s)
    }

    pub fn default_button(self) -> PadButton {
        match self {
            Action::Fullscreen => PadButton::South,
            Action::Back => PadButton::East,
            Action::Snapshot => PadButton::West,
            Action::Audio => PadButton::North,
            Action::More => PadButton::Start,
            Action::Layout => PadButton::Select,
            Action::Prev => PadButton::LeftBumper,
            Action::Next => PadButton::RightBumper,
            Action::Up => PadButton::DPadUp,
            Action::Down => PadButton::DPadDown,
            Action::Left => PadButton::DPadLeft,
            Action::Right => PadButton::DPadRight,
            Action::Eco => PadButton::RightStick,
        }
    }

    /// The preset a direction recalls while [`Action::Audio`] is held: up 1, right 2, down 3,
    /// left 4.
    pub fn preset(self) -> Option<u8> {
        match self {
            Action::Up => Some(1),
            Action::Right => Some(2),
            Action::Down => Some(3),
            Action::Left => Some(4),
            _ => None,
        }
    }
}

/// Which button triggers each action. Every action has exactly one button and no button has
/// two actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bindings {
    map: BTreeMap<Action, PadButton>,
}

impl Default for Bindings {
    fn default() -> Self {
        Bindings {
            map: Action::ALL
                .into_iter()
                .map(|a| (a, a.default_button()))
                .collect(),
        }
    }
}

impl Bindings {
    /// The defaults with the saved overrides applied. Unknown names are skipped.
    pub fn from_config(saved: &BTreeMap<String, String>) -> Bindings {
        let mut b = Bindings::default();
        for (action, button) in saved {
            if let (Some(a), Some(btn)) = (Action::from_name(action), PadButton::from_name(button))
            {
                b.bind(a, btn);
            }
        }
        b
    }

    /// Only the actions that differ from the default, for `config.toml`.
    pub fn to_config(&self) -> BTreeMap<String, String> {
        self.map
            .iter()
            .filter(|(a, b)| a.default_button() != **b)
            .map(|(a, b)| (a.name().to_owned(), b.name().to_owned()))
            .collect()
    }

    pub fn button(&self, action: Action) -> PadButton {
        self.map
            .get(&action)
            .copied()
            .unwrap_or(action.default_button())
    }

    pub fn action(&self, button: PadButton) -> Option<Action> {
        self.map
            .iter()
            .find(|(_, b)| **b == button)
            .map(|(a, _)| *a)
    }

    /// Binds `button` to `action`. The action that had `button` takes `action`'s old button,
    /// so nothing is left unbound.
    pub fn bind(&mut self, action: Action, button: PadButton) {
        let old = self.button(action);
        if let Some(other) = self.action(button) {
            self.map.insert(other, old);
        }
        self.map.insert(action, button);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_the_brief() {
        let b = Bindings::default();
        assert_eq!(b.action(PadButton::South), Some(Action::Fullscreen));
        assert_eq!(b.action(PadButton::East), Some(Action::Back));
        assert_eq!(b.action(PadButton::West), Some(Action::Snapshot));
        assert_eq!(b.action(PadButton::North), Some(Action::Audio));
        assert_eq!(b.action(PadButton::Start), Some(Action::More));
        assert_eq!(b.action(PadButton::Select), Some(Action::Layout));
        assert_eq!(b.action(PadButton::LeftBumper), Some(Action::Prev));
        assert_eq!(b.action(PadButton::RightBumper), Some(Action::Next));
        assert_eq!(b.action(PadButton::DPadLeft), Some(Action::Left));
        assert_eq!(b.action(PadButton::RightStick), Some(Action::Eco));
        assert_eq!(b.action(PadButton::LeftStick), None);
        assert!(b.to_config().is_empty());
    }

    #[test]
    fn bind_swaps_so_no_button_has_two_actions() {
        let mut b = Bindings::default();
        b.bind(Action::Snapshot, PadButton::South);
        assert_eq!(b.button(Action::Snapshot), PadButton::South);
        assert_eq!(b.button(Action::Fullscreen), PadButton::West);
        b.bind(Action::More, PadButton::LeftStick);
        assert_eq!(b.action(PadButton::Start), None);
        assert_eq!(b.action(PadButton::LeftStick), Some(Action::More));
    }

    #[test]
    fn remap_persists_through_config() {
        let mut b = Bindings::default();
        b.bind(Action::Snapshot, PadButton::South);
        let saved = b.to_config();
        assert_eq!(saved.len(), 2);
        assert_eq!(saved.get("snapshot").map(String::as_str), Some("south"));
        assert_eq!(Bindings::from_config(&saved), b);
    }

    #[test]
    fn unknown_saved_names_are_skipped() {
        let saved = BTreeMap::from([
            ("jump".to_owned(), "south".to_owned()),
            ("snapshot".to_owned(), "turbo".to_owned()),
        ]);
        assert_eq!(Bindings::from_config(&saved), Bindings::default());
    }
}

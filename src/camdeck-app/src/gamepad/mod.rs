//! Game controller input (ADR-0022).
//!
//! A [`PadSource`] turns a backend (gilrs, or a fake in tests) into neutral [`PadEvent`]s.
//! [`controller::Controller`] turns those events into [`controller::Command`]s, and the UI
//! (`ui/pad.rs`) turns commands into app messages. Nothing here touches a camera.

pub mod controller;
pub mod gilrs_source;
pub mod mapping;

/// A controller, as numbered by the source.
pub type PadId = usize;

/// The buttons of an Xbox-style pad; PlayStation pads map onto the same positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PadButton {
    /// A / Cross.
    South,
    /// B / Circle.
    East,
    /// X / Square.
    West,
    /// Y / Triangle.
    North,
    LeftBumper,
    RightBumper,
    /// View / Share.
    Select,
    /// Menu / Options.
    Start,
    LeftStick,
    RightStick,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

impl PadButton {
    pub const ALL: [PadButton; 14] = [
        PadButton::South,
        PadButton::East,
        PadButton::West,
        PadButton::North,
        PadButton::LeftBumper,
        PadButton::RightBumper,
        PadButton::Select,
        PadButton::Start,
        PadButton::LeftStick,
        PadButton::RightStick,
        PadButton::DPadUp,
        PadButton::DPadDown,
        PadButton::DPadLeft,
        PadButton::DPadRight,
    ];

    /// The stable name saved in `config.toml`.
    pub fn name(self) -> &'static str {
        match self {
            PadButton::South => "south",
            PadButton::East => "east",
            PadButton::West => "west",
            PadButton::North => "north",
            PadButton::LeftBumper => "lb",
            PadButton::RightBumper => "rb",
            PadButton::Select => "select",
            PadButton::Start => "start",
            PadButton::LeftStick => "ls",
            PadButton::RightStick => "rs",
            PadButton::DPadUp => "up",
            PadButton::DPadDown => "down",
            PadButton::DPadLeft => "left",
            PadButton::DPadRight => "right",
        }
    }

    pub fn from_name(s: &str) -> Option<PadButton> {
        PadButton::ALL.into_iter().find(|b| b.name() == s)
    }

    /// Both glyph names, Xbox first: `A / Cross`.
    pub fn glyph(self) -> &'static str {
        match self {
            PadButton::South => "A / Cross",
            PadButton::East => "B / Circle",
            PadButton::West => "X / Square",
            PadButton::North => "Y / Triangle",
            PadButton::LeftBumper => "LB / L1",
            PadButton::RightBumper => "RB / R1",
            PadButton::Select => "View / Share",
            PadButton::Start => "Menu / Options",
            PadButton::LeftStick => "LS / L3",
            PadButton::RightStick => "RS / R3",
            PadButton::DPadUp => "D-pad \u{2191}",
            PadButton::DPadDown => "D-pad \u{2193}",
            PadButton::DPadLeft => "D-pad \u{2190}",
            PadButton::DPadRight => "D-pad \u{2192}",
        }
    }

    /// The glyph name on a pad of `kind`, for the live view.
    pub fn glyph_for(self, kind: PadKind) -> &'static str {
        let both = self.glyph();
        let mut parts = both.split(" / ");
        match (kind, parts.next(), parts.next()) {
            (PadKind::Xbox, Some(x), Some(_)) => x,
            (PadKind::PlayStation, Some(_), Some(ps)) => ps,
            _ => both,
        }
    }
}

/// Sticks and triggers. Sticks are `-1..=1` (up and right positive); triggers `0..=1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PadAxis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

impl PadAxis {
    pub const ALL: [PadAxis; 6] = [
        PadAxis::LeftX,
        PadAxis::LeftY,
        PadAxis::RightX,
        PadAxis::RightY,
        PadAxis::LeftTrigger,
        PadAxis::RightTrigger,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// The family of a controller, from its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKind {
    Xbox,
    PlayStation,
    Generic,
}

impl PadKind {
    /// Guesses the family from the name the OS reports.
    pub fn from_name(name: &str) -> PadKind {
        let n = name.to_ascii_lowercase();
        if ["xbox", "xinput", "microsoft"]
            .iter()
            .any(|k| n.contains(k))
        {
            PadKind::Xbox
        } else if [
            "playstation",
            "dualshock",
            "dualsense",
            "sony",
            "ps4",
            "ps5",
            "wireless controller",
        ]
        .iter()
        .any(|k| n.contains(k))
        {
            PadKind::PlayStation
        } else {
            PadKind::Generic
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PadEvent {
    Connected {
        id: PadId,
        name: String,
        kind: PadKind,
    },
    Disconnected {
        id: PadId,
    },
    Button {
        id: PadId,
        button: PadButton,
        pressed: bool,
    },
    Axis {
        id: PadId,
        axis: PadAxis,
        value: f32,
    },
}

/// Where pad events come from. The real source is [`gilrs_source::GilrsSource`]; tests use a
/// fake that returns scripted events.
pub trait PadSource {
    /// The events since the last call. Never blocks.
    fn poll(&mut self) -> Vec<PadEvent>;
}

/// A source that replays scripted batches, one per poll.
#[cfg(test)]
#[derive(Default)]
pub struct FakeSource(pub std::collections::VecDeque<Vec<PadEvent>>);

#[cfg(test)]
impl PadSource for FakeSource {
    fn poll(&mut self) -> Vec<PadEvent> {
        self.0.pop_front().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_names_round_trip() {
        for b in PadButton::ALL {
            assert_eq!(PadButton::from_name(b.name()), Some(b));
        }
        assert_eq!(PadButton::from_name("nope"), None);
    }

    #[test]
    fn kind_from_name() {
        assert_eq!(
            PadKind::from_name("Xbox Wireless Controller"),
            PadKind::Xbox
        );
        assert_eq!(
            PadKind::from_name("DualSense Wireless Controller"),
            PadKind::PlayStation
        );
        assert_eq!(
            PadKind::from_name("Sony Interactive Entertainment Wireless Controller"),
            PadKind::PlayStation
        );
        assert_eq!(PadKind::from_name("8BitDo Pro 2"), PadKind::Generic);
    }

    #[test]
    fn glyphs_show_both_families() {
        assert_eq!(PadButton::South.glyph(), "A / Cross");
        assert_eq!(PadButton::South.glyph_for(PadKind::Xbox), "A");
        assert_eq!(PadButton::South.glyph_for(PadKind::PlayStation), "Cross");
        assert_eq!(PadButton::LeftBumper.glyph_for(PadKind::PlayStation), "L1");
        assert_eq!(
            PadButton::DPadUp.glyph_for(PadKind::PlayStation),
            "D-pad \u{2191}"
        );
    }
}

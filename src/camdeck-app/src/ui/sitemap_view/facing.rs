//! Which way a camera looks, in words.

use super::bearing::Compass;
use crate::i18n::{self, Key};

/// The compass point in words ("north-east").
pub fn compass_word(point: Compass) -> &'static str {
    i18n::t(match point {
        Compass::North => Key::SmCompassN,
        Compass::NorthEast => Key::SmCompassNE,
        Compass::East => Key::SmCompassE,
        Compass::SouthEast => Key::SmCompassSE,
        Compass::South => Key::SmCompassS,
        Compass::SouthWest => Key::SmCompassSW,
        Compass::West => Key::SmCompassW,
        Compass::NorthWest => Key::SmCompassNW,
    })
}

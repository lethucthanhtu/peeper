//! Which way a camera looks, in words.

use super::bearing::Way;
use crate::i18n::map::facing as say;

/// The way in words ("right").
pub fn way_word(way: Way) -> &'static str {
    match way {
        Way::Up => say::up(),
        Way::Right => say::right(),
        Way::Down => say::down(),
        Way::Left => say::left(),
    }
}

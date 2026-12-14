//! The words of the site map: confidence as a word, never a bare number or a percentage, and
//! the screen-reader labels.

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::model::BlindSpotEntry;

use crate::i18n::{self, Key};
use crate::ui::story_card::text::fill;

/// The word for a confidence label.
pub fn word(label: ConfidenceLabel) -> &'static str {
    i18n::t(match label {
        ConfidenceLabel::Low => Key::SmLow,
        ConfidenceLabel::Fair => Key::SmFair,
        ConfidenceLabel::Good => Key::SmGood,
    })
}

/// A number the way a person says it: one decimal at most, no trailing ".0".
pub fn num(value: f32) -> String {
    if !value.is_finite() {
        return "?".to_owned();
    }
    let tenths = (value * 10.0).round();
    if tenths % 10.0 == 0.0 {
        i18n::number(f64::from(tenths / 10.0), 0)
    } else {
        i18n::number(f64::from(tenths / 10.0), 1)
    }
}

/// The label of a camera on the map; a camera whose pose no longer applies says so.
pub fn camera_label(name: &str, known: bool) -> String {
    let key = if known {
        Key::SmCameraLabel
    } else {
        Key::StoryMoved
    };
    fill(key, &[("camera", name)])
}

/// The name of blind spot number `ordinal` (counting from 1): the owner's name, else "Blind
/// spot 2".
pub fn blind_name(entry: &BlindSpotEntry, ordinal: usize) -> String {
    match entry.name.as_deref().filter(|n| !n.trim().is_empty()) {
        Some(name) => fill(Key::SmBlindSpot, &[("name", name.trim())]),
        None => fill(Key::SmBlindSpotN, &[("n", &ordinal.to_string())]),
    }
}

/// The label of a blind spot for a screen reader: its name and how big it is.
pub fn blind_label(entry: &BlindSpotEntry, ordinal: usize) -> String {
    let area = num(entry.spot.area_m2);
    let desc = fill(Key::SmBlindDesc, &[("area", &area)]);
    format!("{}. {desc}", blind_name(entry, ordinal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_drop_a_trailing_zero_decimal() {
        assert_eq!(num(3.0), "3");
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(num(1.5), "1.5");
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(num(1.5), "1,5");
        assert_eq!(num(2.96), "3");
        assert_eq!(num(f32::NAN), "?");
    }
}

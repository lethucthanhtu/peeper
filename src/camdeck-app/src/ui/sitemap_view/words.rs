//! The words of the site map: confidence as a word with a range, never a bare number or a
//! percentage, and the sentences of the question card and the screen-reader labels.

use camdeck_geo::{ConfidenceLabel, Estimate, Source};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::build::Question;
use camdeck_sitemap::model::{BlindSpotEntry, SiteFile};

use crate::i18n::{self, Key};
use crate::ui::story_card::text::fill;

/// Unit shown after a distance.
pub const METRES: &str = " m";
/// Unit shown after an angle.
pub const DEGREES: &str = "°";

/// The word for a confidence label.
pub fn word(label: ConfidenceLabel) -> &'static str {
    i18n::t(match label {
        ConfidenceLabel::Rough => Key::SmRough,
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

/// An estimate as a word and a range ("Rough, ~3 m, ±1.5 m"), or as the owner's own value.
pub fn range(est: &Estimate<f32>, unit: &str) -> String {
    let value = num(est.value);
    if est.source == Source::OwnerSet {
        return fill(Key::SmSetByYou, &[("value", &value), ("unit", unit)]);
    }
    let spread = num(est.cov.max(0.0).sqrt());
    fill(
        Key::SmRange,
        &[
            ("word", word(est.label())),
            ("value", &value),
            ("spread", &spread),
            ("unit", unit),
        ],
    )
}

/// "Height: Rough, ~3 m, ±1.5 m".
pub fn height_line(height: &Estimate<f32>) -> String {
    fill(Key::SmHeightLine, &[("range", &range(height, METRES))])
}

/// "Heading: Fair, ~90°, ±10°".
pub fn heading_line(yaw: &Estimate<f32>) -> String {
    fill(Key::SmHeadingLine, &[("range", &range(yaw, DEGREES))])
}

/// "Scale: Rough".
pub fn scale_line(scale: &Estimate<f32>) -> String {
    fill(Key::SmScaleLine, &[("word", word(scale.label()))])
}

/// "Confidence: Rough" for the whole map.
pub fn confidence_line(scale: &Estimate<f32>) -> String {
    fill(Key::SmConfidence, &[("word", word(scale.label()))])
}

/// The cameras the build could not link to the others: placed in a row, not measured. The
/// origin camera is a default by design and the owner's own placement counts as measured.
pub fn unlinked(site: &SiteFile) -> Vec<&CameraKey> {
    let mut names: Vec<&CameraKey> = site
        .cameras
        .iter()
        .filter(|(view, pose)| {
            pose.xy.source == Source::Default && view.camera != site.origin.camera
        })
        .map(|(view, _)| &view.camera)
        .collect();
    names.dedup();
    names
}

/// "Gate, Yard not linked to the others yet, so placed in a row. ..." for the cameras `names`.
pub fn unlinked_line(names: &[String]) -> String {
    fill(Key::SmUnlinked, &[("n", &names.join(", "))])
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

/// The sentence of the question card; `name` turns a camera key into its display name.
pub fn question(q: &Question, name: impl Fn(&CameraKey) -> String) -> String {
    match q {
        Question::CameraHeight { cam, guess_m } => fill(
            Key::SmQuestionHeight,
            &[("camera", &name(cam)), ("guess", &num(*guess_m))],
        ),
        Question::KnownDistance { a, b, guess_m } => fill(
            Key::SmQuestionDistance,
            &[("a", &name(a)), ("b", &name(b)), ("guess", &num(*guess_m))],
        ),
        Question::CameraHeading { cam, .. } => {
            fill(Key::SmQuestionHeading, &[("camera", &name(cam))])
        }
    }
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

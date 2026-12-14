//! What a camera on the flat map says beside its dot (ADR-0078 S1, M2D-04 and M2D-07): an icon
//! and a word for inside or outside, and the badge of its position, as in
//! "[door] Gate · Inside · Fair · Auto". The tooltip and the screen reader add the "why" of the
//! position and of inside or outside. Unsure shows no icon and no colour: it is not a guess.

use camdeck_sitemap::model::Placement;

use super::badge::Badge;
use super::iso::{Place, PlaceFrom};
use crate::i18n::map::badge::{self as say, Word};
use crate::i18n::map::iso::{self as iso_say, Word as IsoWord};
use crate::ui::icons::Icon;

/// The text beside the dot and the longer words for the tooltip and the screen reader.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    /// A door inside, the sun outside, nothing when unsure.
    pub icon: Option<Icon>,
    /// "Gate · Inside · Fair · Auto".
    pub text: String,
    /// "Position: Fair · Auto. … Inside or outside: Inside · Good · By you. …".
    pub tip: String,
}

/// "Inside", "Outside" or "Unsure".
pub fn word(place: &Place) -> &'static str {
    side_word(place.side)
}

/// The word of one side.
pub fn side_word(side: Placement) -> &'static str {
    match side {
        Placement::Inside => iso_say::t(IsoWord::Inside),
        Placement::Outside => iso_say::t(IsoWord::Outside),
        Placement::Unknown => say::t(Word::Unsure),
    }
}

/// The badge of inside or outside; `None` when unsure.
pub fn badge(place: &Place) -> Option<Badge> {
    let (source, why) = match place.from? {
        PlaceFrom::Owner => (Word::Owner, Word::WhyOwnerPlace),
        PlaceFrom::Mount | PlaceFrom::Position => (Word::Auto, Word::WhyAutoPlace),
    };
    Some(Badge {
        level: place.level,
        source,
        why: say::t(why).to_owned(),
    })
}

/// Whether the owner already said inside or outside.
pub fn owner_said(place: &Place) -> bool {
    place.from == Some(PlaceFrom::Owner)
}

/// The tag of camera `name` at a position with badge `position` and inside or outside `place`.
pub fn tag(name: &str, position: &Badge, place: &Place) -> Tag {
    let icon = match place.side {
        Placement::Inside => Some(Icon::Door),
        Placement::Outside => Some(Icon::Sun),
        Placement::Unknown => None,
    };
    let where_ = word(place);
    let text = format!("{name} · {where_} · {}", position.text());
    let place_line = match badge(place) {
        Some(b) => format!("{where_} · {}. {}", b.text(), b.why),
        None => format!("{where_}. {}", say::t(Word::WhyUnsure)),
    };
    let tip = format!(
        "{}: {}. {}\n{}: {place_line}",
        say::t(Word::Position),
        position.text(),
        position.why,
        say::t(Word::Place),
    );
    Tag { icon, text, tip }
}

#[cfg(test)]
mod tests {
    use camdeck_geo::ConfidenceLabel;

    use super::*;

    fn fair() -> Badge {
        Badge {
            level: ConfidenceLabel::Fair,
            source: Word::Auto,
            why: String::new(),
        }
    }

    #[test]
    fn unsure_has_no_icon_and_no_place_colour() {
        let unsure = tag("Yard", &fair(), &Place::UNSURE);
        assert_eq!(unsure.icon, None);
        // The tag carries no colour of its own: the label is drawn in the camera's ink, so
        // Unsure looks like any other camera's name, never like a side.
        let inside = Place {
            side: Placement::Inside,
            level: ConfidenceLabel::Fair,
            from: Some(PlaceFrom::Position),
        };
        assert_eq!(tag("Yard", &fair(), &inside).icon, Some(Icon::Door));
        let outside = Place {
            side: Placement::Outside,
            ..inside
        };
        assert_eq!(tag("Yard", &fair(), &outside).icon, Some(Icon::Sun));
    }
}

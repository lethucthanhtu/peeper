//! Words of the framed canvas and the camera pills of the 2D map.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

words!(
    /// The name of the zoom buttons as a group, for a screen reader.
    zoom_group,
    zoom_group_in,
    "Zoom",
    "Thu phóng"
);

words!(
    /// The legend entry of a camera cone drawn whole: its reach is known.
    field_of_view,
    field_of_view_in,
    "Defined field of view",
    "Vùng nhìn xác định"
);

words!(
    /// The legend entry of a cone whose far part is dashed: its reach is not sure.
    unsure_reach,
    unsure_reach_in,
    "Reach unsure",
    "Tầm nhìn chưa chắc"
);

words!(
    /// The legend entry of a greyed camera: it moved and nothing says where it looks now.
    direction_unknown,
    direction_unknown_in,
    "Direction unknown",
    "Chưa rõ hướng"
);

words!(
    /// The legend entry of a camera nobody can tell is inside or outside.
    side_unknown,
    side_unknown_in,
    "Side unknown",
    "Chưa rõ trong/ngoài"
);

words!(
    /// The pill on a blind spot the owner drew, and its legend entry.
    drawn_spot,
    drawn_spot_in,
    "Drawn blind spot",
    "Vùng mù đã vẽ"
);

words!(
    /// Shown at the bottom right instead of the scale bar when the scale is too rough.
    scale_hidden,
    scale_hidden_in,
    "Scale unknown, scale bar hidden",
    "Chưa rõ tỉ lệ, ẩn thước đo"
);

words!(
    /// Under the legend: what the top of the map is, and that its coordinates are its own.
    caption,
    caption_in,
    "Up = reference direction · Relative coordinates",
    "Phía trên = hướng mốc · Tọa độ tương đối"
);

words!(
    /// The name of the legend for a screen reader, before its entries.
    legend,
    legend_in,
    "Legend",
    "Chú giải"
);

/// "5 m · ±10%", the text under the scale bar. `length` is the bar's text ("~5 m"), `percent`
/// the scale error at one sigma. The same in both languages.
pub fn scale_foot(length: &str, percent: u32) -> String {
    format!("{length} · ±{percent}%")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs = [
            (zoom_group_in(Lang::En), zoom_group_in(Lang::Vi)),
            (field_of_view_in(Lang::En), field_of_view_in(Lang::Vi)),
            (unsure_reach_in(Lang::En), unsure_reach_in(Lang::Vi)),
            (
                direction_unknown_in(Lang::En),
                direction_unknown_in(Lang::Vi),
            ),
            (side_unknown_in(Lang::En), side_unknown_in(Lang::Vi)),
            (drawn_spot_in(Lang::En), drawn_spot_in(Lang::Vi)),
            (scale_hidden_in(Lang::En), scale_hidden_in(Lang::Vi)),
            (caption_in(Lang::En), caption_in(Lang::Vi)),
            (legend_in(Lang::En), legend_in(Lang::Vi)),
        ];
        for (en, vi) in pairs {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }

    #[test]
    fn a_rough_scale_says_that_the_scale_bar_is_hidden() {
        assert_eq!(scale_hidden_in(Lang::En), "Scale unknown, scale bar hidden");
    }

    #[test]
    fn the_scale_foot_says_its_length_and_error() {
        assert_eq!(scale_foot("5 m", 10), "5 m · ±10%");
        assert_eq!(scale_foot("~20 m", 30), "~20 m · ±30%");
    }
}

//! Words for the area suggestions on the Map screen.
//!
//! Kept out of the big per-language tables, which may not grow.

use super::{Lang, current};

pub mod badge;
// The facts of the open camera.
pub mod camera_facts;
pub mod distance;
pub mod facing;
// Inside or outside, for the site map.
pub mod iso;
// The rebuilt 2D Map screen.
pub mod map2d;
pub mod map2d_canvas;
pub mod map2d_cards;
pub mod map2d_edit;
pub mod map2d_place;
pub mod map2d_sweep;
pub mod map2d_why;
pub mod pan_range;
pub mod predict;
pub mod predict_view;
pub mod scale;

/// Why an area is suggested: its cameras sit close together on the built map.
pub fn nearby_reason() -> &'static str {
    nearby_reason_in(current())
}

/// Same as [`nearby_reason`], in a chosen language.
pub fn nearby_reason_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Close together on the map",
        Lang::Vi => "Gần nhau trên bản đồ",
    }
}

/// The name of a suggested area: "Near Gate".
pub fn suggest_near(camera: &str) -> String {
    suggest_near_in(current(), camera)
}

/// Same as [`suggest_near`], in a chosen language.
pub fn suggest_near_in(lang: Lang, camera: &str) -> String {
    match lang {
        Lang::En => format!("Near {camera}"),
        Lang::Vi => format!("Gần {camera}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_name_a_suggested_area() {
        assert_eq!(suggest_near_in(Lang::En, "Gate"), "Near Gate");
        assert_eq!(suggest_near_in(Lang::Vi, "Gate"), "Gần Gate");
    }

    #[test]
    fn both_languages_give_the_nearby_reason() {
        assert_eq!(nearby_reason_in(Lang::En), "Close together on the map");
        assert_eq!(nearby_reason_in(Lang::Vi), "Gần nhau trên bản đồ");
    }
}

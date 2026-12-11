//! Words for a camera outside its area or on the area's wall, on the 2D sketch map.
//!
//! Kept out of the big per-language tables, which may not grow. Each function returns `None`
//! for a camera inside its area: the older "in <area>" wording stays for that case.

use camdeck_config::map_placement::WallPlacement;

use crate::i18n::{Lang, current};

/// "outside Garden" / "on the wall of Garden", for a tooltip.
pub fn spot(area: &str, placement: WallPlacement) -> Option<String> {
    spot_in(current(), area, placement)
}

/// Same as [`spot`], in a chosen language.
pub fn spot_in(lang: Lang, area: &str, placement: WallPlacement) -> Option<String> {
    Some(match (lang, placement) {
        (_, WallPlacement::Inside) => return None,
        (Lang::En, WallPlacement::Outside) => format!("outside {area}"),
        (Lang::En, WallPlacement::OnWall) => format!("on the wall of {area}"),
        (Lang::Vi, WallPlacement::Outside) => format!("ngoài {area}"),
        (Lang::Vi, WallPlacement::OnWall) => format!("trên tường {area}"),
    })
}

/// A camera marker's screen reader name: "Gate, Live, outside Garden".
pub fn camera_a11y(
    camera: &str,
    state: &str,
    area: &str,
    placement: WallPlacement,
) -> Option<String> {
    camera_a11y_in(current(), camera, state, area, placement)
}

/// Same as [`camera_a11y`], in a chosen language.
pub fn camera_a11y_in(
    lang: Lang,
    camera: &str,
    state: &str,
    area: &str,
    placement: WallPlacement,
) -> Option<String> {
    spot_in(lang, area, placement).map(|spot| format!("{camera}, {state}, {spot}"))
}

/// The footer hint while a camera is dragged: "Drop outside Garden".
pub fn drop_hint(area: &str, placement: WallPlacement) -> Option<String> {
    drop_hint_in(current(), area, placement)
}

/// Same as [`drop_hint`], in a chosen language.
pub fn drop_hint_in(lang: Lang, area: &str, placement: WallPlacement) -> Option<String> {
    let spot = spot_in(lang, area, placement)?;
    Some(match lang {
        Lang::En => format!("Drop {spot}"),
        Lang::Vi => format!("Thả {spot}"),
    })
}

/// The status said after a move: "Moved Gate outside Garden".
pub fn moved(camera: &str, area: &str, placement: WallPlacement) -> Option<String> {
    moved_in(current(), camera, area, placement)
}

/// Same as [`moved`], in a chosen language.
pub fn moved_in(lang: Lang, camera: &str, area: &str, placement: WallPlacement) -> Option<String> {
    Some(match (lang, placement) {
        (_, WallPlacement::Inside) => return None,
        (Lang::En, _) => format!("Moved {camera} {}", spot_in(lang, area, placement)?),
        (Lang::Vi, WallPlacement::Outside) => format!("Đã chuyển {camera} ra ngoài {area}"),
        (Lang::Vi, WallPlacement::OnWall) => format!("Đã chuyển {camera} lên tường {area}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_name_a_camera_outside_or_on_the_wall() {
        let out = WallPlacement::Outside;
        let wall = WallPlacement::OnWall;
        assert_eq!(
            camera_a11y_in(Lang::En, "Gate", "Live", "Garden", out).as_deref(),
            Some("Gate, Live, outside Garden")
        );
        assert_eq!(
            camera_a11y_in(Lang::En, "Gate", "Live", "Garden", wall).as_deref(),
            Some("Gate, Live, on the wall of Garden")
        );
        assert_eq!(
            camera_a11y_in(Lang::Vi, "Gate", "Trực tiếp", "Vườn", out).as_deref(),
            Some("Gate, Trực tiếp, ngoài Vườn")
        );
        assert_eq!(
            camera_a11y_in(Lang::Vi, "Gate", "Trực tiếp", "Vườn", wall).as_deref(),
            Some("Gate, Trực tiếp, trên tường Vườn")
        );
    }

    #[test]
    fn both_languages_give_the_drop_hint_and_the_moved_status() {
        let out = WallPlacement::Outside;
        let wall = WallPlacement::OnWall;
        assert_eq!(
            drop_hint_in(Lang::En, "Garden", out).as_deref(),
            Some("Drop outside Garden")
        );
        assert_eq!(
            drop_hint_in(Lang::Vi, "Vườn", wall).as_deref(),
            Some("Thả trên tường Vườn")
        );
        assert_eq!(
            moved_in(Lang::En, "Gate", "Garden", wall).as_deref(),
            Some("Moved Gate on the wall of Garden")
        );
        assert_eq!(
            moved_in(Lang::Vi, "Gate", "Vườn", out).as_deref(),
            Some("Đã chuyển Gate ra ngoài Vườn")
        );
    }

    #[test]
    fn a_camera_inside_keeps_the_older_wording() {
        let inside = WallPlacement::Inside;
        assert_eq!(
            camera_a11y_in(Lang::En, "Gate", "Live", "Garden", inside),
            None
        );
        assert_eq!(drop_hint_in(Lang::Vi, "Vườn", inside), None);
        assert_eq!(moved_in(Lang::En, "Gate", "Garden", inside), None);
    }
}

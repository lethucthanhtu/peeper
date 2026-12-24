//! A blind spot outside the fitted view: nobody can focus or pick on the map what they cannot
//! see, and the side pane still lists it. Synthetic fixture only.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::i18n::{self, Lang};

/// The box of the spot on the map, for a screen reader.
const ON_MAP: &str = "Blind spot 1";
/// Its name field in the side pane.
const IN_PANE: &str = "Name for blind spot 1";

/// The Map screen with one blind spot of the cell `cell`, called `name`.
fn screen(cell: (i32, i32), name: Option<&str>) -> Harness<'static> {
    i18n::set_lang(Lang::En);
    let mut state = spatial_map();
    let mut spot = blind_spot(name);
    spot.spot.cells = vec![cell];
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.blind_spots = vec![spot];
    map_screen(state, ViewState::default(), vec2(1440.0, 900.0))
}

/// A cell 50 m from the cameras.
const FAR: (i32, i32) = (400, 400);

/// The boxes of the spot on the map.
fn on_map(harness: &Harness<'_>, words: &str) -> Vec<Rect> {
    let nodes = harness.query_all_by_label_contains(words);
    nodes.map(|node| node.rect()).collect()
}

#[test]
fn an_unnamed_spot_out_of_view_is_only_in_the_side_pane() {
    let harness = screen(FAR, None);
    let boxes = on_map(&harness, &format!("{ON_MAP}. "));
    assert_eq!(boxes, [], "a box nobody can see takes the focus");
    assert!(harness.query_by_label(IN_PANE).is_some(), "not in the pane");
}

#[test]
fn an_unnamed_spot_in_view_can_be_picked_on_the_map() {
    let near = spatial_map().sitemap.site.expect("a built map");
    let at = near.cameras.values().next().expect("a camera").xy.value;
    let cell = at.map(|m| (m / CELL_M) as i32);
    let harness = screen((cell[0], cell[1]), None);
    assert_eq!(on_map(&harness, &format!("{ON_MAP}. ")).len(), 1);
}

#[test]
fn a_far_spot_with_a_name_is_in_view() {
    let harness = screen(FAR, Some("Shed"));
    let canvas = harness.get_by_label(i18n::map::scale::surface()).rect();
    let seen = harness
        .query_all_by_label_contains("\"Shed\". ")
        .any(|node| canvas.contains_rect(node.rect()));
    assert!(seen, "the named spot is not on the map");
    let pill = format!("{} · Shed", crate::i18n::map::map2d_canvas::drawn_spot());
    let shapes = &harness.output().shapes;
    let drawn = shapes.iter().any(|c| match &c.shape {
        egui::Shape::Text(t) => {
            t.galley.text() == pill && canvas.contains_rect(c.shape.visual_bounding_rect())
        }
        _ => false,
    });
    assert!(drawn, "the named spot has no pill");
    assert!(harness.query_by_label(IN_PANE).is_some(), "not in the pane");
}

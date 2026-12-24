//! The fitted view: it is as large as the cameras and the named blind spots allow, whatever the
//! cones do. Synthetic fixture only.

use camdeck_sitemap::ViewKey;
use eframe::egui::{Rect, Vec2, pos2, vec2};
use egui_kittest::Harness;

use super::*;
use crate::i18n;
use crate::state::AppState;
use crate::ui::grid::GridMemory;
use crate::ui::map::sketch::Map2dState;
use crate::ui::shell::tests::NoTiles;
use crate::ui::sitemap_view::ViewState;
use crate::ui::sitemap_view::tests::blind_spot;
use crate::ui::sitemap_view::tests::iso::spatial_map;

mod small;
mod unseen;

/// Where the cameras of the mockup stand, metres.
const SEVEN: [[f32; 2]; 7] = [
    [0.0, 0.0],
    [15.2, -4.3],
    [13.7, -14.8],
    [20.6, -7.8],
    [26.4, -17.9],
    [9.4, -6.4],
    [18.9, -9.2],
];
/// The canvas of the map screen in a 1440 x 900 window, pixels.
const CANVAS: [f32; 2] = [1048.0, 614.0];
/// The least space round a marker for its glyph, under it for its name and confidence pill (they
/// end 69 px down), and on a small canvas for its name alone, pixels.
const GLYPH_PX: f32 = 14.0;
const PILLS_PX: f32 = 71.0;
const NAME_PX: f32 = 44.0;

/// The Map screen in a window of `size`, after a few frames.
fn map_screen(state: AppState, mut view: ViewState, size: Vec2) -> Harness<'static> {
    let mut sketch = Map2dState::default();
    let mut grid = GridMemory::default();
    let mut harness = Harness::builder()
        .with_size(size)
        .with_context_setup(|ctx| {
            ctx.options_mut(|o| o.warn_on_id_clash = false);
            i18n::install_fonts(ctx);
            theme::install(ctx);
            crate::ui::map::install(ctx);
        })
        .build_ui(move |ui| {
            crate::ui::map::show(ui, &state, &NoTiles, &mut sketch, &mut view, &mut grid);
        });
    harness.run_steps(4);
    harness
}

/// A built map with a camera at each of `at`, that sees about 8 m far like those of the mockup.
fn site_at(at: &[[f32; 2]]) -> SiteFile {
    let mut site = spatial_map().sitemap.site.expect("a built map");
    let (view, pose) = site.cameras.iter().next().expect("a camera");
    let (view, pose) = (view.clone(), pose.clone());
    site.blind_spots.clear();
    site.cameras = at
        .iter()
        .enumerate()
        .map(|(i, xy)| {
            let mut view: ViewKey = view.clone();
            view.camera.0 = format!("synthetic-cam-{i}");
            let mut pose = pose.clone();
            pose.xy.value = *xy;
            pose.xy.source = camdeck_geo::Source::OwnerSet;
            pose.height_m.value = 3.0;
            pose.hfov_deg.value = 76.0;
            pose.tilt_deg.value = 49.0;
            (view, pose)
        })
        .collect();
    site
}

/// The canvas of `size` and the fitted view of `site` in it, as the map screen fits it.
fn fitted(site: &SiteFile, size: [f32; 2]) -> (Rect, Frame) {
    let rect = Rect::from_min_size(pos2(30.0, 40.0), vec2(size[0], size[1]));
    (rect, super::fitted(rect, site))
}

/// Every marker has room for its glyph, and `under` pixels for the words under it.
fn assert_room(rect: Rect, frame: &Frame, site: &SiteFile, under: f32) {
    for pose in site.cameras.values() {
        let at = frame.to_screen(pose.xy.value);
        let marker = Rect::from_min_max(at - Vec2::splat(GLYPH_PX), at + vec2(GLYPH_PX, under));
        assert!(rect.contains_rect(marker), "{marker:?} leaves {rect:?}");
    }
}

#[test]
fn seven_cameras_fill_the_canvas_like_the_mockup() {
    let site = site_at(&SEVEN);
    let (rect, frame) = fitted(&site, CANVAS);
    assert_room(rect, &frame, &site, PILLS_PX);
    // In the mockup the first and the fifth camera are 632 px apart across.
    let across = frame.to_screen(SEVEN[4]).x - frame.to_screen(SEVEN[0]).x;
    assert!(across >= 600.0, "{across} px across");
}

#[test]
fn two_cameras_far_apart_use_the_width() {
    let site = site_at(&[[-60.0, 0.0], [60.0, 0.0]]);
    let (rect, frame) = fitted(&site, CANVAS);
    assert_room(rect, &frame, &site, PILLS_PX);
    let across = frame.px(120.0);
    assert!(across >= 0.8 * rect.width(), "{across} px across");
}

#[test]
fn one_camera_is_in_the_middle_with_its_cone_in_view() {
    for at in [vec![[7.0, 3.0]], vec![[7.0, 3.0]; 3]] {
        let site = site_at(&at);
        let (rect, frame) = fitted(&site, CANVAS);
        assert_room(rect, &frame, &site, PILLS_PX);
        let off = frame.to_screen([7.0, 3.0]) - rect.center();
        assert!(off.length() <= 0.05 * rect.height(), "{off:?} off centre");
        let reach = site.cameras.values().map(reach_m).fold(0.0, f32::max);
        assert!((7.0..9.0).contains(&reach), "a cone of {reach} m");
        let half = frame.px(reach);
        assert!(half <= 0.5 * rect.height(), "a cone of {half} px");
        assert!(half >= 0.25 * rect.height(), "a cone of only {half} px");
    }
}

#[test]
fn a_narrow_canvas_still_shows_every_marker() {
    let site = site_at(&SEVEN);
    let (rect, frame) = fitted(&site, [300.0, 220.0]);
    assert_room(rect, &frame, &site, NAME_PX);
    // Even a sliver keeps the markers on the canvas, in order.
    let (rect, frame) = fitted(&site, [120.0, 60.0]);
    for xy in SEVEN {
        assert!(rect.contains(frame.to_screen(xy)));
    }
    assert!(frame.px(1.0) > 0.0);
}

#[test]
fn cones_and_found_blind_spots_do_not_move_the_map() {
    let mut site = site_at(&SEVEN);
    let before = bounds(&site);
    for pose in site.cameras.values_mut() {
        pose.yaw_deg.value += 140.0;
        pose.hfov_deg.value = 120.0;
    }
    let mut found = blind_spot(None);
    found.spot.cells = vec![(400, 400)];
    site.blind_spots.push(found);
    site.grid.w += 400;
    assert_eq!(bounds(&site), before);
}

#[test]
fn a_named_blind_spot_stays_on_the_canvas() {
    let mut site = site_at(&SEVEN);
    let mut named = blind_spot(Some("Garden corner"));
    named.spot.cells = vec![(160, -200), (161, -201)];
    site.blind_spots.push(named);
    let (rect, frame) = fitted(&site, CANVAS);
    let spot = cell_rect(&frame, 160, -201, 162, -199);
    assert!(rect.contains_rect(spot), "{spot:?} leaves {rect:?}");
}

//! The wedge of a turning range: its shape at any width, and which cameras get one. Synthetic
//! cameras only.

use std::time::Instant;

use camdeck_geo::{Estimate, Method, Source};
use camdeck_sitemap::ViewKey;
use camdeck_sitemap::pose::PoseState;
use eframe::egui::{self, pos2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};

use super::*;
use crate::sitemap::SitemapMsg;
use crate::state::AppState;
use crate::ui::sitemap_view::tests::iso::spatial_map;
use crate::ui::sitemap_view::tests::{Rig, dev, effects, empty_site, key, rig, turns};

/// A frame of 100 px per metre or so, with the camera in the middle.
fn frame() -> Frame {
    let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 800.0));
    Frame::fit(rect, [-4.0, -4.0], [4.0, 4.0])
}

fn wedge(from_deg: f32, span_deg: f32) -> TurnRange {
    TurnRange {
        apex: [0.0, 0.0],
        from_deg,
        span_deg,
        reach: 3.0,
        sure: true,
    }
}

/// Whether the fill covers the point `metres` from the camera at `deg` clockwise from map up.
fn filled(w: &TurnRange, deg: f32, metres: f32) -> bool {
    let f = frame();
    let apex = f.to_screen(w.apex);
    let mesh = fan(apex, &w.arc(&f), Color32::WHITE);
    let a = deg.to_radians();
    let p = f.to_screen([a.sin() * metres, a.cos() * metres]);
    let at = |i: u32| mesh.vertices[i as usize].pos;
    mesh.indices.chunks(3).any(|t| {
        let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
        let side = |u: Pos2, v: Pos2| (v - u).rot90().dot(p - u) >= 0.0;
        let sides = [side(a, b), side(b, c), side(c, a)];
        sides.iter().all(|s| *s) || sides.iter().all(|s| !*s)
    })
}

#[test]
fn the_fill_covers_the_range_and_nothing_else_at_any_width() {
    for span in [10.0, 90.0, 180.0, 200.0, 300.0, 360.0] {
        let w = wedge(-37.0, span);
        for step in 0..72 {
            let off = 2.5 + 5.0 * step as f32;
            assert_eq!(
                filled(&w, -37.0 + off, 2.0),
                off < span,
                "{off} degrees into a range of {span}"
            );
        }
        assert!(
            !filled(&w, -37.0 + span * 0.5, 3.2),
            "no farther than it sees"
        );
    }
}

#[test]
fn every_hatch_line_stays_inside_the_range() {
    let f = frame();
    let apex = f.to_screen([0.0, 0.0]);
    let r = f.px(3.0);
    for (from, span) in [(-45.0, 90.0), (20.0, 200.0), (0.0, 360.0), (135.0, 90.0)] {
        let w = wedge(from, span);
        let lines = w.hatch(apex, r, Rect::EVERYTHING);
        let drawn: f32 = lines.iter().map(|[a, b]| a.distance(*b)).sum();
        // The lines are 8 px apart, so their length times 8 is the area they cover.
        let area = std::f32::consts::PI * r * r * span / 360.0;
        let ratio = drawn * HATCH_PX / area;
        assert!((0.95..1.05).contains(&ratio), "{span}: {ratio}");
        // A line may lie on a straight edge, so the check allows for rounding there.
        let around = wedge(from - 0.1, (span + 0.2).min(360.0));
        for t in [0.02, 0.5, 0.98] {
            for [a, b] in &lines {
                let v = a.lerp(*b, t) - apex;
                assert!(v.length() <= r + 0.1 && around.covers(v), "{span}: {v:?}");
            }
        }
    }
}

#[test]
fn only_the_hatch_in_view_is_made() {
    let f = frame();
    let apex = f.to_screen([0.0, 0.0]);
    // Zoomed in until the wedge is far larger than the window.
    let window = Rect::from_center_size(apex, vec2(800.0, 800.0));
    let lines = wedge(0.0, 360.0).hatch(apex, 1.0e6, window);
    assert!((100..200).contains(&lines.len()), "{}", lines.len());
}

/// The map with Gate able to turn and to see `from..to` degrees round its home heading of 90.
fn scanned(from_deg: f32, to_deg: f32) -> AppState {
    let mut state = spatial_map();
    turns(&mut state, 0);
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.reach.clear();
    let range = PanReach::from_scan(from_deg, to_deg, 1.0, false).expect("a range");
    site.reach.insert(key(0), range);
    state
}

/// The fills of the wedges on the screen: where each starts, and its two ends.
fn wedges(rig: &Rig) -> Vec<[Pos2; 3]> {
    let fill = theme::palette().warning.gamma_multiply(FOUND_ALPHA);
    let shapes = &rig.harness.output().shapes;
    shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Mesh(m) if m.vertices.len() > 3 && m.vertices[0].color == fill => {
                let last = m.vertices.len() - 1;
                Some([0, 1, last].map(|i| m.vertices[i].pos))
            }
            _ => None,
        })
        .collect()
}

fn drawn(state: AppState) -> Vec<[Pos2; 3]> {
    wedges(&rig(state, empty_site()))
}

/// The heading of `p` seen from `apex`, degrees clockwise from map up.
fn heading(apex: Pos2, p: Pos2) -> f32 {
    let v = p - apex;
    v.x.atan2(-v.y).to_degrees()
}

#[test]
fn the_wedge_hangs_on_the_home_heading() {
    let [[apex, left, right]] = drawn(scanned(-60.0, 30.0))[..] else {
        panic!("one wedge")
    };
    assert!((heading(apex, left) - 30.0).abs() < 0.5);
    assert!((heading(apex, right) - 120.0).abs() < 0.5);
}

#[test]
fn a_camera_that_looks_elsewhere_now_keeps_its_wedge() {
    let still = drawn(scanned(-60.0, 30.0));
    let mut state = scanned(-60.0, 30.0);
    let home = ViewKey {
        camera: key(0),
        view: View::Home,
    };
    let settling = PoseState::Settling {
        since: Instant::now(),
        expect: None,
    };
    state.sitemap.poses.insert(home, settling);
    assert_eq!(still.len(), 1);
    assert_eq!(drawn(state), still);
}

#[test]
fn a_camera_that_turned_and_told_so_moves_its_cone_and_not_its_wedge() {
    let panned = |to: f32| {
        let mut state = scanned(-60.0, 30.0);
        effects(&mut state, SitemapMsg::Panned(dev(0), 0.0));
        effects(&mut state, SitemapMsg::Panned(dev(0), to));
        let rig = rig(state, empty_site());
        let gate = rig.harness.get_by_label_contains("Camera Gate, facing ");
        let label = gate.accesskit_node().label().unwrap_or_default();
        (label, wedges(&rig))
    };
    let (home, turned) = (panned(0.0), panned(0.25));
    assert_ne!(home.0, turned.0, "the cone follows the camera");
    assert_eq!(home.1.len(), 1);
    assert_eq!(home.1, turned.1);
}

#[test]
fn a_camera_without_a_usable_range_has_no_wedge() {
    assert_eq!(drawn(scanned(-60.0, 30.0)).len(), 1);
    let mut fixed = scanned(-60.0, 30.0);
    fixed.sitemap.ptz_caps.clear();
    assert_eq!(drawn(fixed).len(), 0, "it cannot turn");
    let with = |range: Option<PanReach>| {
        let mut state = scanned(-60.0, 30.0);
        let site = state.sitemap.site.as_mut().expect("a built map");
        site.reach = range.into_iter().map(|r| (key(0), r)).collect();
        drawn(state).len()
    };
    assert_eq!(with(None), 0, "never scanned");
    let rough = PanReach::from_scan(-60.0, 30.0, 0.3, false);
    assert!(rough.is_some());
    assert_eq!(with(rough), 0, "a rough scan");
    let mut damaged = PanReach::from_scan(-60.0, 30.0, 1.0, false).expect("a range");
    damaged.to_deg = 400.0;
    assert_eq!(with(Some(damaged)), 0, "a damaged file");
}

/// How many hatch lines the canvas has.
fn hatched(state: AppState) -> usize {
    let rig = rig(state, empty_site());
    let colour = theme::palette().warning.gamma_multiply(HATCH_ALPHA);
    let shapes = &rig.harness.output().shapes;
    let of_the_hatch = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, Shape::LineSegment { stroke, .. } if stroke.color == colour && stroke.width == LINE_PX);
    shapes.iter().filter(of_the_hatch).count()
}

/// The map with a sure reach (scale and height) and Gate's home heading set to `yaw`, `cov` and
/// `source`.
fn with_heading(yaw: f32, cov: f32, source: Source) -> AppState {
    let mut state = scanned(-60.0, 30.0);
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.scale = Estimate {
        cov: 0.0025,
        ..site.scale
    };
    for pose in site.cameras.values_mut() {
        pose.height_m.cov = 0.01;
        pose.yaw_deg = Estimate {
            value: yaw,
            cov,
            source,
        };
    }
    state
}

#[test]
fn a_rough_reach_leaves_the_hatch_out() {
    let measured = Source::Auto(Method::SharedFeatures);
    let rough = || {
        let mut state = with_heading(90.0, 4.0, measured);
        state.sitemap.site.as_mut().expect("a built map").scale.cov = 1.0;
        state
    };
    assert!(hatched(with_heading(90.0, 4.0, measured)) > 3);
    assert_eq!(drawn(rough()).len(), 1, "still drawn");
    assert_eq!(hatched(rough()), 0);
}

#[test]
fn a_guessed_heading_leaves_the_hatch_out_whatever_the_compass_says() {
    // 120 degrees with 2 degrees of sigma is Good by relative sigma; the map only guessed it.
    let guess = Source::Auto(Method::Transit);
    let state = with_heading(120.0, 4.0, guess);
    assert_eq!(drawn(state.clone()).len(), 1, "still drawn");
    assert_eq!(hatched(state), 0);
}

#[test]
fn a_measured_heading_near_north_keeps_the_hatch() {
    // 2 degrees with 2 degrees of sigma is Low by relative sigma; the camera was measured.
    for source in [Source::Auto(Method::SharedFeatures), Source::OwnerSet] {
        assert!(hatched(with_heading(2.0, 4.0, source)) > 3, "{source:?}");
    }
}

#[test]
fn a_default_heading_keeps_the_wedge_level_hatch() {
    // The default is not a transit guess, so the certain turning range remains useful.
    assert!(hatched(with_heading(2.0, 4.0, Source::Default)) > 3);
}

#[test]
fn a_default_heading_of_a_camera_other_than_the_origin_leaves_the_hatch_out() {
    // Only the origin camera defines the map's axes; any other default heading is a guess.
    let not_origin = |source: Source| {
        let mut state = with_heading(2.0, 4.0, source);
        let site = state.sitemap.site.as_mut().expect("a built map");
        assert_eq!(site.origin.camera, key(0), "Gate starts as the origin");
        site.origin.camera = key(1);
        state
    };
    assert!(
        hatched(not_origin(Source::OwnerSet)) > 3,
        "the same camera with a known heading keeps its hatch"
    );
    let state = not_origin(Source::Default);
    assert_eq!(drawn(state.clone()).len(), 1, "still drawn");
    assert_eq!(hatched(state), 0);
}

#[test]
fn a_camera_still_to_be_placed_has_no_wedge() {
    let mut state = crate::ui::sitemap_view::tests::state_with_unlinked_map(3);
    turns(&mut state, 1);
    let site = state.sitemap.site.as_mut().expect("a built map");
    let range = PanReach::from_scan(-60.0, 30.0, 1.0, false).expect("a range");
    site.reach.insert(key(1), range);
    assert_eq!(drawn(state).len(), 0);
}

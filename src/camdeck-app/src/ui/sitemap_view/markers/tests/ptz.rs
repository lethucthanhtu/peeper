//! A camera that can turn (PTZ) on the flat map: the larger box it takes, the dashed ring in the
//! colour of its side, the word a screen reader hears and which devices make a camera PTZ.
//! Synthetic fixture only.

use std::collections::BTreeSet;

use eframe::egui::accesskit::Role;
use eframe::egui::{Color32, Pos2, Shape};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::DeviceId;
use camdeck_geo::{Method, Source};
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::Mount;

use super::{camera_at, rig};
use crate::i18n::{self, Lang};
use crate::names::VendorInfo;
use crate::sitemap::{SitemapMsg, key_of, update};
use crate::state::{AppState, CameraView};
use crate::ui::sitemap_view::markers::{glyph, ptz_keys};
use crate::ui::sitemap_view::tests::iso::spatial_map;
use crate::ui::sitemap_view::tests::{dev, key, turns};
use crate::ui::sitemap_view::{canvas, mark};
use crate::ui::theme;

/// The fixture with the cameras in `turning` able to turn, Gate (0) inside and Yard (1) outside.
fn mounted(turning: &[usize]) -> AppState {
    let mut state = spatial_map();
    for (camera, mount) in [(key(0), Mount::Indoor), (key(1), Mount::Outdoor)] {
        update(&mut state, SitemapMsg::SetMountFact { camera, mount });
    }
    for &n in turning {
        turns(&mut state, n);
    }
    state
}

/// The fixture with every heading a guess, so each camera shows its dashed arrow.
fn guessing(mut state: AppState) -> AppState {
    if let Some(site) = state.sitemap.site.as_mut() {
        for pose in site.cameras.values_mut() {
            pose.yaw_deg.source = Source::Auto(Method::Transit);
        }
    }
    state
}

/// The two ends of every straight piece painted in `colour`.
fn pieces(h: &Harness<'_>, colour: Color32) -> Vec<[Pos2; 2]> {
    let shapes = h.output().shapes.iter();
    let found = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::LineSegment { points, stroke } if stroke.color == colour => Some(*points),
        _ => None,
    });
    found.collect()
}

/// The colours of the dashes lying on the ring round camera `name`.
fn ring_colours(h: &Harness<'_>, name: &str) -> Vec<Color32> {
    let centre = camera_at(h, name);
    let on_ring = |p: Pos2| ((p - centre).length() - glyph::DASHED_R).abs() < 0.1;
    let shapes = h.output().shapes.iter();
    let found = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::LineSegment { points, stroke } if points.iter().all(|p| on_ring(*p)) => {
            Some(stroke.color)
        }
        _ => None,
    });
    found.collect()
}

/// How far from camera `name` its dashed arrow starts.
fn arrow_start(h: &Harness<'_>, name: &str) -> f32 {
    let centre = camera_at(h, name);
    let colour = canvas::camera_colour(true).gamma_multiply(mark::GUESS_ALPHA);
    let ends = pieces(h, colour).into_iter().flatten();
    let near = ends.map(|p| (p - centre).length()).filter(|d| *d < 40.0);
    let start = near.fold(f32::MAX, f32::min);
    assert!(start < 40.0, "an arrow at {name}");
    start
}

/// How far below camera `name` the text of its name pill starts.
fn name_drop(h: &Harness<'_>, name: &str) -> f32 {
    let centre = camera_at(h, name);
    let shapes = h.output().shapes.iter();
    let drops = shapes.filter_map(|clipped| match &clipped.shape {
        Shape::Text(text) if text.galley.text() == name => {
            let middle = text.pos.x + text.galley.size().x * 0.5;
            let under = (middle - centre.x).abs() < 1.0 && text.pos.y > centre.y;
            under.then_some(text.pos.y - centre.y)
        }
        _ => None,
    });
    let drop = drops.fold(f32::MAX, f32::min);
    assert!(drop < f32::MAX, "a name pill under {name}");
    drop
}

/// How many times the screen-reader name of camera `name` says PTZ.
fn said_ptz(h: &Harness<'_>, name: &str) -> usize {
    let button = h
        .query_all_by_label_contains(name)
        .find(|n| n.accesskit_node().role() == Role::Button)
        .expect("a camera button");
    button
        .accesskit_node()
        .label()
        .unwrap_or_default()
        .matches("PTZ")
        .count()
}

/// The room a PTZ box takes over a fixed camera's box, each side: (35.5 - 24) / 2.
const EXTRA_PX: f32 = 5.75;

#[test]
fn the_name_pill_of_a_ptz_camera_keeps_clear_of_its_larger_box() {
    let fixed = rig(mounted(&[]));
    let ptz = rig(mounted(&[0]));
    let (before, after) = (name_drop(&fixed, "Gate"), name_drop(&ptz, "Gate"));
    assert!(
        (after - before - EXTRA_PX).abs() < 0.1,
        "{after} vs {before}"
    );
    assert!(after > glyph::DASHED_R + 0.75, "{after} is inside the box");
    let (yard_before, yard_after) = (name_drop(&fixed, "Yard"), name_drop(&ptz, "Yard"));
    assert!((yard_after - yard_before).abs() < 0.01, "a fixed camera");
}

#[test]
fn the_heading_arrow_of_a_ptz_camera_starts_outside_its_larger_box() {
    let fixed = rig(guessing(mounted(&[])));
    let ptz = rig(guessing(mounted(&[0])));
    let (before, after) = (arrow_start(&fixed, "Gate"), arrow_start(&ptz, "Gate"));
    assert!(
        (after - before - EXTRA_PX).abs() < 0.1,
        "{after} vs {before}"
    );
    assert!(after > glyph::DASHED_R + 0.75, "{after} is inside the box");
    let (yard_before, yard_after) = (arrow_start(&fixed, "Yard"), arrow_start(&ptz, "Yard"));
    assert!((yard_after - yard_before).abs() < 0.01, "a fixed camera");
}

#[test]
fn the_dashed_ring_has_the_colour_of_its_camera_and_a_fixed_camera_has_none() {
    let p = theme::palette();
    for (turning, name, colour, other) in [
        (0, "Gate", p.success, "Yard"),
        (1, "Yard", p.accent, "Gate"),
    ] {
        let h = rig(mounted(&[turning]));
        let ring = ring_colours(&h, name);
        assert!(!ring.is_empty(), "a ring round {name}");
        assert!(ring.iter().all(|c| *c == colour), "{name}: {ring:?}");
        assert!(ring_colours(&h, other).is_empty(), "{other} cannot turn");
    }
}

#[test]
fn a_ptz_camera_is_said_to_be_ptz_once_and_a_fixed_one_never() {
    for lang in [Lang::En, Lang::Vi] {
        i18n::set_lang(lang);
        let h = rig(mounted(&[0]));
        let (gate, yard) = (said_ptz(&h, "Gate"), said_ptz(&h, "Yard"));
        i18n::set_lang(Lang::En);
        assert_eq!(gate, 1, "{lang:?}: the camera that turns");
        assert_eq!(yard, 0, "{lang:?}: the fixed camera");
    }
}

#[test]
fn each_way_to_turn_makes_a_camera_ptz_and_a_preset_name_alone_does_not() {
    let ways: [fn(&mut PtzCaps); 5] = [
        |c| c.continuous = true,
        |c| c.presets = true,
        |c| c.absolute = true,
        |c| c.relative = true,
        |c| c.tap_to_point = true,
    ];
    for (i, way) in ways.into_iter().enumerate() {
        let mut caps = PtzCaps::default();
        way(&mut caps);
        let mut state = spatial_map();
        state.sitemap.ptz_caps.insert(dev(0), caps);
        assert_eq!(ptz_keys(&state), BTreeSet::from([key(0)]), "way {i}");
    }
    let mut state = spatial_map();
    let names_only = PtzCaps {
        preset_names: true,
        ..PtzCaps::default()
    };
    state.sitemap.ptz_caps.insert(dev(0), names_only);
    state.sitemap.ptz_caps.insert(dev(1), PtzCaps::default());
    assert!(ptz_keys(&state).is_empty());
}

#[test]
fn twins_and_channels_of_one_recorder_are_told_apart_by_what_each_can_do() {
    let mut state = spatial_map();
    let cloud = DeviceId::bridge("ezviz", "CLOUD1");
    let ch1 = DeviceId::bridge("nvr", "REC1-CH1");
    let ch2 = DeviceId::bridge("nvr", "REC1-CH2");
    let model = state.cameras[0].clone();
    for id in [&cloud, &ch1, &ch2] {
        let id = id.clone();
        state.cameras.push(CameraView {
            id,
            ..model.clone()
        });
    }
    // Gate and the cloud device share a serial: one camera under one key.
    for (id, serial) in [
        (dev(0), "CS-H8c-R100-AB12CD34"),
        (cloud.clone(), "ab12cd34"),
    ] {
        let info = VendorInfo {
            serial: Some(serial.to_owned()),
            ..VendorInfo::default()
        };
        state.names.insert(id, info);
    }
    let caps = |presets, relative, preset_names| PtzCaps {
        presets,
        relative,
        preset_names,
        ..PtzCaps::default()
    };
    let ptz = &mut state.sitemap.ptz_caps;
    ptz.insert(cloud.clone(), caps(true, false, false));
    ptz.insert(dev(1), caps(false, false, true));
    ptz.insert(ch1.clone(), caps(false, false, false));
    ptz.insert(ch2.clone(), caps(false, true, false));
    assert_eq!(key_of(&state, &cloud), key(0), "the twins are one camera");
    let turning: BTreeSet<CameraKey> = [&cloud, &ch2].map(|id| key_of(&state, id)).into();
    assert_eq!(turning.len(), 2);
    assert_eq!(ptz_keys(&state), turning);
}

//! The two ways the demo map can be unsure: cameras that stand on the map with a rough height and
//! field of view, and cameras no measurement links to the others. Both are what the solver hands
//! over; every badge is worked out by the app.

use camdeck_core::caps::PtzCaps;
use camdeck_geo::{Estimate, Source};
use camdeck_sitemap::model::SiteFile;

use super::demo::{GARDEN, SIDE};
use super::fixture::views_of;
use crate::ui::sitemap_view::badge;

/// The variance of the scale the solver gives when the cameras saw too little in common.
const SCALE_VAR: f32 = 0.25;
/// The error of a value the solver could hardly measure, as a share of it: Low.
const SIGMA: f32 = 0.6;

/// A rough scale, and rough heights and fields of view for the Side and Garden cameras. All seven
/// stay on the map.
pub(super) fn rough(site: &mut SiteFile) {
    site.scale.cov = SCALE_VAR;
    let vague = |e: &mut Estimate<f32>| e.cov = (e.value * SIGMA).powi(2);
    for n in [SIDE, GARDEN] {
        for (_, pose) in views_of(site, n) {
            vague(&mut pose.height_m);
            vague(&mut pose.hfov_deg);
        }
    }
}

/// A rough scale, and nothing that links the Side and Garden cameras to the others.
pub(super) fn unlinked(site: &mut SiteFile) {
    site.scale.cov = SCALE_VAR;
    for n in [SIDE, GARDEN] {
        for (_, pose) in views_of(site, n) {
            pose.xy.source = Source::Default;
        }
    }
}

/// What the two demo cameras that can turn say about themselves: the harness never opens a
/// camera, so nothing turns them.
pub(super) fn turning() -> PtzCaps {
    PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    }
}

#[test]
fn a_rough_map_keeps_every_camera_and_an_unlinked_one_loses_two_to_the_tray() {
    use super::fixture::shot;
    use super::frames::Scene;
    for (scene, expected) in [(Scene::LowConfidence, 7), (Scene::LowConfidenceTray, 5)] {
        let state = shot(scene, crate::i18n::Lang::En).state;
        let site = state.sitemap.site.as_ref().expect("a map");
        let placed = site.cameras.iter();
        let placed = placed.filter(|(v, pose)| badge::linked(site, &v.camera, pose));
        assert_eq!(placed.count(), expected, "{scene:?}");
    }
}

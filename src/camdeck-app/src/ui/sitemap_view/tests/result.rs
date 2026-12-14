//! How the last build ended, under the confidence line: the counts, the hint for a camera
//! that gave no picture, and "Try again in daylight". Synthetic cameras only.

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use camdeck_sitemap::build::Frames;

use super::{effects, empty_site, key, rig, sent, state_with};
use crate::sitemap::{CameraAnalysis, SitemapEffect, SitemapMsg, build_all};
use crate::state::AppState;

/// A built map of three cameras: one placed, one at night, one that gave no picture.
fn mixed() -> AppState {
    let mut state = state_with(3);
    effects(&mut state, SitemapMsg::StartBuild);
    for (i, frames) in [Frames::Day, Frames::Night, Frames::Unavailable]
        .into_iter()
        .enumerate()
    {
        effects(
            &mut state,
            SitemapMsg::Grabbed {
                cam: key(i),
                frames,
            },
        );
    }
    let analysis = Some(Box::new(CameraAnalysis::unmeasured(key(0))));
    let solve = effects(
        &mut state,
        SitemapMsg::Analysed {
            cam: key(0),
            analysis,
        },
    );
    let Some(SitemapEffect::Solve { analyses, cams, .. }) = solve.into_iter().next() else {
        panic!("the solver was not asked");
    };
    let site = build_all(&cams, &analyses, None, 1, false).expect("a site");
    effects(&mut state, SitemapMsg::Solved(Box::new(site)));
    state
}

#[test]
fn the_map_says_how_each_camera_ended() {
    let rig = rig(mixed(), empty_site());
    rig.harness
        .get_by_label("Placed 1 of 3 cameras. 1 had night pictures, 1 gave no picture.");
    rig.harness.get_by_label(
        "A camera that gave no picture may need to be opened once in Peeper first. Open it, then build again.",
    );
}

#[test]
fn night_pictures_offer_to_try_again_in_daylight() {
    let mut rig = rig(mixed(), empty_site());
    rig.harness
        .get_by_role_and_label(Role::Button, "Try again in daylight")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Try again in daylight")
        .click();
    rig.harness.run();
    let sent = sent(&rig);
    assert!(
        sent.iter().any(|m| m.contains("RetryInDaylight")),
        "{sent:?}"
    );
}

#[test]
fn a_waiting_map_says_when_and_can_be_called_off() {
    let mut state = mixed();
    effects(&mut state, SitemapMsg::RetryInDaylight);
    let mut rig = rig(state, empty_site());
    rig.harness
        .get_by_label("The map will build again at 10:00.");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Try again in daylight")
            .is_none()
    );
    rig.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .scroll_to_me();
    rig.harness.run();
    rig.harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    rig.harness.run();
    assert!(sent(&rig).iter().any(|m| m.contains("CancelRetry")));
}

#[test]
fn a_full_build_offers_no_retry() {
    let rig = rig(super::state_with_map(2), empty_site());
    rig.harness.get_by_label("Placed 2 of 2 cameras.");
    assert!(
        rig.harness
            .query_by_role_and_label(Role::Button, "Try again in daylight")
            .is_none()
    );
}

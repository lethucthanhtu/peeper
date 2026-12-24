//! The legend under the 2D map: one entry per mark the canvas draws right now, and nothing
//! else, in both languages. Synthetic cameras only.

use std::time::Instant;

use camdeck_geo::Source;
use camdeck_sitemap::model::Mount;
use camdeck_sitemap::pose::PoseState;
use egui_kittest::kittest::Queryable;

use super::iso::spatial_map;
use super::{blind_spot, empty_site, key, rig, state_with_map, swept};
use crate::i18n::map::iso::{self, Word};
use crate::i18n::map::map2d_canvas as say;
use crate::i18n::map::map2d_sweep;
use crate::i18n::{self, Lang};
use crate::sitemap::{SitemapMsg, update};
use crate::state::AppState;

/// Asserts that the map of `state` lists exactly `words`, in order, in both languages.
fn lists(state: impl Fn() -> AppState, words: impl Fn(Lang) -> Vec<&'static str>) {
    for lang in [Lang::En, Lang::Vi] {
        // Making a state sets the app's language, so choose it after.
        let state = state();
        i18n::set_lang(lang);
        let rig = rig(state, empty_site());
        let name = format!("{}: {}.", say::legend_in(lang), words(lang).join(", "));
        rig.harness.get_by_label(&name);
    }
    i18n::set_lang(Lang::En);
}

/// A map whose scale and heights are measured well, so every reach is sure. Nothing says whether
/// its cameras are inside or outside.
fn sure() -> AppState {
    let mut state = state_with_map(2);
    let site = state.sitemap.site.as_mut().expect("a built map");
    site.scale.cov = 0.0025;
    site.blind_spots.clear();
    for pose in site.cameras.values_mut() {
        pose.height_m.cov = 0.01;
        pose.yaw_deg.source = Source::OwnerSet;
    }
    state
}

/// The map of `state` with a scale too rough to be sure of any reach.
fn rough(mut state: AppState) -> AppState {
    state.sitemap.site.as_mut().expect("a built map").scale.cov = 1.0;
    state
}

/// Every camera moved and nothing says where it looks now.
fn moved() -> AppState {
    let mut state = sure();
    let views: Vec<_> = state
        .sitemap
        .site
        .iter()
        .flat_map(|s| s.cameras.keys().cloned())
        .collect();
    for view in views {
        let settling = PoseState::Settling {
            since: Instant::now(),
            expect: None,
        };
        state.sitemap.poses.insert(view, settling);
    }
    state
}

#[test]
fn whole_cones_and_cameras_of_no_known_side_are_the_only_entries() {
    lists(sure, |lang| {
        vec![say::field_of_view_in(lang), say::side_unknown_in(lang)]
    });
}

#[test]
fn a_map_with_no_whole_cone_does_not_list_one() {
    lists(
        || rough(sure()),
        |lang| vec![say::side_unknown_in(lang), say::unsure_reach_in(lang)],
    );
}

#[test]
fn a_map_of_cameras_with_no_known_direction_lists_only_that() {
    lists(moved, |lang| vec![say::direction_unknown_in(lang)]);
}

#[test]
fn a_dashed_cone_of_no_known_direction_is_an_unsure_reach_too() {
    lists(
        || rough(moved()),
        |lang| vec![say::unsure_reach_in(lang), say::direction_unknown_in(lang)],
    );
}

#[test]
fn a_drawn_blind_spot_has_its_entry() {
    let spotted = || {
        let mut state = sure();
        let site = state.sitemap.site.as_mut().expect("a built map");
        site.blind_spots.push(blind_spot(Some("Back lot")));
        state
    };
    lists(spotted, |lang| {
        vec![
            say::field_of_view_in(lang),
            say::side_unknown_in(lang),
            say::drawn_spot_in(lang),
        ]
    });
}

#[test]
fn inside_and_outside_cameras_each_have_their_entry() {
    let sides = || {
        let mut state = spatial_map();
        update(
            &mut state,
            SitemapMsg::SetMountFact {
                camera: key(1),
                mount: Mount::Outdoor,
            },
        );
        let site = state.sitemap.site.as_mut().expect("a built map");
        site.scale.cov = 0.0025;
        site.blind_spots.clear();
        for pose in site.cameras.values_mut() {
            pose.height_m.cov = 0.01;
        }
        state
    };
    lists(sides, |lang| {
        vec![
            say::field_of_view_in(lang),
            iso::t_in(lang, Word::Inside),
            iso::t_in(lang, Word::Outside),
        ]
    });
}

#[test]
fn a_turning_range_has_an_entry_only_while_it_is_drawn() {
    lists(
        || swept(sure(), 0, 1.0),
        |lang| {
            vec![
                say::field_of_view_in(lang),
                map2d_sweep::sweep_range_in(lang),
                say::side_unknown_in(lang),
            ]
        },
    );
    lists(
        || swept(sure(), 0, 0.3),
        |lang| vec![say::field_of_view_in(lang), say::side_unknown_in(lang)],
    );
}

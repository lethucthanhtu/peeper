//! Which cameras the map follows by their picture at all.

use camdeck_core::caps::PtzCaps;
use camdeck_core::traits::PtzPosition;
use camdeck_sitemap::{View, ViewKey};

use super::*;

/// What the Map asks for when it opens after `change`.
fn opened_after(change: impl FnOnce(&mut AppState)) -> Vec<Effect> {
    let mut map = closed(&[confirmed()]);
    change(&mut map.st);
    let caps = map.st.sitemap.ptz_caps.clone().into_iter().collect();
    map.send(0, SitemapMsg::MapShown(caps))
}

/// No timer, no stream, no helper.
fn assert_not_followed(fx: &[Effect], why: &str) {
    let live = fx.iter().any(|e| {
        matches!(
            e,
            Effect::Sitemap(SitemapEffect::LocateLive { .. } | SitemapEffect::WakeLive { .. })
        )
    });
    assert!(!live, "{why}: {fx:?}");
}

fn with_caps(st: &mut AppState, caps: PtzCaps) {
    st.sitemap.ptz_caps.insert(dev(0), caps);
}

#[test]
fn a_turning_camera_without_a_position_report_is_followed() {
    assert!(look_of(&opened_after(|_| ())).is_some());
}

#[test]
fn a_camera_with_a_position_report_is_never_matched() {
    let absolute = opened_after(|st| {
        let caps = PtzCaps {
            absolute: true,
            ..turning()
        };
        with_caps(st, caps);
    });
    assert_not_followed(&absolute, "it can be sent to a position");

    let observed = opened_after(|st| {
        st.ptz_observing.insert(dev(0));
    });
    assert_not_followed(&observed, "its position is being read");

    let presets = opened_after(|st| {
        let all = st.presets.get_mut(&dev(0)).expect("presets");
        all[1].position = Some(PtzPosition {
            pan: 0.1,
            tilt: 0.0,
            zoom: None,
        });
    });
    assert_not_followed(&presets, "a preset has a position");

    let panned = opened_after(|st| {
        update(st, SitemapMsg::Panned(dev(0), 0.1));
    });
    assert_not_followed(&panned, "a pan was read");
}

#[test]
fn a_position_report_ends_the_job_and_the_fix() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(40.0));
    let look = map.wake(61).expect("a look");
    map.send(62, SitemapMsg::Panned(dev(0), 0.1));
    assert!(look.stop.is_set());
    map.answer(63, &look, fix(40.0));
    assert_eq!(map.drawn_turn(63), Some(0.0), "the pan says so");
}

#[test]
fn a_camera_that_becomes_readable_loses_its_job() {
    let (mut map, look) = one();
    map.st.ptz_observing.insert(dev(0));
    map.wake(5);
    assert!(look.stop.is_set());
}

#[test]
fn a_camera_that_cannot_turn_is_not_followed() {
    assert_not_followed(
        &opened_after(|st| with_caps(st, PtzCaps::default())),
        "fixed",
    );
}

#[test]
fn a_camera_without_a_home_view_on_the_map_is_not_followed() {
    let no_map = opened_after(|st| st.sitemap.site = None);
    assert_not_followed(&no_map, "no map");
    let elsewhere = opened_after(|st| {
        let site = st.sitemap.site.as_mut().expect("a map");
        site.cameras.clear();
    });
    assert_not_followed(&elsewhere, "not on the map");
}

#[test]
fn a_removed_camera_is_forgotten() {
    let (mut map, look) = one();
    crate::sitemap::forget(&mut map.st, &dev(0));
    assert!(look.stop.is_set());
}

#[test]
fn a_camera_that_starts_to_report_its_position_is_drawn_by_that_again() {
    let mut map = closed(&[confirmed()]);
    let before = map.facing(0, 0);
    let look = map.show(0).expect("a look");
    map.answer(1, &look, fix(5.0));
    let caps = PtzCaps {
        absolute: true,
        ..turning()
    };
    with_caps(&mut map.st, caps);
    map.wake(5);
    assert_eq!(map.facing(6, 0), before);
    assert_eq!(map.facing(500, 0), before, "no old match hides it");
}

#[test]
fn a_camera_taken_off_the_map_loses_its_job() {
    let (mut map, look) = one();
    map.st.sitemap.site.as_mut().expect("a map").cameras.clear();
    map.wake(5);
    assert!(look.stop.is_set());
}

#[test]
fn a_pan_replaces_the_fix_of_a_camera_whose_abilities_are_not_known() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(40.0));
    map.st.sitemap.ptz_caps.clear();
    map.send(2, SitemapMsg::Panned(dev(0), 0.1));
    assert_eq!(map.drawn_turn(2), Some(0.0), "the pan says so");
}

#[test]
fn a_fix_does_not_turn_a_camera_drawn_from_another_view() {
    let seen_from_a_preset = |map: &mut Open| {
        let home = known_view(&map.st, 0);
        let preset = ViewKey {
            view: View::Preset(2),
            ..home.clone()
        };
        let site = map.st.sitemap.site.as_mut().expect("a map");
        let pose = site.cameras.remove(&home).expect("a home view");
        site.cameras.insert(preset.clone(), pose);
        facings_at(&map.st.sitemap, map.tick(2))[&preset]
    };
    let (mut map, look) = one();
    map.answer(1, &look, fix(40.0));
    assert_eq!(map.drawn_turn(2), Some(40.0));
    let with_fix = seen_from_a_preset(&mut map);
    let without = seen_from_a_preset(&mut closed(&[confirmed()]));
    assert_eq!(with_fix, without);
}

#[test]
fn a_camera_that_only_turns_or_only_recalls_presets_is_followed() {
    let none = PtzCaps {
        continuous: false,
        presets: false,
        ..turning()
    };
    let continuous = PtzCaps {
        continuous: true,
        ..none
    };
    let presets = PtzCaps {
        presets: true,
        ..none
    };
    for (caps, followed) in [(continuous, true), (presets, true), (none, false)] {
        let fx = opened_after(|st| with_caps(st, caps));
        assert_eq!(look_of(&fx).is_some(), followed, "{caps:?}");
    }
}

#[test]
fn a_wake_up_from_before_the_last_camera_left_is_ignored() {
    let (mut map, look) = one();
    let old = map.wake.expect("a wake-up is under way");
    map.answer(1, &look, Found::Never);
    // A new scan brings the camera back while the old wake-up is still on its way.
    map.scanned(2);
    let look = map.show(13).expect("a look at the new scan");
    let new = map.wake.expect("a wake-up is under way");
    assert_ne!(new, old, "a new wake-up was asked for");
    map.answer(14, &look, fix(5.0));
    let stale = map.send(70, SitemapMsg::LiveWake(old));
    assert!(
        !stale
            .iter()
            .any(|e| matches!(e, Effect::Sitemap(SitemapEffect::WakeLive { .. })))
    );
}

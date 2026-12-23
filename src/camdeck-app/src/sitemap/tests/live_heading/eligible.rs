//! Which cameras the map follows by their picture at all.

use camdeck_core::caps::PtzCaps;
use camdeck_core::traits::PtzPosition;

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

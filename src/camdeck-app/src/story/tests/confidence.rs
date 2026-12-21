//! How far a camera pair is learned, driven through the real hub and engine: people walk from the
//! Gate camera to the Yard camera, one walk-through after another, and the words the Map and the
//! story card show are read off the site (M2D-09). Synthetic cameras and frames only.

use super::*;
use crate::story::site::{Learned, Site};
use crate::ui::story_card::text;

/// One tick of both cameras at 4 fps, as the app feeds them: `a` and `b` are what each one sees.
fn tick(hub: &mut Hub, state: &AppState, ids: &[DeviceId; 2], seen: [&[Detection]; 2], t: Instant) {
    hub.feed(state, &ids[0], feed_of(seen[0]), t);
    hub.feed(state, &ids[1], feed_of(seen[1]), t);
}

/// `n` ticks in which `who` walks across the camera `at` (0 or 1) and the other sees nothing,
/// or in which nobody is seen at all. Returns the time after them.
fn ticks(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 2],
    at: Option<usize>,
    n: u8,
    t0: Instant,
) -> Instant {
    let mut t = t0;
    for i in 0..n {
        let person = [person_at(0.1 * f32::from(i % 8))];
        let mut seen: [&[Detection]; 2] = [&[], &[]];
        if let Some(cam) = at {
            seen[cam] = &person;
        }
        tick(hub, state, ids, seen, t);
        t += FAST;
    }
    t
}

/// One person leaves `gate` and shows up at `yard` about eight seconds later, with the cameras
/// running the whole time. Returns the time after a quiet stretch that closes the walk-through.
fn transit(hub: &mut Hub, state: &AppState, ids: &[DeviceId; 2], t0: Instant) -> Instant {
    let t = ticks(hub, state, ids, Some(0), 8, t0);
    let t = ticks(hub, state, ids, None, 32, t);
    let t = ticks(hub, state, ids, Some(1), 8, t);
    ticks(hub, state, ids, None, 160, t)
}

fn world() -> (AppState, [DeviceId; 2]) {
    let ids = [DeviceId::lan("gate"), DeviceId::lan("yard")];
    (state_with(&ids, vehicles_only()), ids)
}

fn site_of(hub: &Hub, state: &AppState) -> Site {
    hub.site(|key| crate::story::site::camera_name(state, key))
}

/// Walk-throughs `1..=n` in a fresh hub, and the site as the Map and the story card read it.
fn learned_after(n: u32) -> Site {
    let (state, ids) = world();
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for _ in 0..n {
        t = transit(&mut hub, &state, &ids, t);
    }
    site_of(&hub, &state)
}

#[test]
fn nineteen_walk_throughs_read_learning_19_of_20() {
    let _turn = serial();
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let site = learned_after(19);
    assert_eq!(
        site.links.iter().map(|l| l.learned).collect::<Vec<_>>(),
        [Learned::Learning { k: 19, n: 20 }]
    );
    let lines = text::graph_lines(&site);
    assert_eq!(lines.len(), 1, "one pair, one line: {lines:?}");
    assert!(
        lines[0].contains("Learning (19 of 20 walk-throughs)"),
        "got {:?}",
        lines[0]
    );
}

#[test]
fn twenty_walk_throughs_stop_counting_and_read_linked() {
    let _turn = serial();
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let site = learned_after(20);
    assert_eq!(
        site.links.iter().map(|l| l.learned).collect::<Vec<_>>(),
        [Learned::Linked]
    );
    let lines = text::graph_lines(&site);
    assert_eq!(lines.len(), 1, "one pair, one line: {lines:?}");
    assert!(lines[0].contains("linked"), "got {:?}", lines[0]);
    assert!(!lines[0].contains("Learning"), "got {:?}", lines[0]);
}

#[test]
fn the_count_grows_one_walk_through_at_a_time() {
    let _turn = serial();
    crate::i18n::set_lang(crate::i18n::Lang::En);
    let (state, ids) = world();
    let mut hub = Hub::default();
    let mut t = Instant::now();
    for want in 1..=19 {
        t = transit(&mut hub, &state, &ids, t);
        let links = site_of(&hub, &state).links;
        let got: Vec<_> = links.iter().map(|l| l.learned).collect();
        assert_eq!(got, [Learned::Learning { k: want, n: 20 }]);
    }
}

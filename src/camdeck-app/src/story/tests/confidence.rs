//! How far a camera pair is learned, driven through the real hub and engine: people walk from the
//! Gate camera to the Yard camera, one walk-through after another, and the words the Map and the
//! story card show are read off the site (M2D-09). Synthetic cameras and frames only.

use super::*;
use crate::story::site::{Learned, Site};
use crate::ui::story_card::text;

/// One tick of both cameras at 4 fps, as the app feeds them: `a` and `b` are what each one sees.
pub(super) fn tick(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 2],
    seen: [&[Detection]; 2],
    t: Instant,
) {
    hub.feed(state, &ids[0], feed_of(seen[0]), t);
    hub.feed(state, &ids[1], feed_of(seen[1]), t);
}

/// `n` ticks in which `who` walks across the camera `at` (0 or 1) and the other sees nothing,
/// or in which nobody is seen at all. Returns the time after them.
pub(super) fn ticks(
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
pub(super) fn transit(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 2],
    t0: Instant,
) -> Instant {
    let t = ticks(hub, state, ids, Some(0), 8, t0);
    let t = ticks(hub, state, ids, None, 32, t);
    let t = ticks(hub, state, ids, Some(1), 8, t);
    ticks(hub, state, ids, None, 160, t)
}

pub(super) fn world() -> (AppState, [DeviceId; 2]) {
    let ids = [DeviceId::lan("gate"), DeviceId::lan("yard")];
    (state_with(&ids, vehicles_only()), ids)
}

pub(super) fn world_three() -> (AppState, [DeviceId; 3]) {
    let ids = [
        DeviceId::lan("gate"),
        DeviceId::lan("yard"),
        DeviceId::lan("side"),
    ];
    (state_with(&ids, vehicles_only()), ids)
}

pub(super) fn world_five() -> (AppState, [DeviceId; 5]) {
    let ids = [
        DeviceId::lan("gate"),
        DeviceId::lan("yard"),
        DeviceId::lan("side"),
        DeviceId::lan("back"),
        DeviceId::lan("porch"),
    ];
    (state_with(&ids, vehicles_only()), ids)
}

fn tick_three(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 3],
    at: Option<usize>,
    person: Option<&Detection>,
    t: Instant,
) {
    for (index, id) in ids.iter().enumerate() {
        let seen = if at == Some(index) {
            person.copied().into_iter().collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        hub.feed(state, id, feed_of(&seen), t);
    }
}

pub(super) fn ticks_three(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 3],
    at: Option<usize>,
    n: u8,
    t0: Instant,
) -> Instant {
    let mut t = t0;
    for i in 0..n {
        let person = person_at(0.1 * f32::from(i % 8));
        tick_three(hub, state, ids, at, at.map(|_| &person), t);
        t += FAST;
    }
    t
}

pub(super) fn transit_three(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 3],
    target: usize,
    t0: Instant,
) -> Instant {
    let t = ticks_three(hub, state, ids, Some(0), 8, t0);
    let t = ticks_three(hub, state, ids, None, 32, t);
    let t = ticks_three(hub, state, ids, Some(target), 8, t);
    ticks_three(hub, state, ids, None, 160, t)
}

fn tick_five(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 5],
    at: Option<usize>,
    x: f32,
    t: Instant,
) {
    let person = person_at(x);
    for (index, id) in ids.iter().enumerate() {
        let seen = if at == Some(index) {
            vec![person]
        } else {
            Vec::new()
        };
        hub.feed(state, id, feed_of(&seen), t);
    }
}

pub(super) fn ticks_five(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 5],
    at: Option<usize>,
    n: u8,
    t0: Instant,
) -> Instant {
    let mut t = t0;
    for i in 0..n {
        tick_five(hub, state, ids, at, 0.1 * f32::from(i), t);
        t += FAST;
    }
    t
}

pub(super) fn transit_five(
    hub: &mut Hub,
    state: &AppState,
    ids: &[DeviceId; 5],
    target: usize,
    t0: Instant,
) -> Instant {
    let mut t = t0;
    for i in 0..8u8 {
        tick_five(hub, state, ids, Some(0), 0.1 * f32::from(i), t);
        t += FAST;
    }
    for _ in 0..32 {
        tick_five(hub, state, ids, None, 0.0, t);
        t += FAST;
    }
    for i in 0..8u8 {
        tick_five(hub, state, ids, Some(target), 0.1 * f32::from(i), t);
        t += FAST;
    }
    for _ in 0..160 {
        tick_five(hub, state, ids, None, 0.0, t);
        t += FAST;
    }
    t
}

fn site_of(hub: &Hub, state: &AppState) -> Site {
    hub.site(|key| crate::story::site::camera_name(state, key))
}

pub(super) fn place_three(state: &mut AppState, ids: &[DeviceId; 3]) {
    use camdeck_sitemap::pose::{CameraPose, PoseState};

    for (index, id) in ids.iter().enumerate() {
        let camera = key_of(state, id);
        let value = index as f32 * 10.0;
        let estimate = |value: f32| camdeck_geo::Estimate {
            value,
            cov: (value.abs() * 0.05).powi(2),
            source: camdeck_geo::Source::OwnerSet,
        };
        let pose = CameraPose {
            xy: camdeck_geo::Estimate {
                value: [value, 0.0],
                cov: [[0.0; 2]; 2],
                source: camdeck_geo::Source::OwnerSet,
            },
            height_m: estimate(3.0),
            yaw_deg: estimate(10.0),
            tilt_deg: estimate(45.0),
            hfov_deg: estimate(90.0),
            distortion: [0.0, 0.0],
            reach_set_m: None,
        };
        state.sitemap.poses.insert(
            camdeck_sitemap::ViewKey {
                camera,
                view: camdeck_sitemap::View::Home,
            },
            PoseState::Known {
                view: camdeck_sitemap::View::Home,
                pose,
            },
        );
    }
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

#[test]
fn switching_prediction_off_hides_paths_but_keeps_learning_transits() {
    let _turn = serial();
    let (mut state, ids) = world();
    state.settings.map.prediction = false;
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = transit(&mut hub, &state, &ids, now);
    }
    assert!(matches!(
        hub.prediction(&state, now, |_| true),
        crate::story::PredictionState::Off
    ));
    let count = |hub: &Hub| {
        hub.engine()
            .transit()
            .stats()
            .iter()
            .map(|stats| stats.count)
            .sum::<u32>()
    };
    let before = count(&hub);
    assert!(before >= 20, "learned transits are retained while hidden");

    transit(&mut hub, &state, &ids, now);
    assert!(
        count(&hub) > before,
        "the disabled map does not stop transit learning"
    );
}

#[test]
fn prediction_output_shows_ready_and_learning_pairs_from_one_exit() {
    let _turn = serial();
    let (mut state, ids) = world_three();
    let gate = key_of(&state, &ids[0]);
    let yard = key_of(&state, &ids[1]);
    let side = key_of(&state, &ids[2]);
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = transit_three(&mut hub, &state, &ids, 1, now);
    }
    now = transit_three(&mut hub, &state, &ids, 2, now);
    place_three(&mut state, &ids);
    now = ticks_three(&mut hub, &state, &ids, Some(0), 8, now);
    now = ticks_three(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now + Duration::from_secs(1));

    let crate::story::PredictionState::On(model) = hub.prediction(&state, now, |_| true) else {
        panic!("prediction is enabled");
    };
    let id = hub
        .stories()
        .iter()
        .find(|story| {
            story.from == gate
                && matches!(story.state, camdeck_sitemap::StoryState::Expected { .. })
        })
        .map(|story| story.id)
        .expect("the last Gate exit is expected");
    let story = model
        .stories
        .iter()
        .find(|story| story.id == id)
        .expect("the last Gate exit is expected");
    let yard_chip = story
        .chips
        .iter()
        .find(|chip| {
            matches!(&chip.target, crate::story::Target::Camera { camera, .. } if camera == &yard)
        })
        .expect("the ready pair is ranked in top");
    assert_eq!(
        yard_chip.assessment,
        crate::story::Assessment::Ready {
            percent: 90,
            window_s: (5, 6),
        }
    );
    let side_chip = story
        .chips
        .iter()
        .find(|chip| {
            matches!(&chip.target, crate::story::Target::Camera { camera, .. } if camera == &side)
        })
        .expect("the under-trained pair is appended");
    assert_eq!(
        side_chip.assessment,
        crate::story::Assessment::Learning { k: 1, n: 20 }
    );
    assert_eq!(side_chip.band, None);
    assert!(matches!(
        side_chip.geometry,
        crate::story::Geometry::Chord(ref chord) if chord.learning && chord.widths_m.is_none()
    ));
}

#[test]
fn prediction_output_shows_a_learning_pair_when_no_route_is_ready() {
    let _turn = serial();
    let (mut state, ids) = world_three();
    let gate = key_of(&state, &ids[0]);
    let yard = key_of(&state, &ids[1]);
    let mut hub = Hub::default();
    let now = transit_three(&mut hub, &state, &ids, 1, Instant::now());
    place_three(&mut state, &ids);
    let now = ticks_three(&mut hub, &state, &ids, Some(0), 8, now);
    let now = ticks_three(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now + Duration::from_secs(1));

    let crate::story::PredictionState::On(model) = hub.prediction(&state, now, |_| true) else {
        panic!("prediction is enabled");
    };
    let id = hub
        .stories()
        .iter()
        .find(|story| {
            story.from == gate
                && matches!(story.state, camdeck_sitemap::StoryState::Learning { .. })
        })
        .map(|story| story.id)
        .expect("the last Gate exit is still learning");
    let story = model
        .stories
        .iter()
        .find(|story| story.id == id)
        .expect("the last Gate exit is still learning");
    let chip = story
        .chips
        .iter()
        .find(|chip| {
            matches!(&chip.target, crate::story::Target::Camera { camera, .. } if camera == &yard)
        })
        .expect("the learning pair is shown even with an empty top");
    assert_eq!(
        chip.assessment,
        crate::story::Assessment::Learning { k: 1, n: 20 }
    );
    assert_eq!(chip.band, None);
    assert!(matches!(
        chip.geometry,
        crate::story::Geometry::Chord(ref chord) if chord.learning && chord.widths_m.is_none()
    ));
}

#[test]
fn prediction_learning_routes_sort_by_count_and_zone_and_fill_only_three_slots() {
    let _turn = serial();
    let (state, ids) = world_five();
    let keys: Vec<_> = ids.iter().map(|id| key_of(&state, id)).collect();
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for (target, count) in [(1, 2), (2, 1), (3, 4), (4, 3)] {
        for _ in 0..count {
            now = transit_five(&mut hub, &state, &ids, target, now);
        }
    }
    now = ticks_five(&mut hub, &state, &ids, Some(0), 8, now);
    now = ticks_five(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now + Duration::from_secs(1));

    let crate::story::PredictionState::On(model) = hub.prediction(&state, now, |_| true) else {
        panic!("prediction is enabled");
    };
    let story = model
        .stories
        .iter()
        .find(|story| story.from == keys[0])
        .unwrap_or_else(|| panic!("new exit not found among {:?}", model.stories));
    let targets: Vec<_> = story
        .chips
        .iter()
        .map(|chip| match &chip.target {
            crate::story::Target::Camera { camera, .. } => camera.clone(),
            target => panic!("expected a camera target, got {target:?}"),
        })
        .collect();
    assert_eq!(targets, [keys[3].clone(), keys[4].clone(), keys[1].clone()]);
    assert_eq!(
        story
            .chips
            .iter()
            .map(|chip| chip.assessment)
            .collect::<Vec<_>>(),
        [
            crate::story::Assessment::Learning { k: 4, n: 20 },
            crate::story::Assessment::Learning { k: 3, n: 20 },
            crate::story::Assessment::Learning { k: 2, n: 20 },
        ]
    );
}

#[test]
fn an_unplaced_entry_camera_keeps_its_chip_in_the_tray_without_a_chord() {
    use camdeck_sitemap::pose::{CameraPose, PoseState};

    let _turn = serial();
    let (mut state, ids) = world();
    let mut hub = Hub::default();
    let mut now = Instant::now();
    for _ in 0..20 {
        now = transit(&mut hub, &state, &ids, now);
    }
    now = ticks(&mut hub, &state, &ids, Some(0), 8, now);
    now = ticks(&mut hub, &state, &ids, None, 20, now);
    hub.tick(&state, now + Duration::from_secs(1));

    let from = key_of(&state, &ids[0]);
    let toward = key_of(&state, &ids[1]);
    let estimate = |value: f32| camdeck_geo::Estimate {
        value,
        cov: (value.abs() * 0.05).powi(2),
        source: camdeck_geo::Source::OwnerSet,
    };
    let pose = |xy| CameraPose {
        xy: camdeck_geo::Estimate {
            value: xy,
            cov: [[0.0; 2]; 2],
            source: camdeck_geo::Source::OwnerSet,
        },
        height_m: estimate(3.0),
        yaw_deg: estimate(10.0),
        tilt_deg: estimate(45.0),
        hfov_deg: estimate(90.0),
        distortion: [0.0, 0.0],
        reach_set_m: None,
    };
    for (camera, position) in [(&from, [0.0, 0.0]), (&toward, [10.0, 0.0])] {
        state.sitemap.poses.insert(
            camdeck_sitemap::ViewKey {
                camera: camera.clone(),
                view: camdeck_sitemap::View::Home,
            },
            PoseState::Known {
                view: camdeck_sitemap::View::Home,
                pose: pose(position),
            },
        );
    }

    let crate::story::PredictionState::On(model) =
        hub.prediction(&state, now, |camera| camera == &from)
    else {
        panic!("prediction is enabled");
    };
    let story = model
        .stories
        .iter()
        .find(|story| matches!(story.state, camdeck_sitemap::StoryState::Expected { .. }))
        .expect("the new story has an arrival window");
    let chip = story
        .chips
        .iter()
        .find(|chip| {
            matches!(
                &chip.target,
                crate::story::Target::Camera { camera, .. } if camera == &toward
            )
        })
        .unwrap_or_else(|| panic!("the trained pair is a story target: {:?}", model.stories));
    assert!(matches!(chip.geometry, crate::story::Geometry::Tray { .. }));

    for unplaced in [&from, &toward] {
        let crate::story::PredictionState::On(model) =
            hub.prediction(&state, now, |camera| camera != unplaced)
        else {
            panic!("prediction is enabled");
        };
        let story = model
            .stories
            .iter()
            .find(|story| matches!(story.state, camdeck_sitemap::StoryState::Expected { .. }))
            .expect("the new story has an arrival window");
        let chip = story
            .chips
            .iter()
            .find(|chip| {
                matches!(
                    &chip.target,
                    crate::story::Target::Camera { camera, .. } if camera == &toward
                )
            })
            .expect("the trained pair is a story target");
        assert!(
            !matches!(chip.geometry, crate::story::Geometry::Chord(_)),
            "unplaced endpoint {unplaced:?}"
        );
    }

    let crate::story::PredictionState::On(model) = hub.prediction(&state, now, |_| true) else {
        panic!("prediction is enabled");
    };
    let story = model
        .stories
        .iter()
        .find(|story| matches!(story.state, camdeck_sitemap::StoryState::Expected { .. }))
        .expect("the new story has an arrival window");
    let chip = story
        .chips
        .iter()
        .find(|chip| {
            matches!(
                &chip.target,
                crate::story::Target::Camera { camera, .. } if camera == &toward
            )
        })
        .expect("the trained pair is a story target");
    assert!(matches!(chip.geometry, crate::story::Geometry::Chord(_)));
}

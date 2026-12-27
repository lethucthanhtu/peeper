use std::time::Duration;

use super::*;
use crate::key::View;
use crate::transit::PairState;

pub(super) fn vk(cam: &str) -> ViewKey {
    ViewKey {
        camera: CameraKey(cam.to_string()),
        view: View::Home,
    }
}

pub(super) fn cam(c: &str) -> CameraKey {
    CameraKey(c.to_string())
}

fn ended(at: [f32; 2], class: Class) -> TrackEvent {
    TrackEvent::Ended {
        id: TrackId::fresh(),
        at,
        heading: 0.0,
        speed: 0.0,
        class,
    }
}

pub(super) fn started(at: [f32; 2], class: Class) -> TrackEvent {
    TrackEvent::Started {
        id: TrackId::fresh(),
        at,
        class,
        retention_continuation: false,
    }
}

pub(super) fn secs(t: Instant, s: u64) -> Instant {
    t + Duration::from_secs(s)
}

/// An exit and an entry point per camera, far apart so they are different zones.
pub(super) const EXIT: [f32; 2] = [0.9, 0.5];
pub(super) const ENTRY: [f32; 2] = [0.1, 0.5];

/// Teach the engine that people leaving `front` at EXIT show up at `back` at ENTRY 8..15 s
/// later. Returns the exit zone, the entry zone and the time after the training.
pub(super) fn train(e: &mut StoryEngine, t0: Instant) -> (ZoneId, ZoneId, Instant) {
    for i in 0..20u64 {
        let t = secs(t0, i * 60);
        e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t)
            .unwrap();
        let linked = e.on_start(
            &vk("back"),
            &started(ENTRY, Class::Person),
            None,
            secs(t, 8 + i % 8),
        );
        assert!(linked.is_some(), "training cycle {i}");
    }
    let a = e.zones().zones(&vk("front"))[0].id;
    let b = e.zones().zones(&vk("back"))[0].id;
    assert!(matches!(e.transit().state(a, b), PairState::Ready { .. }));
    (a, b, secs(t0, 20 * 60))
}

pub(super) fn only(stories: Vec<Story>) -> Story {
    assert_eq!(stories.len(), 1, "{stories:?}");
    stories.into_iter().next().unwrap()
}

#[test]
fn expected_window_then_overdue() {
    let mut e = StoryEngine::new();
    let (a, b, t0) = train(&mut e, Instant::now());
    let id = e
        .on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    assert_eq!(e.exit_zone(id), Some(a));
    let s = only(e.tick(secs(t0, 5)));
    assert_eq!(s.state, StoryState::Expected { window_s: (8, 15) });
    assert_eq!(s.top[0].node, Node::Zone(b));
    assert_eq!(s.top[0].band, Likelihood::Likely);
    assert_eq!(s.toward, Some(cam("back")));
    assert_eq!(s.from, cam("front"));
    assert!(!s.linked);
    assert_eq!(only(e.tick(secs(t0, 25))).state, StoryState::Overdue);
    assert_eq!(only(e.tick(secs(t0, 601))).state, StoryState::Ended);
    assert_eq!(e.exit_zone(id), None);
}

#[test]
fn rounded_window_is_shared_and_contains_the_measured_range() {
    assert_eq!(super::rounded_window((8.1, 14.01)), (8, 15));
}

#[test]
fn untrained_story_is_learning() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    let s = only(e.tick(secs(t0, 5)));
    assert_eq!(s.state, StoryState::Learning { k: 0, n: 20 });
    assert!(s.top.is_empty());
    assert_eq!(s.toward, None);
}

#[test]
fn story_expiry_wakeup_has_bounds_and_exact_boundary() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();

    let delay = e
        .next_expiry(secs(t0, 599))
        .expect("the open story has a retention deadline");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(e.next_expiry(secs(t0, 600)), None);
}

#[test]
fn appearance_only_expiry_is_included_in_engine_wakeup() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let pixels = vec![128u8; 16 * 16 * 4];
    let hist = Hist::from_bgra(&pixels, 16, 16, 64, [0.0, 0.0, 1.0, 1.0])
        .expect("fixture has a valid histogram");
    e.appearance_mut().put(TrackId::fresh(), hist, t0);

    let delay = e
        .next_expiry(secs(t0, 599))
        .expect("appearance without an open story still needs a wake-up");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(e.next_expiry(secs(t0, 600)), None);
}

#[test]
fn retention_continuation_does_not_create_an_arrival() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let candidate = e
        .on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .expect("the exit opens a candidate story");
    let continuation = TrackEvent::Started {
        id: TrackId::fresh(),
        at: ENTRY,
        class: Class::Person,
        retention_continuation: true,
    };
    let transit_before = e.transit().stats();

    assert_eq!(
        e.on_start(&vk("back"), &continuation, None, secs(t0, 1)),
        None
    );
    assert!(e.zones().zones(&vk("back")).is_empty());
    assert_eq!(e.transit().stats(), transit_before);
    assert!(
        e.tick(secs(t0, 1))
            .iter()
            .any(|story| story.id == candidate && !story.linked)
    );
}

#[test]
fn quiet_pair_drifts_to_sinks_not_blind_spot() {
    let mut e = StoryEngine::new();
    let (a, _, t0) = train(&mut e, Instant::now());
    e.set_blind_spots(a, vec![7]);
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    let s = only(e.tick(secs(t0, 45)));
    let nodes: Vec<Node> = s.top.iter().map(|ranked| ranked.node).collect();
    assert!(
        nodes.contains(&Node::LeftSite) && nodes.contains(&Node::Indoors),
        "{nodes:?}"
    );
    assert!(!nodes.contains(&Node::BlindSpot(7)), "{nodes:?}");
}

#[test]
fn blind_spot_shares_mass_while_arrival_is_due() {
    let mut e = StoryEngine::new();
    let (a, b, t0) = train(&mut e, Instant::now());
    e.set_blind_spots(a, vec![7]);
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    let s = only(e.tick(secs(t0, 5)));
    let nodes: Vec<Node> = s.top.iter().map(|ranked| ranked.node).collect();
    assert_eq!(nodes, vec![Node::Zone(b), Node::BlindSpot(7)]);
    assert!(
        s.top
            .iter()
            .all(|ranked| ranked.band == Likelihood::Possible)
    );
}

#[test]
fn likelihood_is_ordinal() {
    // Adding a float field to StoryState breaks this destructuring on purpose: its state carries
    // only words and whole seconds.
    fn check(s: Story) {
        let Story {
            id,
            class,
            linked,
            from,
            toward,
            state,
            top,
            elapsed_s: _,
            candidates: _,
        } = s;
        let _: (StoryId, Class, bool, CameraKey, Option<CameraKey>) =
            (id, class, linked, from, toward);
        let _: Vec<crate::story::RankedNode> = top;
        match state {
            StoryState::Learning { k, n } => {
                let _: (u32, u32) = (k, n);
            }
            StoryState::Expected { window_s: (lo, hi) } => {
                let _: (u32, u32) = (lo, hi);
            }
            StoryState::Overdue | StoryState::Arrived | StoryState::Paused | StoryState::Ended => {}
        }
    }
    let mut e = StoryEngine::new();
    let (_, _, t0) = train(&mut e, Instant::now());
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    let stories = e.tick(secs(t0, 5));
    assert!(!stories.is_empty());
    for s in stories {
        for ranked in &s.top {
            assert!(matches!(
                ranked.band,
                Likelihood::Likely | Likelihood::Possible
            ));
        }
        check(s);
    }
}

#[test]
fn single_candidate_links_by_time_and_direction_and_teaches() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let id = e
        .on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    let got = e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        None,
        secs(t0, 10),
    );
    assert_eq!(got, Some((id, LinkReason::TimeAndDirection)));
    let s = only(e.tick(secs(t0, 11)));
    assert_eq!(
        (s.state, s.linked, s.toward),
        (StoryState::Arrived, true, Some(cam("back")))
    );
    let a = e.zones().zones(&vk("front"))[0].id;
    let b = e.zones().zones(&vk("back"))[0].id;
    assert_eq!(e.transit().state(a, b), PairState::Learning { k: 1, n: 20 });
    assert!(
        e.tick(secs(t0, 60)).is_empty(),
        "arrived stories do not linger"
    );
}

#[test]
fn arrived_linger_wakeup_has_bounds_and_exact_boundary() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        None,
        secs(t0, 10),
    )
    .expect("the only open story links to the arrival");
    let arrived = secs(t0, 10);

    let delay = e
        .next_expiry(arrived)
        .expect("the arrived story has a linger deadline");
    let expected = Duration::from_secs(30) + Duration::from_nanos(1);
    assert!(delay > Duration::from_millis(1) && delay <= expected);
    assert_eq!(delay, expected);
    let after_linger = arrived + expected;
    assert!(e.tick(after_linger).is_empty());
    assert_eq!(
        e.next_expiry(after_linger),
        None,
        "the arrived story leaves at the exact linger boundary"
    );
}

#[test]
fn ambiguous_reentry_is_not_linked() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    e.on_end(&vk("side"), &ended(EXIT, Class::Person), None, secs(t0, 1))
        .unwrap();
    let got = e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        None,
        secs(t0, 10),
    );
    assert_eq!(got, None);
    let a = e.zones().zones(&vk("front"))[0].id;
    let b = e.zones().zones(&vk("back"))[0].id;
    assert_eq!(e.transit().state(a, b), PairState::Learning { k: 0, n: 20 });
}

#[test]
fn nothing_links_across_classes_or_within_a_camera_or_too_late() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    assert_eq!(
        e.on_start(
            &vk("back"),
            &started(ENTRY, Class::Vehicle),
            None,
            secs(t0, 10)
        ),
        None
    );
    assert_eq!(
        e.on_start(
            &vk("front"),
            &started(ENTRY, Class::Person),
            None,
            secs(t0, 10)
        ),
        None
    );
    assert_eq!(
        e.on_start(
            &vk("back"),
            &started(ENTRY, Class::Person),
            None,
            secs(t0, 400)
        ),
        None
    );
}

fn solid(r: u8, g: u8, b: u8) -> Hist {
    let d: Vec<u8> = (0..16 * 16).flat_map(|_| [b, g, r, 255]).collect();
    Hist::from_bgra(&d, 16, 16, 64, [0.0, 0.0, 1.0, 1.0]).unwrap()
}

/// Two people leave through different cameras; a red one comes back.
fn two_leave(e: &mut StoryEngine, t0: Instant) -> (StoryId, StoryId) {
    let red = e
        .on_end(
            &vk("front"),
            &ended(EXIT, Class::Person),
            Some(solid(220, 20, 20)),
            t0,
        )
        .unwrap();
    let blue = e
        .on_end(
            &vk("side"),
            &ended(EXIT, Class::Person),
            Some(solid(20, 20, 220)),
            secs(t0, 1),
        )
        .unwrap();
    (red, blue)
}

#[test]
fn appearance_breaks_tie_when_enabled() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let (red, _) = two_leave(&mut e, t0);
    let got = e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        Some(solid(215, 25, 20)),
        secs(t0, 10),
    );
    assert_eq!(got, Some((red, LinkReason::Appearance)));
}

#[test]
fn appearance_is_ignored_when_disabled() {
    let mut e = StoryEngine::new();
    e.appearance_mut().enabled = false;
    let t0 = Instant::now();
    two_leave(&mut e, t0);
    let got = e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        Some(solid(215, 25, 20)),
        secs(t0, 10),
    );
    assert_eq!(got, None);
}

#[test]
fn similar_looking_candidates_stay_unlinked() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    e.on_end(
        &vk("front"),
        &ended(EXIT, Class::Person),
        Some(solid(220, 20, 20)),
        t0,
    )
    .unwrap();
    e.on_end(
        &vk("side"),
        &ended(EXIT, Class::Person),
        Some(solid(222, 22, 18)),
        secs(t0, 1),
    )
    .unwrap();
    let got = e.on_start(
        &vk("back"),
        &started(ENTRY, Class::Person),
        Some(solid(220, 20, 20)),
        secs(t0, 10),
    );
    assert_eq!(got, None);
}

#[test]
fn story_ends_after_10_min() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let id = e
        .on_end(
            &vk("front"),
            &ended(EXIT, Class::Person),
            Some(solid(1, 2, 3)),
            t0,
        )
        .unwrap();
    assert_eq!(e.appearance_mut().len(), 1);
    let s = only(e.tick(secs(t0, 601)));
    assert_eq!((s.id, s.state), (id, StoryState::Ended));
    assert!(s.top.is_empty() && s.toward.is_none());
    assert!(e.tick(secs(t0, 602)).is_empty());
    assert_eq!(
        e.appearance_mut().len(),
        0,
        "histograms wiped with the story"
    );
}

#[test]
fn paused_camera_produces_no_expectations() {
    let mut e = StoryEngine::new();
    let (_, _, t0) = train(&mut e, Instant::now());
    e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, t0)
        .unwrap();
    e.pause_camera(&cam("front"));
    let s = only(e.tick(secs(t0, 5)));
    assert_eq!(s.state, StoryState::Paused);
    assert!(s.top.is_empty() && s.toward.is_none());
    assert_eq!(
        e.on_end(&vk("front"), &ended(EXIT, Class::Person), None, secs(t0, 6)),
        None
    );
    e.resume_camera(&cam("front"));
    assert!(matches!(
        only(e.tick(secs(t0, 7))).state,
        StoryState::Expected { .. }
    ));
}

#[test]
fn open_stories_are_bounded() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    for i in 0..100u64 {
        e.on_end(
            &vk("front"),
            &ended(EXIT, Class::Person),
            None,
            secs(t0, i / 10),
        )
        .unwrap();
    }
    assert!(e.tick(secs(t0, 10)).len() <= MAX_OPEN);
}

#[test]
fn on_start_wipes_old_appearance_without_a_tick() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    two_leave(&mut e, t0);
    assert_eq!(e.appearance_mut().len(), 2);
    let late = t0 + RETENTION + Duration::from_secs(2);
    e.on_start(&vk("back"), &started(ENTRY, Class::Person), None, late);
    assert!(e.appearance_mut().is_empty());
}

#[test]
fn on_end_wipes_old_appearance_without_a_tick() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    two_leave(&mut e, t0);
    let late = t0 + RETENTION + Duration::from_secs(2);
    e.on_end(&vk("back"), &ended(EXIT, Class::Person), None, late);
    assert!(e.appearance_mut().is_empty());
}

#[test]
fn even_a_paused_camera_event_wipes_old_appearance() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    two_leave(&mut e, t0);
    e.pause_camera(&cam("back"));
    let late = t0 + RETENTION + Duration::from_secs(2);
    assert_eq!(
        e.on_end(&vk("back"), &ended(EXIT, Class::Person), None, late),
        None
    );
    assert!(e.appearance_mut().is_empty());
}

#[test]
fn a_view_that_stops_reporting_takes_its_routes_with_it() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let (a, b, t) = train(&mut e, t0);
    e.set_blind_spots(a, vec![1]);
    // Only a third camera reports for longer than the stale limit.
    let late = t + crate::zones::STALE_VIEW + Duration::from_secs(1);
    e.on_end(&vk("side"), &ended(EXIT, Class::Person), None, late);
    assert!(e.zones().zones(&vk("front")).is_empty());
    assert!(e.zones().zones(&vk("back")).is_empty());
    assert!(e.transit().routes_from(a).is_empty());
    assert_eq!(
        e.transit().state(a, b),
        PairState::Learning { k: 0, n: LEARN_N }
    );
    assert!(!e.blind.contains_key(&a));
}

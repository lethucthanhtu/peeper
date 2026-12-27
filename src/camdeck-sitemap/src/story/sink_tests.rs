//! The four sinks: where people go when they never show up on another camera.

use super::tests::{ENTRY, EXIT, only, secs, started, train, vk};
use super::*;
use crate::model::{LearnedFile, SinkCounts};

fn ended_with(at: [f32; 2], speed: f32) -> TrackEvent {
    TrackEvent::Ended {
        id: TrackId::fresh(),
        at,
        heading: 0.0,
        speed,
        class: Class::Person,
    }
}

/// One person leaves `front` at `at` with `speed` and is never seen again. Returns the exit
/// zone and the counts once the story reached the retention time.
fn vanish(e: &mut StoryEngine, at: [f32; 2], speed: f32, t: Instant) -> (ZoneId, SinkCounts) {
    e.on_end(&vk("front"), &ended_with(at, speed), None, t)
        .unwrap();
    let zone = e.zones().zones(&vk("front"))[0].id;
    let before = e.sinks().get(zone);
    assert_eq!(e.tick(secs(t, 599)).len(), 1);
    assert_eq!(e.sinks().get(zone), before, "not counted before retention");
    e.tick(secs(t, 601));
    (zone, e.sinks().get(zone))
}

#[test]
fn walking_out_of_the_frame_edge_is_left_site() {
    let mut e = StoryEngine::new();
    let (zone, c) = vanish(&mut e, [0.97, 0.5], 0.3, Instant::now());
    assert_eq!((c.left_site, c.indoors, c.still, c.blind), (1, 0, 0, 0));
    assert!(e.transit().routes_from(zone).is_empty());
    assert!(e.transit().stats().is_empty());
}

#[test]
fn vanishing_mid_frame_while_moving_is_indoors() {
    let mut e = StoryEngine::new();
    let (_, c) = vanish(&mut e, EXIT, 0.3, Instant::now());
    assert_eq!((c.left_site, c.indoors, c.still, c.blind), (0, 1, 0, 0));
    assert!(e.transit().stats().is_empty());
}

#[test]
fn vanishing_mid_frame_while_standing_is_still() {
    let mut e = StoryEngine::new();
    let (_, c) = vanish(&mut e, EXIT, 0.0, Instant::now());
    assert_eq!((c.left_site, c.indoors, c.still, c.blind), (0, 0, 1, 0));
    assert!(e.transit().stats().is_empty());
}

#[test]
fn an_exit_with_blind_spots_counts_blind() {
    let mut e = StoryEngine::new();
    let t = Instant::now();
    let (zone, c) = vanish(&mut e, EXIT, 0.3, t);
    assert_eq!(c.indoors, 1);
    e.set_blind_spots(zone, vec![0]);
    let (_, c) = vanish(&mut e, EXIT, 0.3, secs(t, 700));
    assert_eq!((c.left_site, c.indoors, c.still, c.blind), (0, 1, 0, 1));
    assert!(e.transit().stats().is_empty());
}

#[test]
fn a_linked_story_counts_no_sink() {
    let mut e = StoryEngine::new();
    let (a, _, t) = train(&mut e, Instant::now());
    e.tick(secs(t, 700));
    assert_eq!(e.sinks().get(a), SinkCounts::default());
}

#[test]
fn an_unlinked_story_counts_once_even_when_ticked_again() {
    let mut e = StoryEngine::new();
    let t = Instant::now();
    let (zone, _) = vanish(&mut e, EXIT, 0.3, t);
    e.tick(secs(t, 800));
    assert_eq!(e.sinks().get(zone).indoors, 1);
}

#[test]
fn a_story_dropped_for_a_paused_camera_counts_nothing() {
    let mut e = StoryEngine::new();
    e.pause_camera(&CameraKey("front".to_string()));
    let t = Instant::now();
    assert!(
        e.on_end(&vk("front"), &ended_with(EXIT, 0.3), None, t)
            .is_none()
    );
    e.tick(secs(t, 601));
    assert!(e.sinks().is_empty());
}

#[test]
fn export_then_restore_keeps_counts_and_the_top_answer() {
    let mut e = StoryEngine::new();
    let t0 = Instant::now();
    let (a, b, t) = train(&mut e, t0);
    // One person who never arrived raises the exit count and a sink.
    e.on_end(&vk("front"), &ended_with(EXIT, 0.0), None, t)
        .unwrap();
    e.tick(secs(t, 601));
    let mut file = LearnedFile::new();
    e.export_into(&mut file);
    assert_eq!(file.sinks.get(&a).map(|c| c.still), Some(1));
    assert_eq!(file.sinks.get(&a).map(|c| c.exits), Some(21));

    let bytes = file.to_bytes().unwrap();
    let reopened = LearnedFile::from_bytes(&bytes).unwrap();
    assert!(!reopened.read_only);
    let mut r = StoryEngine::new();
    r.restore(&reopened.file, secs(t, 700));

    assert_eq!(r.transit().stats(), e.transit().stats());
    assert_eq!(r.transit().exit_counts(), e.transit().exit_counts());
    assert_eq!(r.sinks().get(a), e.sinks().get(a));
    assert_eq!(r.zones().zones(&vk("front")), e.zones().zones(&vk("front")));

    let now = secs(t, 800);
    for engine in [&mut e, &mut r] {
        engine
            .on_end(&vk("front"), &ended_with(EXIT, 0.3), None, now)
            .unwrap();
    }
    let was = only(e.tick(secs(now, 5)));
    let is = only(r.tick(secs(now, 5)));
    assert_eq!(is.top, was.top);
    assert_eq!(is.top.first().map(|t| t.node), Some(Node::Zone(b)));
    assert_eq!(is.state, was.state);
}

#[test]
fn a_restored_engine_goes_on_learning_with_fresh_zone_ids() {
    let mut e = StoryEngine::new();
    let (a, b, t) = train(&mut e, Instant::now());
    let mut file = LearnedFile::new();
    e.export_into(&mut file);
    let mut r = StoryEngine::new();
    r.restore(&file, t);
    let far = [0.5, 0.9];
    r.on_end(&vk("front"), &ended_with(far, 0.3), None, t)
        .unwrap();
    let ids: Vec<ZoneId> = r.zones().zones(&vk("front")).iter().map(|z| z.id).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&a) && !ids.contains(&b));
    let fresh = ids.iter().find(|z| **z != a).unwrap();
    assert!(r.zones().zones(&vk("back")).iter().all(|z| z.id != *fresh));
}

#[test]
fn restore_replaces_what_the_engine_knew_and_drops_open_stories() {
    let mut e = StoryEngine::new();
    let t = Instant::now();
    e.on_end(&vk("front"), &ended_with(EXIT, 0.3), None, t)
        .unwrap();
    e.restore(&LearnedFile::new(), t);
    assert!(e.tick(secs(t, 1)).is_empty());
    assert!(e.zones().zones(&vk("front")).is_empty());
}

#[test]
fn forget_camera_drops_only_that_camera() {
    let mut e = StoryEngine::new();
    let (a, b, t) = train(&mut e, Instant::now());
    e.on_end(&vk("front"), &ended_with(EXIT, 0.3), None, t)
        .unwrap();
    e.on_end(&vk("back"), &ended_with(ENTRY, 0.3), None, t)
        .unwrap();
    e.pause_camera(&CameraKey("back".to_string()));
    assert!(e.forget_camera(&CameraKey("back".to_string())));
    assert!(e.zones().zones(&vk("back")).is_empty());
    assert_eq!(e.zones().zones(&vk("front")).len(), 1);
    assert!(e.transit().stats().is_empty(), "pairs touching b are gone");
    assert_eq!(e.transit().state(a, b), PairState::Learning { k: 0, n: 20 });
    let left = e.tick(secs(t, 1));
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].from, CameraKey("front".to_string()));
    assert!(
        !e.forget_camera(&CameraKey("back".to_string())),
        "nothing left"
    );
    let mut file = LearnedFile::new();
    e.export_into(&mut file);
    assert!(file.zones.keys().all(|v| v.camera.0 == "front"));
}

#[test]
fn reset_learned_forgets_everything_but_keeps_pauses() {
    let mut e = StoryEngine::new();
    let (a, _, t) = train(&mut e, Instant::now());
    e.set_blind_spots(a, vec![1]);
    e.on_end(&vk("front"), &ended_with(EXIT, 0.3), None, t)
        .unwrap();
    e.tick(secs(t, 601));
    assert!(!e.sinks().is_empty());
    e.pause_camera(&CameraKey("back".to_string()));
    e.reset_learned();
    assert!(e.zones().zones(&vk("front")).is_empty());
    assert!(e.transit().stats().is_empty());
    assert!(e.transit().exit_counts().is_empty());
    assert!(e.sinks().is_empty());
    assert!(e.tick(secs(t, 602)).is_empty());
    let mut file = LearnedFile::new();
    e.export_into(&mut file);
    assert!(file.zones.is_empty() && file.transits.is_empty() && file.sinks.is_empty());
    assert!(
        e.on_start(&vk("back"), &started(ENTRY, Class::Person), None, t)
            .is_none(),
        "the camera is still paused"
    );
}

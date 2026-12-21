//! Restoring a learned file whose routes or sinks point at zones that were not restored.

use std::time::Instant;

use super::tests::vk;
use super::*;
use crate::model::{LearnedFile, SinkCounts};
use crate::transit::TransitStats;
use crate::zones::{MAX_ZONES_PER_VIEW, Zone, ZoneKind};

fn zone(id: u32, centre: [f32; 2]) -> Zone {
    Zone {
        id: ZoneId(id),
        centre,
        radius: 0.05,
        kind: ZoneKind::Both,
        count: 3,
    }
}

fn route(a: u32, b: u32) -> TransitStats {
    TransitStats {
        a: ZoneId(a),
        b: ZoneId(b),
        bins: vec![0, 2],
        count: 2,
    }
}

fn sink() -> SinkCounts {
    SinkCounts {
        exits: 4,
        left_site: 1,
        ..SinkCounts::default()
    }
}

/// A file with routes 1->2 and 1->`missing`, and exit counts and sinks on 1 and `missing`.
fn file_with(zones: Vec<(&str, Vec<Zone>)>, missing: u32) -> LearnedFile {
    let mut file = LearnedFile::new();
    for (cam, z) in zones {
        file.zones.insert(vk(cam), z);
    }
    file.transits = vec![route(1, 2), route(1, missing), route(missing, 2)];
    file.sinks.insert(ZoneId(1), sink());
    file.sinks.insert(ZoneId(missing), sink());
    file
}

fn restored(file: &LearnedFile) -> StoryEngine {
    let mut e = StoryEngine::new();
    e.restore(file, Instant::now());
    e
}

/// Routes, exit counts and sinks are kept for zone 1 and the route 1->2, and nothing that
/// names `missing` is kept.
fn assert_only_restored_zones(e: &StoryEngine, missing: u32) {
    let pairs: Vec<(ZoneId, ZoneId)> = e.transit().stats().iter().map(|s| (s.a, s.b)).collect();
    assert_eq!(pairs, vec![(ZoneId(1), ZoneId(2))]);
    assert_eq!(e.transit().exit_counts(), vec![(ZoneId(1), 4)]);
    let sinks: Vec<ZoneId> = e.sinks().counts().into_keys().collect();
    assert_eq!(sinks, vec![ZoneId(1)]);
    assert!(!sinks.contains(&ZoneId(missing)));
}

#[test]
fn routes_and_sinks_of_a_zone_with_an_invalid_centre_are_dropped() {
    let zones = vec![
        zone(1, [0.1, 0.1]),
        zone(2, [0.9, 0.9]),
        zone(3, [f32::NAN, 0.5]),
    ];
    let e = restored(&file_with(vec![("front", zones)], 3));
    assert_only_restored_zones(&e, 3);
}

#[test]
fn routes_and_sinks_of_a_zone_absent_from_the_file_are_dropped() {
    let zones = vec![zone(1, [0.1, 0.1]), zone(2, [0.9, 0.9])];
    let e = restored(&file_with(vec![("front", zones)], 7));
    assert_only_restored_zones(&e, 7);
}

#[test]
fn routes_and_sinks_of_a_truncated_zone_are_dropped() {
    let cap = u32::try_from(MAX_ZONES_PER_VIEW).unwrap_or(u32::MAX);
    let zones: Vec<Zone> = (1..=cap + 1)
        .map(|i| zone(i, [0.05 * i as f32, 0.5]))
        .collect();
    let e = restored(&file_with(vec![("front", zones)], cap + 1));
    assert!(
        e.zones()
            .zones(&vk("front"))
            .iter()
            .all(|z| z.id != ZoneId(cap + 1))
    );
    let pairs: Vec<(ZoneId, ZoneId)> = e.transit().stats().iter().map(|s| (s.a, s.b)).collect();
    assert_eq!(pairs, vec![(ZoneId(1), ZoneId(2))]);
    let sinks: Vec<ZoneId> = e.sinks().counts().into_keys().collect();
    assert_eq!(sinks, vec![ZoneId(1)]);
}

#[test]
fn a_duplicate_zone_id_keeps_only_the_first_zone_and_its_routes() {
    let front = vec![zone(1, [0.1, 0.1]), zone(2, [0.9, 0.9])];
    let side = vec![zone(2, [0.5, 0.5])];
    let e = restored(&file_with(vec![("front", front), ("side", side)], 9));
    assert!(e.zones().zones(&vk("side")).is_empty());
    assert_eq!(e.zones().zones(&vk("front")).len(), 2);
    assert_only_restored_zones(&e, 9);
}

//! Which cameras the map may scan by itself: the due rule and the plan each camera gets.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;

use super::*;
use crate::state::scan::{MAX_STOPS, PlanKind, make_scannable};

/// A wall time to count from.
pub(super) const T0: u64 = 1_800_000_000;
const HOUR: u64 = 3600;

/// A camera that turns by itself and has presets.
pub(super) fn turning() -> PtzCaps {
    PtzCaps {
        continuous: true,
        presets: true,
        ..PtzCaps::default()
    }
}

/// `n` live PTZ cameras with presets, and what the Map screen told about them.
pub(super) fn ptz(n: u8) -> AppState {
    let mut st = state_with(n);
    for i in 0..n {
        make_scannable(&mut st, &dev(i));
        st.sitemap.ptz_caps.insert(dev(i), turning());
    }
    st
}

pub(super) fn record(state: ScanState, at: u64, attempts: u32) -> ScanRecord {
    ScanRecord {
        state,
        at,
        attempts,
        moves: 3,
        parked: Some(true),
        home: None,
        home_settled: false,
    }
}

pub(super) fn records(of: &[(u8, ScanRecord)]) -> ScanRecords {
    ScanRecords(of.iter().map(|(i, r)| (key(*i), r.clone())).collect())
}

/// The cameras due at `now` when the file held `of`.
fn due(st: &mut AppState, of: &[(u8, ScanRecord)], now: u64) -> Vec<DeviceId> {
    update(st, SitemapMsg::ScansLoaded(records(of)));
    due_plans(st, now).into_iter().map(|(d, _)| d).collect()
}

#[test]
fn a_camera_without_a_record_is_due_in_list_order() {
    let all = due(&mut ptz(3), &[], T0);
    assert_eq!(all, [dev(0), dev(1), dev(2)]);
}

#[test]
fn nothing_is_due_before_the_records_were_read() {
    assert!(due_plans(&ptz(1), T0).is_empty());
}

#[test]
fn a_done_or_declined_camera_is_never_due() {
    for state in [ScanState::Done, ScanState::Declined] {
        let got = due(&mut ptz(1), &[(0, record(state, 0, 1))], T0);
        assert!(got.is_empty(), "{state:?}");
    }
}

#[test]
fn a_failed_attempt_is_due_again_after_twenty_hours() {
    for state in [
        ScanState::Failed,
        ScanState::Interrupted,
        ScanState::Started,
    ] {
        for (attempts, after, want) in [
            (1, 20 * HOUR - 1, false),
            (1, 20 * HOUR, true),
            (2, 20 * HOUR, true),
            (3, 20 * HOUR, false),
            (3, 2000 * HOUR, false),
        ] {
            let old = [(0, record(state, T0, attempts))];
            let got = due(&mut ptz(1), &old, T0 + after);
            assert_eq!(!got.is_empty(), want, "{state:?} {attempts} {after}");
        }
    }
}

#[test]
fn a_clock_that_went_backwards_makes_nothing_due() {
    let old = [(0, record(ScanState::Failed, T0, 1))];
    assert!(due(&mut ptz(1), &old, T0 - 1).is_empty());
    assert!(due(&mut ptz(1), &old, 0).is_empty());
}

#[test]
fn a_camera_without_presets_a_picture_or_known_moves_is_not_due() {
    let mut st = ptz(4);
    st.presets.remove(&dev(0));
    st.tiles.remove(&dev(1));
    st.sitemap.ptz_caps.remove(&dev(2));
    assert_eq!(due(&mut st, &[], T0), [dev(3)]);
}

#[test]
fn a_camera_that_cannot_move_is_not_due() {
    let mut st = ptz(1);
    st.sitemap.ptz_caps.insert(dev(0), PtzCaps::default());
    assert!(due(&mut st, &[], T0).is_empty());
}

#[test]
fn a_camera_that_turns_gets_one_relative_row_from_its_first_preset() {
    let mut st = ptz(1);
    assert_eq!(due(&mut st, &[], T0).len(), 1);
    let (_, plan) = due_plans(&st, T0).remove(0);
    assert_eq!(plan.home.id, PresetId::new("1"));
    let cfg = crate::state::scan::ScanConfig {
        presets: (1..=4).map(|i| PresetId::new(i.to_string())).collect(),
        home: PresetId::new("1"),
        mode: crate::state::scan::ConfigMode::Relative {
            rows: 1,
            skip_steps: Vec::new(),
        },
        hfov_prior_deg: crate::state::scan::DEFAULT_HFOV_DEG,
    };
    let want = crate::state::scan::plan(&turning(), &cfg).expect("a plan");
    assert_eq!(format!("{plan:?}"), format!("{want:?}"));
}

#[test]
fn a_camera_with_presets_only_visits_the_first_stops() {
    let mut st = ptz(1);
    let caps = PtzCaps {
        presets: true,
        ..PtzCaps::default()
    };
    st.sitemap.ptz_caps.insert(dev(0), caps);
    let one = st.presets[&dev(0)][0].clone();
    let many = (1..=30).map(|i| camdeck_core::traits::Preset {
        id: PresetId::new(i.to_string()),
        ..one.clone()
    });
    st.presets.insert(dev(0), many.collect());
    assert_eq!(due(&mut st, &[], T0).len(), 1);
    let (_, plan) = due_plans(&st, T0).remove(0);
    assert_eq!(plan.home.id, PresetId::new("1"));
    assert!(matches!(plan.kind, PlanKind::Presets(_)), "{plan:?}");
    assert!(!plan.truncated, "at most {MAX_STOPS} stops are asked for");
}

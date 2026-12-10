//! The capability check and plan building.

use camdeck_core::caps::PtzCaps;
use camdeck_core::ids::PresetId;

use super::super::{ConfigMode, MAX_STOPS, PlanError, PlanKind, ScanConfig, can_scan, plan};
use super::sim::{caps, ids};

fn config(presets: u32, home: &str, mode: ConfigMode) -> ScanConfig {
    ScanConfig {
        presets: ids(presets),
        home: PresetId::new(home),
        mode,
        hfov_prior_deg: 60.0,
    }
}

fn stops(list: &[u32]) -> ConfigMode {
    ConfigMode::Presets {
        stops: list.iter().map(|i| PresetId::new(i.to_string())).collect(),
    }
}

fn numbers(kind: &PlanKind) -> Vec<u32> {
    match kind {
        PlanKind::Presets(list) => list.iter().map(|p| p.number).collect(),
        PlanKind::Relative(_) => panic!("not a preset plan"),
    }
}

#[test]
fn the_capability_check_needs_a_preset_to_park_at() {
    let presets_only = PtzCaps {
        presets: true,
        ..PtzCaps::default()
    };
    let continuous_only = PtzCaps {
        continuous: true,
        ..PtzCaps::default()
    };
    assert!(can_scan(&caps(), 1), "continuous plus one preset");
    assert!(!can_scan(&caps(), 0), "no preset to park at");
    assert!(can_scan(&presets_only, 2));
    assert!(
        !can_scan(&presets_only, 1),
        "one preset alone gives one frame"
    );
    assert!(!can_scan(&continuous_only, 3), "presets not supported");
}

#[test]
fn preset_stops_are_deduplicated_and_visited_nearest_first() {
    let p = plan(&caps(), &config(4, "1", stops(&[4, 2, 4, 3]))).unwrap();
    assert_eq!(numbers(&p.kind), vec![2, 3, 4]);
    assert_eq!(p.home.number, 1);
    assert!(!p.truncated);
    let p = plan(&caps(), &config(4, "3", stops(&[1, 4, 2]))).unwrap();
    assert_eq!(
        numbers(&p.kind),
        vec![2, 1, 4],
        "ties go to the lower number"
    );
}

#[test]
fn too_many_presets_are_cut_to_the_move_budget() {
    let all: Vec<u32> = (1..=20).collect();
    let p = plan(&caps(), &config(20, "1", stops(&all))).unwrap();
    assert_eq!(numbers(&p.kind).len(), MAX_STOPS);
    assert!(p.truncated);
    assert_eq!(p.summary().moves, 15, "the park makes fifteen");
}

#[test]
fn bad_configs_are_rejected() {
    let presets_only = PtzCaps {
        presets: true,
        ..PtzCaps::default()
    };
    let relative = ConfigMode::Relative {
        rows: 1,
        skip_steps: Vec::new(),
    };
    let cases = [
        (caps(), config(0, "1", stops(&[1])), PlanError::NoPresets),
        (caps(), config(4, "9", stops(&[1])), PlanError::HomeMissing),
        (caps(), config(4, "1", stops(&[7])), PlanError::StopMissing),
        (caps(), config(4, "1", stops(&[])), PlanError::NoStops),
        (
            presets_only,
            config(4, "1", relative),
            PlanError::NoContinuous,
        ),
        (
            caps(),
            config(
                4,
                "1",
                ConfigMode::Relative {
                    rows: 3,
                    skip_steps: Vec::new(),
                },
            ),
            PlanError::BadRows,
        ),
    ];
    for (caps, cfg, want) in cases {
        assert_eq!(plan(&caps, &cfg), Err(want));
    }
}

#[test]
fn the_summary_counts_stops_and_the_park() {
    let p = plan(&caps(), &config(4, "1", stops(&[2, 3]))).unwrap();
    let summary = p.summary();
    assert_eq!(summary.moves, 3);
    assert!(summary.secs > 0);
    let relative = ConfigMode::Relative {
        rows: 1,
        skip_steps: Vec::new(),
    };
    let p = plan(&caps(), &config(4, "1", relative)).unwrap();
    assert!(p.summary().moves <= 15);
}

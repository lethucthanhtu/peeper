use std::time::{Duration, Instant};

use crate::RETENTION;

use super::*;

const FRAME: f32 = 0.5; // 2 fps

fn det(foot: [f32; 2]) -> Det {
    let (h, w) = (0.2, 0.08);
    Det {
        rect: [foot[0] - w / 2.0, foot[1] - h, foot[0] + w / 2.0, foot[1]],
        class: Class::Person,
        score: 0.9,
    }
}

fn det_of(class: Class, foot: [f32; 2]) -> Det {
    Det { class, ..det(foot) }
}

fn sized_det(foot: [f32; 2], scale: f32) -> Det {
    let w = scale.min(0.8);
    Det {
        rect: [
            foot[0] - w / 2.0,
            foot[1] - scale,
            foot[0] + w / 2.0,
            foot[1],
        ],
        class: Class::Person,
        score: 0.9,
    }
}

fn at(t0: Instant, frame: u32) -> Instant {
    t0 + Duration::from_secs_f32(FRAME * frame as f32)
}

fn id_of(tr: &Tracker, det_idx: usize) -> Option<TrackId> {
    tr.assignments()
        .iter()
        .find(|(i, _)| *i == det_idx)
        .map(|(_, id)| *id)
}

#[test]
fn constant_velocity_walker_is_one_id() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let mut ids = Vec::new();
    let (mut started, mut ended) = (0, 0);
    for f in 0..30 {
        let foot = [0.1 + 0.02 * f as f32, 0.5 + 0.005 * f as f32];
        for ev in tr.update(&[det(foot)], at(t0, f)) {
            match ev {
                TrackEvent::Started { .. } => started += 1,
                TrackEvent::Ended { .. } => ended += 1,
            }
        }
        ids.push(id_of(&tr, 0));
    }
    assert!(ids[0].is_some());
    assert!(
        ids.iter().all(|i| *i == ids[0]),
        "one id for the whole walk"
    );
    assert_eq!((started, ended), (1, 0));
    assert_eq!(tr.len(), 1);
}

#[test]
fn started_needs_two_hits() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    assert!(tr.update(&[det([0.3, 0.5])], at(t0, 0)).is_empty());
    let evs = tr.update(&[det([0.32, 0.5])], at(t0, 1));
    match evs.as_slice() {
        [TrackEvent::Started { at, .. }] => {
            assert!(
                (at[0] - 0.3).abs() < 1e-4 && (at[1] - 0.5).abs() < 1e-4,
                "first foot point"
            );
        }
        other => panic!("expected one Started, got {other:?}"),
    }
    // A one-frame ghost never confirms and ends silently.
    let mut tr = Tracker::new();
    assert!(tr.update(&[det([0.7, 0.5])], at(t0, 0)).is_empty());
    assert!(tr.update(&[], at(t0, 1)).is_empty());
    assert!(tr.update(&[], at(t0, 20)).is_empty());
    assert!(tr.is_empty());
}

#[test]
fn crossing_walkers_keep_ids() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let (mut id_a, mut id_b) = (None, None);
    for f in 0..24u32 {
        let a = [0.2 + 0.02 * f as f32, 0.50];
        let b = [0.8 - 0.02 * f as f32, 0.52];
        // B is hidden behind A for three frames while they cross.
        let occluded = (14..17).contains(&f);
        let dets: Vec<Det> = if occluded {
            vec![det(a)]
        } else {
            vec![det(a), det(b)]
        };
        tr.update(&dets, at(t0, f));
        let ia = id_of(&tr, 0);
        let ib = if occluded { None } else { id_of(&tr, 1) };
        if f == 3 {
            (id_a, id_b) = (ia, ib);
            assert!(id_a.is_some() && id_b.is_some() && id_a != id_b);
        }
        if f > 3 {
            assert_eq!(ia, id_a, "walker A keeps its id at frame {f}");
            if !occluded {
                assert_eq!(ib, id_b, "walker B keeps its id at frame {f}");
            }
        }
    }
    assert_eq!(tr.len(), 2, "no ghost tracks were left behind");
}

#[test]
fn ended_has_the_foot_speed_of_the_walker() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    // 0.02 per frame along x at 2 fps is 0.04 per second.
    for f in 0..8u32 {
        tr.update(&[det([0.2 + 0.02 * f as f32, 0.5])], at(t0, f));
    }
    let evs = tr.update(&[], at(t0, 7) + Duration::from_secs(5));
    match evs.as_slice() {
        [TrackEvent::Ended { speed, .. }] => assert!((speed - 0.04).abs() < 0.005, "{speed}"),
        other => panic!("expected one Ended, got {other:?}"),
    }
}

#[test]
fn a_track_that_never_moved_ends_with_zero_speed() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    for f in 0..6u32 {
        tr.update(&[det([0.5, 0.5])], at(t0, f));
    }
    let evs = tr.update(&[], at(t0, 5) + Duration::from_secs(5));
    match evs.as_slice() {
        [TrackEvent::Ended { speed, .. }] => assert!(*speed < 1e-3, "{speed}"),
        other => panic!("expected one Ended, got {other:?}"),
    }
}

#[test]
fn ended_has_heading_within_10deg() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let theta = 30.0_f32.to_radians();
    let mut last = [0.0; 2];
    for f in 0..8u32 {
        last = [
            0.2 + 0.02 * theta.cos() * f as f32,
            0.3 + 0.02 * theta.sin() * f as f32,
        ];
        tr.update(&[det(last)], at(t0, f));
    }
    // The walker leaves the view; five seconds later the track ends.
    let evs = tr.update(&[], at(t0, 7) + Duration::from_secs(5));
    match evs.as_slice() {
        [
            TrackEvent::Ended {
                at, heading, class, ..
            },
        ] => {
            assert_eq!(*class, Class::Person);
            assert!((at[0] - last[0]).abs() < 1e-3 && (at[1] - last[1]).abs() < 1e-3);
            assert!(
                (heading - theta).abs() < 10.0_f32.to_radians(),
                "heading {heading}"
            );
        }
        other => panic!("expected one Ended, got {other:?}"),
    }
    assert!(tr.is_empty());
}

#[test]
fn tracks_wiped_after_10_minutes() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    for f in 0..4u32 {
        tr.update(&[det([0.2 + 0.02 * f as f32, 0.5])], at(t0, f));
    }
    assert_eq!(tr.len(), 1);
    tr.update(&[], t0 + Duration::from_secs(601));
    assert!(tr.is_empty(), "nothing older than 10 minutes is kept");
}

#[test]
fn expire_uses_the_birth_boundary_even_after_a_later_observation() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    tr.update(&[det([0.2, 0.5])], t0);
    let last_obs = t0 + Duration::from_millis(250);
    tr.update(&[det([0.22, 0.5])], last_obs);
    assert_eq!(tr.len(), 1);

    tr.expire(t0 + RETENTION - Duration::from_millis(1));
    assert_eq!(tr.len(), 1);
    tr.expire(t0 + RETENTION);
    assert!(tr.is_empty());
}

#[test]
fn update_expires_at_exact_retention_since_last_observation() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    tr.update(&[det([0.2, 0.5])], t0);
    let original = id_of(&tr, 0).expect("first frame starts a track");
    tr.update(&[det([0.2, 0.5])], t0 + RETENTION);
    assert_ne!(id_of(&tr, 0), Some(original));
}

#[test]
fn continuously_observed_track_is_forgotten_without_an_exit_at_birth_retention() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let mut events = tr.update(&[det([0.2, 0.5])], t0);
    let original = id_of(&tr, 0).expect("first frame starts a track");
    for second in 1..=599 {
        events.extend(tr.update(&[det([0.2, 0.5])], t0 + Duration::from_secs(second)));
    }
    assert_eq!(id_of(&tr, 0), Some(original));
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, TrackEvent::Started { .. }))
            .count(),
        1
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, TrackEvent::Ended { .. }))
            .count(),
        0
    );

    tr.expire(t0 + RETENTION - Duration::from_millis(1));
    assert_eq!(tr.len(), 1);
    tr.expire(t0 + RETENTION);
    assert_eq!(tr.len(), 0);

    let restarted = tr.update(&[det([0.2, 0.5])], t0 + RETENTION);
    assert_ne!(
        id_of(&tr, 0),
        Some(original),
        "the still-visible person starts a new retained identity"
    );
    let confirmed = tr.update(
        &[det([0.2, 0.5])],
        t0 + RETENTION + Duration::from_millis(250),
    );
    assert!(matches!(
        confirmed.as_slice(),
        [TrackEvent::Started { id, .. }] if *id != original
    ));
    assert!(
        restarted.is_empty(),
        "the first hit is an unconfirmed track"
    );
}

#[test]
fn retention_rebirth_is_marked_only_for_a_nearby_continuation() {
    let t0 = Instant::now();
    let confirm = |tr: &mut Tracker, d: Det, at: Instant| {
        assert!(tr.update(&[d], at).is_empty());
        tr.update(&[d], at + Duration::from_millis(250))
    };

    let mut nearby = retention_marker(t0);
    assert!(matches!(
        confirm(&mut nearby, det([0.2, 0.5]), t0 + RETENTION).as_slice(),
        [TrackEvent::Started {
            retention_continuation: true,
            ..
        }]
    ));

    let mut distant = retention_marker(t0);
    assert!(matches!(
        confirm(&mut distant, det([0.8, 0.5]), t0 + RETENTION).as_slice(),
        [TrackEvent::Started {
            retention_continuation: false,
            ..
        }]
    ));

    let mut wrong_class = retention_marker(t0);
    assert!(matches!(
        confirm(
            &mut wrong_class,
            det_of(Class::Vehicle, [0.2, 0.5]),
            t0 + RETENTION
        )
        .as_slice(),
        [TrackEvent::Started {
            retention_continuation: false,
            ..
        }]
    ));

    let mut expired = retention_marker(t0);
    let after_marker = t0 + RETENTION + MAX_AGE;
    expired.expire(after_marker);
    assert!(matches!(
        confirm(&mut expired, det([0.2, 0.5]), after_marker).as_slice(),
        [TrackEvent::Started {
            retention_continuation: false,
            ..
        }]
    ));
}

fn retention_marker(t0: Instant) -> Tracker {
    let mut tr = Tracker::new();
    tr.update(&[det([0.2, 0.5])], t0);
    tr.update(&[det([0.2, 0.5])], t0 + Duration::from_millis(250));
    tr.update(
        &[det([0.2, 0.5])],
        t0 + RETENTION - Duration::from_millis(250),
    );
    tr.expire(t0 + RETENTION);
    assert!(tr.is_empty(), "retention cuts the confirmed track");
    tr
}

#[test]
fn continuation_marker_expires_from_the_last_observation() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let marker_expiry = t0 + RETENTION - Duration::from_millis(250) + MAX_AGE;

    assert_eq!(
        tr.next_expiry(t0 + RETENTION),
        Some(Duration::from_millis(2750)),
        "the marker remains only until the retained track's final observation plus MAX_AGE"
    );
    tr.expire(marker_expiry);
    assert_eq!(tr.next_expiry(marker_expiry), None);
}

#[test]
fn a_claimed_continuation_survives_marker_expiry_until_confirmation() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let claim_at = t0 + RETENTION + MAX_AGE - Duration::from_millis(300);
    let confirm_at = claim_at + Duration::from_millis(250);
    let detection = det([0.2, 0.5]);

    assert!(tr.update(&[detection], claim_at).is_empty());
    let events = tr.update(&[detection], confirm_at);

    assert!(matches!(
        events.as_slice(),
        [TrackEvent::Started {
            retention_continuation: true,
            ..
        }]
    ));
}

#[test]
fn expire_drops_an_expired_marker_when_its_tentative_claimer_is_removed() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let claimed_at = t0 + RETENTION;
    assert!(tr.update(&[det([0.2, 0.5])], claimed_at).is_empty());
    assert_eq!(
        tr.continuations.len(),
        1,
        "the tentative track claims the marker"
    );

    tr.expire(claimed_at + RETENTION);

    assert!(
        tr.continuations.is_empty(),
        "a marker whose tentative claimer expired follows its own expiry"
    );
}

#[test]
fn expire_dropping_a_tentative_claimer_restores_marker_wakeup() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let claimed_at = t0 + RETENTION;
    assert!(tr.update(&[det([0.2, 0.5])], claimed_at).is_empty());
    let dropped_at = claimed_at + Duration::from_millis(250);

    assert!(tr.update(&[], dropped_at).is_empty());

    assert_eq!(
        tr.next_expiry(dropped_at),
        Some(Duration::from_millis(2500)),
        "the marker's own expiry remains scheduled after its tentative claimer is removed"
    );
    assert!(
        tr.update(&[det([0.2, 0.5])], dropped_at + Duration::from_millis(250))
            .is_empty()
    );
    assert!(
        tr.continuations[0].claimed_by.is_some(),
        "a new track at the same place can reclaim the released marker"
    );
}

#[test]
fn continuation_marker_uses_the_cut_tracks_scale() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let small = sized_det([0.2, 0.5], 0.1);
    tr.update(&[small], t0);
    tr.update(&[small], t0 + Duration::from_millis(250));
    tr.update(&[small], t0 + RETENTION - Duration::from_millis(250));
    tr.expire(t0 + RETENTION);

    let large_far = sized_det([0.75, 0.5], 0.8);
    assert!(tr.update(&[large_far], t0 + RETENTION).is_empty());
    let events = tr.update(&[large_far], t0 + RETENTION + Duration::from_millis(250));
    assert!(matches!(
        events.as_slice(),
        [TrackEvent::Started {
            retention_continuation: false,
            ..
        }]
    ));
}

#[test]
fn continuation_marker_claims_the_nearest_new_detection_not_input_order() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let far = det([0.27, 0.5]);
    let near = det([0.21, 0.5]);
    assert!(tr.update(&[far, near], t0 + RETENTION).is_empty());

    let events = tr.update(&[far, near], t0 + RETENTION + Duration::from_millis(250));
    assert_eq!(events.len(), 2);
    assert!(events.iter().any(|event| matches!(
        event,
        TrackEvent::Started {
            at,
            retention_continuation: false,
            ..
        } if (at[0] - 0.27).abs() < 1e-4
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        TrackEvent::Started {
            at,
            retention_continuation: true,
            ..
        } if (at[0] - 0.21).abs() < 1e-4
    )));
}

#[test]
fn confirming_a_continuation_consumes_its_marker() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let first = det([0.2, 0.5]);
    assert!(tr.update(&[first], t0 + RETENTION).is_empty());
    let events = tr.update(&[first], t0 + RETENTION + Duration::from_millis(250));

    assert!(matches!(
        events.as_slice(),
        [TrackEvent::Started {
            retention_continuation: true,
            ..
        }]
    ));
    assert!(tr.continuations.is_empty());
}

#[test]
fn continuation_markers_claim_several_new_detections_one_to_one_by_nearest_distance() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let original = [det([0.2, 0.5]), det([0.8, 0.5])];
    tr.update(&original, t0);
    tr.update(&original, t0 + Duration::from_millis(250));
    tr.update(&original, t0 + RETENTION - Duration::from_millis(250));
    tr.expire(t0 + RETENTION);

    let far_left = det([0.27, 0.5]);
    let near_right = det([0.79, 0.5]);
    let near_left = det([0.21, 0.5]);
    let reborn = [far_left, near_right, near_left];
    assert!(tr.update(&reborn, t0 + RETENTION).is_empty());
    let events = tr.update(&reborn, t0 + RETENTION + Duration::from_millis(250));

    assert_eq!(
        events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    TrackEvent::Started {
                        retention_continuation: true,
                        ..
                    }
                )
            })
            .count(),
        2,
        "each marker continues its nearest new track"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        TrackEvent::Started {
            at,
            retention_continuation: true,
            ..
        } if (at[0] - 0.21).abs() < 1e-4
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        TrackEvent::Started {
            at,
            retention_continuation: true,
            ..
        } if (at[0] - 0.79).abs() < 1e-4
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        TrackEvent::Started {
            at,
            retention_continuation: false,
            ..
        } if (at[0] - 0.27).abs() < 1e-4
    )));
}

#[test]
fn a_ghost_does_not_consume_a_continuation_marker() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let real = det([0.2, 0.5]);
    assert!(tr.update(&[real], t0 + RETENTION).is_empty());
    assert!(
        tr.update(&[], t0 + RETENTION + Duration::from_millis(250))
            .is_empty()
    );
    assert!(
        tr.update(&[real], t0 + RETENTION + Duration::from_millis(500))
            .is_empty()
    );

    let events = tr.update(&[real], t0 + RETENTION + Duration::from_millis(750));
    assert!(matches!(
        events.as_slice(),
        [TrackEvent::Started {
            retention_continuation: true,
            ..
        }]
    ));
}

#[test]
fn two_tentative_tracks_cannot_both_claim_one_continuation_marker() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let first = det([0.21, 0.5]);
    let second = det([0.27, 0.5]);
    assert!(tr.update(&[first], t0 + RETENTION).is_empty());
    tr.tracks[0].hits = 0;

    let events = tr.update(
        &[first, second],
        t0 + RETENTION + Duration::from_millis(250),
    );
    assert!(events.is_empty(), "both candidates remain tentative");
    assert_eq!(tr.tracks.len(), 2);
    assert_eq!(
        tr.continuations
            .iter()
            .filter(|marker| marker.claimed_by.is_some())
            .count(),
        1,
        "the later tentative track cannot claim an already-claimed marker"
    );
    let first_id = tr.tracks[0].id;
    assert!(tr.tracks[0].continuation.is_some());
    assert!(
        tr.continuations[0].claimed_by == Some(first_id),
        "the later tentative track cannot take ownership of the claimed marker"
    );

    let events = tr.update(
        &[first, second],
        t0 + RETENTION + Duration::from_millis(500),
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| {
                matches!(
                    event,
                    TrackEvent::Started {
                        retention_continuation: true,
                        ..
                    }
                )
            })
            .count(),
        1,
        "one marker can suppress only one confirmed successor"
    );
}

#[test]
fn next_expiry_includes_an_unclaimed_continuation_marker() {
    let t0 = Instant::now();
    let tr = retention_marker(t0);
    assert_eq!(
        tr.next_expiry(t0 + RETENTION),
        Some(Duration::from_millis(2750))
    );
}

#[test]
fn next_expiry_uses_the_tentative_claimers_limit_before_the_marker_expires() {
    let t0 = Instant::now();
    let mut tr = retention_marker(t0);
    let claimed_at = t0 + RETENTION;

    assert!(tr.update(&[det([0.2, 0.5])], claimed_at).is_empty());
    assert!(
        tr.continuations[0].expires > claimed_at,
        "the claimed marker has not expired yet"
    );
    assert!(tr.continuations[0].claimed_by.is_some());
    assert_eq!(
        tr.next_expiry(claimed_at),
        Some(RETENTION),
        "the tentative claimer's own retention limit is the next expiry"
    );
}

#[test]
fn next_expiry_uses_last_observation_when_its_boundary_is_earlier() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    tr.update(&[det([0.2, 0.5])], t0 + Duration::from_secs(300));
    tr.update(&[det([0.2, 0.5])], t0);

    let delay = tr
        .next_expiry(t0 + RETENTION - Duration::from_secs(1))
        .expect("the regressed last-observation boundary is the earliest expiry");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(tr.next_expiry(t0 + RETENTION), None);
    tr.expire(t0 + RETENTION);
    assert!(
        tr.is_empty(),
        "last-observation expiry wins 300 seconds early"
    );
}

#[test]
fn next_expiry_wakes_at_birth_retention() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    tr.update(&[det([0.2, 0.5])], t0);
    tr.update(&[det([0.2, 0.5])], t0 + Duration::from_millis(250));

    let delay = tr
        .next_expiry(t0 + RETENTION - Duration::from_secs(1))
        .expect("the live track has an expiry");
    assert!(delay > Duration::from_millis(1) && delay <= Duration::from_secs(1));
    assert_eq!(delay, Duration::from_secs(1));
    assert_eq!(tr.next_expiry(t0 + RETENTION), None);
}

#[test]
fn boxes_far_outside_the_frame_never_start_a_track() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let far = |rect: [f32; 4]| Det {
        rect,
        class: Class::Person,
        score: 0.9,
    };
    let boxes = [
        far([10.0, 10.0, 11.0, 11.0]),
        far([-5.0, -5.0, -4.0, -4.0]),
        far([0.2, 0.2, 1.6, 0.9]),
        far([-0.6, 0.2, 0.3, 0.9]),
    ];
    for f in 0..4 {
        assert!(tr.update(&boxes, at(t0, f)).is_empty());
        assert!(tr.assignments().is_empty());
        assert!(tr.is_empty());
    }
}

#[test]
fn boxes_slightly_past_the_edge_are_still_tracked() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    let edge = Det {
        rect: [-0.1, 0.5, 0.05, 0.9],
        class: Class::Person,
        score: 0.9,
    };
    tr.update(&[edge], at(t0, 0));
    assert_eq!(tr.len(), 1);
}

#[test]
fn motion_is_the_mean_over_the_recent_observations() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    for f in 0..8 {
        tr.update(
            &[det([0.1 + 0.02 * f as f32, 0.5 + 0.01 * f as f32])],
            at(t0, f),
        );
    }
    let id = id_of(&tr, 0).expect("a track");
    let m = tr.motion(id).expect("a moving track");
    let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() < 1e-4;
    assert!(near(m.foot, [0.24, 0.57]), "{m:?}");
    assert!(near(m.velocity, [0.04, 0.02]), "{m:?}");
    assert!((m.over_s - 4.0 * FRAME).abs() < 1e-4, "{m:?}");
    assert_eq!(tr.class(id), Some(Class::Person));
    assert_eq!(tr.class(TrackId::fresh()), None);
}

#[test]
fn a_new_missed_or_unknown_track_has_no_motion() {
    let t0 = Instant::now();
    let mut tr = Tracker::new();
    tr.update(&[det([0.3, 0.5])], at(t0, 0));
    let id = id_of(&tr, 0).expect("a track");
    assert_eq!(tr.motion(id), None, "one observation");
    tr.update(&[det([0.32, 0.5])], at(t0, 1));
    assert!(tr.motion(id).is_some());
    assert_eq!(tr.motion(TrackId::fresh()), None, "not a live track");
    tr.update(&[], at(t0, 2));
    assert_eq!(tr.motion(id), None, "not seen in the last frame");
}

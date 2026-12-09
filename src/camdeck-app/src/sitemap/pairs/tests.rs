use camdeck_geo::PinholeCamera;
use camdeck_geo::solve::{PairEvidence, WeightedEvidence, solve_weighted};
use camdeck_sitemap::pairing::LONE_CONFIDENCE;
use camdeck_sitemap::{CameraKey, Hist};

use super::*;
use crate::sitemap::Look;

const SIZE: (u32, u32) = (1280, 720);
const RED: [u8; 3] = [200, 20, 20];
const BLUE: [u8; 3] = [20, 20, 200];
/// Camera b stands this far to the right of camera a, looking the same way.
const SHIFT: [f32; 2] = [4.0, 0.0];

/// A camera with the default lens, mounted 3 m up and tilted 30 degrees (its unmeasured
/// defaults), that saw a person at each of `feet` (pixels) in stills 0, 1, 2...
fn camera(name: &str, feet: &[[f32; 2]]) -> CameraAnalysis {
    let mut c = CameraAnalysis::unmeasured(CameraKey(name.to_owned()));
    c.size = SIZE;
    c.seen = feet
        .iter()
        .enumerate()
        .map(|(i, &foot)| Sighting {
            still: i as u8,
            foot,
            look: None,
        })
        .collect();
    c
}

/// The pixel in which a default camera sees the ground point `g`.
fn pixel(g: [f32; 2]) -> [f32; 2] {
    let p: PinholeCamera = camera("base", &[]).pinhole().expect("a usable camera");
    p.ground_to_image(g).expect("in front of the camera")
}

/// A synthetic look: a picture of one flat colour.
fn look(colour: [u8; 3]) -> Option<Look> {
    let data: Vec<u8> = (0..16)
        .flat_map(|_| [colour[2], colour[1], colour[0], 255])
        .collect();
    Hist::from_bgra(&data, 4, 4, 16, [0.0, 0.0, 1.0, 1.0]).map(Look::new)
}

/// One person's ground points over four stills.
fn walk() -> [[f32; 2]; 4] {
    [[-1.0, 4.0], [0.5, 5.0], [2.0, 6.5], [3.0, 5.5]]
}

/// Another person's, in the same four stills.
fn other_walk() -> [[f32; 2]; 4] {
    [[3.0, 8.0], [1.5, 9.0], [-2.0, 7.0], [-1.5, 6.0]]
}

/// Where camera b sees the ground point `g` of camera a's frame.
fn in_b(g: [f32; 2]) -> [f32; 2] {
    pixel([g[0] - SHIFT[0], g[1] - SHIFT[1]])
}

/// Two cameras that both saw two people in each of four stills, one in a red coat and one in a
/// blue one. Camera b lists them in the opposite order, so index alone would pair strangers.
fn crowd() -> (CameraAnalysis, CameraAnalysis) {
    let (mut a, mut b) = (camera("a", &[]), camera("b", &[]));
    let people = [(walk(), RED), (other_walk(), BLUE)];
    for still in 0..4u8 {
        for (route, colour) in &people {
            a.seen.push(Sighting {
                still,
                foot: pixel(route[usize::from(still)]),
                look: look(*colour),
            });
        }
        for (route, colour) in people.iter().rev() {
            b.seen.push(Sighting {
                still,
                foot: in_b(route[usize::from(still)]),
                look: look(*colour),
            });
        }
    }
    (a, b)
}

/// The points of the one link `evidence` holds.
fn points(evidence: &[WeightedEvidence]) -> &[([f32; 2], [f32; 2])] {
    let Some(WeightedEvidence {
        evidence: PairEvidence::SharedPoints(pairs),
        ..
    }) = evidence.first()
    else {
        panic!("no link");
    };
    pairs
}

#[test]
fn a_person_seen_by_both_cameras_links_them_at_the_true_offset() {
    let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(g)).collect();
    let b_feet: Vec<[f32; 2]> = walk().iter().map(|&g| in_b(g)).collect();
    let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
    let evidence = pair_evidence(&[&a, &b], false);
    assert_eq!(evidence.len(), 1);
    let placed = solve_weighted(2, &evidence);
    let p = placed[1].expect("camera b is placed").position.value;
    assert!(
        (p[0] - SHIFT[0]).abs() < 0.3 && (p[1] - SHIFT[1]).abs() < 0.3,
        "{p:?}"
    );
}

#[test]
fn strangers_that_do_not_move_together_make_no_link() {
    let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(g)).collect();
    // Camera b saw somebody else, walking in another order and another direction.
    let order = [[3.0, 6.5], [-2.0, 4.0], [1.0, 8.0], [-1.0, 5.0]];
    let b_feet: Vec<[f32; 2]> = order.iter().map(|&g| pixel(g)).collect();
    let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
    assert!(pair_evidence(&[&a, &b], false).is_empty());
}

#[test]
fn too_few_shared_stills_make_no_link() {
    let feet: Vec<[f32; 2]> = walk().iter().take(2).map(|&g| pixel(g)).collect();
    let (a, b) = (camera("a", &feet), camera("b", &feet));
    assert!(pair_evidence(&[&a, &b], false).is_empty());
}

#[test]
fn a_person_who_stood_still_makes_no_link() {
    let still = pixel([0.0, 5.0]);
    let (a, b) = (camera("a", &[still; 4]), camera("b", &[still; 4]));
    assert!(pair_evidence(&[&a, &b], false).is_empty());
}

#[test]
fn stills_are_matched_by_number_not_by_position() {
    let mut a = camera("a", &[]);
    let mut b = camera("b", &[]);
    for (i, g) in walk().iter().enumerate() {
        // Camera b missed still 1.
        a.seen.push(Sighting {
            still: i as u8,
            foot: pixel(*g),
            look: None,
        });
        if i != 1 {
            b.seen.push(Sighting {
                still: i as u8,
                foot: pixel(*g),
                look: None,
            });
        }
    }
    assert_eq!(points(&pair_evidence(&[&a, &b], false)).len(), 3);
}

#[test]
fn a_camera_without_a_picture_size_gives_no_points() {
    let mut a = camera("a", &[[640.0, 500.0]; 4]);
    a.size = (0, 0);
    let b = camera("b", &[[640.0, 500.0]; 4]);
    assert!(pair_evidence(&[&a, &b], false).is_empty());
}

#[test]
fn a_crowd_of_two_pairs_by_look_when_appearance_is_on() {
    let (a, b) = crowd();
    let evidence = pair_evidence(&[&a, &b], true);
    // Two people in each of four stills: eight points, every one with its own double.
    assert_eq!(points(&evidence).len(), 8);
    let placed = solve_weighted(2, &evidence);
    let p = placed[1].expect("camera b is placed").position.value;
    assert!(
        (p[0] - SHIFT[0]).abs() < 0.3 && (p[1] - SHIFT[1]).abs() < 0.3,
        "{p:?}"
    );
}

#[test]
fn a_crowd_makes_no_pairs_when_appearance_is_off() {
    let (a, b) = crowd();
    assert!(pair_evidence(&[&a, &b], false).is_empty());
}

#[test]
fn with_appearance_off_only_the_lone_stills_of_a_mixed_run_pair() {
    let (mut a, mut b) = crowd();
    // Stills 4, 5 and 6: only the first person, alone in both cameras.
    for still in 4..7u8 {
        let g = walk()[usize::from(still) - 3];
        a.seen.push(Sighting {
            still,
            foot: pixel(g),
            look: look(RED),
        });
        b.seen.push(Sighting {
            still,
            foot: in_b(g),
            look: look(RED),
        });
    }
    let off = pair_evidence(&[&a, &b], false);
    assert_eq!(points(&off).len(), 3);
    let on = pair_evidence(&[&a, &b], true);
    assert_eq!(points(&on).len(), 11);
}

#[test]
fn a_missing_look_falls_back_to_the_lone_rule() {
    let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(g)).collect();
    let b_feet: Vec<[f32; 2]> = walk().iter().map(|&g| in_b(g)).collect();
    let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
    // Appearance is on, but no histogram was taken.
    assert_eq!(points(&pair_evidence(&[&a, &b], true)).len(), 4);
}

#[test]
fn lone_pairs_without_looks_carry_the_lone_confidence() {
    let a_feet: Vec<[f32; 2]> = walk().iter().map(|&g| pixel(g)).collect();
    let b_feet: Vec<[f32; 2]> = walk().iter().map(|&g| in_b(g)).collect();
    let (a, b) = (camera("a", &a_feet), camera("b", &b_feet));
    let evidence = pair_evidence(&[&a, &b], false);
    assert!((evidence[0].confidence - LONE_CONFIDENCE).abs() < 1e-3);
}

#[test]
fn a_lone_pair_that_also_looks_alike_is_trusted_more() {
    let (mut a, mut b) = (camera("a", &[]), camera("b", &[]));
    for (i, g) in walk().iter().enumerate() {
        a.seen.push(Sighting {
            still: i as u8,
            foot: pixel(*g),
            look: look(RED),
        });
        b.seen.push(Sighting {
            still: i as u8,
            foot: in_b(*g),
            look: look(RED),
        });
    }
    let on = pair_evidence(&[&a, &b], true);
    let off = pair_evidence(&[&a, &b], false);
    assert!(on[0].confidence > off[0].confidence);
    assert!(on[0].confidence <= 1.0);
}

#[test]
fn crowd_evidence_has_a_usable_confidence_and_the_cameras_in_order() {
    let (a, b) = crowd();
    let evidence = pair_evidence(&[&a, &b], true);
    let w = &evidence[0];
    assert_eq!((w.a, w.b), (0, 1));
    assert!(
        w.confidence > 0.0 && w.confidence <= 1.0,
        "{}",
        w.confidence
    );
}

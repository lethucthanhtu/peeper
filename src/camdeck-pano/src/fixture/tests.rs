use image::RgbImage;

use super::*;

fn shot(place: Place, light: Light) -> Shot {
    Shot {
        seed: 7,
        place,
        light,
        yaw_deg: 25.0,
    }
}

fn decode(shot: &Shot) -> RgbImage {
    let bytes = notification_jpeg(shot).expect("encode");
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
        .expect("decode")
        .to_rgb8()
}

fn luma(p: [u8; 3]) -> f64 {
    0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])
}

fn mean_luma(img: &RgbImage) -> f64 {
    let sum: f64 = img.pixels().map(|p| luma(p.0)).sum();
    sum / f64::from(img.width() * img.height())
}

/// The share of the top third that a pixel sky estimator counts as sky.
fn sky_share(img: &RgbImage) -> f64 {
    let (w, step) = (img.width(), (img.width() / 64).max(1));
    let (mut sky, mut total) = (0u32, 0u32);
    for y in 0..img.height() / 3 {
        for x in 0..w - step {
            let p = img.get_pixel(x, y).0;
            let next = img.get_pixel(x + step, y).0;
            total += 1;
            let is_sky = luma(p) >= 110.0
                && i32::from(p[2]) - i32::from(p[0]) >= 15
                && p[2] >= p[1]
                && (luma(next) - luma(p)).abs() <= 12.0;
            sky += u32::from(is_sky);
        }
    }
    f64::from(sky) / f64::from(total)
}

#[test]
fn the_same_shot_gives_the_same_bytes() {
    for place in [Place::Outdoor, Place::Indoor, Place::IndoorWindowSky] {
        let s = shot(place, Light::Day);
        assert_eq!(
            notification_jpeg(&s).expect("a"),
            notification_jpeg(&s).expect("b")
        );
    }
    assert_eq!(
        render(&shot(Place::Outdoor, Light::Night)),
        render(&shot(Place::Outdoor, Light::Night))
    );
}

#[test]
fn a_different_seed_or_yaw_gives_different_bytes() {
    for place in [Place::Outdoor, Place::Indoor] {
        let a = shot(place, Light::Day);
        let seed = Shot { seed: 8, ..a };
        let yaw = Shot { yaw_deg: 60.0, ..a };
        let bytes = notification_jpeg(&a).expect("a");
        assert_ne!(bytes, notification_jpeg(&seed).expect("seed"));
        assert_ne!(bytes, notification_jpeg(&yaw).expect("yaw"));
    }
}

#[test]
fn the_notification_picture_is_364_by_180_and_the_full_frame_is_larger() {
    let img = decode(&shot(Place::Outdoor, Light::Day));
    assert_eq!(img.dimensions(), NOTIFICATION_SIZE);
    assert_eq!(NOTIFICATION_SIZE, (364, 180));
    let full = render(&shot(Place::Outdoor, Light::Day));
    assert_eq!(full.dimensions(), (728, 360));
}

#[test]
fn day_is_clearly_brighter_than_night() {
    for place in [Place::Outdoor, Place::Indoor, Place::IndoorWindowSky] {
        let day = mean_luma(&render(&shot(place, Light::Day)));
        let night = mean_luma(&render(&shot(place, Light::Night)));
        assert!(day > night * 2.5, "{place:?}: day {day} night {night}");
        assert!(night > 2.0, "{place:?}: night is dark but not black");
    }
}

#[test]
fn outdoor_day_has_a_lot_of_sky_in_the_top_third() {
    let s = shot(Place::Outdoor, Light::Day);
    assert!(sky_share(&render(&s)) > 0.3);
    assert!(sky_share(&decode(&s)) > 0.3);
}

#[test]
fn indoor_day_has_no_sky() {
    let s = shot(Place::Indoor, Light::Day);
    assert!(sky_share(&render(&s)) < 0.02);
    assert!(sky_share(&decode(&s)) < 0.02);
}

#[test]
fn a_window_shows_some_sky_in_an_indoor_day_frame() {
    let s = shot(Place::IndoorWindowSky, Light::Day);
    for share in [sky_share(&render(&s)), sky_share(&decode(&s))] {
        assert!((0.05..0.6).contains(&share), "share {share}");
    }
}

#[test]
fn night_never_looks_like_sky() {
    for place in [Place::Outdoor, Place::Indoor, Place::IndoorWindowSky] {
        let s = shot(place, Light::Night);
        assert!(sky_share(&render(&s)) < 0.02, "{place:?}");
        assert!(sky_share(&decode(&s)) < 0.02, "{place:?}");
    }
}

#[test]
fn many_seeds_keep_the_sky_rules() {
    for seed in 0..4 {
        let out = Shot {
            seed,
            yaw_deg: f64::from(seed as u32) * 90.0 - 135.0,
            ..shot(Place::Outdoor, Light::Day)
        };
        assert!(sky_share(&render(&out)) > 0.3, "outdoor seed {seed}");
        let room = Shot {
            place: Place::Indoor,
            ..out
        };
        assert!(sky_share(&render(&room)) < 0.02, "indoor seed {seed}");
    }
}

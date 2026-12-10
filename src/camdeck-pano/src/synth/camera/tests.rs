use futures::executor::block_on;

use super::*;

fn camera(config: FakePtzConfig) -> FakePtzCamera {
    FakePtzCamera::new(Arc::new(Panorama::generate(2, 1200, 600)), config)
}

#[test]
fn a_pulse_moves_by_speed_times_time() {
    let cam = camera(FakePtzConfig::basic());
    cam.pulse(
        PtzVelocity {
            pan: 0.5,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_secs(2),
    );
    assert!(
        (cam.true_pose().yaw - 30.0).abs() < 1e-9,
        "0.5 * 30 deg/s * 2 s"
    );
    cam.pulse(
        PtzVelocity {
            pan: 0.0,
            tilt: -1.0,
            zoom: 0.0,
        },
        Duration::from_secs(1),
    );
    assert!((cam.true_pose().pitch + 30.0).abs() < 1e-9);
}

#[test]
fn speed_error_and_jitter_make_the_camera_miss_its_commands() {
    let mut config = FakePtzConfig::basic();
    config.speed_error = 0.2;
    let cam = camera(config.clone());
    cam.pulse(
        PtzVelocity {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_secs(1),
    );
    assert!((cam.true_pose().yaw - 36.0).abs() < 1e-9);
    config.speed_error = 0.0;
    config.jitter = 0.1;
    let (a, b) = (camera(config.clone()), camera(config));
    for _ in 0..3 {
        a.pulse(
            PtzVelocity {
                pan: 1.0,
                tilt: 0.0,
                zoom: 0.0,
            },
            Duration::from_secs(1),
        );
        b.pulse(
            PtzVelocity {
                pan: 1.0,
                tilt: 0.0,
                zoom: 0.0,
            },
            Duration::from_secs(1),
        );
    }
    assert!(
        (a.true_pose().yaw - 90.0).abs() > 0.01,
        "jitter moves the result"
    );
    assert_eq!(a.true_pose(), b.true_pose(), "same seed, same jitter");
}

#[test]
fn the_device_timeout_stops_a_forgotten_move_and_limits_hold() {
    let mut config = FakePtzConfig::basic();
    config.yaw_limits = Some((-100.0, 100.0));
    let cam = camera(config);
    block_on(cam.continuous_move(
        PtzVelocity {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_secs(1),
    ))
    .expect("move");
    cam.advance(Duration::from_secs(60));
    assert!(
        (cam.true_pose().yaw - 30.0).abs() < 1e-9,
        "the device-side timeout ended the move"
    );
    cam.pulse(
        PtzVelocity {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_secs(10),
    );
    assert!((cam.true_pose().yaw - 100.0).abs() < 1e-9, "end stop");
}

#[test]
fn presets_point_and_the_command_log_follow_the_caps() {
    let mut config = FakePtzConfig::basic();
    config.caps = PtzCaps {
        continuous: true,
        presets: true,
        tap_to_point: true,
        ..PtzCaps::default()
    };
    config.presets = vec![
        ("home".into(), Pose::new(0.0, 0.0)),
        ("door".into(), Pose::new(90.0, 5.0)),
    ];
    let cam = camera(config);
    let presets = block_on(cam.presets()).expect("presets");
    assert_eq!(presets.len(), 2);
    block_on(cam.goto_preset(&presets[1].id)).expect("goto");
    assert!((cam.true_pose().yaw - 90.0).abs() < 1e-9);
    block_on(cam.point(1.0, 0.5)).expect("point");
    assert!(
        (cam.true_pose().yaw - 120.0).abs() < 0.1,
        "the right edge of a 60 degree view is 30 degrees away"
    );
    assert!(block_on(cam.goto_preset(&PresetId::new("9"))).is_err());
    let log = cam.log();
    assert_eq!(log[0].command, FakeCommand::GotoPreset("door".into()));
    assert!(matches!(log[1].command, FakeCommand::Point(..)));

    let plain = camera(FakePtzConfig::basic());
    assert!(block_on(plain.presets()).is_err() && block_on(plain.point(0.5, 0.5)).is_err());
}

#[test]
fn frames_show_where_the_camera_really_points() {
    let cam = camera(FakePtzConfig::basic());
    let before = cam.frame();
    cam.pulse(
        PtzVelocity {
            pan: 1.0,
            tilt: 0.0,
            zoom: 0.0,
        },
        Duration::from_secs(1),
    );
    assert_ne!(before.as_raw(), cam.frame().as_raw());
    assert_eq!(before.dimensions(), (640, 360));
}

//! What an answer changes, and which answers no longer count.

use super::*;

#[test]
fn a_fix_turns_the_drawn_heading_clockwise_for_right_and_wraps() {
    for turned in [30.0, -30.0, 175.0, -175.0, 200.0] {
        let (mut map, look) = one();
        map.answer(1, &look, fix(turned));
        let want = camdeck_sitemap::build::wrap_deg(turned + 180.0) - 180.0;
        let got = map.drawn_turn(1).expect("a heading");
        assert!((got - want).abs() < 0.01, "{turned}: {got}");
        let yaw = map.facing(1, 0).heading().expect("a heading").yaw_deg;
        assert!((0.0..360.0).contains(&yaw), "{yaw}");
    }
}

#[test]
fn a_fix_counts_for_3_minutes_from_the_moment_its_picture_was_asked_for() {
    let (mut map, look) = one();
    map.answer(20, &look, fix(5.0));
    assert_eq!(map.drawn_turn(180), Some(5.0));
    assert_eq!(map.facing(181, 0), Facing::Unknown);
}

#[test]
fn a_failure_keeps_the_last_fix_for_as_long_as_it_counts() {
    let (mut map, look) = one();
    map.answer(0, &look, fix(5.0));
    let look = map.wake(60).expect("a look");
    map.answer(61, &look, Found::NotNow);
    assert_eq!(map.drawn_turn(62), Some(5.0));
    assert_eq!(map.facing(181, 0), Facing::Unknown);
}

#[test]
fn a_move_makes_the_heading_unknown_at_once_and_the_stop_does_not_bring_it_back() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(5.0));
    map.command(2, 0, velocity(0.5));
    assert_eq!(map.facing(2, 0), Facing::Unknown);
    map.command(3, 0, PtzCmd::Stop);
    assert_eq!(map.facing(3, 0), Facing::Unknown);
}

#[test]
fn an_answer_from_before_a_move_a_stop_or_a_jump_is_dropped() {
    type Cause = fn(&mut Open);
    let causes: [(&str, Cause); 3] = [
        ("move", |m| {
            m.command(2, 0, PtzCmd::Goto(PresetId::new("4")));
        }),
        ("stop", |m| m.command(2, 0, PtzCmd::Stop)),
        ("jump", |m| {
            let now = m.tick(2);
            jumped(&mut m.st, &dev(0), now);
        }),
    ];
    for (what, cause) in causes {
        let (mut map, look) = one();
        cause(&mut map);
        assert!(look.stop.is_set(), "{what}: the job goes on");
        let before = map.facing(3, 0);
        map.answer(3, &look, fix(77.0));
        assert_eq!(map.facing(3, 0), before, "{what}");
    }
}

#[test]
fn a_move_of_another_camera_leaves_the_job_alone() {
    let (mut map, look) = open(&[confirmed(), confirmed()]);
    let look = look.expect("a look");
    map.command(1, 1, velocity(0.5));
    assert!(!look.stop.is_set());
    map.answer(2, &look, fix(5.0));
    assert_eq!(map.drawn_turn(2), Some(5.0));
}

#[test]
fn a_stale_ticket_changes_nothing_and_leaves_the_new_job_alone() {
    let (mut map, old) = one();
    map.command(1, 0, PtzCmd::Stop);
    let new = map.wake(11).expect("a new look");
    assert_ne!(old.ticket, new.ticket);
    map.answer(12, &old, fix(77.0));
    assert_ne!(map.drawn_turn(12), Some(77.0));
    assert!(!new.stop.is_set());
    map.answer(13, &new, fix(5.0));
    assert_eq!(map.drawn_turn(13), Some(5.0));
}

#[test]
fn a_late_wake_up_does_not_start_a_second_timer() {
    let (mut map, _look) = one();
    let old = map.wake.expect("a wake-up");
    map.wake(5);
    let current = map.wake;
    map.send(6, SitemapMsg::LiveWake(old));
    assert_eq!(map.wake, current);
}

#[test]
fn only_a_camera_found_at_home_is_recorded_as_parked() {
    let saves = |fx: &[Effect]| {
        fx.iter()
            .any(|e| matches!(e, Effect::Sitemap(SitemapEffect::SaveScans { .. })))
    };
    let (mut map, look) = open(&[not_confirmed()]);
    let fx = map.answer(1, &look.expect("a look"), fix(0.0));
    assert_eq!(map.parked(0), None);
    assert!(!saves(&fx), "{fx:?}");
    assert_eq!(
        map.drawn_turn(1),
        Some(0.0),
        "the heading is known all the same"
    );

    let look = map.wake(61).expect("a look");
    let home = Found::Fix {
        turned_deg: 0.5,
        home: true,
    };
    let fx = map.answer(62, &look, home);
    assert_eq!(map.parked(0), Some(true));
    assert!(saves(&fx), "{fx:?}");
    // Said once; a camera that turned away later was home after the scan all the same.
    let look = map.wake(122).expect("a look");
    assert!(!saves(&map.answer(123, &look, home)));
    let look = map.wake(183).expect("a look");
    map.answer(184, &look, fix(40.0));
    assert_eq!(map.parked(0), Some(true));
}

#[test]
fn a_new_map_takes_the_heading_it_was_built_with() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(40.0));
    let site = solved_site(&mut map.st, 1);
    run(&mut map.st, SitemapMsg::Solved(Box::new(site)));
    assert_eq!(map.drawn_turn(2), Some(0.0));
}

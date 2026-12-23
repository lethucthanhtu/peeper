//! Which camera is looked at next, and when.

use super::*;

// --- Which camera is next ---------------------------------------------------------------

#[test]
fn an_unconfirmed_return_comes_first_then_an_unknown_heading_then_the_oldest_fix() {
    let mut map = closed(&[confirmed(), confirmed(), confirmed(), not_confirmed()]);
    // Camera 2 went to a preset the map does not know, long enough ago to have settled.
    map.command(0, 2, PtzCmd::Goto(PresetId::new("4")));
    assert_eq!(map.facing(30, 2), Facing::Unknown);
    let mut look = map.show(30).expect("a look");
    for (secs, n) in [(31, 3), (32, 2), (33, 0), (34, 1)] {
        assert_eq!(look.cam, dev(n), "at {secs} s");
        let fx = map.answer(secs, &look, fix(5.0));
        match look_of(&fx) {
            Some(next) => look = next,
            None => assert_eq!(n, 1, "all have a fix now"),
        }
    }
    // All are due again. The return of camera 3 is still open; then the oldest fixes come.
    let mut look = map.wake(120).expect("a look");
    for (secs, n) in [(121, 3), (122, 2), (123, 0)] {
        assert_eq!(look.cam, dev(n), "at {secs} s");
        look = look_of(&map.answer(secs, &look, fix(5.0))).expect("the next");
    }
    assert_eq!(look.cam, dev(1));
}

#[test]
fn an_unconfirmed_return_comes_before_an_older_fix() {
    let mut map = closed(&[confirmed(), not_confirmed()]);
    // Camera 1 has to settle first, so camera 0 gets the older fix.
    map.command(0, 1, PtzCmd::Goto(PresetId::new("4")));
    let look = map.show(0).expect("a look");
    assert_eq!(look.cam, dev(0));
    map.answer(1, &look, fix(5.0));
    let look = map.wake(10).expect("a look");
    assert_eq!(look.cam, dev(1));
    map.answer(11, &look, fix(5.0));
    assert_eq!(map.wake(71).map(|l| l.cam), Some(dev(1)));
}

#[test]
fn only_one_camera_is_looked_at_and_only_one_wake_up_waits() {
    let (mut map, look) = open(&[confirmed(), confirmed()]);
    assert_eq!(look.expect("a look").cam, dev(0));
    let first = map.wake;
    assert!(map.show(1).is_none(), "camera 0 is being looked at");
    assert_eq!(map.wake, first, "one wake-up is enough");
    assert!(map.wake(5).is_none());
    assert_ne!(map.wake, first, "the next one");
}

// --- When -------------------------------------------------------------------------------

#[test]
fn a_camera_is_looked_at_again_after_60_seconds() {
    let (mut map, look) = one();
    map.answer(2, &look, fix(5.0));
    assert_due(&mut map, 62);
}

#[test]
fn failures_wait_60_seconds_and_then_twice_as_long_up_to_10_minutes() {
    let (mut map, mut look) = one();
    let mut now = 0;
    for wait in [60, 120, 240, 480, 600, 600] {
        map.answer(now, &look, Found::NotNow);
        now += wait;
        look = assert_due(&mut map, now);
    }
    map.answer(now, &look, fix(5.0));
    look = assert_due(&mut map, now + 60);
    map.answer(now + 60, &look, Found::NotNow);
    assert_due(&mut map, now + 120);
}

#[test]
fn each_camera_has_its_own_back_off() {
    let (mut map, first) = open(&[confirmed(), confirmed()]);
    let next = look_of(&map.answer(0, &first.expect("a look"), Found::NotNow));
    map.answer(0, &next.expect("camera 1"), fix(5.0));
    let first = map.wake(60).expect("camera 0 is due");
    assert_eq!(first.cam, dev(0));
    let next = look_of(&map.answer(60, &first, Found::NotNow)).expect("camera 1 is due");
    assert_eq!(next.cam, dev(1));
    map.answer(60, &next, fix(5.0));
    assert_eq!(map.wake(120).map(|l| l.cam), Some(dev(1)), "0 waits longer");
}

#[test]
fn a_scan_that_cannot_answer_is_not_asked_again_until_the_map_is_reopened() {
    let (mut map, look) = one();
    map.answer(1, &look, Found::Never);
    assert!(map.wake(5000).is_none());
    assert_eq!(map.wake, None, "nobody to follow, no timer");
    map.send(5001, SitemapMsg::MapHidden);
    assert!(map.show(5002).is_some());
}

#[test]
fn a_new_scan_is_asked_even_where_the_old_one_could_not_answer() {
    let (mut map, look) = one();
    map.answer(1, &look, Found::Never);
    map.scanned(20);
    assert!(map.show(40).is_some());
}

#[test]
fn a_move_by_peeper_makes_the_camera_due_once_the_picture_has_settled() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(5.0));
    map.command(20, 0, PtzCmd::Goto(PresetId::new("2")));
    assert_due(&mut map, 30);

    // A move that goes on has not settled before its stop.
    let (mut map, look) = one();
    map.answer(1, &look, fix(5.0));
    map.command(20, 0, velocity(0.5));
    assert!(map.wake(45).is_none());
    map.command(50, 0, PtzCmd::Stop);
    assert_due(&mut map, 60);
}

#[test]
fn a_move_whose_stop_never_came_is_looked_at_after_a_minute() {
    let (mut map, look) = one();
    map.answer(1, &look, fix(5.0));
    map.command(20, 0, velocity(0.5));
    assert_due(&mut map, 80);
}

#[test]
fn a_scene_jump_makes_the_camera_due_even_during_a_back_off() {
    let (mut map, look) = one();
    map.answer(0, &look, Found::NotNow);
    let look = map.wake(60).expect("a look");
    map.answer(60, &look, Found::NotNow);
    let now = map.tick(70);
    jumped(&mut map.st, &dev(0), now);
    let look = assert_due(&mut map, 80);
    // The jump did not forgive the failures so far.
    map.answer(80, &look, Found::NotNow);
    assert_due(&mut map, 80 + 240);
}

#[test]
fn the_scene_jump_message_reaches_the_map() {
    let (mut map, look) = one();
    map.answer(0, &look, fix(5.0));
    assert_eq!(map.drawn_turn(1), Some(5.0));
    crate::state::update(&mut map.st, Msg::SceneJumped(dev(0)));
    assert_eq!(map.facing(1, 0), Facing::Unknown);
}

#[test]
fn a_scene_jump_lets_the_next_due_camera_start_at_once() {
    let (mut map, look) = open(&[confirmed(), confirmed()]);
    let look = look.expect("a look");
    assert_eq!(look.cam, dev(0));
    let fx = crate::state::update(&mut map.st, Msg::SceneJumped(dev(0)));
    assert!(look.stop.is_set());
    let next = look_of(&fx).expect("the next look");
    assert_eq!(next.cam, dev(1));
}

#[test]
fn a_move_does_not_make_a_scan_worth_asking_again() {
    for cmd in [PtzCmd::Goto(PresetId::new("2")), PtzCmd::Stop] {
        // The other camera keeps the wake-ups going.
        let (mut map, look) = open(&[confirmed(), confirmed()]);
        let other = map.answer(1, &look.expect("a look"), Found::Never);
        let other = look_of(&other).expect("the other camera");
        assert_eq!(other.cam, dev(1));
        map.command(2, 0, cmd.clone());
        let after = map.answer(3, &other, fix(5.0));
        assert!(look_of(&after).is_none(), "{cmd:?}");
        assert!(map.wake(50).is_none(), "{cmd:?}");
    }
}

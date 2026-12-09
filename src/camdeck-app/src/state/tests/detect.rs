//! Reducer tests: Preset detection areas (ADR-0027): the active preset, the position observer, travel and arrival.

use super::*;

#[test]
fn a_preset_area_is_saved_and_survives_a_config_round_trip() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    assert!(matches!(
        set_area(&mut st, &id, &p1).as_slice(),
        [Effect::SaveConfig]
    ));
    assert!(
        set_area(&mut st, &id, &p1).is_empty(),
        "same area: nothing to save"
    );
    assert_eq!(st.preset_area(&id, &p1), Some(left_half()));
    let cfg = st.to_config();
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let reloaded = AppState::new(&dir, &cfg, Layout::default());
    assert_eq!(reloaded.preset_area(&id, &p1), Some(left_half()));
    let fx = update(
        &mut st,
        Msg::SetPresetArea {
            device: id.clone(),
            preset: p1.clone(),
            area: None,
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.preset_areas.is_empty());
}

#[test]
fn the_active_preset_follows_gotos_and_a_manual_move_forgets_it() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
    set_area(&mut st, &id, &p1);
    assert_eq!(st.detect_view(&id), DetectView::default());

    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let v = st.detect_view(&id);
    assert_eq!(v.area.as_deref(), Some(&left_half()));
    assert_eq!(v.moves, 1);

    // A preset without an area analyses the whole picture.
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
    assert_eq!(st.active_preset.get(&id), Some(&p2));
    assert_eq!(st.detect_view(&id).area, None);
    assert_eq!(st.detect_view(&id).moves, 2);

    // The scheduler's move counts too.
    st.pending_scheduled.insert(id.clone(), 2);
    update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
    assert!(st.detect_view(&id).area.is_some());
    assert_eq!(st.detect_view(&id).moves, 3);

    // Stop keeps the view; a manual move makes it unknown.
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Stop));
    assert_eq!(st.detect_view(&id).moves, 3);
    update(
        &mut st,
        Msg::Ptz(
            id.clone(),
            PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
        ),
    );
    assert_eq!(st.active_preset.get(&id), None);
    assert_eq!(st.detect_view(&id).area, None);
    assert_eq!(st.detect_view(&id).moves, 4);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Point { x: 0.2, y: 0.3 }),
    );
    assert_eq!(st.detect_view(&id).area, None);
}

#[test]
fn stable_position_observation_switches_the_active_area_only_on_change() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
    set_area(&mut st, &id, &p1);
    set_area(&mut st, &id, &p2);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let before = st.detect_view(&id).moves;

    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1.clone())),
    );
    assert_eq!(st.detect_view(&id).moves, before);
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2.clone())),
    );
    assert_eq!(st.active_preset.get(&id), Some(&p2));
    assert_eq!(st.detect_view(&id).area.as_deref(), Some(&left_half()));
    assert_eq!(st.detect_view(&id).moves, before + 1);
}

#[test]
fn elsewhere_clears_the_mask_and_unknown_observation_changes_nothing() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let before = st.detect_view(&id).moves;
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Unknown),
    );
    assert_eq!(st.active_preset.get(&id), Some(&p1));
    assert_eq!(st.detect_view(&id).moves, before);
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Elsewhere),
    );
    assert!(!st.active_preset.contains_key(&id));
    assert_eq!(st.detect_view(&id).area, None);
    assert_eq!(st.detect_view(&id).moves, before + 1);
    // Repeats are idempotent: no active preset left, so Elsewhere is not a move.
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Elsewhere),
    );
    assert_eq!(st.detect_view(&id).moves, before + 1);
}

#[test]
fn observed_preset_change_schedules_area_sync() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    let p2 = PresetId::new("2");
    set_area(&mut st, &id, &p2);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
    let moves = st.detect_view(&id).moves;

    let fx = no_thumbs(update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2.clone())),
    ));
    assert!(
        matches!(
            fx.as_slice(),
            [Effect::AreaSyncAfter(d, m, delay)]
                if d == &id && *m == moves + 1 && delay.is_zero()
        ),
        "two equal reads: the camera rests there, push at once: {fx:?}"
    );
    // The same observation again changes nothing, so nothing is scheduled.
    let fx = update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2)),
    );
    assert!(fx.is_empty(), "{fx:?}");
}

#[test]
fn scene_jump_during_scheduled_goto_is_ignored() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    let p1 = PresetId::new("1");
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    // The goto counts as the camera's own move: the ticker speeds up, and the scheduler is
    // not told a human moved it.
    assert!(st.last_own_move(&id).is_some());

    // The camera travels to the scheduled preset: the picture jumps, which is no news.
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.detect_view(&id).moves, 0);
    // Still ignored while the goto is pending, even past the short window.
    st.ptz_activity.remove(&id);
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.detect_view(&id).moves, 0);

    update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1));
}

/// Moves the camera's last own move into the past, beyond any settle window.
fn age_own_move(st: &mut AppState, id: &DeviceId, by: Duration) {
    let at = Instant::now()
        .checked_sub(by)
        .expect("the clock is past the boot");
    st.ptz_activity.insert(id.clone(), at);
}

/// Owner bug (2026-12-08): the new preset's area must not be applied while the camera is
/// still turning, and must be applied as soon as it is seen on the preset.
#[test]
fn a_preset_without_coordinates_never_holds_detection_back() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    st.presets.insert(
        id.clone(),
        vec![Preset {
            id: p1.clone(),
            name: "1".into(),
            position: None,
        }],
    );
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
    assert!(!st.detect_view(&id).travelling);
}

#[test]
fn detection_waits_while_a_polled_camera_travels_and_resumes_on_arrival() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    give_position(&mut st, &id, &p1);
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    assert!(st.detect_view(&id).travelling, "sent, not seen there yet");
    // The same observation again is the arrival.
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1)),
    );
    assert!(!st.detect_view(&id).travelling);
}

#[test]
fn detection_does_not_wait_for_a_camera_whose_position_is_not_polled() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
    assert!(
        !st.detect_view(&id).travelling,
        "nothing could end the wait"
    );
}

#[test]
fn the_travel_wait_ends_with_the_own_move_window_and_with_a_failed_goto() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    give_position(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
    assert!(!st.detect_view(&id).travelling, "never wait for ever");
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    assert!(st.detect_view(&id).travelling);
    update(&mut st, Msg::PtzGotoFailed(id.clone(), p1));
    assert!(!st.detect_view(&id).travelling);
    // A manual move elsewhere or the observer stopping also ends it.
    update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
    );
    update(&mut st, Msg::PtzObserverActive(id.clone(), false));
    assert!(!st.detect_view(&id).travelling);
}

/// A read of another preset during an own trip is stale and ignored, but only within the
/// fast-poll window: a goto the camera never completes must not hide a later outside move.
#[test]
fn a_stale_preset_read_is_ignored_only_while_the_trip_is_recent() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
    give_position(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let seen_on_p2 = || Msg::PtzObserved(id.clone(), PtzObservation::Preset(p2.clone()));
    update(&mut st, seen_on_p2());
    assert_eq!(
        st.active_preset.get(&id),
        Some(&p1),
        "a stale read keeps the target"
    );
    age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
    update(&mut st, seen_on_p2());
    assert_eq!(
        st.active_preset.get(&id),
        Some(&p2),
        "a later outside move wins"
    );
    assert!(st.detect_view(&id).arrived);
}

#[test]
fn scene_jump_clears_stale_preset_but_not_after_a_recent_own_move() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let before = st.detect_view(&id).moves;
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1));
    assert_eq!(st.detect_view(&id).moves, before);

    st.ptz_activity.remove(&id);
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert!(!st.active_preset.contains_key(&id));
    assert_eq!(st.detect_view(&id).moves, before + 1);
}

/// Regression (QC P2): an IR switch or lightning on a camera whose position nobody polls
/// dropped the real preset's area until the next manual goto.
#[test]
fn scene_jump_without_a_running_observer_keeps_the_preset() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    st.ptz_activity.remove(&id);
    let before = st.detect_view(&id).moves;

    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1));
    assert!(st.detect_view(&id).area.is_some());
    assert_eq!(st.detect_view(&id).moves, before);

    // An observer that stopped (gave up, tile offline) cannot restore it either.
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::PtzObserverActive(id.clone(), false));
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1));
}

/// Regression (QC P2): a slow camera still turning after a goto, past the old 3 s guard.
#[test]
fn scene_jump_after_a_slow_or_scheduled_goto_is_ignored() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    age_own_move(&mut st, &id, Duration::from_secs(10));
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1), "manual goto");

    // A scheduled goto that was reached: the camera may still settle.
    st.pending_scheduled.insert(id.clone(), st.ptz_moves[&id]);
    update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
    age_own_move(&mut st, &id, Duration::from_secs(10));
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1), "scheduled goto");

    // Once the settle window is over, the jump is news again.
    age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert!(!st.active_preset.contains_key(&id));
}

#[test]
fn removing_a_camera_forgets_its_observer() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    assert!(st.ptz_observing.contains(&id));
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(!st.ptz_observing.contains(&id));
}

/// Regression: a manual goto that failed left its preset active, so the preset's area was
/// used on a picture that never got there.
#[test]
fn a_failed_goto_forgets_its_preset_but_not_a_newer_one() {
    let id = DeviceId::lan("cam-1");
    let other = DeviceId::lan("cam-2");
    let mut st = state_with(&id);
    let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    update(&mut st, Msg::Ptz(other.clone(), PtzCmd::Goto(p1.clone())));
    assert_eq!(st.detect_view(&id).moves, 1);

    let fx = update(&mut st, Msg::PtzGotoFailed(id.clone(), p1.clone()));
    assert!(fx.is_empty());
    assert_eq!(st.active_preset.get(&id), None);
    assert_eq!(st.detect_view(&id).area, None);
    assert_eq!(
        st.detect_view(&id).moves,
        2,
        "where it looks is unknown now"
    );
    assert_eq!(
        st.active_preset.get(&other),
        Some(&p1),
        "other cameras keep theirs"
    );

    // A late failure of an older goto does not undo a newer one.
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
    update(&mut st, Msg::PtzGotoFailed(id.clone(), p1));
    assert_eq!(st.active_preset.get(&id), Some(&p2));
    assert_eq!(st.detect_view(&id).moves, 4);
}

/// QC review 1, blocker 1: once the camera was seen on its goto target, a large scene change is
/// news again at once, not only after the own-move window: the trip is over.
#[test]
fn a_scene_jump_after_a_confirmed_arrival_clears_the_preset_at_once() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    give_position(&mut st, &id, &p1);
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1), "still turning");
    update(
        &mut st,
        Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1.clone())),
    );
    assert!(st.detect_view(&id).arrived);

    update(&mut st, Msg::SceneJumped(id.clone()));
    assert_eq!(st.active_preset.get(&id), None, "moved outside Peeper");
    assert_eq!(st.detect_view(&id).area, None);
}

/// QC review 1, items 5 and 6: during an own trip the camera is between presets, so an
/// `Elsewhere` read is the travel itself and keeps the target. After the own-move window it
/// is a real outside move again and clears it.
#[test]
fn an_elsewhere_read_during_a_goto_keeps_the_target() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    give_position(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let elsewhere = || Msg::PtzObserved(id.clone(), PtzObservation::Elsewhere);
    update(&mut st, elsewhere());
    assert_eq!(st.active_preset.get(&id), Some(&p1));
    assert!(st.detect_view(&id).travelling);

    age_own_move(&mut st, &id, OWN_MOVE_WINDOW + Duration::from_secs(1));
    update(&mut st, elsewhere());
    assert_eq!(st.active_preset.get(&id), None);
}

/// QC review 1, items 5 and 8: a scheduled goto that fails ends the travel wait at once, so
/// detection does not stay paused for the whole own-move window.
#[test]
fn a_failed_scheduled_goto_ends_the_travel_wait() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);
    give_position(&mut st, &id, &PresetId::new("1"));
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:58 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    assert!(st.detect_view(&id).travelling);

    update(
        &mut st,
        Msg::PresetScheduleFailed {
            device: id.clone(),
            preset: 1,
            scheduled: camdeck_config::model::ScheduleTime::new(7, 0).unwrap(),
            error: camdeck_core::error::Error::Offline { device: None },
            at: std::time::UNIX_EPOCH,
        },
    );
    assert!(!st.detect_view(&id).travelling);
    assert!(st.pending_scheduled.is_empty());
}

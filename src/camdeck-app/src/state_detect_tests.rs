//! Reducer tests for preset detection areas (ADR-0027): the active preset's area, the position
//! observer, travel and arrival, and pushing areas to the camera.

use std::path::Path;

use super::tests::{schedule_at_07, scheduled_gotos, state_with};
use super::*;

fn left_half() -> DetectionArea {
    use camdeck_core::area::DetectionZone;
    DetectionArea::from_cells(DetectionZone::Motion, 1, 2, "10").unwrap()
}

fn set_area(st: &mut AppState, id: &DeviceId, preset: &PresetId) -> Vec<Effect> {
    update(
        st,
        Msg::SetPresetArea {
            device: id.clone(),
            preset: preset.clone(),
            area: Some(left_half()),
        },
    )
}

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

/// Gives preset `p` stored coordinates, so the observer can confirm an arrival there.
fn give_position(st: &mut AppState, id: &DeviceId, p: &PresetId) {
    st.presets.insert(
        id.clone(),
        vec![Preset {
            id: p.clone(),
            name: p.as_str().to_owned(),
            position: Some(camdeck_core::traits::PtzPosition {
                pan: 0.1,
                tilt: 0.0,
                zoom: None,
            }),
        }],
    );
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

/// A camera with preset 1's area saved and preset-area sync on.
fn syncing(id: &DeviceId) -> (AppState, PresetId) {
    let mut st = state_with(id);
    let p1 = PresetId::new("1");
    set_area(&mut st, id, &p1);
    let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
    assert!(
        matches!(fx.as_slice(), [Effect::SaveConfig]),
        "no active preset yet: only the flag is saved"
    );
    (st, p1)
}

/// Drops the preset-thumbnail effects so the area-sync tests assert only on their own effects.
fn no_thumbs(fx: Vec<Effect>) -> Vec<Effect> {
    fx.into_iter()
        .filter(|e| {
            !matches!(
                e,
                Effect::CapturePresetThumb { .. }
                    | Effect::CapturePresetThumbAfter { .. }
                    | Effect::DeletePresetThumb { .. }
            )
        })
        .collect()
}

fn sync_due(st: &mut AppState, id: &DeviceId, at: Instant) -> Vec<Effect> {
    let moves = st.ptz_moves.get(id).copied().unwrap_or(0);
    update(
        st,
        Msg::AreaSyncDue {
            device: id.clone(),
            moves,
            at,
        },
    )
}

#[test]
fn preset_area_sync_is_off_unless_turned_on_and_survives_a_round_trip() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    let fx = no_thumbs(update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())),
    ));
    assert!(matches!(fx.as_slice(), [Effect::Ptz(..)]), "off: no push");
    assert!(sync_due(&mut st, &id, Instant::now()).is_empty());

    let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::AreaSyncAfter(d, 1, _)] if d == &id
    ));
    assert!(update(&mut st, Msg::SetPresetAreaSync(id.clone(), true)).is_empty());
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let reloaded = AppState::new(&dir, &st.to_config(), Layout::default());
    assert!(reloaded.settings.preset_area_sync.contains(id.as_str()));

    let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), false));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.settings.preset_area_sync.is_empty());
    // An unknown camera is ignored.
    let ghost = DeviceId::lan("ghost");
    assert!(update(&mut st, Msg::SetPresetAreaSync(ghost, true)).is_empty());
}

#[test]
fn a_goto_pushes_the_preset_area_after_it_settles() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    let fx = no_thumbs(update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())),
    ));
    assert!(matches!(
        fx.as_slice(),
        [Effect::AreaSyncAfter(d, 1, delay), Effect::Ptz(..)]
            if d == &id && *delay == crate::area_sync::SETTLE
    ));
    let fx = sync_due(&mut st, &id, Instant::now());
    let [Effect::AreaSyncPush(d, area, seq)] = fx.as_slice() else {
        panic!("expected a push, got {fx:?}");
    };
    assert_eq!((d, area), (&id, &left_half()));

    // The camera's reply updates the overlay and ends the push.
    let seq = *seq;
    update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half())));
    assert!(
        update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half()))).is_empty(),
        "a reply counts once"
    );
}

/// QC review 1, item 3: with the observer on, the area is pushed the moment the arrival is
/// confirmed, not after a fixed settle time. The push scheduled at the goto is only a fallback
/// for an arrival never seen, and finds nothing left to do.
#[test]
fn an_observed_arrival_pushes_the_preset_area_at_once() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    give_position(&mut st, &id, &p1);
    update(&mut st, Msg::PtzObserverActive(id.clone(), true));
    let fx = no_thumbs(update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())),
    ));
    assert!(
        matches!(
            fx.as_slice(),
            [Effect::AreaSyncAfter(_, 1, d), Effect::Ptz(..)] if *d == OWN_MOVE_WINDOW
        ),
        "travelling: only a fallback push: {fx:?}"
    );
    let arrived = || Msg::PtzObserved(id.clone(), PtzObservation::Preset(p1.clone()));
    let fx = no_thumbs(update(&mut st, arrived()));
    assert!(
        matches!(fx.as_slice(), [Effect::AreaSyncAfter(d, 1, delay)] if d == &id && delay.is_zero()),
        "{fx:?}"
    );
    let t = Instant::now();
    let fx = sync_due(&mut st, &id, t);
    let [Effect::AreaSyncPush(_, area, seq)] = fx.as_slice() else {
        panic!("the arrival pushes at once, got {fx:?}");
    };
    assert_eq!(area, &left_half());
    update(&mut st, Msg::AreaSynced(id.clone(), *seq, Ok(left_half())));
    assert!(
        update(&mut st, arrived()).is_empty(),
        "resting re-reads push nothing"
    );
    assert!(sync_due(&mut st, &id, t + OWN_MOVE_WINDOW - Duration::from_secs(1)).is_empty());
}

#[test]
fn a_push_is_dropped_when_the_camera_moved_again_or_has_no_area() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let stale = st.ptz_moves[&id];
    update(
        &mut st,
        Msg::Ptz(
            id.clone(),
            PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
        ),
    );
    let fx = update(
        &mut st,
        Msg::AreaSyncDue {
            device: id.clone(),
            moves: stale,
            at: Instant::now(),
        },
    );
    assert!(fx.is_empty(), "moved since: stale");
    // A manual move leaves no active preset, so nothing to push even when current.
    assert!(sync_due(&mut st, &id, Instant::now()).is_empty());
    // A preset without a saved area pushes nothing.
    let fx = no_thumbs(update(
        &mut st,
        Msg::Ptz(id.clone(), PtzCmd::Goto(PresetId::new("2"))),
    ));
    assert!(matches!(fx.as_slice(), [Effect::Ptz(..)]));
    assert!(sync_due(&mut st, &id, Instant::now()).is_empty());
}

#[test]
fn a_repeat_of_the_pushed_area_is_skipped_and_tracking_stops_pushes() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let t = Instant::now();
    let fx = sync_due(&mut st, &id, t);
    let [Effect::AreaSyncPush(_, _, seq)] = fx.as_slice() else {
        panic!("expected a push, got {fx:?}");
    };
    let seq = *seq;
    update(&mut st, Msg::AreaSynced(id.clone(), seq, Ok(left_half())));
    // The camera already has this area: no second push inside the cooldown.
    let fx = sync_due(&mut st, &id, t + Duration::from_secs(5));
    assert!(fx.is_empty(), "{fx:?}");
    update(
        &mut st,
        Msg::Quick(QuickMsg::Read(
            id.clone(),
            QuickControl::Tracking,
            Some(true),
        )),
    );
    assert!(sync_due(&mut st, &id, t + Duration::from_secs(60)).is_empty());
}

#[test]
fn a_failed_push_is_one_notification_and_not_supported_is_silent() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    let push = |st: &mut AppState, at: Instant| -> u64 {
        update(st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
        match sync_due(st, &id, at).as_slice() {
            [Effect::AreaSyncPush(_, _, seq)] => *seq,
            other => panic!("expected a push, got {other:?}"),
        }
    };
    let t = Instant::now();
    let seq = push(&mut st, t);
    let not_supported = camdeck_core::error::Error::NotSupported {
        capability: camdeck_core::caps::CapabilityKind::Other,
    };
    update(
        &mut st,
        Msg::AreaSynced(id.clone(), seq, Err(not_supported)),
    );
    assert!(st.notifications.alarms.is_empty());

    for i in 1..=2u64 {
        let seq = push(
            &mut st,
            t + crate::area_sync::COOLDOWN * u32::try_from(i).unwrap(),
        );
        update(
            &mut st,
            Msg::AreaSynced(
                id.clone(),
                seq,
                Err(camdeck_core::error::Error::Offline { device: None }),
            ),
        );
    }
    assert_eq!(
        st.notifications.alarms.len(),
        1,
        "a repeat replaces the row"
    );
    assert_eq!(
        st.notifications.alarms[0].kind,
        EventKind::Other(crate::area_sync::EVENT_KIND.into())
    );
}

/// QC review 2: a failed push is retried a few times with a growing backoff for the same move,
/// then given up until something changes.
#[test]
fn a_failed_push_is_retried_with_backoff_then_given_up() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let moves = st.ptz_moves[&id];
    let offline = || Err(camdeck_core::error::Error::Offline { device: None });
    let mut at = Instant::now();
    let mut fx = sync_due(&mut st, &id, at);
    for step in crate::area_sync::RETRY {
        let [Effect::AreaSyncPush(_, area, seq)] = fx.as_slice() else {
            panic!("expected a push, got {fx:?}");
        };
        assert_eq!(area, &left_half());
        let retry = update(&mut st, Msg::AreaSynced(id.clone(), *seq, offline()));
        assert!(
            matches!(retry.as_slice(), [Effect::AreaSyncAfter(d, m, delay)]
                if d == &id && *m == moves && *delay == step),
            "{retry:?}"
        );
        // Spaced past the burst window so only the retry rule is under test.
        at += crate::area_sync::COOLDOWN;
        fx = sync_due(&mut st, &id, at);
    }
    let [Effect::AreaSyncPush(_, _, seq)] = fx.as_slice() else {
        panic!("the last retry pushes, got {fx:?}");
    };
    let give_up = update(&mut st, Msg::AreaSynced(id.clone(), *seq, offline()));
    assert!(give_up.is_empty(), "attempts are bounded: {give_up:?}");
    assert_eq!(st.notifications.alarms.len(), 1, "one notification row");
}

#[test]
fn changing_the_active_presets_area_pushes_it_again() {
    let id = DeviceId::lan("cam-1");
    let (mut st, p1) = syncing(&id);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let mut top = left_half();
    top.fill(false);
    top.set(0, 1, true);
    let fx = update(
        &mut st,
        Msg::SetPresetArea {
            device: id.clone(),
            preset: p1.clone(),
            area: Some(top),
        },
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::AreaSyncAfter(d, 1, _)] if d == &id
    ));
}

#[test]
fn auto_tracking_turns_the_preset_area_off() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1)));
    assert!(st.detect_view(&id).area.is_some());
    update(
        &mut st,
        Msg::Quick(QuickMsg::Read(
            id.clone(),
            QuickControl::Tracking,
            Some(true),
        )),
    );
    assert_eq!(st.detect_view(&id).area, None);
    update(
        &mut st,
        Msg::Quick(QuickMsg::Read(
            id.clone(),
            QuickControl::Tracking,
            Some(false),
        )),
    );
    assert!(st.detect_view(&id).area.is_some());
}

#[test]
fn deleting_a_preset_or_camera_drops_its_area() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let (p1, p2) = (PresetId::new("1"), PresetId::new("2"));
    set_area(&mut st, &id, &p1);
    set_area(&mut st, &id, &p2);
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let fx = no_thumbs(update(
        &mut st,
        Msg::PresetDeleted {
            device: id.clone(),
            preset: p1.clone(),
            list: None,
        },
    ));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.preset_area(&id, &p1), None);
    assert_eq!(st.active_preset.get(&id), None);
    assert!(st.preset_area(&id, &p2).is_some());
    update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2)));
    assert!(st.last_own_move(&id).is_some());
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.settings.preset_areas.is_empty());
    assert!(st.active_preset.is_empty());
    assert!(st.ptz_moves.is_empty());
    assert!(
        st.last_own_move(&id).is_none(),
        "the activity stamp goes too"
    );
}

#[test]
fn the_editor_keeps_a_preset_area_in_the_config_and_a_full_grid_drops_it() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    set_area(&mut st, &id, &p1);
    // The sender cannot pick the saved area: the reducer reads it from the config.
    let fx = update(
        &mut st,
        Msg::Area(AreaMsg::EditPreset {
            id: id.clone(),
            preset: p1.clone(),
            saved: None,
        }),
    );
    assert!(fx.is_empty(), "nothing goes to the camera");
    assert_eq!(st.area.editor().unwrap().draft, Some(left_half()));
    update(
        &mut st,
        Msg::Area(AreaMsg::Paint {
            row: 0,
            col: 1,
            on: true,
        }),
    );
    let fx = update(&mut st, Msg::Area(AreaMsg::Save));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]), "{fx:?}");
    assert_eq!(
        st.preset_area(&id, &p1),
        None,
        "every cell on masks nothing"
    );
    update(&mut st, Msg::Area(AreaMsg::Fill(false)));
    let fx = update(&mut st, Msg::Area(AreaMsg::Save));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.preset_area(&id, &p1).unwrap().active_count(), 0);
    // Deleting the preset closes its editor.
    update(
        &mut st,
        Msg::PresetDeleted {
            device: id.clone(),
            preset: p1,
            list: None,
        },
    );
    assert!(st.area.editor().is_none());
    // Unknown cameras are dropped.
    let gone = DeviceId::lan("gone");
    let msg = AreaMsg::EditPreset {
        id: gone,
        preset: PresetId::new("1"),
        saved: None,
    };
    assert!(update(&mut st, Msg::Area(msg)).is_empty());
    assert!(st.area.editor().is_none());
}

//! Reducer tests: Pushing preset detection areas to the camera (ADR-0027).

use super::*;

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
    assert!(
        matches!(
            crate::sitemap::tests::without_scan_load(&fx).as_slice(),
            [Effect::Ptz(..)]
        ),
        "off: no push"
    );
    assert!(sync_due(&mut st, &id, Instant::now()).is_empty());

    let fx = update(&mut st, Msg::SetPresetAreaSync(id.clone(), true));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SaveConfig, Effect::AreaSyncAfter(d, 1, _)] if d == &id
    ));
    assert!(update(&mut st, Msg::SetPresetAreaSync(id.clone(), true)).is_empty());
    let dir = crate::test_home::data_dir();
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
        crate::sitemap::tests::without_scan_load(&fx).as_slice(),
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
            crate::sitemap::tests::without_scan_load(&fx).as_slice(),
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

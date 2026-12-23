//! Reducer tests: Scheduled preset gotos, including linked twin cameras.

use super::*;

#[test]
fn repeated_schedule_failures_coalesce_per_device_and_entry() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    // The same entry failing day after day keeps one notification, refreshed and unread.
    let _ = update(&mut st, failed(&id, 1, 7, 1_000));
    st.notifications.mark_all_read();
    let _ = update(&mut st, failed(&id, 1, 7, 90_000));
    let _ = update(&mut st, failed(&id, 1, 7, 180_000));
    assert_eq!(st.notifications.alarms.len(), 1);
    assert_eq!(
        st.notifications.alarms[0].at,
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(180_000)
    );
    assert_eq!(st.notifications.unread, 1);
    // Another entry (different time or preset) is its own notification.
    let _ = update(&mut st, failed(&id, 1, 17, 180_100));
    let _ = update(&mut st, failed(&id, 2, 7, 180_200));
    assert_eq!(st.notifications.alarms.len(), 3);
    assert_eq!(st.notifications.unread, 3);
}

/// Regression: a "reached" that arrived after a manual move set the scheduled preset (and
/// its detection area) although the camera had been moved away.
#[test]
fn a_late_scheduled_reached_does_not_undo_a_newer_manual_move() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);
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
    update(
        &mut st,
        Msg::Ptz(
            id.clone(),
            PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
        ),
    );
    update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
    assert_eq!(st.active_preset.get(&id), None);
    assert_eq!(st.detect_view(&id).moves, 1, "the late reply is not a move");
    assert!(st.pending_scheduled.is_empty());

    // Without a move in between, the reply sets the preset.
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:58 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
    update(&mut st, Msg::ScheduledPresetReached(id.clone(), p1.clone()));
    assert_eq!(st.active_preset.get(&id), Some(&p1));

    // A failure clears the record too.
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-06 06:59:58 +07:00)),
    );
    update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-06 07:00:05 +07:00)),
    );
    assert_eq!(st.pending_scheduled.len(), 1);
    update(&mut st, failed(&id, 1, 7, 1_000));
    assert!(st.pending_scheduled.is_empty());
}

#[test]
fn manual_ptz_defers_the_scheduled_goto_for_that_camera_only() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);

    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:50 +07:00)),
    );
    let manual = Msg::Ptz(
        id.clone(),
        PtzCmd::Move(PtzVelocity::clamped(0.5, 0.0, 0.0)),
    );
    assert!(matches!(
        crate::sitemap::tests::without_scan_load(&update(&mut st, manual)).as_slice(),
        [Effect::Ptz(..)]
    ));
    // 07:00 is crossed in the tick that saw the manual move: the manual choice wins.
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
    // Nothing moves the camera back later (the old 5 minute mark, or hours on).
    for at in [
        datetime!(2026-12-04 07:05:10 +07:00),
        datetime!(2026-12-04 13:00:00 +07:00),
    ] {
        let fx = update(&mut st, Msg::PresetScheduleTick(at));
        assert_eq!(scheduled_gotos(&fx), 0, "{at}: {fx:?}");
    }
    // The next day's 07:00 is the next transition and fires again.
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:58 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:03 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
}

#[test]
fn an_invalid_schedule_is_not_saved_and_keeps_the_dialog_open() {
    use camdeck_config::model::{PresetScheduleEntry, ScheduleTime, Weekday};
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let _ = update(&mut st, Msg::OpenPresetSchedule(id.clone()));
    for bad in [0u16, 256] {
        let fx = update(
            &mut st,
            Msg::SavePresetSchedule {
                device: id.clone(),
                schedule: CameraPresetSchedule {
                    enabled: true,
                    entries: vec![PresetScheduleEntry {
                        time: ScheduleTime::new(7, 0).unwrap(),
                        days: vec![Weekday::Mon],
                        preset: bad,
                        enabled: true,
                    }],
                },
            },
        );
        assert!(fx.is_empty(), "preset {bad}");
        assert!(st.settings.preset_schedules.is_empty());
        assert!(matches!(&st.dialogs.open, Some(Dialog::PresetSchedule(_))));
    }
}

#[test]
fn saving_dedupes_days_and_saving_for_a_missing_camera_closes_the_dialog() {
    use camdeck_config::model::{PresetScheduleEntry, ScheduleTime, Weekday};
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let schedule = CameraPresetSchedule {
        enabled: true,
        entries: vec![PresetScheduleEntry {
            time: ScheduleTime::new(7, 0).unwrap(),
            days: vec![Weekday::Wed, Weekday::Mon, Weekday::Wed],
            preset: 3,
            enabled: true,
        }],
    };
    let _ = update(&mut st, Msg::OpenPresetSchedule(id.clone()));
    let fx = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: id.clone(),
            schedule: schedule.clone(),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(st.dialogs.open.is_none());
    let saved = &st.settings.preset_schedules[id.as_str()];
    assert_eq!(saved.entries[0].days, vec![Weekday::Mon, Weekday::Wed]);

    let gone = DeviceId::lan("gone");
    st.dialogs.open = Some(Dialog::PresetSchedule(gone.clone()));
    let fx = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: gone,
            schedule,
        },
    );
    assert!(fx.is_empty());
    assert!(st.dialogs.open.is_none());
}

#[test]
fn saving_an_empty_schedule_keeps_a_switched_off_master_flag() {
    use camdeck_config::model::CameraPresetSchedule;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);
    let save = |enabled| Msg::SavePresetSchedule {
        device: id.clone(),
        schedule: CameraPresetSchedule {
            enabled,
            entries: Vec::new(),
        },
    };
    let _ = update(&mut st, save(false));
    let kept = st.settings.preset_schedules.get(id.as_str());
    assert!(kept.is_some_and(|s| !s.enabled && s.entries.is_empty()));
    // Enabled and empty is the default state: nothing to remember.
    let _ = update(&mut st, save(true));
    assert!(!st.settings.preset_schedules.contains_key(id.as_str()));
}

/// A LAN camera and its EZVIZ cloud twin (serials link them), with presets loaded on LAN.
fn linked_twins_state(lan_serial: &str, cloud_serial: &str) -> (AppState, DeviceId, DeviceId) {
    use crate::names::VendorInfo;
    let lan = DeviceId::lan("gate");
    let cloud = DeviceId::bridge("ezviz", "CLOUD1");
    let dir = crate::test_home::data_dir();
    let mut cfg = Config::default();
    for (id, provider) in [
        (&lan, ProviderId::lan()),
        (&cloud, ProviderId::bridge("ezviz")),
    ] {
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Gate",
            provider,
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
    }
    let mut st = AppState::new(&dir, &cfg, Layout::default());
    for (id, serial) in [(&lan, lan_serial), (&cloud, cloud_serial)] {
        st.names.insert(
            id.clone(),
            VendorInfo {
                serial: Some(serial.to_owned()),
                ..VendorInfo::default()
            },
        );
    }
    st.presets.insert(
        lan.clone(),
        vec![Preset {
            id: PresetId::new("1"),
            name: "Gate".into(),
            position: None,
        }],
    );
    (st, lan, cloud)
}

#[test]
fn schedule_saved_on_cloud_twin_follows_the_canonical_lan_camera_without_duplicates() {
    let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
    schedule_at_07(&cloud, &mut st);
    // The editor for the LAN camera sees the schedule saved earlier on the cloud twin.
    assert_eq!(st.preset_schedule_for(&lan).entries.len(), 1);
    // The ticker runs it once, keyed by the canonical (preset-holding LAN) camera.
    let effective = st.effective_preset_schedules();
    assert_eq!(
        effective.keys().cloned().collect::<Vec<_>>(),
        vec![lan.as_str().to_owned()]
    );
    // Both twins holding a schedule still yield one schedule per physical camera.
    schedule_at_07(&lan, &mut st);
    assert_eq!(st.effective_preset_schedules().len(), 1);
    // Saving on the canonical id migrates: the stale twin entry is removed.
    let schedule = st.preset_schedule_for(&lan);
    let _ = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: lan.clone(),
            schedule,
        },
    );
    assert!(st.settings.preset_schedules.contains_key(lan.as_str()));
    assert!(!st.settings.preset_schedules.contains_key(cloud.as_str()));
}

#[test]
fn twins_with_different_schedules_merge_instead_of_losing_one_on_save() {
    let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
    schedule_at_07(&lan, &mut st);
    schedule_at_07(&cloud, &mut st);
    // The cloud twin's copy differs: it also holds an 18:00 row for preset 2.
    {
        use camdeck_config::model::ScheduleTime;
        let cloud_sched = st
            .settings
            .preset_schedules
            .get_mut(cloud.as_str())
            .unwrap();
        let mut evening = cloud_sched.entries[0].clone();
        evening.time = ScheduleTime::new(18, 0).unwrap();
        evening.preset = 2;
        cloud_sched.entries.push(evening);
    }
    let merged = st.preset_schedule_for(&cloud);
    assert_eq!(
        merged.entries.len(),
        2,
        "identical rows dedupe, distinct rows are kept"
    );
    assert_eq!(
        merged.entries[0].preset, 1,
        "the canonical camera's rows come first"
    );
    assert_eq!(merged.entries[1].preset, 2);
    assert_eq!(st.effective_preset_schedules()[lan.as_str()], merged);
    // Saving what the editor shows keeps every row before the twin entry is removed.
    let _ = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: lan.clone(),
            schedule: merged.clone(),
        },
    );
    assert_eq!(st.settings.preset_schedules[lan.as_str()], merged);
    assert!(!st.settings.preset_schedules.contains_key(cloud.as_str()));
}

#[test]
fn saving_from_a_stale_twin_id_writes_the_canonical_camera_and_clears_every_twin() {
    // The LAN camera has loaded presets, so it is canonical; the dialog still submits the
    // cloud twin's id (a dirty editor keeps the id it opened with).
    let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
    schedule_at_07(&lan, &mut st);
    schedule_at_07(&cloud, &mut st);
    let mut edited = st.preset_schedule_for(&cloud);
    edited.entries[0].preset = 3;
    let _ = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: cloud.clone(),
            schedule: edited.clone(),
        },
    );
    assert_eq!(
        st.settings.preset_schedules.get(lan.as_str()),
        Some(&edited),
        "the save lands on the canonical camera"
    );
    assert!(
        !st.settings.preset_schedules.contains_key(cloud.as_str()),
        "the stale twin's copy is removed"
    );
    assert_eq!(st.effective_preset_schedules()[lan.as_str()], edited);
}

#[test]
fn a_switched_off_canonical_schedule_does_not_switch_off_an_enabled_twin_when_merged() {
    let (mut st, lan, cloud) = linked_twins_state("CS-H8c-R100-AB12CD34", "ab12cd34");
    schedule_at_07(&lan, &mut st);
    schedule_at_07(&cloud, &mut st);
    st.settings
        .preset_schedules
        .get_mut(lan.as_str())
        .unwrap()
        .enabled = false;
    {
        use camdeck_config::model::ScheduleTime;
        let cloud_sched = st
            .settings
            .preset_schedules
            .get_mut(cloud.as_str())
            .unwrap();
        cloud_sched.entries[0].time = ScheduleTime::new(18, 0).unwrap();
        cloud_sched.entries[0].preset = 2;
    }
    let merged = st.preset_schedule_for(&lan);
    assert!(merged.enabled, "an enabled twin keeps the merged master on");
    assert_eq!(merged.entries.len(), 2);
    assert!(
        !merged.entries[0].enabled,
        "the switched-off canonical row stays off"
    );
    assert!(
        merged.entries[1].enabled && merged.entries[1].preset == 2,
        "the enabled twin's row still runs"
    );
    assert!(st.has_enabled_preset_schedule());
    // Both switched off: the merge stays off as a whole and keeps the rows as they were.
    st.settings
        .preset_schedules
        .get_mut(cloud.as_str())
        .unwrap()
        .enabled = false;
    let off = st.preset_schedule_for(&lan);
    assert!(!off.enabled);
    assert!(off.entries.iter().all(|e| e.enabled));
}

#[test]
fn blank_serials_never_link_cameras_for_schedules() {
    let (mut st, lan, cloud) = linked_twins_state("  ", "");
    assert!(st.linked_twins(&lan).is_empty());
    schedule_at_07(&cloud, &mut st);
    assert!(st.preset_schedule_for(&lan).entries.is_empty());
    assert_eq!(
        st.effective_preset_schedules()
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        vec![cloud.as_str().to_owned()]
    );
}

#[test]
fn has_enabled_preset_schedule_needs_the_master_switch_and_an_enabled_row() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert!(!st.has_enabled_preset_schedule());
    schedule_at_07(&id, &mut st);
    assert!(st.has_enabled_preset_schedule());
    let sched = st.settings.preset_schedules.get_mut(id.as_str()).unwrap();
    sched.entries[0].enabled = false;
    assert!(!st.has_enabled_preset_schedule(), "row off");
    let sched = st.settings.preset_schedules.get_mut(id.as_str()).unwrap();
    sched.entries[0].enabled = true;
    sched.enabled = false;
    assert!(!st.has_enabled_preset_schedule(), "master switch off");
}

#[test]
fn enabling_the_first_schedule_after_an_idle_period_only_anchors_the_next_tick() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    // The ticker ran at 06:00, then idled (no schedule) until the user saved one at 07:01.
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:00:00 +07:00)),
    );
    let mut schedule = CameraPresetSchedule::default();
    schedule_at_07(&id, &mut st);
    schedule.entries = st
        .settings
        .preset_schedules
        .remove(id.as_str())
        .unwrap()
        .entries;
    let _ = update(
        &mut st,
        Msg::SavePresetSchedule {
            device: id.clone(),
            schedule,
        },
    );
    assert!(st.has_enabled_preset_schedule());
    // The 07:00 boundary lies before the first tick after the save: it is not replayed.
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:01:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:03 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
}

#[test]
fn resuming_from_sleep_never_replays_a_stale_scheduled_goto() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);

    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:55:00 +07:00)),
    );
    // The machine slept through 07:00 and wakes at 08:00: the resume message must not make
    // the next tick burst the missed move (the scheduler's last tick stays the 06:55 anchor).
    let fx = update(&mut st, Msg::Resumed);
    assert!(matches!(fx.as_slice(), [Effect::ResumeAll]));
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 08:00:00 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 0, "{fx:?}");
    // The next day's boundary still fires normally.
    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 06:59:55 +07:00)),
    );
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-05 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
}

#[test]
fn a_stop_does_not_count_as_manual_ptz() {
    use time::macros::datetime;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    schedule_at_07(&id, &mut st);

    let _ = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 06:59:50 +07:00)),
    );
    let _ = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Stop));
    let fx = update(
        &mut st,
        Msg::PresetScheduleTick(datetime!(2026-12-04 07:00:05 +07:00)),
    );
    assert_eq!(scheduled_gotos(&fx), 1, "{fx:?}");
}

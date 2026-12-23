//! Reducer tests: Live tiles: quality, quick controls, privacy, recording and popup windows.

use super::*;

#[test]
fn a_quick_control_change_is_sent_and_rolled_back_with_a_banner() {
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    let fx = update(&mut st, Msg::Quick(QuickMsg::Open(a.clone())));
    assert!(matches!(&fx[..], [Effect::QuickRead(id, None)] if *id == a));
    update(
        &mut st,
        Msg::Quick(QuickMsg::Read(
            a.clone(),
            QuickControl::Tracking,
            Some(false),
        )),
    );
    let fx = update(
        &mut st,
        Msg::Quick(QuickMsg::Set(a.clone(), QuickControl::Tracking, true)),
    );
    let [Effect::QuickSet(id, QuickControl::Tracking, true, seq)] = &fx[..] else {
        panic!("{fx:?}");
    };
    assert_eq!(*id, a);
    assert_eq!(st.quick.get(&a, QuickControl::Tracking), Some(true));
    update(
        &mut st,
        Msg::Quick(QuickMsg::Done(
            a.clone(),
            QuickControl::Tracking,
            *seq,
            None,
        )),
    );
    assert_eq!(st.quick.get(&a, QuickControl::Tracking), Some(false));
    assert!(
        st.banners
            .iter()
            .any(|b| b.text == crate::i18n::quick_failed())
    );
    // Unknown cameras are ignored.
    let missing = DeviceId::lan("missing");
    assert!(update(&mut st, Msg::Quick(QuickMsg::Open(missing))).is_empty());
}

#[test]
fn a_failing_stream_reads_privacy_and_privacy_off_restarts_it() {
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    let view = TileView {
        state: StateKind::DeviceLost,
        path: None,
        decoder: None,
        hint: None,
        stream: StreamId::Main,
        retry: None,
    };
    let fx = update(&mut st, Msg::TileUpdate(a.clone(), view));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::QuickRead(id, Some(QuickControl::Privacy)) if *id == a))
    );
    update(
        &mut st,
        Msg::Quick(QuickMsg::Read(a.clone(), QuickControl::Privacy, Some(true))),
    );
    assert!(st.quick.privacy_on(&a));
    let fx = update(
        &mut st,
        Msg::Quick(QuickMsg::Set(a.clone(), QuickControl::Privacy, false)),
    );
    let [Effect::QuickSet(_, _, false, seq)] = &fx[..] else {
        panic!("{fx:?}");
    };
    let fx = update(
        &mut st,
        Msg::Quick(QuickMsg::Done(
            a.clone(),
            QuickControl::Privacy,
            *seq,
            Some(false),
        )),
    );
    assert!(matches!(&fx[..], [Effect::RetryTile(id)] if *id == a));
}

#[test]
fn toggle_record_starts_only_when_live_and_second_click_stops() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert!(update(&mut st, Msg::ToggleRecord(id.clone())).is_empty());
    assert!(update(&mut st, Msg::ToggleRecord(DeviceId::lan("missing"))).is_empty());

    live(&id, &mut st, StateKind::Live);
    let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
    // No recording folder set: it records into the default recordings folder (UX-45).
    let rec = st.settings.recordings_default.clone();
    assert_ne!(rec, st.snapshot_dir());
    assert!(matches!(
        fx.as_slice(),
        [Effect::StartRecording(d, name, dir)] if d == &id && name == "Front" && dir == &rec
    ));
    assert!(
        st.recordings.is_empty(),
        "shown only once the recorder runs"
    );

    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
    );
    assert!(st.recordings.contains_key(&id));
    let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
    assert!(matches!(fx.as_slice(), [Effect::StopRecording(d)] if d == &id));
    assert!(st.recordings.is_empty());
}

#[test]
fn record_dir_setting_saves_and_round_trips() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    let dir = PathBuf::from(r"E:\Videos");
    let fx = update(&mut st, Msg::SetRecordDir(Some(dir.clone())));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.record_dir(), dir);
    assert_eq!(st.to_config().recordings.dir, Some(dir.clone()));

    live(&id, &mut st, StateKind::Refreshing);
    let fx = update(&mut st, Msg::ToggleRecord(id.clone()));
    assert!(matches!(fx.as_slice(), [Effect::StartRecording(_, _, d)] if d == &dir));

    update(&mut st, Msg::SetRecordDir(None));
    assert_eq!(st.record_dir(), st.settings.recordings_default);
    assert_eq!(st.to_config().recordings.dir, None);
}

#[test]
fn recording_outcome_clears_indicator_and_shows_banner() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    // Started for an unknown camera is ignored.
    update(
        &mut st,
        Msg::Recording(DeviceId::lan("x"), RecordEvent::Started(Instant::now())),
    );
    assert!(st.recordings.is_empty());

    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
    );
    let saved = PathBuf::from(r"E:\Videos\Front_2026-11-24_10-00-00.mp4");
    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Saved(Some(saved.clone()))),
    );
    assert!(st.recordings.is_empty());
    assert!(
        st.banners
            .iter()
            .any(|b| b.kind == BannerKind::Success
                && b.text.contains("Front_2026-11-24_10-00-00.mp4"))
    );

    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
    );
    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Failed(RecordError::DiskFull)),
    );
    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Failed(RecordError::DiskFull)),
    );
    assert!(st.recordings.is_empty());
    let full: Vec<_> = st
        .banners
        .iter()
        .filter(|b| b.kind == BannerKind::Error && b.text.contains("ổ đĩa đầy"))
        .collect();
    assert_eq!(full.len(), 1, "the disk-full hint is shown once");

    // Saved without a file (no keyframe ever arrived) adds no banner.
    let before = st.banners.len();
    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Saved(None)),
    );
    assert_eq!(st.banners.len(), before);
}

#[test]
fn removing_a_camera_drops_its_recording_indicator() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    update(
        &mut st,
        Msg::Recording(id.clone(), RecordEvent::Started(Instant::now())),
    );
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.recordings.is_empty());
}

#[test]
fn lan_tile_named_by_its_id_takes_the_cloud_twins_name_from_the_book() {
    use crate::names::{NameBook, VendorInfo};
    let lan = DeviceId::lan("0f8e2c4a");
    let mut st = state_with(&lan);
    st.cameras[0].name = lan.as_str().to_owned();
    assert!(!st.display_name(&lan).contains("0f8e2c4a"));
    let mut book = NameBook::default();
    let serial = Some("BD1234567".to_owned());
    let lan_info = VendorInfo {
        serial: serial.clone(),
        ..VendorInfo::default()
    };
    book.insert(lan.clone(), lan_info);
    let cloud_info = VendorInfo {
        name: Some("Garage".into()),
        model: None,
        serial,
    };
    book.insert(DeviceId::bridge("ezviz", "BD1234567"), cloud_info);
    update(&mut st, Msg::NamesUpdated(book));
    assert_eq!(st.display_name(&lan), "Garage");
    update(
        &mut st,
        Msg::AlarmReceived(AlarmEvent {
            id: AlarmId::new("alm-1"),
            device_id: lan.clone(),
            kind: EventKind::Motion,
            at: std::time::SystemTime::now(),
            has_picture: false,
        }),
    );
    assert_eq!(st.notifications.alarms[0].camera_name, "Garage");
}

#[test]
fn live_quality_is_stored_per_camera_and_saved() {
    let a = DeviceId::lan("cam-1");
    let b = DeviceId::lan("cam-2");
    let mut st = state_with(&a);
    assert_eq!(st.live_quality(&a), LiveQuality::Auto);
    // An unknown camera is ignored.
    assert!(update(&mut st, Msg::SetLiveQuality(b.clone(), LiveQuality::High)).is_empty());
    let fx = update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Smooth));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.live_quality(&a), LiveQuality::Smooth);
    assert_eq!(
        st.to_config().live_quality.get(a.as_str()),
        Some(&LiveQuality::Smooth)
    );
    // The same value again changes nothing.
    assert!(update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Smooth)).is_empty());
    // Auto removes the entry so the config stays small.
    update(&mut st, Msg::SetLiveQuality(a.clone(), LiveQuality::Auto));
    assert!(st.settings.live_quality.is_empty());
}

#[test]
fn high_quality_switches_a_smooth_camera_back_to_the_main_stream() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    update(
        &mut st,
        Msg::SetLiveQuality(id.clone(), LiveQuality::Smooth),
    );
    let fx = update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Sub));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SwitchStream(_, StreamId::Sub)]
    ));
    update(&mut st, Msg::SetLiveQuality(id.clone(), LiveQuality::High));
    let fx = update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Main));
    assert!(matches!(
        fx.as_slice(),
        [Effect::SwitchStream(_, StreamId::Main)]
    ));
    assert!(update(&mut st, Msg::StreamChosen(id.clone(), StreamId::Main)).is_empty());
    assert_eq!(st.chosen.get(&id), Some(&StreamId::Main));
}
#[test]
fn preset_names_rename_save_delete_and_roundtrip_config() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    let p2 = PresetId::new("2");

    // Rename persists via SaveConfig and forwards to provider/bridge, surviving config round-trip.
    let fx = update(
        &mut st,
        Msg::RenamePreset {
            device: id.clone(),
            preset: p1.clone(),
            name: "  Cổng chính  ".into(),
        },
    );
    assert!(
        matches!(
            fx.as_slice(),
            [
                Effect::Ptz(d, PtzCmd::RenamePreset { preset, name }),
                Effect::SaveConfig,
            ] if d == &id && preset == &p1 && name == "Cổng chính"
        ),
        "unexpected effects: {fx:?}"
    );
    assert_eq!(
        st.preset_names_for(&id)
            .and_then(|m| m.get(p1.as_str()))
            .map(String::as_str),
        Some("Cổng chính")
    );
    let cfg = st.to_config();
    let dir = crate::test_home::data_dir();
    let reloaded = AppState::new(&dir, &cfg, Layout::default());
    assert_eq!(
        reloaded
            .preset_names_for(&id)
            .and_then(|m| m.get(p1.as_str()))
            .map(String::as_str),
        Some("Cổng chính")
    );

    // Save preset emits Ptz(SavePreset) and PresetSaved records the optional name.
    let fx = update(
        &mut st,
        Msg::SavePreset {
            device: id.clone(),
            name: Some("Sân sau".into()),
        },
    );
    assert!(matches!(
        crate::sitemap::tests::without_scan_load(&fx).as_slice(),
        [Effect::Ptz(d, PtzCmd::SavePreset(Some(n)))] if d == &id && n == "Sân sau"
    ));
    let fx = update(
        &mut st,
        Msg::PresetSaved {
            device: id.clone(),
            preset: p2.clone(),
            name: Some("Sân sau".into()),
            list: None,
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(
        st.preset_names_for(&id)
            .and_then(|m| m.get(p2.as_str()))
            .map(String::as_str),
        Some("Sân sau")
    );

    // Deleting a preset clears its stored name, deletes its thumbnail, and persists via SaveConfig.
    let fx = update(
        &mut st,
        Msg::PresetDeleted {
            device: id.clone(),
            preset: p2.clone(),
            list: None,
        },
    );
    assert!(
        matches!(
            fx.as_slice(),
            [
                Effect::DeletePresetThumb { device, preset },
                Effect::SaveConfig,
            ] if device == &id && preset == &p2
        ),
        "unexpected effects: {fx:?}"
    );
    assert!(
        st.preset_names_for(&id)
            .and_then(|m| m.get(p2.as_str()))
            .is_none(),
        "deleting a preset must clear its name"
    );

    // Blank rename clears custom name; removing camera drops remaining names.
    update(
        &mut st,
        Msg::RenamePreset {
            device: id.clone(),
            preset: p1.clone(),
            name: "   ".into(),
        },
    );
    assert!(st.preset_names_for(&id).is_none());

    update(
        &mut st,
        Msg::RenamePreset {
            device: id.clone(),
            preset: p1,
            name: "Gate".into(),
        },
    );
    let fx = update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.preset_names_for(&id).is_none());
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::DeleteCameraPresetThumbs(d) if d == &id))
    );
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::DeleteDeviceKey(d) if d == &id))
    );
}

#[test]
fn remember_popup_rect_persists_layout_and_ignores_duplicates_or_zero_size() {
    let mut st = state_with(&DeviceId::lan("c1"));
    let rect = PopupRect {
        x: 200,
        y: 120,
        width: 720,
        height: 540,
    };
    let fx = update(&mut st, Msg::RememberPopupRect("settings".into(), rect));
    assert!(matches!(fx.as_slice(), [Effect::SaveLayout]));
    assert_eq!(st.layout.popups.get("settings"), Some(&rect));

    // Identical rect emits no redundant save.
    let fx2 = update(&mut st, Msg::RememberPopupRect("settings".into(), rect));
    assert!(fx2.is_empty());

    // Zero-size or empty kind is ignored.
    let bad = PopupRect {
        x: 0,
        y: 0,
        width: 0,
        height: 400,
    };
    assert!(update(&mut st, Msg::RememberPopupRect("settings".into(), bad)).is_empty());
    assert!(update(&mut st, Msg::RememberPopupRect(String::new(), rect)).is_empty());
}

#[test]
fn emptying_the_fullscreen_slot_leaves_fullscreen() {
    let a = DeviceId::lan("a");
    let mut st = state_with(&a);
    update(&mut st, Msg::ToggleFullscreen(0));
    assert_eq!(st.fullscreen, Some(0));
    // The camera moves to another slot: the slot shown in fullscreen is now empty.
    update(
        &mut st,
        Msg::AssignTile {
            page: 0,
            slot: 1,
            device: Some(a.clone()),
        },
    );
    assert_eq!(st.fullscreen, None);
    assert_eq!(st.layout.fullscreen, None);
    // Clearing the fullscreen slot itself does the same.
    update(&mut st, Msg::ToggleFullscreen(1));
    update(
        &mut st,
        Msg::AssignTile {
            page: 0,
            slot: 1,
            device: None,
        },
    );
    assert_eq!(st.fullscreen, None);
}

#[test]
fn assigning_tiles_that_leave_the_fullscreen_slot_filled_keeps_fullscreen() {
    let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
    let mut st = state_with(&a);
    update(&mut st, Msg::AddCamera(area_cam(&b, "Cam")));
    update(&mut st, Msg::ToggleFullscreen(0));
    let assign = |st: &mut AppState, page, slot, device| {
        update(st, Msg::AssignTile { page, slot, device });
    };
    // A new camera replaces the one in the fullscreen slot: the slot is still filled.
    let c = DeviceId::lan("c");
    update(&mut st, Msg::AddCamera(area_cam(&c, "Cam")));
    assign(&mut st, 0, 0, Some(c));
    assert_eq!(st.fullscreen, Some(0));
    // Another slot gets a camera, or is cleared.
    assign(&mut st, 0, 2, Some(b.clone()));
    assert_eq!(st.fullscreen, Some(0));
    assign(&mut st, 0, 2, None);
    assert_eq!(st.fullscreen, Some(0));
    // A slot on another page.
    assign(&mut st, 1, 0, Some(b));
    assert_eq!(st.fullscreen, Some(0));
    assert_eq!(st.layout.fullscreen, Some((0, 0)));
}

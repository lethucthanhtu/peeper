//! Reducer tests: Camera groups, the group dialog and removing a camera.

use super::*;

#[test]
fn a_group_name_is_trimmed_folded_and_capped_and_blank_means_none() {
    assert_eq!(clean_group("  Trong   nhà 	"), Some("Trong nhà".into()));
    assert_eq!(clean_group(" 	 "), None);
    assert_eq!(clean_group(""), None);
    let long = "x".repeat(GROUP_MAX_CHARS + 5);
    assert_eq!(clean_group(&long).unwrap().chars().count(), GROUP_MAX_CHARS);
}

#[test]
fn set_camera_group_saves_survives_edit_and_is_dropped_with_the_camera() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    assert_eq!(st.group(&id), None);

    let fx = update(
        &mut st,
        Msg::SetCameraGroup(id.clone(), " Ngoài trời ".into()),
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.group(&id), Some("Ngoài trời"));
    // The same group again changes nothing and saves nothing.
    assert!(
        update(
            &mut st,
            Msg::SetCameraGroup(id.clone(), "Ngoài trời".into())
        )
        .is_empty()
    );
    // An unknown camera is ignored.
    assert!(
        update(
            &mut st,
            Msg::SetCameraGroup(DeviceId::lan("zz"), "X".into())
        )
        .is_empty()
    );

    // Saved with the camera, and read back.
    let cfg = st.to_config();
    assert_eq!(cfg.camera[0].group, "Ngoài trời");
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let back = AppState::new(&dir, &cfg, Layout::default());
    assert_eq!(back.group(&id), Some("Ngoài trời"));

    // Editing the connection (the form has no group) keeps the group.
    let mut edited = CameraConfig::from(st.camera(&id).unwrap());
    edited.host = "192.0.2.11".into();
    update(&mut st, Msg::EditCamera(edited));
    assert_eq!(st.group(&id), Some("Ngoài trời"));

    // A blank name takes the camera out of its group.
    let fx = update(&mut st, Msg::SetCameraGroup(id.clone(), "  ".into()));
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.group(&id), None);
    assert_eq!(st.to_config().camera[0].group, "");

    update(&mut st, Msg::SetCameraGroup(id.clone(), "Sân".into()));
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.groups.is_empty());
}

#[test]
fn group_names_lists_each_group_once_in_order() {
    let (a, b, c) = (DeviceId::lan("a"), DeviceId::lan("b"), DeviceId::lan("c"));
    let mut st = state_with(&a);
    for id in [&b, &c] {
        st.cameras.push(st.cameras[0].clone());
        st.cameras.last_mut().unwrap().id = id.clone();
    }
    update(&mut st, Msg::SetCameraGroup(a, "Trong nhà".into()));
    update(&mut st, Msg::SetCameraGroup(b, "Ngoài trời".into()));
    // Another case of a group in use joins that group, spelt as it already is.
    update(&mut st, Msg::SetCameraGroup(c.clone(), "trong NHÀ".into()));
    assert_eq!(st.group(&c), Some("Trong nhà"));
    assert_eq!(
        st.group_names(),
        vec!["Ngoài trời".to_owned(), "Trong nhà".to_owned()]
    );
}

#[test]
fn groups_differing_only_in_case_join_on_load_spelt_as_first_seen() {
    let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
    let mut cfg = Config::default();
    for (i, group) in ["Trong nh\u{e0}", "trong NH\u{c0}", "Garden", "garden"]
        .into_iter()
        .enumerate()
    {
        let mut cam = CameraConfig::new(
            DeviceId::lan(&format!("c{i}")),
            "Cam",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        );
        cam.group = group.into();
        cfg.camera.push(cam);
    }
    let st = AppState::new(&dir, &cfg, Layout::default());
    assert_eq!(st.group(&DeviceId::lan("c1")), Some("Trong nh\u{e0}"));
    assert_eq!(st.group(&DeviceId::lan("c3")), Some("Garden"));
    assert_eq!(
        st.group_names(),
        vec!["Garden".to_owned(), "Trong nh\u{e0}".to_owned()]
    );
}

#[test]
fn the_group_dialog_opens_for_a_known_camera_and_closes_on_save_or_removal() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    update(&mut st, Msg::OpenCameraGroup(DeviceId::lan("zz")));
    assert_eq!(st.dialogs.open, None);

    update(&mut st, Msg::OpenCameraGroup(id.clone()));
    assert_eq!(st.dialogs.open, Some(Dialog::CameraGroup(id.clone())));
    // Saving the same (empty) group still closes the dialog, with nothing to save.
    assert!(update(&mut st, Msg::SetCameraGroup(id.clone(), String::new())).is_empty());
    assert_eq!(st.dialogs.open, None);

    update(&mut st, Msg::OpenCameraGroup(id.clone()));
    update(&mut st, Msg::RemoveCamera(id));
    assert_eq!(st.dialogs.open, None);
}

#[test]
fn remove_camera_closes_its_playback_and_verify_code_dialog() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    update(
        &mut st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    let fx = update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.playback.is_none());
    assert!(fx.iter().any(|e| matches!(e, Effect::PlaybackStop)));

    update(&mut st, Msg::OpenVerifyCode(id.clone()));
    assert_eq!(st.dialogs.open, Some(Dialog::VerifyCode(id.clone())));
    let fx = update(
        &mut st,
        Msg::SubmitVerificationCode(id.clone(), SecretString::from("FAKE-CODE")),
    );
    assert_eq!(st.dialogs.open, None);
    assert!(matches!(
        fx.as_slice(),
        [Effect::SetVerificationCode(d, _)] if d == &id
    ));
}

#[test]
fn removing_a_camera_cancels_its_clip_and_forgets_its_ptz_failure_and_held_preset_delete() {
    use crate::ptz_failure::PtzFailReason;
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    update(
        &mut st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    update(&mut st, Msg::OpenClipExport);
    update(&mut st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
    let fx = update(&mut st, Msg::Clip(ClipMsg::Confirm));
    let seq = fx
        .iter()
        .find_map(|e| match e {
            Effect::ClipStart { seq, .. } => Some(*seq),
            _ => None,
        })
        .expect("the export starts");
    update(
        &mut st,
        Msg::PtzFailed(id.clone(), PtzCmd::Stop, PtzFailReason::Unreachable),
    );
    update(
        &mut st,
        Msg::DeletePreset {
            device: id.clone(),
            preset: PresetId::new("1"),
        },
    );
    assert!(st.ptz_failures.is_failing(&id) && st.preset_undo.due(&id).is_some());

    let fx = update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::ClipCancel(s) if *s == seq)),
        "{fx:?}"
    );
    assert!(!st.clip.busy() && st.clip.dialog.is_none());
    assert!(!st.ptz_failures.is_failing(&id));
    assert_eq!(st.preset_undo.due(&id), None);
}

/// Saving a camera under an id that exists replaces it like Edit does: same list position, and
/// what was learned from the old connection (presets, chosen stream, thumbnails) is dropped.
#[test]
fn adding_a_camera_under_an_existing_id_replaces_it_like_edit() {
    let (a, b) = (DeviceId::lan("a"), DeviceId::lan("b"));
    let mut st = state_with(&a);
    let new_cam = |id: &DeviceId, host: &str| {
        CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            host,
        )
    };
    update(&mut st, Msg::AddCamera(new_cam(&b, "192.0.2.11")));
    let p1 = PresetId::new("1");
    st.chosen.insert(a.clone(), StreamId::Main);
    st.presets.insert(
        a.clone(),
        vec![Preset {
            id: p1.clone(),
            name: "1".into(),
            position: None,
        }],
    );
    st.preset_thumbs.insert(
        (a.clone(), p1),
        (
            1,
            ThumbPixels {
                size: [1, 1],
                rgba: std::sync::Arc::from(vec![0_u8; 4]),
            },
        ),
    );

    let fx = update(&mut st, Msg::AddCamera(new_cam(&a, "192.0.2.12")));

    let ids: Vec<_> = st.cameras.iter().map(|c| c.id.clone()).collect();
    assert_eq!(ids, vec![a.clone(), b]);
    assert!(!st.chosen.contains_key(&a));
    assert!(!st.presets.contains_key(&a));
    assert!(st.preset_thumbs.is_empty());
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StopTile(d) if d == &a))
    );
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StartTile(d) if d == &a))
    );
}

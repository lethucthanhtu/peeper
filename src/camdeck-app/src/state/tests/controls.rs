//! Reducer tests: Camera controls: detection area editor, camera settings and the siren.

use super::*;

#[test]
fn area_messages_reach_the_editor_and_drop_unknown_cameras() {
    use camdeck_core::area::{DetectionArea, DetectionZone};

    let id = DeviceId::lan("cam-area");
    let mut st = state_with(&id);
    let fx = update(&mut st, Msg::Area(AreaMsg::Edit(id.clone())));
    assert!(matches!(fx.as_slice(), [Effect::AreaRead(d)] if d == &id));
    let area = DetectionArea::new(DetectionZone::Motion, 2, 2).unwrap();
    update(&mut st, Msg::Area(AreaMsg::Read(id.clone(), Ok(area))));
    update(&mut st, Msg::Area(AreaMsg::Fill(true)));
    let fx = update(&mut st, Msg::Area(AreaMsg::Save));
    assert!(
        matches!(fx.as_slice(), [Effect::AreaSet(d, a, 1)] if d == &id && a.active_count() == 4)
    );
    // Removing the camera closes its editor.
    update(&mut st, Msg::RemoveCamera(id.clone()));
    assert!(st.area.editor().is_none());
    let gone = DeviceId::lan("gone");
    assert!(update(&mut st, Msg::Area(AreaMsg::Toggle(gone.clone()))).is_empty());
    assert!(!st.area.shown(&gone));
}

#[test]
fn cam_settings_optimistic_set_rollback_and_banner() {
    use camdeck_core::caps::{CameraSettingKey, CameraSettingValue, NightVisionMode};

    let id = DeviceId::lan("cam-det");
    let mut st = state_with(&id);

    let fx = update(&mut st, Msg::CamSettings(CamSettingsMsg::Open(id.clone())));
    assert!(matches!(fx.as_slice(), [Effect::CamSettingsRead(d)] if d == &id));

    update(
        &mut st,
        Msg::CamSettings(CamSettingsMsg::Read(
            id.clone(),
            CameraSettingKey::NightVision,
            Some(CameraSettingValue::NightVision(NightVisionMode::Smart)),
        )),
    );
    let fx = update(
        &mut st,
        Msg::CamSettings(CamSettingsMsg::Set(
            id.clone(),
            CameraSettingKey::NightVision,
            CameraSettingValue::NightVision(NightVisionMode::Color),
        )),
    );
    let seq = match fx.as_slice() {
        [
            Effect::CamSettingsSet(
                d,
                CameraSettingKey::NightVision,
                CameraSettingValue::NightVision(NightVisionMode::Color),
                seq,
            ),
        ] if d == &id => *seq,
        other => panic!("unexpected effects: {other:?}"),
    };
    assert_eq!(
        st.cam_settings.night_vision(&id),
        Some(NightVisionMode::Color)
    );

    // Failure rolls back to Smart and pushes one error banner.
    update(
        &mut st,
        Msg::CamSettings(CamSettingsMsg::Done(
            id.clone(),
            CameraSettingKey::NightVision,
            seq,
            None,
        )),
    );
    assert_eq!(
        st.cam_settings.night_vision(&id),
        Some(NightVisionMode::Smart)
    );
    assert!(
        st.banners.iter().any(|b| b.kind == BannerKind::Error),
        "rollback must surface an error banner"
    );
}

#[test]
fn siren_confirm_watches_expiry_and_clears_indicator() {
    use camdeck_core::caps::QuickControl;

    let id = DeviceId::lan("cam-siren");
    let mut st = state_with(&id);

    update(
        &mut st,
        Msg::Quick(QuickMsg::Set(id.clone(), QuickControl::Siren, true)),
    );
    let fx = update(&mut st, Msg::Quick(QuickMsg::ConfirmSiren));
    let set_seq = fx
        .iter()
        .find_map(|e| match e {
            Effect::QuickSet(d, QuickControl::Siren, true, seq) if d == &id => Some(*seq),
            _ => None,
        })
        .expect("ConfirmSiren emits QuickSet");
    assert!(st.quick.siren_on(&id));

    let fx = update(
        &mut st,
        Msg::Quick(QuickMsg::Done(
            id.clone(),
            QuickControl::Siren,
            set_seq,
            Some(true),
        )),
    );
    let watch_seq = fx
        .iter()
        .find_map(|e| match e {
            Effect::QuickWatchSiren(d, seq, delay) if d == &id && !delay.is_zero() => Some(*seq),
            _ => None,
        })
        .expect("Done(Siren, true) emits QuickWatchSiren");
    assert_eq!(set_seq, watch_seq);
    assert!(st.quick.siren_on(&id));

    update(
        &mut st,
        Msg::Quick(QuickMsg::SirenElapsed(id.clone(), watch_seq)),
    );
    assert!(!st.quick.siren_on(&id));
}

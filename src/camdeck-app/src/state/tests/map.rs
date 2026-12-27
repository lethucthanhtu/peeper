//! Reducer tests: the Map screen. The retired area sketch's saved fields stay as loaded
//! (ADR-0078 §1a); opening a camera from the map.

use super::*;

mod visit;

/// Three cameras in two areas, with the old sketch's saved rectangle and marker positions.
fn sketch_state() -> (AppState, [DeviceId; 3]) {
    let ids = [
        DeviceId::lan("cam-a"),
        DeviceId::lan("cam-b"),
        DeviceId::lan("cam-c"),
    ];
    let dir = crate::test_home::data_dir();
    let cfg = Config {
        camera: vec![
            area_cam(&ids[0], "Garden 1"),
            area_cam(&ids[1], "Porch"),
            area_cam(&ids[2], "Gate"),
        ],
        areas: vec![
            Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                cameras: vec![ids[0].clone(), ids[1].clone()],
                map_rect: Some(MapRect {
                    x: 40.0,
                    y: 60.0,
                    w: 320.0,
                    h: 180.0,
                }),
            },
            Area {
                id: "area:front".into(),
                name: "Front".into(),
                cameras: vec![ids[2].clone()],
                map_rect: None,
            },
        ],
        map_cameras: ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let step = 40.0 * i as f32;
                (
                    id.as_str().to_owned(),
                    MapPoint {
                        x: 100.0 + step,
                        y: 120.0,
                    },
                )
            })
            .collect(),
        ..Config::default()
    };
    let state = AppState::new(&dir, &cfg, Layout::default());
    (state, ids)
}

#[test]
fn no_msg_writes_the_retired_sketch_fields() {
    let (mut st, [a, b, c]) = sketch_state();
    let saved = st.settings.map_cameras.clone();
    let garden_rect = st.areas()[0].map_rect;

    for msg in [
        Msg::OpenMap,
        Msg::AssignCameraToArea {
            camera: b.clone(),
            area_id: Some("area:front".into()),
        },
        Msg::AssignCameraToArea {
            camera: a.clone(),
            area_id: None,
        },
        Msg::CreateArea {
            name: "Shed".into(),
        },
        Msg::AcceptAreaSuggestion {
            name: "Drive".into(),
            cameras: vec![a.clone()],
        },
        Msg::DeleteArea {
            id: "area:front".into(),
        },
        Msg::RemoveCamera(c.clone()),
        Msg::CloseMap,
    ] {
        let label = format!("{msg:?}");
        update(&mut st, msg);
        assert_eq!(st.settings.map_cameras, saved, "after {label}");
    }
    let garden = st.areas().iter().find(|ar| ar.id == "area:garden");
    assert_eq!(garden.and_then(|ar| ar.map_rect), garden_rect);

    // The loaded values reach the next save unchanged.
    let cfg = st.to_config();
    assert_eq!(cfg.map_cameras, saved);
    let garden = cfg.areas.iter().find(|ar| ar.id == "area:garden");
    assert_eq!(garden.and_then(|ar| ar.map_rect), garden_rect);
}

#[test]
fn a_fresh_state_saves_no_sketch_fields() {
    let id = DeviceId::lan("a");
    let mut st = state_with(&id);
    update(
        &mut st,
        Msg::CreateArea {
            name: "Garden".into(),
        },
    );
    let area_id = Some(st.areas()[0].id.clone());
    update(
        &mut st,
        Msg::AssignCameraToArea {
            camera: id.clone(),
            area_id,
        },
    );
    let cfg = st.to_config();
    assert!(cfg.map_cameras.is_empty());
    assert!(cfg.areas.iter().all(|ar| ar.map_rect.is_none()));
    assert_eq!(cfg.version, 2);
}

#[test]
fn opening_a_camera_from_the_map_closes_it_and_focuses_the_camera() {
    let (mut st, [_, b, _]) = sketch_state();
    update(&mut st, Msg::OpenMap);
    assert!(st.map_open);
    let fx = update(&mut st, Msg::OpenCameraFromMap(b.clone()));
    assert!(!st.map_open);
    assert!(st.fullscreen.is_some());
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::StartTile(d) if d == &b))
    );
    assert!(fx.iter().any(|e| matches!(e, Effect::SaveLayout)));
}

/// Starts a clip export on an open playback of `id`; returns its sequence number.
fn export_clip(st: &mut AppState, id: &DeviceId) -> u64 {
    update(
        st,
        Msg::OpenPlayback {
            device: id.clone(),
            day: (2026, 11, 24),
            day_start_unix: 1_700_000_000,
        },
    );
    update(st, Msg::OpenClipExport);
    update(st, Msg::Clip(ClipMsg::SetDir(r"E:\Clips".into())));
    let fx = update(st, Msg::Clip(ClipMsg::Confirm));
    fx.iter()
        .find_map(|e| match e {
            Effect::ClipStart { seq, .. } => Some(*seq),
            _ => None,
        })
        .expect("the export starts")
}

#[test]
fn opening_the_map_closes_playback_like_the_close_button() {
    for toggle in [false, true] {
        let id = DeviceId::lan("a");
        let mut st = state_with(&id);
        let seq = export_clip(&mut st, &id);
        let msg = if toggle { Msg::ToggleMap } else { Msg::OpenMap };
        let fx = update(&mut st, msg);
        assert!(st.map_open && st.playback.is_none());
        assert!(
            fx.iter()
                .any(|e| matches!(e, Effect::ClipCancel(s) if *s == seq)),
            "the running export is cancelled (toggle: {toggle}): {fx:?}"
        );
        assert!(fx.iter().any(|e| matches!(e, Effect::PlaybackStop)));
        assert!(!st.clip.busy());
    }
}

#[test]
fn opening_the_map_forgets_a_day_events_fetch_parked_by_eco() {
    for toggle in [false, true] {
        let id = DeviceId::lan("a");
        let park = |st: &mut AppState| {
            st.settings.eco = true;
            update(st, Msg::WindowAway(true));
            let open = Msg::OpenPlayback {
                device: id.clone(),
                day: (2026, 11, 24),
                day_start_unix: 1_700_000_000,
            };
            update(st, open);
        };
        // Control: the setup does park a fetch.
        let mut control = state_with(&id);
        park(&mut control);
        assert!(control.day_events.take_deferred(), "the fetch is parked");

        let mut st = state_with(&id);
        park(&mut st);
        update(&mut st, if toggle { Msg::ToggleMap } else { Msg::OpenMap });
        assert!(st.playback.is_none());
        assert!(
            !st.day_events.take_deferred(),
            "no panel is left to fill (toggle: {toggle})"
        );
    }
}

#[test]
fn the_prediction_switch_is_saved_and_loaded_without_changing_other_map_settings() {
    let id = DeviceId::lan("gate");
    let mut state = state_with(&id);
    assert!(state.settings.map.prediction);
    let mut next = state.settings.map.clone();
    next.prediction = false;

    assert!(matches!(
        update(&mut state, Msg::SetMapConfig(next)).as_slice(),
        [Effect::SaveConfig]
    ));
    assert!(!state.settings.map.prediction);
    assert!(state.settings.map.auto_scan);

    let dir = crate::test_home::data_dir();
    let config = state.to_config();
    let reloaded = AppState::new(&dir, &config, Layout::default());
    assert!(!reloaded.settings.map.prediction);
    assert!(reloaded.settings.map.auto_scan);
}

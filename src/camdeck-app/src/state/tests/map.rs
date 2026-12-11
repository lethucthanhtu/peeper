//! Reducer tests: The 2D map: drag, resize, persistence and opening a camera.

use super::*;

#[test]
fn map2d_drag_move_resize_persistence_and_open_camera_work() {
    let a = DeviceId::lan("cam-a");
    let b = DeviceId::lan("cam-b");
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let cfg = Config {
        camera: vec![area_cam(&a, "Garden 1"), area_cam(&b, "Porch")],
        areas: vec![
            Area {
                id: "area:garden".into(),
                name: "Garden".into(),
                cameras: vec![a.clone()],
                map_rect: None,
            },
            Area {
                id: "area:front".into(),
                name: "Front".into(),
                cameras: vec![],
                map_rect: None,
            },
        ],
        ..Config::default()
    };
    let mut st = AppState::new(&dir, &cfg, Layout::default());

    // Move camera b onto Front area with an explicit map point -> assigns + persists.
    let fx = update(
        &mut st,
        Msg::MoveCameraOnMap {
            camera: b.clone(),
            pos: MapPoint { x: 640.0, y: 180.0 },
            area_id: Some("area:front".into()),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.area_of(&b).map(|ar| ar.id.as_str()), Some("area:front"));
    assert_eq!(
        st.settings.map_cameras.get(b.as_str()),
        Some(&MapPoint { x: 640.0, y: 180.0 })
    );

    // Move Front area -> shifts member camera b by the same delta.
    let before_front = st
        .map_layout()
        .areas
        .into_iter()
        .find(|ar| ar.id == "area:front")
        .unwrap()
        .rect;
    let moved_rect = MapRect {
        x: before_front.x + 20.0,
        y: before_front.y + 10.0,
        w: before_front.w,
        h: before_front.h,
    };
    let fx = update(
        &mut st,
        Msg::MoveArea {
            id: "area:front".into(),
            rect: moved_rect,
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.areas()[1].map_rect, Some(moved_rect));
    let shifted = st.settings.map_cameras[b.as_str()];
    assert!(
        moved_rect.contains(shifted),
        "shifted camera stays inside area"
    );

    // Resize Front area -> clamps camera inside resized rect.
    let smaller = MapRect {
        x: moved_rect.x,
        y: moved_rect.y,
        w: 180.0,
        h: 130.0,
    };
    update(
        &mut st,
        Msg::ResizeArea {
            id: "area:front".into(),
            rect: smaller,
        },
    );
    assert_eq!(st.areas()[1].map_rect, Some(smaller));
    assert!(smaller.contains(st.settings.map_cameras[b.as_str()]));

    // Round-trip through Config preserves map_rect and map_cameras.
    let saved = st.to_config();
    let reloaded = AppState::new(&dir, &saved, Layout::default());
    assert_eq!(reloaded.areas()[1].map_rect, Some(smaller));
    assert_eq!(
        reloaded.settings.map_cameras.get(b.as_str()),
        st.settings.map_cameras.get(b.as_str())
    );

    // OpenCameraFromMap closes map, places unplaced camera, starts tile, and focuses it.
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

    // ResetMapLayout clears custom positions.
    let fx = update(&mut st, Msg::ResetMapLayout);
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert!(!st.has_custom_map_positions());

    // A drop far outside the target area keeps the membership and stays outside,
    // clamped only to the map canvas (an outdoor camera, ADR wall placement).
    let front_rect = st
        .map_layout()
        .areas
        .into_iter()
        .find(|ar| ar.id == "area:front")
        .unwrap()
        .rect;
    update(
        &mut st,
        Msg::MoveCameraOnMap {
            camera: b.clone(),
            pos: MapPoint { x: -50.0, y: 10.0 },
            area_id: Some("area:front".into()),
        },
    );
    let outdoor = st.settings.map_cameras[b.as_str()];
    assert_eq!(st.area_of(&b).map(|ar| ar.id.as_str()), Some("area:front"));
    assert_eq!(outdoor, MapPoint { x: 16.0, y: 16.0 });
    assert!(!front_rect.contains(outdoor));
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
fn an_outdoor_camera_keeps_its_side_of_the_wall_when_the_area_moves_or_resizes() {
    use camdeck_config::map_placement::{WallPlacement, classify};
    let a = DeviceId::lan("cam-a");
    let house = MapRect {
        x: 300.0,
        y: 200.0,
        w: 300.0,
        h: 200.0,
    };
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let cfg = Config {
        camera: vec![area_cam(&a, "Gate")],
        areas: vec![Area {
            id: "area:house".into(),
            name: "House".into(),
            cameras: vec![a.clone()],
            map_rect: Some(house),
        }],
        ..Config::default()
    };
    let mut st = AppState::new(&dir, &cfg, Layout::default());

    // Dropped just outside the left wall: snaps onto it.
    update(
        &mut st,
        Msg::MoveCameraOnMap {
            camera: a.clone(),
            pos: MapPoint { x: 292.0, y: 300.0 },
            area_id: Some("area:house".into()),
        },
    );
    assert_eq!(
        st.settings.map_cameras[a.as_str()],
        MapPoint { x: 300.0, y: 300.0 }
    );

    // Dropped well outside: stays outdoors, membership kept.
    update(
        &mut st,
        Msg::MoveCameraOnMap {
            camera: a.clone(),
            pos: MapPoint { x: 240.0, y: 300.0 },
            area_id: Some("area:house".into()),
        },
    );
    assert_eq!(
        st.settings.map_cameras[a.as_str()],
        MapPoint { x: 240.0, y: 300.0 }
    );

    // Moving the area carries the outdoor camera along, still outside.
    let moved = MapRect { x: 350.0, ..house };
    update(
        &mut st,
        Msg::MoveArea {
            id: "area:house".into(),
            rect: moved,
        },
    );
    let carried = st.settings.map_cameras[a.as_str()];
    assert_eq!(carried, MapPoint { x: 290.0, y: 300.0 });
    assert_eq!(classify(moved, carried), WallPlacement::Outside);

    // Shrinking the area does not pull the outdoor camera inside.
    let smaller = MapRect {
        w: 200.0,
        h: 150.0,
        ..moved
    };
    update(
        &mut st,
        Msg::ResizeArea {
            id: "area:house".into(),
            rect: smaller,
        },
    );
    assert_eq!(st.settings.map_cameras[a.as_str()], carried);
    assert_eq!(st.area_of(&a).map(|ar| ar.id.as_str()), Some("area:house"));
}

#[test]
fn an_arrow_step_never_parks_a_camera_on_the_area_title() {
    let a = DeviceId::lan("cam-a");
    let house = MapRect {
        x: 300.0,
        y: 200.0,
        w: 300.0,
        h: 200.0,
    };
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    // Saved by an older version just below the title header.
    let top_inner = MapPoint { x: 450.0, y: 240.0 };
    let mut cfg = Config {
        camera: vec![area_cam(&a, "Hall")],
        areas: vec![Area {
            id: "area:house".into(),
            name: "House".into(),
            cameras: vec![a.clone()],
            map_rect: Some(house),
        }],
        ..Config::default()
    };
    cfg.map_cameras.insert(a.as_str().to_owned(), top_inner);
    let mut st = AppState::new(&dir, &cfg, Layout::default());
    let nudge = |st: &mut AppState, x: f32, y: f32| {
        update(
            st,
            Msg::NudgeCameraOnMap {
                camera: a.clone(),
                pos: MapPoint { x, y },
                area_id: Some("area:house".into()),
            },
        );
        st.settings.map_cameras[a.as_str()]
    };

    // Up from the interior: past the title, onto the top wall.
    assert_eq!(
        nudge(&mut st, 450.0, 215.0),
        MapPoint { x: 450.0, y: 200.0 }
    );
    // Up again: crosses the wall, now outside.
    assert_eq!(
        nudge(&mut st, 450.0, 175.0),
        MapPoint { x: 450.0, y: 175.0 }
    );
    // Back down onto the wall stays there; one more step goes below the title.
    assert_eq!(
        nudge(&mut st, 450.0, 200.0),
        MapPoint { x: 450.0, y: 200.0 }
    );
    assert_eq!(nudge(&mut st, 450.0, 225.0), top_inner);
}

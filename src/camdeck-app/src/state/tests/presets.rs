//! Reducer tests: Preset pictures: capture, settle, revisions and the memory cap.

use super::*;

#[test]
fn preset_thumb_captured_on_save_when_live_and_skipped_when_offline() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");

    // Offline tile: saving a preset does not request a live-frame capture.
    let fx = update(
        &mut st,
        Msg::PresetSaved {
            device: id.clone(),
            preset: p1.clone(),
            name: Some("Gate".into()),
            list: None,
        },
    );
    assert!(
        !fx.iter()
            .any(|e| matches!(e, Effect::CapturePresetThumb { .. }))
    );

    // Live tile: saving a preset captures a thumbnail immediately from the live frame.
    st.tiles.insert(
        id.clone(),
        TileView {
            state: StateKind::Live,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        },
    );
    let p2 = PresetId::new("2");
    let fx = update(
        &mut st,
        Msg::PresetSaved {
            device: id.clone(),
            preset: p2.clone(),
            name: Some("Yard".into()),
            list: None,
        },
    );
    assert!(
        fx.iter()
            .any(|e| matches!(e, Effect::CapturePresetThumb { device, preset } if device == &id && preset == &p2)),
        "expected immediate live thumbnail capture on save, got {fx:?}"
    );
}

#[test]
fn preset_thumb_settle_after_goto_cancels_on_newer_move_or_failure() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    let p2 = PresetId::new("2");
    st.tiles.insert(
        id.clone(),
        TileView {
            state: StateKind::Live,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        },
    );
    let sync_fx = update(
        &mut st,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: p1.clone(),
                    name: "Gate".into(),
                    position: None,
                },
                Preset {
                    id: p2.clone(),
                    name: "Yard".into(),
                    position: None,
                },
            ],
        ),
    );
    assert!(matches!(
        sync_fx.as_slice(),
        [Effect::SyncPresetThumbs { device, keep }] if device == &id && keep == &[p1.clone(), p2.clone()]
    ));

    // Goto schedules a settle capture for its move generation.
    let fx = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let moves = fx
        .iter()
        .find_map(|e| match e {
            Effect::CapturePresetThumbAfter {
                device,
                preset,
                moves,
                delay,
            } if device == &id && preset == &p1 && *delay == PRESET_THUMB_GOTO_SETTLE => {
                Some(*moves)
            }
            _ => None,
        })
        .expect("CapturePresetThumbAfter scheduled");

    // When the settle timer fires with matching move generation, capture runs.
    let fx = update(
        &mut st,
        Msg::PresetThumbSettleDue {
            device: id.clone(),
            preset: p1.clone(),
            moves,
        },
    );
    assert!(matches!(
        fx.as_slice(),
        [Effect::CapturePresetThumb { device, preset }] if device == &id && preset == &p1
    ));

    // A newer manual move cancels a stale settle timer.
    let fx2 = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p2.clone())));
    let moves2 = fx2
        .iter()
        .find_map(|e| match e {
            Effect::CapturePresetThumbAfter { moves, .. } => Some(*moves),
            _ => None,
        })
        .expect("second settle scheduled");
    update(
        &mut st,
        Msg::Ptz(
            id.clone(),
            PtzCmd::Move(camdeck_core::traits::PtzVelocity {
                pan: 0.5,
                tilt: 0.0,
                zoom: 0.0,
            }),
        ),
    );
    let stale = update(
        &mut st,
        Msg::PresetThumbSettleDue {
            device: id.clone(),
            preset: p2.clone(),
            moves: moves2,
        },
    );
    assert!(stale.is_empty(), "manual move must cancel stale settle");

    // A failed goto cancels its settle timer too.
    let fx3 = update(&mut st, Msg::Ptz(id.clone(), PtzCmd::Goto(p1.clone())));
    let moves3 = fx3
        .iter()
        .find_map(|e| match e {
            Effect::CapturePresetThumbAfter { moves, .. } => Some(*moves),
            _ => None,
        })
        .expect("third settle scheduled");
    update(&mut st, Msg::PtzGotoFailed(id.clone(), p1.clone()));
    let after_fail = update(
        &mut st,
        Msg::PresetThumbSettleDue {
            device: id.clone(),
            preset: p1.clone(),
            moves: moves3,
        },
    );
    assert!(after_fail.is_empty(), "failed goto must cancel settle");
}

#[test]
fn preset_thumb_ready_updates_revision_and_cleans_up_on_delete_or_prune() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let p1 = PresetId::new("1");
    let p2 = PresetId::new("2");
    update(
        &mut st,
        Msg::PresetsLoaded(
            id.clone(),
            vec![
                Preset {
                    id: p1.clone(),
                    name: "Gate".into(),
                    position: None,
                },
                Preset {
                    id: p2.clone(),
                    name: "Yard".into(),
                    position: None,
                },
            ],
        ),
    );
    let px = ThumbPixels {
        size: [2, 2],
        rgba: std::sync::Arc::from([255u8; 16]),
    };
    update(
        &mut st,
        Msg::PresetThumbReady {
            device: id.clone(),
            preset: p1.clone(),
            pixels: px.clone(),
        },
    );
    let rev1 = st.preset_thumb(&id, &p1).expect("thumb stored").0;
    update(
        &mut st,
        Msg::PresetThumbReady {
            device: id.clone(),
            preset: p1.clone(),
            pixels: px.clone(),
        },
    );
    let rev2 = st.preset_thumb(&id, &p1).expect("thumb refreshed").0;
    assert!(rev2 > rev1, "refresh must bump revision");

    update(
        &mut st,
        Msg::PresetThumbReady {
            device: id.clone(),
            preset: p2.clone(),
            pixels: px,
        },
    );
    // Deleting p1 drops only p1's thumbnail.
    update(
        &mut st,
        Msg::PresetDeleted {
            device: id.clone(),
            preset: p1.clone(),
            list: None,
        },
    );
    assert!(st.preset_thumb(&id, &p1).is_none());
    assert!(st.preset_thumb(&id, &p2).is_some());

    // An empty list (failed or route-uncertain read) neither prunes memory nor disk.
    let fx = update(&mut st, Msg::PresetsLoaded(id.clone(), Vec::new()));
    assert!(fx.is_empty(), "{fx:?}");
    assert!(st.preset_thumb(&id, &p2).is_some());

    // A list without p2 prunes it from memory and disk.
    let only_p1 = vec![Preset {
        id: p1.clone(),
        name: "Gate".into(),
        position: None,
    }];
    let fx = update(&mut st, Msg::PresetsLoaded(id.clone(), only_p1));
    assert!(matches!(fx.as_slice(), [Effect::SyncPresetThumbs { .. }]));
    assert!(st.preset_thumb(&id, &p2).is_none());

    // Pictures read back from disk never replace a newer one already shown.
    let newer = ThumbPixels {
        size: [2, 2],
        rgba: std::sync::Arc::from(vec![9u8; 16]),
    };
    update(
        &mut st,
        Msg::PresetThumbReady {
            device: id.clone(),
            preset: p1.clone(),
            pixels: newer.clone(),
        },
    );
    update(
        &mut st,
        Msg::PresetThumbsRestored {
            device: id.clone(),
            thumbs: vec![(p1.clone(), thumb_px())],
        },
    );
    assert_eq!(st.preset_thumb(&id, &p1).unwrap().1.size, newer.size);
}

#[test]
fn decoded_preset_pictures_in_memory_stay_under_the_cap_and_drop_the_oldest() {
    let id = DeviceId::lan("cam-1");
    let mut st = state_with(&id);
    let big = |b: u8| ThumbPixels {
        size: [1024, 1024],
        rgba: std::sync::Arc::from(vec![b; 1024 * 1024 * 4]),
    };
    let ids: Vec<PresetId> = (1..=4).map(|n| PresetId::new(n.to_string())).collect();
    let list = ids
        .iter()
        .map(|p| Preset {
            id: p.clone(),
            name: p.as_str().into(),
            position: None,
        })
        .collect();
    update(&mut st, Msg::PresetsLoaded(id.clone(), list));
    for p in &ids {
        update(
            &mut st,
            Msg::PresetThumbReady {
                device: id.clone(),
                preset: p.clone(),
                pixels: big(1),
            },
        );
    }
    // Four 4 MiB pictures do not fit in 8 MiB: the two oldest are gone.
    assert!(st.preset_thumb(&id, &ids[0]).is_none());
    assert!(st.preset_thumb(&id, &ids[1]).is_none());
    assert!(st.preset_thumb(&id, &ids[2]).is_some());
    assert!(st.preset_thumb(&id, &ids[3]).is_some());
}

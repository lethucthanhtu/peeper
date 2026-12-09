//! Reducer tests: Areas: create, assign, reorder, twins and suggestions.

use super::*;

#[test]
fn areas_crud_assignment_reordering_and_config_roundtrip() {
    let a = DeviceId::lan("cam-a");
    let b = DeviceId::lan("cam-b");
    let c = DeviceId::lan("cam-c");
    let cfg = Config {
        camera: vec![
            area_cam(&a, "Garden 1"),
            area_cam(&b, "Garden 2"),
            area_cam(&c, "Front Gate"),
        ],
        ..Config::default()
    };
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut st = AppState::new(&dir, &cfg, Layout::default());

    assert!(st.areas().is_empty());
    assert_eq!(
        st.unassigned_cameras(),
        vec![a.clone(), b.clone(), c.clone()]
    );

    // Suggestions propose Garden from Garden 1 + Garden 2.
    let sugg = st.area_suggestions();
    assert_eq!(sugg.len(), 1);
    assert_eq!(sugg[0].name, "Garden");
    assert_eq!(sugg[0].cameras, vec![a.clone(), b.clone()]);

    // Accept suggestion creates the area and assigns both cameras in order.
    let fx = update(
        &mut st,
        Msg::AcceptAreaSuggestion {
            name: sugg[0].name.clone(),
            cameras: sugg[0].cameras.clone(),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.areas().len(), 1);
    let garden_id = st.areas()[0].id.clone();
    assert_eq!(st.area_groups()[0].cameras, vec![a.clone(), b.clone()]);
    assert_eq!(st.unassigned_cameras(), vec![c.clone()]);
    assert!(st.area_suggestions().is_empty());

    // Duplicate name (case-insensitive) and blank name are ignored.
    assert!(
        update(
            &mut st,
            Msg::CreateArea {
                name: "garden".into()
            }
        )
        .is_empty()
    );
    assert!(update(&mut st, Msg::CreateArea { name: "   ".into() }).is_empty());

    // Create second area and move cam-b from Garden to Front (enforces at most one area).
    let fx = update(
        &mut st,
        Msg::CreateArea {
            name: "Front".into(),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    let front_id = st.areas()[1].id.clone();

    let fx = update(
        &mut st,
        Msg::AssignCameraToArea {
            camera: b.clone(),
            area_id: Some(front_id.clone()),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(
        st.area_of(&a).map(|ar| ar.id.as_str()),
        Some(garden_id.as_str())
    );
    assert_eq!(
        st.area_of(&b).map(|ar| ar.id.as_str()),
        Some(front_id.as_str())
    );

    // Assign cam-c to Front, then reorder cam-c above cam-b.
    update(
        &mut st,
        Msg::AssignCameraToArea {
            camera: c.clone(),
            area_id: Some(front_id.clone()),
        },
    );
    assert_eq!(st.area_groups()[1].cameras, vec![b.clone(), c.clone()]);
    let fx = update(
        &mut st,
        Msg::ReorderCameraInArea {
            area_id: front_id.clone(),
            camera: c.clone(),
            delta: -1,
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.area_groups()[1].cameras, vec![c.clone(), b.clone()]);

    // Rename Front -> Porch; round-trip through Config.
    let fx = update(
        &mut st,
        Msg::RenameArea {
            id: front_id.clone(),
            name: "Porch".into(),
        },
    );
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    let saved = st.to_config();
    let reloaded = AppState::new(&dir, &saved, Layout::default());
    assert_eq!(reloaded.areas().len(), 2);
    assert_eq!(reloaded.areas()[1].name, "Porch");
    assert_eq!(reloaded.areas()[1].cameras, vec![c.clone(), b.clone()]);

    // Delete Porch makes its cameras unassigned again.
    let fx = update(&mut st, Msg::DeleteArea { id: front_id });
    assert!(matches!(fx.as_slice(), [Effect::SaveConfig]));
    assert_eq!(st.areas().len(), 1);
    assert_eq!(st.unassigned_cameras(), vec![b, c]);
}

#[test]
fn areas_treat_linked_twin_cameras_as_one_canonical_camera() {
    let lan = DeviceId::lan("lan-garden");
    let cloud = DeviceId::bridge("ezviz", "SERIAL9999");
    let other = DeviceId::lan("lan-garden-2");
    // Pre-existing config stored the cloud twin id in an area before serials linked them.
    let cfg = Config {
        camera: vec![
            area_cam(&lan, "Garden 1"),
            area_cam(&cloud, "Garden 1"),
            area_cam(&other, "Garden 2"),
        ],
        areas: vec![Area {
            id: "area:1".into(),
            name: "Garden".into(),
            cameras: vec![cloud.clone()],
            map_rect: None,
        }],
        ..Config::default()
    };
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut st = AppState::new(&dir, &cfg, Layout::default());

    // Link LAN and cloud twins via unambiguous hardware serial.
    let mut book = crate::names::NameBook::default();
    book.insert(
        lan.clone(),
        crate::names::VendorInfo {
            name: None,
            model: Some("CS-H8c".into()),
            serial: Some("CS-H8c-R100-SERIAL9999".into()),
        },
    );
    book.insert(
        cloud.clone(),
        crate::names::VendorInfo {
            name: None,
            model: Some("CS-H8c".into()),
            serial: Some("SERIAL9999".into()),
        },
    );
    update(&mut st, Msg::NamesUpdated(book));

    // Canonical camera list collapses the twin pair to the LAN camera.
    assert_eq!(st.canonical_cameras(), vec![lan.clone(), other.clone()]);
    // Both twins resolve to the same area, and area_groups counts them as 1 camera (LAN).
    assert_eq!(st.area_of(&lan).map(|a| a.name.as_str()), Some("Garden"));
    assert_eq!(st.area_of(&cloud).map(|a| a.name.as_str()), Some("Garden"));
    let groups = st.area_groups();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].cameras, vec![lan.clone()]);
    assert_eq!(st.unassigned_cameras(), vec![other.clone()]);

    // Assigning the cloud twin to a new area moves the physical camera and canonicalizes to LAN.
    update(
        &mut st,
        Msg::CreateArea {
            name: "Yard".into(),
        },
    );
    let yard_id = st.areas()[1].id.clone();
    update(
        &mut st,
        Msg::AssignCameraToArea {
            camera: cloud.clone(),
            area_id: Some(yard_id.clone()),
        },
    );
    assert!(st.area_groups()[0].cameras.is_empty());
    assert_eq!(st.area_groups()[1].cameras, vec![lan.clone()]);
    assert_eq!(st.areas()[1].cameras, vec![lan.clone()]);

    // Removing the LAN camera hands its area membership to its surviving linked cloud twin
    // instead of leaving the physical camera unassigned.
    update(&mut st, Msg::RemoveCamera(lan));
    assert_eq!(st.area_groups()[1].cameras, vec![cloud.clone()]);
    assert_eq!(st.areas()[1].cameras, vec![cloud.clone()]);
    assert_eq!(st.area_of(&cloud).map(|a| a.name.as_str()), Some("Yard"));

    // Removing the last remaining twin clears it from the area.
    update(&mut st, Msg::RemoveCamera(cloud));
    assert!(st.areas()[1].cameras.is_empty());
}

#[test]
fn multi_signal_area_suggestions_use_local_network_and_shared_account() {
    use camdeck_config::areas::SuggestionReason;
    use camdeck_config::model::AccountMeta;

    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut cfg = Config::default();
    // Two LAN cameras on the same private /24 subnet with unrelated names.
    cfg.camera.push(CameraConfig::new(
        DeviceId::lan("net-1"),
        "Gate",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.168.1.20",
    ));
    cfg.camera.push(CameraConfig::new(
        DeviceId::lan("net-2"),
        "Kitchen",
        ProviderId::lan(),
        PresetKey::new("generic"),
        "192.168.1.35",
    ));
    // Two cloud cameras on the same EZVIZ account with unrelated names.
    cfg.camera.push(CameraConfig::new(
        DeviceId::bridge("ezviz", "SER0001"),
        "Balcony",
        ProviderId::new("ezviz"),
        PresetKey::new("generic"),
        "",
    ));
    cfg.camera.push(CameraConfig::new(
        DeviceId::bridge("ezviz", "SER0002"),
        "Roof",
        ProviderId::new("ezviz"),
        PresetKey::new("generic"),
        "",
    ));
    cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: vec![AccountMeta {
                account_id: "acc-home".into(),
                display_name: Some("owner@example.test".into()),
                credential_refs: vec![],
            }],
        },
    );

    let st = AppState::new(&dir, &cfg, Layout::default());
    let sugg = st.area_suggestions();
    assert_eq!(sugg.len(), 2, "{sugg:?}");
    assert_eq!(sugg[0].name, "Local network");
    assert_eq!(sugg[0].reason, SuggestionReason::LocalNetwork);
    assert_eq!(
        sugg[0].cameras,
        vec![DeviceId::lan("net-1"), DeviceId::lan("net-2")]
    );
    assert_eq!(sugg[1].name, "EZVIZ home");
    assert_eq!(sugg[1].reason, SuggestionReason::SharedAccount);
    assert_eq!(
        sugg[1].cameras,
        vec![
            DeviceId::bridge("ezviz", "SER0001"),
            DeviceId::bridge("ezviz", "SER0002"),
        ]
    );
    // Never leak raw IPs or email addresses in suggested names.
    for s in &sugg {
        assert!(!s.name.contains("192.168") && !s.name.contains("@"));
    }
}

#[test]
fn multi_account_bridges_suggest_separate_neutral_account_groups() {
    use camdeck_config::areas::SuggestionReason;
    use camdeck_config::model::AccountMeta;

    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut cfg = Config::default();
    for (ser, name) in [
        ("SERA1", "Balcony"),
        ("SERA2", "Roof"),
        ("SERB1", "Garage"),
        ("SERB2", "Patio"),
        ("SERUNK1", "Lobby"),
        ("SERUNK2", "Attic"),
    ] {
        cfg.camera.push(CameraConfig::new(
            DeviceId::bridge("ezviz", ser),
            name,
            ProviderId::new("ezviz"),
            PresetKey::new("generic"),
            "",
        ));
    }
    cfg.bridges.insert(
        "ezviz".into(),
        BridgeConfig {
            enabled: true,
            accounts: vec![
                AccountMeta {
                    account_id: "acc-alpha".into(),
                    display_name: Some("alice@example.test".into()),
                    credential_refs: vec![
                        "device-key/bridge/ezviz/SERA1".into(),
                        "device-key/bridge/ezviz/SERA2".into(),
                    ],
                },
                AccountMeta {
                    account_id: "acc-beta".into(),
                    display_name: Some("bob@example.test".into()),
                    credential_refs: vec![
                        "device-key/bridge/ezviz/SERB1".into(),
                        "device-key/bridge/ezviz/SERB2".into(),
                    ],
                },
            ],
        },
    );

    let st = AppState::new(&dir, &cfg, Layout::default());
    let sugg = st.area_suggestions();
    assert_eq!(
        sugg.len(),
        2,
        "must not merge multi-account cameras: {sugg:?}"
    );
    assert_eq!(sugg[0].name, "EZVIZ account 1");
    assert_eq!(sugg[0].reason, SuggestionReason::SharedAccount);
    assert_eq!(
        sugg[0].cameras,
        vec![
            DeviceId::bridge("ezviz", "SERA1"),
            DeviceId::bridge("ezviz", "SERA2"),
        ]
    );
    assert_eq!(sugg[1].name, "EZVIZ account 2");
    assert_eq!(sugg[1].reason, SuggestionReason::SharedAccount);
    assert_eq!(
        sugg[1].cameras,
        vec![
            DeviceId::bridge("ezviz", "SERB1"),
            DeviceId::bridge("ezviz", "SERB2"),
        ]
    );
    for s in &sugg {
        assert!(
            !s.name.contains('@')
                && !s.name.contains("alice")
                && !s.name.contains("bob")
                && !s.name.contains("acc-"),
            "suggested name must stay neutral and secret-free: {}",
            s.name
        );
    }
}

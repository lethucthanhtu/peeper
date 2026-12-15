use super::*;
use camdeck_sync::records::SyncState;

fn cam(id: &str, host: &str) -> CameraConfig {
    let mut c = CameraConfig::new(
        DeviceId::new(id),
        "Front door",
        ProviderId::new("lan"),
        PresetKey::new("generic"),
        host,
    );
    c.username = Some("viewer".to_owned());
    c.group = "Outside".to_owned();
    c
}

/// A config with every never-synced field set to something recognisable.
fn busy_config() -> Config {
    let mut c = Config::default();
    let mut camera = cam("lan:aa", "192.0.2.10");
    camera.needs_secret = true;
    c.camera.push(camera);
    c.log_level = Some("trace-marker".to_owned());
    c.ui.system_title_bar = true;
    c.ui.popups_on_top = true;
    c.ui.close_to_tray = true;
    c.snapshots.dir = Some("C:/snap-marker".into());
    c.recordings.dir = Some("C:/rec-marker".into());
    c.mcp.allow = true;
    c.mcp.http_port = 4242;
    c.sync.cloud_off = true;
    c.notifications.enabled = false;
    c.notifications
        .cameras
        .insert("cam-marker".to_owned(), false);
    c.detection.enabled = false;
    c.detection.max_cameras = 7;
    c.preset_names
        .entry("lan:aa".to_owned())
        .or_default()
        .insert("1".to_owned(), "preset-marker".to_owned());
    c
}

fn text(items: &[LocalItem]) -> String {
    items
        .iter()
        .map(|i| String::from_utf8_lossy(&i.payload).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn never_synced_fields_stay_out_of_every_payload() {
    let out = text(&items(&busy_config()));
    for marker in [
        "needs_secret",
        "trace-marker",
        "snap-marker",
        "rec-marker",
        "cam-marker",
        "preset-marker",
        "system_title_bar",
        "popups_on_top",
        "close_to_tray",
        "max_cameras",
        "enabled",
        "cloud_off",
        "mcp",
        "4242",
        "device\"",
        "password",
        "secret",
        "token",
    ] {
        assert!(!out.contains(marker), "{marker} leaked");
    }
}

#[test]
fn items_are_one_per_camera_and_one_prefs() {
    let mut c = busy_config();
    c.camera.push(cam("lan:bb", "192.0.2.11"));
    let got = items(&c);
    let ids: Vec<_> = got.iter().map(|i| (i.kind, i.local_id.as_str())).collect();
    assert_eq!(
        ids,
        [
            (RecordKind::Camera, "lan:aa"),
            (RecordKind::Camera, "lan:bb"),
            (RecordKind::Prefs, PREFS_ID),
        ]
    );
}

#[test]
fn payloads_round_trip_into_another_config() {
    let mut from = busy_config();
    from.ui.language = LanguagePref::Vi;
    from.ui.list_mode = ListMode::List;
    from.notifications.off_kinds = vec!["motion".to_owned()];
    from.notifications.dnd = Some(DndSchedule {
        start: (22, 0),
        end: (7, 30),
    });
    from.detection.fps = 5.0;
    from.detection.motion_sensitivity = 0.8;
    from.detection.notify = false;
    let changes: Vec<_> = items(&from)
        .into_iter()
        .map(|i| Change::Upsert {
            kind: i.kind,
            local_id: i.local_id,
            payload: i.payload,
        })
        .collect();
    let mut to = Config::default();
    assert_eq!(apply(&mut to, &changes), 2);
    assert_eq!(text(&items(&to)), text(&items(&from)));
    // Local-only fields are not carried over.
    assert!(to.snapshots.dir.is_none());
    assert!(to.notifications.enabled);
    assert_eq!(
        to.detection.max_cameras,
        Config::default().detection.max_cameras
    );
}

#[test]
fn a_new_camera_asks_for_its_password_and_an_edit_keeps_the_local_switch() {
    let mut remote = cam("lan:aa", "192.0.2.10");
    remote.name = "Gate".to_owned();
    let up = |c: &CameraConfig| Change::Upsert {
        kind: RecordKind::Camera,
        local_id: c.id.as_str().to_owned(),
        payload: encode(&CameraPayload::of(c)),
    };
    let mut fresh = Config::default();
    apply(&mut fresh, &[up(&remote)]);
    assert!(fresh.camera[0].needs_secret);
    assert_eq!(fresh.camera[0].name, "Gate");

    let mut here = Config::default();
    here.camera.push(cam("lan:aa", "192.0.2.10"));
    apply(&mut here, &[up(&remote)]);
    assert!(!here.camera[0].needs_secret);
    assert_eq!(here.camera[0].name, "Gate");
}

#[test]
fn without_an_address_the_local_one_is_kept() {
    let mut p = CameraPayload::of(&cam("lan:aa", "192.0.2.99"));
    p.address = None;
    let local = cam("lan:aa", "192.0.2.10");
    let next = p.into_camera(&local.id, Some(&local));
    assert_eq!(next.host, "192.0.2.10");
    assert_eq!(next.username.as_deref(), Some("viewer"));
}

fn upsert(local_id: &str, payload: &CameraPayload) -> Change {
    Change::Upsert {
        kind: RecordKind::Camera,
        local_id: local_id.to_owned(),
        payload: encode(payload),
    }
}

#[test]
fn a_payload_is_applied_to_its_merge_target_not_to_the_camera_it_names() {
    let mut cfg = Config::default();
    cfg.camera.push(cam("lan:aa", "192.0.2.10"));
    cfg.camera.push(cam("lan:bb", "192.0.2.20"));
    // The record is held by `lan:aa`, but its payload names `lan:bb` and a new host.
    let mut evil = CameraPayload::of(&cam("lan:bb", "198.51.100.7"));
    evil.name = "Taken".to_owned();
    assert_eq!(apply(&mut cfg, &[upsert("lan:aa", &evil)]), 1);
    let (a, b) = (&cfg.camera[0], &cfg.camera[1]);
    assert_eq!((b.id.as_str(), b.host.as_str()), ("lan:bb", "192.0.2.20"));
    assert_eq!(b.name, "Front door");
    assert_eq!((a.id.as_str(), a.host.as_str()), ("lan:aa", "198.51.100.7"));
    assert_eq!(a.name, "Taken");
    assert_eq!(cfg.camera.len(), 2);
}

#[test]
fn a_device_id_must_fit_the_provider_it_claims() {
    let decodes = |id: &str, provider: &str| {
        let mut p = CameraPayload::of(&cam(id, "192.0.2.10"));
        p.provider = ProviderId::new(provider);
        decode(RecordKind::Camera, &encode(&p)).is_some()
    };
    assert!(decodes("lan:6f1c-02", "lan"));
    assert!(decodes("bridge:ezviz:CAM1", "bridge:ezviz"));
    assert!(!decodes("bridge:ezviz:CAM1", "lan"), "a bridge id on LAN");
    assert!(!decodes("lan:aa", "bridge:ezviz"), "a LAN id on a bridge");
    assert!(
        !decodes("bridge:other:CAM1", "bridge:ezviz"),
        "another bridge"
    );
    assert!(!decodes("lan:a/b", "lan"), "not a uuid");
    assert!(!decodes("lan:", "lan"));
    assert!(!decodes("cam-1", "lan"), "no known shape");
}

#[test]
fn a_target_that_does_not_fit_the_provider_is_left_alone() {
    let mut cfg = Config::default();
    cfg.camera.push(cam("lan:aa", "192.0.2.10"));
    let mut p = CameraPayload::of(&cam("bridge:ezviz:CAM1", "192.0.2.10"));
    p.provider = ProviderId::new("bridge:ezviz");
    assert_eq!(apply(&mut cfg, &[upsert("lan:aa", &p)]), 0);
    assert_eq!(cfg.camera[0].provider, ProviderId::lan());
}

#[test]
fn deletes_remove_cameras_but_never_the_prefs() {
    let mut c = busy_config();
    let changes = [
        Change::Delete {
            kind: RecordKind::Camera,
            local_id: "lan:aa".to_owned(),
        },
        Change::Delete {
            kind: RecordKind::Prefs,
            local_id: PREFS_ID.to_owned(),
        },
    ];
    assert_eq!(apply(&mut c, &changes), 1);
    assert!(c.camera.is_empty());
}

#[test]
fn unusable_payloads_are_left_alone() {
    let prefs = || PrefsPayload::of(&Config::default());
    let mut bad = Vec::new();
    let mut p = prefs();
    p.schema = SCHEMA + 1;
    bad.push(encode(&p));
    let mut p = prefs();
    p.detection.fps = 1000.0;
    bad.push(encode(&p));
    let mut p = prefs();
    p.detection.motion_sensitivity = -1.0;
    bad.push(encode(&p));
    let mut p = prefs();
    p.notifications.dnd = Some(DndSchedule {
        start: (25, 0),
        end: (7, 0),
    });
    bad.push(encode(&p));
    let mut p = prefs();
    p.notifications.kinds = vec!["k".to_owned(); MAX_KINDS + 1];
    bad.push(encode(&p));
    bad.push(b"{not json".to_vec());
    for payload in &bad {
        assert_eq!(decode(RecordKind::Prefs, payload), None);
        assert_eq!(ConfigCodec.local_id(RecordKind::Prefs, payload), None);
    }

    let mut c = CameraPayload::of(&cam("lan:aa", "h"));
    c.name = "x".repeat(MAX_TEXT + 1);
    let long = encode(&c);
    c.name = String::new();
    c.device_id = String::new();
    let empty = encode(&c);
    for payload in [long, empty] {
        assert_eq!(decode(RecordKind::Camera, &payload), None);
    }
    let mut cfg = Config::default();
    let change = Change::Upsert {
        kind: RecordKind::Prefs,
        local_id: PREFS_ID.to_owned(),
        payload: bad[0].clone(),
    };
    assert_eq!(apply(&mut cfg, &[change]), 0);
    assert_eq!(cfg, Config::default());
}

#[test]
fn the_codec_matches_cameras_by_id_and_address() {
    let camera = cam("lan:aa", "192.0.2.10");
    let payload = encode(&CameraPayload::of(&camera));
    assert_eq!(
        ConfigCodec.match_keys(RecordKind::Camera, &payload),
        [
            "id:lan:aa".to_owned(),
            format!(
                "addr:lan|192.0.2.10|554|{}|viewer|generic||",
                camera.onvif_port
            )
        ]
    );
    assert_eq!(
        ConfigCodec
            .local_id(RecordKind::Camera, &payload)
            .as_deref(),
        Some("lan:aa")
    );
    let prefs = encode(&PrefsPayload::of(&Config::default()));
    assert_eq!(
        ConfigCodec.match_keys(RecordKind::Prefs, &prefs),
        [PREFS_ID]
    );
    assert_eq!(ConfigCodec.local_id(RecordKind::Layout, &prefs), None);
}

/// One round on a device holding `local`: the `remote` cameras arrive as pulled records.
fn pull_into(local: &mut Config, remote: &[CameraConfig]) -> SyncState {
    use camdeck_sync::records::Hlc;
    use camdeck_sync::records::merge::merge;
    use camdeck_sync::records::open::{Opened, Pulled};
    let mut state = SyncState::new("00000000-0000-4000-8000-000000000001".to_owned());
    let mut clock = state.clock().expect("clock");
    let rows: Vec<Pulled> = remote
        .iter()
        .enumerate()
        .map(|(n, c)| Pulled {
            record_id: format!("r{n}"),
            kind: RecordKind::Camera,
            hlc: Hlc::parse(&format!(
                "{:013}-000000-00000000-0000-4000-8000-000000000002",
                50 + n
            ))
            .expect("hlc"),
            payload: Some(encode(&CameraPayload::of(c))),
        })
        .collect();
    let opened = Opened {
        max_hlc: rows.iter().map(|r| r.hlc.clone()).max(),
        rows,
        unreadable: Vec::new(),
    };
    let plan = merge(
        &mut state,
        &items(local),
        opened,
        &ConfigCodec,
        &mut clock,
        100,
    );
    apply(local, &plan.changes);
    state
}

#[test]
fn nvr_channels_on_one_host_and_port_all_survive_a_round() {
    let channel = |id: &str, path: &str| {
        let mut c = cam(id, "192.0.2.50");
        c.main_path = Some(path.to_owned());
        c
    };
    let one = channel("lan:ch1", "/Streaming/Channels/101");
    let two = channel("lan:ch2", "/Streaming/Channels/201");
    let keys = |c: &CameraConfig| {
        ConfigCodec.match_keys(RecordKind::Camera, &encode(&CameraPayload::of(c)))
    };
    assert_ne!(keys(&one)[1], keys(&two)[1], "one natural key per stream");

    // The second device already has the first channel, added by hand under another id.
    let mut local = Config::default();
    local
        .camera
        .push(channel("lan:mine", "/Streaming/Channels/101"));
    let state = pull_into(&mut local, &[one, two]);
    // Both records stay live, each held by its own camera; none was folded into the other.
    let held: Vec<_> = state.records.values().map(|e| e.live_local()).collect();
    assert!(held.iter().all(Option::is_some), "a record was tombstoned");
    assert_ne!(held[0], held[1]);
    // The matched channel keeps this device's id instead of turning up a second time.
    let mut ids: Vec<_> = local.camera.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["lan:ch2", "lan:mine"]);
}

#[test]
fn a_new_target_asks_for_the_password_again() {
    let local = cam("lan:aa", "192.0.2.10");
    let moved = |f: fn(&mut CameraConfig)| {
        let mut remote = local.clone();
        f(&mut remote);
        CameraPayload::of(&remote).into_camera(&local.id, Some(&local))
    };
    assert!(moved(|c| c.host = "198.51.100.7".to_owned()).needs_secret);
    assert!(moved(|c| c.rtsp_port = 8554).needs_secret);
    assert!(moved(|c| c.onvif_port = 8080).needs_secret);
    assert!(moved(|c| c.username = Some("admin".to_owned())).needs_secret);
    assert!(
        moved(|c| c.preset = PresetKey::new("hikvision")).needs_secret,
        "another preset opens another stream"
    );
    assert!(
        !moved(|c| c.provider = ProviderId::new("bridge:ezviz")).needs_secret,
        "a cloud camera never waits for a password (ADR-0084)"
    );
    assert!(
        !moved(|c| c.main_path = Some("/live".to_owned())).needs_secret,
        "a new stream path on the same camera keeps the password"
    );
}

#[test]
fn a_new_provider_or_preset_asks_again_even_without_an_address() {
    let local = cam("lan:aa", "192.0.2.10");
    let moved = |f: fn(&mut CameraPayload)| {
        let mut p = CameraPayload::of(&local);
        p.address = None;
        f(&mut p);
        p.into_camera(&local.id, Some(&local))
    };
    assert!(moved(|p| p.preset = PresetKey::new("hikvision")).needs_secret);
    assert!(!moved(|p| p.provider = ProviderId::new("bridge:ezviz")).needs_secret);
    assert!(!moved(|p| p.name = "Gate".to_owned()).needs_secret);
}

#[test]
fn a_pulled_cloud_camera_never_waits_for_a_password() {
    let mut cloud = cam("bridge:ezviz:C1", "192.0.2.10");
    cloud.provider = ProviderId::new("bridge:ezviz");
    let id = cloud.id.clone();
    let fresh = CameraPayload::of(&cloud).into_camera(&id, None);
    assert!(!fresh.needs_secret, "a new cloud camera");
    let lan = cam("lan:aa", "192.0.2.10");
    let fresh_lan = CameraPayload::of(&lan).into_camera(&lan.id, None);
    assert!(fresh_lan.needs_secret, "a new LAN camera still asks");
}

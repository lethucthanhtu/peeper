//! The account page after a round: the "pulled cameras" line and the "could not be opened" note.

use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
use egui_kittest::kittest::Queryable;

use super::kittest_tests::{keys_state, open};
use crate::i18n::sync_round;
use crate::state::{AppState, CameraView};
use crate::sync_flow::{KeyOutcome, SyncReport};

/// A made-up LAN camera; no real host or login.
fn cam(uuid: &str, needs_secret: bool) -> CameraView {
    CameraView {
        id: DeviceId::lan(uuid),
        name: format!("Cam {uuid}"),
        provider: ProviderId::lan(),
        preset: PresetKey::from("ezviz-h8c"),
        host: "192.0.2.10".into(),
        rtsp_port: 554,
        onvif_port: 80,
        username: Some("admin".into()),
        main_path: None,
        sub_path: None,
        needs_secret,
    }
}

/// Signed in, keys ready, and one round finished with `report`.
fn after_round(state: &mut AppState, report: SyncReport) {
    keys_state(state, KeyOutcome::Ready);
    state.sync.begin_sync();
    state.sync.finished(Ok(report));
}

#[test]
fn pulled_cameras_that_wait_for_a_password_are_named() {
    let h = open(|s| {
        s.cameras = vec![cam("aa", true), cam("bb", true)];
        let report = SyncReport {
            pulled: 2,
            need_password: 2,
            ..SyncReport::default()
        };
        after_round(s, report);
    });
    let _ = h.get_by_label(&sync_round::pulled_need_password(2));
}

#[test]
fn the_pulled_line_goes_once_every_password_is_typed() {
    let h = open(|s| {
        s.cameras = vec![cam("aa", false), cam("bb", false)];
        let report = SyncReport {
            pulled: 2,
            need_password: 2,
            ..SyncReport::default()
        };
        after_round(s, report);
    });
    assert!(
        h.query_by_label(&sync_round::pulled_need_password(2))
            .is_none()
    );
}

#[test]
fn records_this_pc_cannot_open_are_counted_with_a_hint() {
    let h = open(|s| {
        let report = SyncReport {
            pulled: 5,
            unreadable: 2,
            ..SyncReport::default()
        };
        after_round(s, report);
    });
    let _ = h.get_by_label(&sync_round::unreadable_notice(5, 2));
    let _ = h.get_by_label(sync_round::unreadable_hint());
}

#[test]
fn a_round_that_opened_everything_shows_no_unreadable_note() {
    let h = open(|s| {
        let report = SyncReport {
            pulled: 5,
            ..SyncReport::default()
        };
        after_round(s, report);
    });
    assert!(h.query_by_label(sync_round::unreadable_hint()).is_none());
    assert!(h.query_by_label_contains("could not be opened").is_none());
}

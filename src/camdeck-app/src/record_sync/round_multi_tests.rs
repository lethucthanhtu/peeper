//! Rounds on two PCs that touch the same cameras: unreadable rows, conflicting edits and a
//! camera deleted and added again.

use camdeck_sync::RecordKind;
use camdeck_sync::records::envelope::{Binding, seal_record};
use camdeck_sync::records::{Hlc, Row};

use super::*;

/// The ids of the cameras in `cfg`, sorted.
fn ids(cfg: &Config) -> Vec<&str> {
    let mut ids: Vec<&str> = cfg.camera.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    ids
}

/// The rows of the account that are not tombstones.
fn live_rows(mock: &MockSupabase) -> usize {
    mock.records_of(MockSupabase::USER)
        .into_iter()
        .filter(|r| !r.deleted)
        .count()
}

/// A camera row sealed with `keyring`, as another PC holding another account key would push it.
fn foreign_camera_row(keyring: &Keyring, at: u64) -> Row {
    let mut other = Config::default();
    other.camera.push(cam("lan:cc", "Shed"));
    let payload = mapper::items(&other)
        .into_iter()
        .find(|i| i.kind == RecordKind::Camera)
        .expect("the camera item")
        .payload;
    let record_id = uuid::Uuid::new_v4().to_string();
    let hlc = format!("{at:013}-000000-{}", uuid::Uuid::new_v4());
    let stamp = Hlc::parse(&hlc).expect("stamp");
    let binding = Binding {
        kind: RecordKind::Camera,
        record_id: &record_id,
        user_id: MockSupabase::USER,
        hlc: &stamp,
    };
    Row {
        envelope: Some(seal_record(keyring, binding, &payload).expect("seal")),
        record_id,
        kind: RecordKind::Camera.as_str().to_owned(),
        hlc,
        deleted: false,
    }
}

#[test]
fn a_record_sealed_with_a_key_this_pc_lacks_does_not_stop_the_round() {
    let (mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    let mut garden = cam("lan:bb", "Garden");
    garden.host = "192.0.2.11".to_owned();
    a.cfg.camera.push(garden);
    a.sync(&keyring, NOW).expect("a");
    let other_key = Keyring::generate().expect("another keyring");
    mock.seed(
        MockSupabase::USER,
        vec![foreign_camera_row(&other_key, NOW + 500)],
    );

    let report = b.sync(&keyring, NOW + 1_000).expect("the round goes on");
    assert_eq!(report.unreadable, 1, "the one row it could not open");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"], "the other records apply");
    assert!(b.camera("lan:cc").is_none());
    let again = b.sync(&keyring, NOW + 2_000).expect("next round");
    assert_eq!(again.unreadable, 1, "still counted, still not applied");
    assert_eq!(ids(&b.cfg), ["lan:aa", "lan:bb"]);
    assert_eq!(live_rows(&mock), 4, "B left the row it cannot open alone");
}

#[test]
fn the_later_of_two_edits_to_one_camera_wins_on_both_pcs() {
    let (mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    let mut garden = cam("lan:bb", "Garden");
    garden.host = "192.0.2.11".to_owned();
    a.cfg.camera.push(garden);
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");

    // Both rename the same camera before either has seen the other's edit.
    rename(&mut a.cfg, "lan:aa", "Porch");
    rename(&mut b.cfg, "lan:aa", "Gate");
    a.sync(&keyring, NOW + 2_000).expect("a edit");
    b.sync(&keyring, NOW + 3_000)
        .expect("b edit, stamped later");
    a.sync(&keyring, NOW + 4_000).expect("a, second round");
    b.sync(&keyring, NOW + 5_000).expect("b, second round");

    for pc in [&a, &b] {
        assert_eq!(pc.camera("lan:aa").map(|c| c.name.as_str()), Some("Gate"));
        assert_eq!(ids(&pc.cfg), ["lan:aa", "lan:bb"], "no duplicate camera");
    }
    assert_eq!(live_rows(&mock), 3, "two cameras and the prefs");
    assert_eq!(
        a.sync(&keyring, NOW + 6_000).expect("a"),
        SyncReport::default(),
        "converged: nothing left to move"
    );
}

#[test]
fn a_camera_added_again_after_a_delete_reaches_the_other_pc() {
    let (mock, keyring, mut a, mut b) = setup();
    a.cfg.camera.push(cam("lan:aa", "Front door"));
    a.sync(&keyring, NOW).expect("a");
    b.sync(&keyring, NOW + 1_000).expect("b");

    a.cfg.camera.clear();
    a.sync(&keyring, NOW + 2_000).expect("a delete");
    b.sync(&keyring, NOW + 3_000).expect("b gets the tombstone");
    assert!(b.cfg.camera.is_empty());
    assert_eq!(live_rows(&mock), 1, "only the prefs stay live");

    a.cfg.camera.push(cam("lan:aa", "Front door again"));
    a.sync(&keyring, NOW + 4_000).expect("a re-add");
    b.sync(&keyring, NOW + 5_000).expect("b gets it back");
    assert_eq!(ids(&b.cfg), ["lan:aa"], "one camera, not two");
    assert_eq!(
        b.camera("lan:aa").map(|c| c.name.as_str()),
        Some("Front door again")
    );
    assert_eq!(live_rows(&mock), 2);
}

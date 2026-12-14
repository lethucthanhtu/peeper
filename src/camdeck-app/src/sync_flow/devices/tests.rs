use super::*;
use crate::sync_flow::{DeviceRow, KeyOutcome};

fn account() -> Account {
    Account {
        email: "a@b.c".into(),
    }
}

/// Signed in, with the key step not run yet.
fn preparing() -> SyncFlow {
    let mut f = SyncFlow::default();
    f.restored(true, Some(account()));
    f
}

fn listing(names: &[(&str, &str)]) -> KeyView {
    KeyView {
        devices: names
            .iter()
            .map(|(id, name)| DeviceRow {
                id: (*id).into(),
                name: (*name).into(),
                this_device: *id == "me",
            })
            .collect(),
        pending: Vec::new(),
    }
}

#[test]
fn a_changed_device_list_shows_a_notice_until_seen() {
    let mut f = preparing();
    f.keys_ready(Ok(KeyOutcome::Ready));
    f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
    assert_eq!(f.device_notice, None, "the first list is the baseline");
    f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
    assert_eq!(f.device_notice, None, "nothing changed");
    f.key_view_ready(Ok(listing(&[("me", "desk")])));
    assert_eq!(
        f.device_notice,
        Some(DeviceNotice {
            removed: vec!["laptop".into()],
            added: Vec::new(),
        })
    );
    f.key_view_ready(Ok(listing(&[("me", "desk"), ("c", "phone")])));
    assert_eq!(
        f.device_notice,
        Some(DeviceNotice {
            removed: vec!["laptop".into()],
            added: vec!["phone".into()],
        }),
        "changes add up until the user has seen them"
    );
    f.device_notice_seen();
    assert_eq!(f.device_notice, None);
    f.key_view_ready(Ok(listing(&[("me", "desk")])));
    assert_eq!(
        f.device_notice.as_ref().map(|n| n.removed.clone()),
        Some(vec!["phone".to_owned()])
    );
    f.sign_out();
    assert_eq!(f.device_notice, None);
}

#[test]
fn a_device_added_then_removed_before_it_was_seen_is_only_shown_once() {
    let mut f = preparing();
    f.keys_ready(Ok(KeyOutcome::Ready));
    f.key_view_ready(Ok(listing(&[("me", "desk")])));
    f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
    f.key_view_ready(Ok(listing(&[("me", "desk")])));
    assert_eq!(f.device_notice, None, "added then removed cancels out");
}

#[test]
fn a_cut_baseline_counts_the_marker_as_unknown_devices_already_seen() {
    let ids: Vec<String> = ["me", "a", "+1"].map(str::to_owned).to_vec();
    let same = listing(&[("me", "desk"), ("a", "laptop"), ("b", "phone")]);
    assert_eq!(DeviceNotice::added_since(&ids, &same), None);
    let more = listing(&[
        ("me", "desk"),
        ("a", "laptop"),
        ("b", "phone"),
        ("c", "tab"),
    ]);
    assert_eq!(
        DeviceNotice::added_since(&ids, &more).map(|n| n.added),
        Some(vec!["phone".to_owned(), "tab".to_owned()]),
        "more unknown devices than the cut: name every unknown one"
    );
}

#[test]
fn this_pc_is_left_out_of_the_seen_list() {
    let mut f = preparing();
    f.keys_ready(Ok(KeyOutcome::Ready));
    f.key_view_ready(Ok(listing(&[("me", "desk"), ("b", "laptop")])));
    assert_eq!(
        f.devices_to_save().map(|(_, ids)| ids),
        Some(vec!["b".to_owned()]),
        "this PC would take one of the places a cut list leaves for unknown devices"
    );
}

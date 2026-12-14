//! The saved device list: the cap and the ids it accepts.

use super::*;
use crate::sync_flow::DeviceNotice;

fn listing(ids: &[String]) -> KeyView {
    KeyView {
        devices: ids
            .iter()
            .map(|id| DeviceRow {
                this_device: id == "id0",
                id: id.clone(),
                name: format!("name-{id}"),
            })
            .collect(),
        pending: Vec::new(),
    }
}

#[test]
fn a_list_over_the_cap_keeps_the_baseline_and_marks_the_cut() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let many: Vec<String> = (0..33).map(|i| format!("id{i}")).collect();
    a.save_devices_seen(&account(), &many);
    let saved = a
        .devices_seen(&account())
        .expect("the baseline is kept, never deleted");
    assert_eq!(saved[..30], many[..30], "the first 30 ids are kept");
    assert_eq!(
        saved[30..],
        ["+3".to_owned()],
        "a marker counts the cut ids"
    );

    assert_eq!(
        DeviceNotice::added_since(&saved, &listing(&many)),
        None,
        "the cut ids are not reported as added in every session"
    );
    let mut more = many.clone();
    more.push("new".into());
    assert!(
        DeviceNotice::added_since(&saved, &listing(&more)).is_some(),
        "one device more than the cut still raises the notice"
    );
}

#[test]
fn an_id_outside_the_allowed_characters_is_skipped_and_cannot_split_the_list() {
    let dir = Arc::new(MemoryDirectory::new());
    let (a, _) = first(&dir);
    let ids: Vec<String> = ["ok-1", "evil\nok-2", "", "x y", "+5", "ok-3"]
        .map(str::to_owned)
        .to_vec();
    a.save_devices_seen(&account(), &ids);
    assert_eq!(
        a.devices_seen(&account()),
        Some(vec!["ok-1".to_owned(), "ok-3".to_owned()])
    );
}

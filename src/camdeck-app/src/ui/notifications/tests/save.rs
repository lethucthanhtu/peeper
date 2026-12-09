//! Saving an alarm picture to a file.

use super::*;

#[test]
fn save_alarm_picture_allocates_unique_filenames_without_overwriting() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alarm = AlarmView {
        id: AlarmId::new("a1"),
        device_id: DeviceId::new("ezviz:cam"),
        camera_name: "Gate".into(),
        kind: EventKind::Person,
        at: UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
        has_picture: true,
        read: false,
        detail: None,
    };
    let img1 = Image {
        mime: "image/png",
        bytes: b"first-image".to_vec(),
    };
    let img2 = Image {
        mime: "image/png",
        bytes: b"second-image".to_vec(),
    };

    let p1 = save_alarm_picture(dir.path(), Some(&alarm), &img1).expect("first save");
    let p2 = save_alarm_picture(dir.path(), Some(&alarm), &img2).expect("second save");
    assert_ne!(p1, p2);
    assert_eq!(
        p1.file_name().and_then(|n| n.to_str()),
        Some("alarm-1700000000.png")
    );
    assert_eq!(
        p2.file_name().and_then(|n| n.to_str()),
        Some("alarm-1700000000-1.png")
    );
    assert_eq!(std::fs::read(&p1).expect("read p1"), b"first-image");
    assert_eq!(std::fs::read(&p2).expect("read p2"), b"second-image");
}

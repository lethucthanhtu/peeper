use std::path::PathBuf;
use std::time::Duration;

use super::super::{Key, Lang, set_lang, tr};
use super::*;
use crate::update::{InstallReport, InstallResult, UpdateError, Version};
use camdeck_core::error::MediaError;

const SECRET: &str = "SENTINEL-7f3a9c-DO-NOT-LEAK";

/// One of every error kind, each carrying the sentinel where it can hold text.
fn every_error() -> Vec<Error> {
    vec![
        Error::NotSupported {
            capability: camdeck_core::caps::CapabilityKind::Ptz,
        },
        Error::Auth { user_action: true },
        Error::Offline { device: None },
        Error::Timeout,
        Error::RateLimited {
            retry_after: Duration::from_secs(5),
        },
        Error::Vendor {
            code: "FAKE-CODE-123".into(),
            message: SECRET.into(),
        },
        Error::Incompatible {
            supported: vec![SECRET.into()],
        },
        Error::Protocol(SECRET.into()),
        Error::SecretStoreUnavailable(SECRET.into()),
        Error::Media(MediaError::Decoder(SECRET.into())),
        Error::Io(SECRET.into()),
        Error::Internal(SECRET.into()),
    ]
}

#[test]
fn every_error_kind_has_a_plain_cause_and_one_action() {
    let mut seen = std::collections::HashSet::new();
    for &lang in Lang::ALL {
        for e in every_error() {
            let why = error_why_in(lang, &e);
            assert!(why.ends_with('.'), "{lang:?} {e:?}: {why}");
            assert!(!why.contains('{') && !why.contains(SECRET), "{why}");
            assert_ne!(
                why,
                error_kind_in(lang, &e),
                "{e:?} reads like the short kind"
            );
            assert!(
                seen.insert((lang, why)),
                "{lang:?}: {why} is shared by two kinds"
            );
        }
    }
}

#[test]
fn the_banners_say_why_and_never_show_the_raw_text() {
    let e = Error::Vendor {
        code: "FAKE-CODE-123".into(),
        message: SECRET.into(),
    };
    for &lang in Lang::ALL {
        set_lang(lang);
        let why = error_why_in(lang, &e);
        let banners = [
            login_failed("fake", &e),
            login_retry("fake", &e),
            account_action_failed(&e),
            snapshot_failed(&e),
            playback_list_failed(&e),
            ptz_preset_save_failed(&e),
            ptz_preset_rename_failed(&e),
            ptz_preset_delete_failed(&e),
            preset_area_sync_failed(&e),
            preset_schedule_failed(
                1,
                camdeck_config::model::ScheduleTime::new(7, 30).unwrap(),
                &e,
            ),
            area_read_failed_in(lang, &e),
            area_save_failed_in(lang, &e),
        ];
        for b in &banners {
            assert!(b.contains(why), "{lang:?}: {b:?} lacks the plain cause");
            assert!(!b.contains("FAKE-CODE") && !b.contains(SECRET), "{b:?}");
            assert!(!b.contains('{'), "{b:?}");
        }
    }
    set_lang(Lang::Vi);
}

#[test]
fn a_snapshot_failure_reads_as_a_sentence() {
    set_lang(Lang::En);
    assert_eq!(
        snapshot_failed(&Error::Timeout),
        "Could not take the snapshot. No answer in time. Check the network and try again."
    );
    set_lang(Lang::Vi);
    assert!(snapshot_failed(&Error::Timeout).starts_with("Không chụp được ảnh. "));
}

#[test]
fn the_error_kind_stays_a_short_secret_free_word() {
    let e = Error::Vendor {
        code: "1".into(),
        message: "FAKE-PASSWORD".into(),
    };
    assert_eq!(error_kind_in(Lang::Vi, &e), "lỗi nhà sản xuất");
    assert_eq!(error_kind_in(Lang::En, &e), "vendor error");
}

#[test]
fn area_errors_name_the_reason_the_bridge_reports() {
    let vendor = |code: &str| Error::Vendor {
        code: code.into(),
        message: SECRET.into(),
    };
    assert_eq!(
        area_read_failed_in(Lang::En, &vendor("area:maskTooWide")),
        "Couldn't read the detection area. An area row is wider than the grid."
    );
    assert_eq!(
        area_read_failed_in(Lang::Vi, &vendor("area:maskCount")),
        "Không đọc được vùng phát hiện. Số hàng của vùng không khớp với chiều cao lưới."
    );
    for lang in [Lang::En, Lang::Vi] {
        let mut seen = std::collections::HashSet::new();
        for issue in AreaReadIssue::ALL {
            let text = area_read_failed_in(lang, &vendor(issue.vendor_code()));
            assert!(
                !text.contains("SENTINEL") && !text.contains(issue.vendor_code()),
                "{text}"
            );
            assert!(seen.insert(text), "{issue:?} shares its text");
            let saved = area_save_failed_in(lang, &vendor(issue.vendor_code()));
            assert!(saved.contains(area_error_in(lang, &vendor(issue.vendor_code()))));
        }
        // Any other vendor code gives the plain cause of the error kind.
        assert!(area_read_failed_in(lang, &vendor("2003")).contains(tr(lang, Key::ErrWhyVendor)));
    }
}

#[test]
fn the_start_up_dialog_puts_the_raw_error_after_the_details_label() {
    for (lang, label) in [(Lang::En, "Details: "), (Lang::Vi, "Chi tiết: ")] {
        set_lang(lang);
        let text = startup_failed(&"os error 5 (FAKE)");
        let (plain, raw) = text.split_once(label).expect("a details label");
        assert!(!plain.contains("os error"), "{plain}");
        assert_eq!(raw, "os error 5 (FAKE)");
    }
    set_lang(Lang::Vi);
}

#[test]
fn the_add_camera_and_import_failures_leave_the_raw_text_to_the_details_section() {
    for &lang in Lang::ALL {
        set_lang(lang);
        for text in [
            add_cam_test_failed(),
            add_cam_scan_failed(),
            import_load_failed(),
            import_scan_failed(),
        ] {
            assert!(text.ends_with('.'), "{text}");
            assert!(!text.contains('{'), "{text}");
        }
    }
    set_lang(Lang::Vi);
}

#[test]
fn an_install_failure_hides_the_exit_code() {
    let report = |result| InstallReport {
        version: Version::current(),
        result,
        log: PathBuf::from(r"E:\data\logs\update.log"),
        error: None,
    };
    for &lang in Lang::ALL {
        set_lang(lang);
        let (_, text) = update_installed(&report(InstallResult::Failed(1603)), Version::current());
        assert!(!text.contains("1603") && !text.contains('{'), "{text}");
        assert!(text.contains("update.log"), "{text}");
    }
    set_lang(Lang::Vi);
}

#[test]
fn an_update_io_failure_keeps_the_os_text_for_the_details_section() {
    let e = UpdateError::Io("os error 5 (FAKE)".into());
    for &lang in Lang::ALL {
        set_lang(lang);
        assert!(!update_failed(&e).contains("os error"));
    }
    assert_eq!(update_failed_details(&e), Some("os error 5 (FAKE)"));
    assert_eq!(update_failed_details(&UpdateError::Offline), None);
    set_lang(Lang::Vi);
}

#[test]
fn the_recording_failures_say_what_to_do() {
    use camdeck_media::recorder::RecordError;
    set_lang(Lang::En);
    assert!(recording_failed(RecordError::DiskFull).contains("Free space"));
    assert!(recording_failed(RecordError::Io).contains("Settings"));
    set_lang(Lang::Vi);
    assert!(recording_failed(RecordError::DiskFull).contains("Giải phóng"));
    assert!(recording_failed(RecordError::Io).contains("Cài đặt"));
}

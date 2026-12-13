//! The Vietnamese texts keep to the agreed wording: scans every string for the variants that were
//! rejected, so a new key cannot bring one back.

use super::{Key, Lang, tr};

/// Whether `word` appears in `text` as a whole word (letters, digits and `_` on either side
/// do not count as a boundary).
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !part(before) && !part(after)
    })
}

/// `text` without its `{name}` placeholders.
fn strip_placeholders(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '{' => inside = true,
            '}' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

/// Each rejected variant with the wording to use instead.
fn rejected(text: &str) -> Vec<&'static str> {
    // `{preset}` and the like are code names, not words the user reads.
    let text = &strip_placeholders(text);
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    let mut check = |hit: bool, name: &'static str| {
        if hit {
            found.push(name);
        }
    };
    check(
        text.contains("xoá") || text.contains("Xoá"),
        "xoá (write xóa)",
    );
    check(
        lower.contains("điểm đặt"),
        "điểm đặt (write vị trí đặt sẵn)",
    );
    // "Màu nhấn" is Windows' own name for the accent colour, so that phrase stays.
    let pressing = lower.replace("màu nhấn", "");
    check(pressing.contains("nhấn"), "Nhấn (write Bấm)");
    check(lower.contains("click"), "click (write bấm)");
    check(lower.contains("preset"), "preset (write vị trí đặt sẵn)");
    check(has_word(text, "Cloud"), "Cloud (write Đám mây)");
    found
}

#[test]
fn the_vietnamese_texts_use_none_of_the_rejected_variants() {
    let bad: Vec<String> = Key::ALL
        .iter()
        .filter_map(|&k| {
            let hits = rejected(tr(Lang::Vi, k));
            (!hits.is_empty()).then(|| format!("{k:?}: {}", hits.join(", ")))
        })
        .collect();
    assert!(
        bad.is_empty(),
        "rejected wording in vi.rs:\n{}",
        bad.join("\n")
    );
}

#[test]
fn the_scan_catches_each_rejected_variant() {
    for text in [
        "xoá",
        "Xoá camera",
        "Chọn điểm đặt",
        "Nhấn Enter",
        "nhấn vào",
        "click vào",
        "Preset 1",
        "Cloud",
        "Dùng Cloud này",
    ] {
        assert!(!rejected(text).is_empty(), "{text}");
    }
    for text in [
        "xóa",
        "Đám mây",
        "Cloudflare",
        "Bấm Enter",
        "Vị trí đặt sẵn",
    ] {
        assert!(rejected(text).is_empty(), "{text}");
    }
}

#[test]
fn thu_nho_only_ever_means_minimise_the_window() {
    let users: Vec<Key> = Key::ALL
        .iter()
        .copied()
        .filter(|&k| tr(Lang::Vi, k).to_lowercase().contains("thu nhỏ"))
        .collect();
    assert_eq!(users, [Key::WindowMinimize, Key::SettingsStartMinimized]);
}

#[test]
fn the_two_sync_states_without_an_account_read_differently_in_both_languages() {
    for lang in Lang::ALL {
        assert_ne!(
            tr(*lang, Key::SyncStatusUnavailable),
            tr(*lang, Key::SyncStatusSignedOut),
            "{lang:?}"
        );
    }
}

#[test]
fn the_watching_count_reads_as_a_count_in_vietnamese() {
    let text = tr(Lang::Vi, Key::ListWatching);
    assert_eq!(text, "Đang xem {live}/{total}");
}

/// Keys that name a camera alert (the switch, the list, the bell). Rule Q18: "Cảnh báo" means
/// alert, "Thông báo" is kept for Windows notifications only.
const ALERT_KEYS: [Key; 9] = [
    Key::ShellAlertsOn,
    Key::ShellAlertsOff,
    Key::NotificationsTitle,
    Key::NotificationsBellTooltip,
    Key::NotificationsEmptyHint,
    Key::NotificationsEmptyFiltered,
    Key::ActNotifications,
    Key::DetectNotify,
    Key::SideBridgeAlerts,
];

#[test]
fn alert_texts_say_canh_bao_never_thong_bao() {
    for key in ALERT_KEYS {
        let vi = tr(Lang::Vi, key).to_lowercase();
        assert!(!vi.contains("thông báo"), "{key:?}: {vi}");
        assert!(vi.contains("cảnh báo"), "{key:?}: {vi}");
        let en = tr(Lang::En, key).to_lowercase();
        assert!(!en.contains("notification"), "{key:?}: {en}");
    }
}

#[test]
fn the_tray_switch_names_windows_notifications_in_both_languages() {
    for key in [Key::TrayAlertsOn, Key::TrayAlertsOff] {
        assert!(tr(Lang::Vi, key).starts_with("Thông báo"), "{key:?}");
        assert!(tr(Lang::En, key).starts_with("Notifications"), "{key:?}");
    }
}

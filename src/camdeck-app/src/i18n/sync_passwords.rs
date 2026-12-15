//! Words for the "Sync camera passwords" switch of the Peeper account page (ADR-0081, ADR-0083) and
//! for the automatic sign-in of a synced cloud account. Kept out of the big per-language tables,
//! which may not grow.

use super::{Lang, current};

words!(
    /// Title of the switch: whether LAN camera passwords and cloud account sign-ins sync between
    /// the devices of the account.
    passwords_title,
    passwords_title_in,
    "Sync camera passwords and cloud sign-ins",
    "Đồng bộ mật khẩu camera và đăng nhập đám mây"
);
words!(
    /// Muted line under the switch of an Easy account: the server operator could read them.
    passwords_easy_warning,
    passwords_easy_warning_in,
    "On an Easy account the sync operator could read synced passwords and cloud sign-ins. Strict keeps them end-to-end encrypted.",
    "Với tài khoản Dễ dùng, bên vận hành đồng bộ có thể đọc mật khẩu và đăng nhập đám mây đã đồng bộ. Chế độ Chặt chẽ giữ chúng được mã hóa đầu cuối."
);
words!(
    /// Banner over the bridges dialog: the synced sign-in needs a code from the vendor.
    replay_verify,
    replay_verify_in,
    "This account needs verification on this device.",
    "Tài khoản này cần xác minh trên thiết bị này."
);
words!(
    /// Banner after the one automatic sign-in of a synced cloud account did not work.
    replay_failed,
    replay_failed_in,
    "A synced cloud sign-in did not work here. Sign in again.",
    "Đăng nhập đám mây đã đồng bộ không dùng được ở đây. Hãy đăng nhập lại."
);
words!(
    /// Banner when a cloud sign-in worked but this device could not keep it for sync.
    keep_failed,
    keep_failed_in,
    "Sign-in worked, but keeping it for sync failed. Sign in again to retry.",
    "Đăng nhập đã thành công nhưng không lưu được để đồng bộ. Hãy đăng nhập lại để thử lại."
);

/// Notice on the host for a cloud account (shown by its `label`) that keeps no sign-in for sync:
/// one sign-in here lets the user's other devices open its cameras.
pub fn sign_in_to_sync(label: &str) -> String {
    sign_in_to_sync_in(current(), label)
}

pub(super) fn sign_in_to_sync_in(lang: Lang, label: &str) -> String {
    match lang {
        Lang::En => {
            format!("Sign in to {label} once on this device so it syncs to your other devices.")
        }
        Lang::Vi => format!(
            "Hãy đăng nhập {label} một lần trên thiết bị này để đồng bộ sang các thiết bị khác của bạn."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_their_own_words() {
        assert_ne!(passwords_title_in(Lang::En), passwords_title_in(Lang::Vi));
        assert_ne!(
            passwords_easy_warning_in(Lang::En),
            passwords_easy_warning_in(Lang::Vi)
        );
        assert_ne!(replay_verify_in(Lang::En), replay_verify_in(Lang::Vi));
        assert_ne!(replay_failed_in(Lang::En), replay_failed_in(Lang::Vi));
        assert_ne!(keep_failed_in(Lang::En), keep_failed_in(Lang::Vi));
        let (en, vi) = (
            sign_in_to_sync_in(Lang::En, "x"),
            sign_in_to_sync_in(Lang::Vi, "x"),
        );
        assert!(en != vi && en.contains('x') && vi.contains('x'));
        for lang in [Lang::En, Lang::Vi] {
            assert!(!passwords_title_in(lang).is_empty());
            assert!(!passwords_easy_warning_in(lang).is_empty());
        }
    }

    #[test]
    fn the_switch_names_cloud_sign_ins_and_the_easy_risk() {
        assert!(passwords_title_in(Lang::En).contains("cloud sign-ins"));
        assert!(passwords_title_in(Lang::Vi).contains("đăng nhập đám mây"));
        assert!(
            passwords_easy_warning_in(Lang::En)
                .contains("could read synced passwords and cloud sign-ins")
        );
        assert!(passwords_easy_warning_in(Lang::Vi).contains("đăng nhập đám mây"));
    }
}

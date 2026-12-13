//! Words for the account's recovery mode, Easy or Strict (ADR-0077), and the "new device signed
//! in" row. Kept out of the big per-language tables, which may not grow.

use super::{Lang, current};

/// Picks the words of the current language. One line per string keeps the pairs together.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident, $name_in:ident, $en:expr, $vi:expr) => {
        $(#[$doc])*
        pub fn $name() -> &'static str {
            $name_in(current())
        }

        #[doc = concat!("Same as [`", stringify!($name), "`], in a chosen language.")]
        pub fn $name_in(lang: Lang) -> &'static str {
            match lang {
                Lang::En => $en,
                Lang::Vi => $vi,
            }
        }
    };
}

words!(
    /// Title of the mode row.
    mode_title,
    mode_title_in,
    "Account recovery",
    "Khôi phục tài khoản"
);
words!(
    /// Name of the Easy mode, shown as the current mode.
    mode_easy,
    mode_easy_in,
    "Easy",
    "Dễ dùng"
);
words!(
    /// Name of the Strict mode, shown as the current mode.
    mode_strict,
    mode_strict_in,
    "Strict",
    "Chặt chẽ"
);
words!(
    /// One line under Easy: what it does and what it costs.
    mode_easy_hint,
    mode_easy_hint_in,
    "Just sign in on a new device. The server keeps your recovery code, so it could read your synced data.",
    "Chỉ cần đăng nhập trên máy mới. Máy chủ giữ mã khôi phục của bạn, nên máy chủ có thể đọc dữ liệu đồng bộ."
);
words!(
    /// One line under Strict: what it does and what it costs.
    mode_strict_hint,
    mode_strict_hint_in,
    "A new device needs approval from another device or your recovery code. Only you can read your synced data.",
    "Máy mới cần được duyệt từ máy khác hoặc nhập mã khôi phục. Chỉ bạn đọc được dữ liệu đồng bộ."
);
words!(
    /// Button that starts the switch to Easy.
    mode_to_easy,
    mode_to_easy_in,
    "Switch to Easy",
    "Chuyển sang Dễ dùng"
);
words!(
    /// Button that starts the switch to Strict.
    mode_to_strict,
    mode_to_strict_in,
    "Switch to Strict",
    "Chuyển sang Chặt chẽ"
);
words!(
    /// The question before switching to Easy. It says the other devices are signed out.
    mode_ask_easy,
    mode_ask_easy_in,
    "Switch to Easy? This signs out your other devices and makes a new recovery code. The server will keep it.",
    "Chuyển sang Dễ dùng? Việc này đăng xuất các máy khác và tạo mã khôi phục mới. Máy chủ sẽ giữ mã này."
);
words!(
    /// The question before switching to Strict.
    mode_ask_strict,
    mode_ask_strict_in,
    "Switch to Strict? This makes a new recovery code that only you keep. The server stops keeping one.",
    "Chuyển sang Chặt chẽ? Việc này tạo mã khôi phục mới, chỉ bạn giữ. Máy chủ sẽ không giữ mã nữa."
);
words!(
    /// While the mode is being read.
    mode_reading,
    mode_reading_in,
    "Checking…",
    "Đang kiểm tra…"
);
words!(
    /// While a switch is running.
    mode_switching,
    mode_switching_in,
    "Switching…",
    "Đang chuyển…"
);
words!(
    /// The mode could not be read.
    mode_read_failed,
    mode_read_failed_in,
    "Could not read the mode.",
    "Không đọc được chế độ."
);
words!(
    /// Retry button of the failed read, of an unstored code and of a half-done switch.
    mode_try_again,
    mode_try_again_in,
    "Try again",
    "Thử lại"
);
words!(
    /// Easy is on but the server does not hold the code yet.
    mode_not_stored,
    mode_not_stored_in,
    "Easy is on, but the server does not hold your code yet. Try again.",
    "Chế độ Dễ dùng đã bật, nhưng máy chủ chưa giữ mã của bạn. Hãy thử lại."
);
words!(
    /// A switch to Strict stopped half way.
    mode_half_done,
    mode_half_done_in,
    "The switch is half done. Your old recovery code still works. Try again to finish.",
    "Mới chuyển được một nửa. Mã khôi phục cũ vẫn dùng được. Hãy thử lại để hoàn tất."
);

/// The in-app row for a device that signed in since this PC last looked.
pub fn new_device_signed_in(names: &str) -> String {
    new_device_signed_in_in(current(), names)
}

/// Same as [`new_device_signed_in`], in a chosen language.
pub fn new_device_signed_in_in(lang: Lang, names: &str) -> String {
    match lang {
        Lang::En => format!("New device signed in: {names}"),
        Lang::Vi => format!("Máy mới đã đăng nhập: {names}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every string in both languages: non-empty, and the two differ.
    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs: [(&str, &str); 14] = [
            (mode_title_in(Lang::En), mode_title_in(Lang::Vi)),
            (mode_easy_in(Lang::En), mode_easy_in(Lang::Vi)),
            (mode_strict_in(Lang::En), mode_strict_in(Lang::Vi)),
            (mode_easy_hint_in(Lang::En), mode_easy_hint_in(Lang::Vi)),
            (mode_strict_hint_in(Lang::En), mode_strict_hint_in(Lang::Vi)),
            (mode_to_easy_in(Lang::En), mode_to_easy_in(Lang::Vi)),
            (mode_to_strict_in(Lang::En), mode_to_strict_in(Lang::Vi)),
            (mode_ask_easy_in(Lang::En), mode_ask_easy_in(Lang::Vi)),
            (mode_ask_strict_in(Lang::En), mode_ask_strict_in(Lang::Vi)),
            (mode_reading_in(Lang::En), mode_reading_in(Lang::Vi)),
            (mode_switching_in(Lang::En), mode_switching_in(Lang::Vi)),
            (mode_read_failed_in(Lang::En), mode_read_failed_in(Lang::Vi)),
            (mode_not_stored_in(Lang::En), mode_not_stored_in(Lang::Vi)),
            (mode_half_done_in(Lang::En), mode_half_done_in(Lang::Vi)),
        ];
        for (en, vi) in pairs {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
        assert_ne!(mode_try_again_in(Lang::En), mode_try_again_in(Lang::Vi));
    }

    #[test]
    fn the_easy_question_says_the_other_devices_are_signed_out() {
        assert!(mode_ask_easy_in(Lang::En).contains("signs out your other devices"));
        assert!(mode_ask_easy_in(Lang::Vi).contains("đăng xuất các máy khác"));
    }

    #[test]
    fn the_new_device_row_names_the_device_in_both_languages() {
        assert_eq!(
            new_device_signed_in_in(Lang::En, "Laptop"),
            "New device signed in: Laptop"
        );
        assert_eq!(
            new_device_signed_in_in(Lang::Vi, "Laptop"),
            "Máy mới đã đăng nhập: Laptop"
        );
    }

    /// The repo spells Vietnamese the new way: "xóa", "khỏe", not "xoá", "khoẻ".
    #[test]
    fn vietnamese_uses_the_repo_spelling() {
        let all = [
            mode_title_in(Lang::Vi),
            mode_easy_hint_in(Lang::Vi),
            mode_strict_hint_in(Lang::Vi),
            mode_ask_easy_in(Lang::Vi),
            mode_ask_strict_in(Lang::Vi),
            mode_half_done_in(Lang::Vi),
            mode_not_stored_in(Lang::Vi),
        ];
        for s in all {
            for old in ["xoá", "khoẻ", "uý"] {
                assert!(!s.contains(old), "{s:?} has {old:?}");
            }
        }
    }
}

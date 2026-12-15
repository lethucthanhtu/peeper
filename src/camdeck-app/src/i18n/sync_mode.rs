//! Words for the account's recovery mode, Easy or Strict (ADR-0077), and the "new device signed
//! in" row. Kept out of the big per-language tables, which may not grow.

use super::{Lang, current};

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
    /// Above the Easy and Strict choice on the sign-in form. Nothing is picked for the user.
    mode_choose,
    mode_choose_in,
    "Choose how a new account keeps its recovery code:",
    "Chọn cách tài khoản mới giữ mã khôi phục:"
);
words!(
    /// Under the choice: the choice is for a new account only; an existing one keeps its mode.
    mode_existing_keeps,
    mode_existing_keeps_in,
    "If this Google account already has a Peeper account, it keeps the mode it has.",
    "Nếu tài khoản Google này đã có tài khoản Peeper, tài khoản đó giữ nguyên chế độ hiện có."
);
words!(
    /// One line under Strict: what it does and what it costs.
    mode_strict_hint,
    mode_strict_hint_in,
    "Data you sync from now on can be read only by your devices.",
    "Dữ liệu bạn đồng bộ từ nay chỉ các máy của bạn đọc được."
);
words!(
    /// The second line under Strict: what it costs on a new device.
    mode_strict_cost,
    mode_strict_cost_in,
    "A new device needs approval from a device you already use, or your recovery code.",
    "Máy mới cần được duyệt từ một máy bạn đang dùng, hoặc cần mã khôi phục của bạn."
);
words!(
    /// Read on the disabled Google button while neither mode is picked.
    mode_pick_first,
    mode_pick_first_in,
    "Choose Easy or Strict first.",
    "Hãy chọn Dễ dùng hoặc Chặt chẽ trước."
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
    /// The question before switching to Easy. It says the other devices are signed out and that
    /// the operator could read what already synced (ADR-0083).
    mode_ask_easy,
    mode_ask_easy_in,
    "Switch to Easy? This signs out your other devices and makes a new recovery code. The server will keep it, so the sync operator could read passwords and cloud sign-ins already synced.",
    "Chuyển sang Dễ dùng? Việc này đăng xuất các máy khác và tạo mã khôi phục mới. Máy chủ sẽ giữ mã này, nên bên vận hành đồng bộ có thể đọc mật khẩu và đăng nhập đám mây đã đồng bộ."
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
        let pairs: [(&str, &str); 18] = [
            (mode_title_in(Lang::En), mode_title_in(Lang::Vi)),
            (mode_choose_in(Lang::En), mode_choose_in(Lang::Vi)),
            (
                mode_existing_keeps_in(Lang::En),
                mode_existing_keeps_in(Lang::Vi),
            ),
            (mode_easy_in(Lang::En), mode_easy_in(Lang::Vi)),
            (mode_strict_in(Lang::En), mode_strict_in(Lang::Vi)),
            (mode_easy_hint_in(Lang::En), mode_easy_hint_in(Lang::Vi)),
            (mode_strict_hint_in(Lang::En), mode_strict_hint_in(Lang::Vi)),
            (mode_strict_cost_in(Lang::En), mode_strict_cost_in(Lang::Vi)),
            (mode_pick_first_in(Lang::En), mode_pick_first_in(Lang::Vi)),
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

    /// The Strict line claims only what Strict does: data synced from now on, read only by the
    /// user's devices. The sign-in words carry no zero-width joiner.
    #[test]
    fn the_strict_hint_is_honest_and_the_sign_in_words_are_clean() {
        assert_eq!(
            mode_strict_hint_in(Lang::En),
            "Data you sync from now on can be read only by your devices."
        );
        assert!(mode_strict_hint_in(Lang::Vi).contains("từ nay"));
        assert!(mode_existing_keeps_in(Lang::En).contains("keeps the mode it has"));
        for lang in [Lang::En, Lang::Vi] {
            for s in [
                mode_choose_in(lang),
                mode_existing_keeps_in(lang),
                mode_easy_hint_in(lang),
                mode_strict_hint_in(lang),
                mode_strict_cost_in(lang),
                mode_pick_first_in(lang),
            ] {
                assert!(!s.contains('\u{200d}'), "{s:?}");
            }
        }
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
            mode_choose_in(Lang::Vi),
            mode_existing_keeps_in(Lang::Vi),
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

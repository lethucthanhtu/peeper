//! Words for the Peeper account page after sync: cameras that wait for their password on this PC,
//! and records this PC could not open. Kept out of the big per-language tables, which may not
//! grow.

use super::{Lang, current};

pub mod status;

words!(
    /// Under the "could not be opened" line: why, and what the user can do.
    unreadable_hint,
    unreadable_hint_in,
    "This PC may be missing an older key: sign in again, or approve this PC from the first PC. Records from a newer Peeper open after an update.",
    "Máy này có thể thiếu một khóa cũ: hãy đăng nhập lại, hoặc duyệt máy này từ máy đầu tiên. Bản ghi từ Peeper mới hơn sẽ mở được sau khi cập nhật."
);

/// `n` cameras on this PC wait for their password. Peeper does not sync camera passwords.
pub fn need_password(n: usize) -> String {
    need_password_in(current(), n)
}

/// Same as [`need_password`], in a chosen language.
pub fn need_password_in(lang: Lang, n: usize) -> String {
    const EN: &str = "Type it once here, or turn on \"Sync camera passwords and cloud sign-ins\" on a PC that has it.";
    const VI: &str = "Hãy nhập một lần ở đây, hoặc bật \"Đồng bộ mật khẩu camera và đăng nhập đám mây\" trên máy đã có.";
    match (lang, n) {
        (Lang::En, 1) => format!("1 camera on this PC waits for its password. {EN}"),
        (Lang::En, _) => format!("{n} cameras on this PC wait for their password. {EN}"),
        (Lang::Vi, _) => format!("{n} camera trên máy này đang chờ mật khẩu. {VI}"),
    }
}

/// The last round could not open `n` records on this PC.
pub fn unreadable_notice(n: usize) -> String {
    unreadable_notice_in(current(), n)
}

/// Same as [`unreadable_notice`], in a chosen language.
pub fn unreadable_notice_in(lang: Lang, n: usize) -> String {
    match (lang, n) {
        (Lang::En, 1) => "1 record could not be opened on this PC.".to_owned(),
        (Lang::En, _) => format!("{n} records could not be opened on this PC."),
        (Lang::Vi, _) => format!("{n} bản ghi không mở được trên máy này."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_line_counts_the_cameras_in_both_languages() {
        assert!(need_password_in(Lang::En, 5).starts_with("5 cameras on this PC wait for their"));
        assert!(need_password_in(Lang::En, 1).starts_with("1 camera on this PC waits for its"));
        assert!(need_password_in(Lang::Vi, 5).starts_with("5 camera"));
        for lang in [Lang::En, Lang::Vi] {
            assert!(!need_password_in(lang, 2).contains("never"));
        }
    }

    #[test]
    fn the_unreadable_line_counts_zero_one_and_many() {
        assert_eq!(
            unreadable_notice_in(Lang::En, 0),
            "0 records could not be opened on this PC."
        );
        assert_eq!(
            unreadable_notice_in(Lang::En, 1),
            "1 record could not be opened on this PC."
        );
        assert_eq!(
            unreadable_notice_in(Lang::En, 2),
            "2 records could not be opened on this PC."
        );
        assert_eq!(
            unreadable_notice_in(Lang::Vi, 1),
            "1 bản ghi không mở được trên máy này."
        );
        assert_ne!(unreadable_hint_in(Lang::En), unreadable_hint_in(Lang::Vi));
    }

    /// No zero-width joiner, and the repo's Vietnamese tone marks: "khóa", "hòa", "khỏe",
    /// "thủy", not the old "khoá", "hoà", "khoẻ", "thuỷ".
    #[test]
    fn the_words_are_clean() {
        for lang in [Lang::En, Lang::Vi] {
            for s in [
                need_password_in(lang, 1),
                need_password_in(lang, 2),
                unreadable_notice_in(lang, 1),
                unreadable_notice_in(lang, 2),
                unreadable_hint_in(lang).to_owned(),
            ] {
                assert!(!s.contains('\u{200d}'), "{s:?}");
                for old in ["khoá", "hoà", "khoẻ", "thuỷ"] {
                    assert!(!s.to_lowercase().contains(old), "{old} in {s:?}");
                }
            }
        }
    }
}

//! Words for what a sync round brought to this PC: pulled cameras that wait for their password,
//! and records this PC could not open. Kept out of the big per-language tables, which may not
//! grow.

use super::{Lang, current};

words!(
    /// Under the "could not be opened" line: why, and what the user can do.
    unreadable_hint,
    unreadable_hint_in,
    "This PC may be missing an older key: sign in again, or approve this PC from the first PC. Records from a newer Peeper open after an update.",
    "Máy này có thể thiếu một khóa cũ: hãy đăng nhập lại, hoặc duyệt máy này từ máy đầu tiên. Bản ghi từ Peeper mới hơn sẽ mở được sau khi cập nhật."
);

/// Cameras came down from the account without their passwords, which never sync.
pub fn pulled_need_password(n: usize) -> String {
    pulled_need_password_in(current(), n)
}

/// Same as [`pulled_need_password`], in a chosen language.
pub fn pulled_need_password_in(lang: Lang, n: usize) -> String {
    match (lang, n) {
        (Lang::En, 1) => "Pulled 1 camera. Enter its password to watch.".to_owned(),
        (Lang::En, _) => format!("Pulled {n} cameras. Enter each camera's password to watch."),
        (Lang::Vi, _) => {
            format!("Đã tải về {n} camera. Hãy nhập mật khẩu của từng camera để xem.")
        }
    }
}

/// A round took `pulled` records and could not open `unreadable` more.
pub fn unreadable_notice(pulled: usize, unreadable: usize) -> String {
    unreadable_notice_in(current(), pulled, unreadable)
}

/// Same as [`unreadable_notice`], in a chosen language.
pub fn unreadable_notice_in(lang: Lang, pulled: usize, unreadable: usize) -> String {
    match lang {
        Lang::En => {
            format!("{pulled} records pulled, {unreadable} could not be opened on this PC.")
        }
        Lang::Vi => {
            format!("Đã tải về {pulled} bản ghi, {unreadable} bản ghi không mở được trên máy này.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pulled_line_counts_the_cameras_in_both_languages() {
        assert_eq!(
            pulled_need_password_in(Lang::En, 5),
            "Pulled 5 cameras. Enter each camera's password to watch."
        );
        assert_eq!(
            pulled_need_password_in(Lang::En, 1),
            "Pulled 1 camera. Enter its password to watch."
        );
        assert!(pulled_need_password_in(Lang::Vi, 5).contains("5 camera"));
    }

    #[test]
    fn the_unreadable_line_names_both_counts_in_both_languages() {
        assert_eq!(
            unreadable_notice_in(Lang::En, 4, 2),
            "4 records pulled, 2 could not be opened on this PC."
        );
        let vi = unreadable_notice_in(Lang::Vi, 4, 2);
        assert!(vi.contains('4') && vi.contains('2'), "{vi}");
        assert_ne!(unreadable_hint_in(Lang::En), unreadable_hint_in(Lang::Vi));
    }

    /// No zero-width joiner, and the repo's Vietnamese spelling ("khóa", not "khoá").
    #[test]
    fn the_words_are_clean() {
        for lang in [Lang::En, Lang::Vi] {
            for s in [
                pulled_need_password_in(lang, 2),
                unreadable_notice_in(lang, 1, 1),
                unreadable_hint_in(lang).to_owned(),
            ] {
                assert!(!s.contains('\u{200d}'), "{s:?}");
                assert!(!s.contains("khoá"), "{s:?}");
            }
        }
    }
}

//! Words for the "Sync camera passwords" switch of the Peeper account page (ADR-0081). Kept out of
//! the big per-language tables, which may not grow.

use super::{Lang, current};

words!(
    /// Title of the switch: whether LAN camera passwords sync between the devices of the account.
    passwords_title,
    passwords_title_in,
    "Sync camera passwords",
    "Đồng bộ mật khẩu camera"
);
words!(
    /// Muted line under the switch of an Easy account: the server operator could read them.
    passwords_easy_warning,
    passwords_easy_warning_in,
    "On an Easy account the sync operator could read synced passwords. Strict keeps them end-to-end encrypted.",
    "Với tài khoản Dễ dùng, bên vận hành đồng bộ có thể đọc mật khẩu đã đồng bộ. Chế độ Chặt chẽ giữ chúng được mã hóa đầu cuối."
);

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
        for lang in [Lang::En, Lang::Vi] {
            assert!(!passwords_title_in(lang).is_empty());
            assert!(!passwords_easy_warning_in(lang).is_empty());
        }
    }
}

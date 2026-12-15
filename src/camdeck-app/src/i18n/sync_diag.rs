//! Words for the reason code after a sync failure sentence ("(code: browser_launch)"). Kept out of
//! the big per-language tables, which may not grow.

use super::{Lang, current};

words!(
    /// Label of the short reason code shown after a sync failure; the code itself is not
    /// translated, so a screenshot matches the log.
    code_label,
    code_label_in,
    "code",
    "mã lỗi"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_have_their_own_words() {
        assert_ne!(code_label_in(Lang::En), code_label_in(Lang::Vi));
    }
}

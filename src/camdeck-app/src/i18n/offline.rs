//! The Build-map sentence about cameras that were offline and so were skipped.
//!
//! Kept out of the big per-language tables: it needs only a count, and the count decides the
//! plural form in English.

use super::{Lang, current};

/// "1 was offline and was skipped" / "3 were offline and were skipped" in the window's language.
pub fn skipped(n: usize) -> String {
    skipped_in(current(), n)
}

/// Same as [`skipped`], in a chosen language.
pub fn skipped_in(lang: Lang, n: usize) -> String {
    match (lang, n) {
        (Lang::Vi, _) => format!("{n} camera ngoại tuyến nên bị bỏ qua"),
        (Lang::En, 1) => format!("{n} was offline and was skipped"),
        (Lang::En, _) => format!("{n} were offline and were skipped"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_picks_the_singular_or_the_plural() {
        assert_eq!(skipped_in(Lang::En, 1), "1 was offline and was skipped");
        assert_eq!(skipped_in(Lang::En, 3), "3 were offline and were skipped");
    }

    #[test]
    fn vietnamese_has_one_form() {
        assert_eq!(
            skipped_in(Lang::Vi, 1),
            "1 camera ngoại tuyến nên bị bỏ qua"
        );
        assert_eq!(
            skipped_in(Lang::Vi, 2),
            "2 camera ngoại tuyến nên bị bỏ qua"
        );
    }
}

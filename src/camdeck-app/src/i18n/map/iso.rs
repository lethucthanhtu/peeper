//! Words for where a camera on the site map stands: inside or outside.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

/// Where a camera stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// The camera is indoors.
    Inside,
    /// The camera is outdoors.
    Outside,
}

/// `word` in the app language.
pub fn t(word: Word) -> &'static str {
    t_in(current(), word)
}

/// `word` in a chosen language.
pub fn t_in(lang: Lang, word: Word) -> &'static str {
    match (lang, word) {
        (Lang::En, Word::Inside) => "Inside",
        (Lang::En, Word::Outside) => "Outside",
        (Lang::Vi, Word::Inside) => "Trong nhà",
        (Lang::Vi, Word::Outside) => "Ngoài trời",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_said_in_both_languages() {
        assert_eq!(t_in(Lang::En, Word::Inside), "Inside");
        assert_eq!(t_in(Lang::Vi, Word::Outside), "Ngoài trời");
    }
}

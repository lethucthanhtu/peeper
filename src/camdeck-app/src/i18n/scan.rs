//! Words for the PTZ panorama scan (ADR-0046).
//!
//! Kept out of the big per-language tables, which may not grow.

use super::{Lang, current};

/// The tag on a notification that came from a camera while it was scanned or just after.
pub fn during_scan() -> &'static str {
    during_scan_in(current())
}

/// Same as [`during_scan`], in a chosen language.
pub fn during_scan_in(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "During scan",
        Lang::Vi => "Trong lúc quét",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_languages_tag_an_alarm_during_a_scan() {
        assert_eq!(during_scan_in(Lang::En), "During scan");
        assert_eq!(during_scan_in(Lang::Vi), "Trong lúc quét");
    }
}

//! Words for the scale bar and the zoom controls of the flat site map.
//!
//! Kept out of the big per-language tables, which may not grow.

use crate::i18n::{Lang, current};

words!(
    /// Shown instead of the scale bar when the scale is too rough to draw one.
    unknown,
    unknown_in,
    "Scale unknown",
    "Chưa rõ tỉ lệ"
);

words!(
    /// The button that zooms the map in.
    zoom_in,
    zoom_in_in,
    "Zoom in",
    "Phóng to"
);

words!(
    /// The button that zooms the map out.
    zoom_out,
    zoom_out_in,
    "Zoom out",
    "Thu nhỏ"
);

words!(
    /// The button that shows the whole map again.
    fit,
    fit_in,
    "Fit",
    "Vừa khung"
);

words!(
    /// The name of the map surface for a screen reader, with its keys.
    surface,
    surface_in,
    "Map view. Plus and minus zoom, 0 fits the map, arrow keys pan",
    "Khung bản đồ. Phím cộng và trừ để phóng to, thu nhỏ, phím 0 để vừa khung, phím mũi tên để di chuyển"
);

/// "Scale bar: ~5 m, ±30% (1 sigma)", the tooltip and the screen-reader name of the bar.
/// `length` is the bar's text ("~5 m"), `percent` the scale error at one sigma.
pub fn bar(length: &str, percent: u32) -> String {
    bar_in(current(), length, percent)
}

/// Same as [`bar`], in a chosen language.
pub fn bar_in(lang: Lang, length: &str, percent: u32) -> String {
    match lang {
        Lang::En => format!("Scale bar: {length}, ±{percent}% (1 sigma)"),
        Lang::Vi => format!("Thước tỉ lệ: {length}, ±{percent}% (1 sigma)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_string_has_english_and_vietnamese() {
        let pairs = [
            (unknown_in(Lang::En), unknown_in(Lang::Vi)),
            (zoom_in_in(Lang::En), zoom_in_in(Lang::Vi)),
            (zoom_out_in(Lang::En), zoom_out_in(Lang::Vi)),
            (fit_in(Lang::En), fit_in(Lang::Vi)),
            (surface_in(Lang::En), surface_in(Lang::Vi)),
            (&*bar_in(Lang::En, "5 m", 10), &*bar_in(Lang::Vi, "5 m", 10)),
        ];
        for (en, vi) in pairs {
            assert!(!en.is_empty() && !vi.is_empty());
            assert_ne!(en, vi);
        }
    }

    #[test]
    fn the_bar_says_its_length_and_error() {
        assert_eq!(
            bar_in(Lang::En, "~5 m", 30),
            "Scale bar: ~5 m, ±30% (1 sigma)"
        );
        assert_eq!(
            bar_in(Lang::Vi, "5 m", 10),
            "Thước tỉ lệ: 5 m, ±10% (1 sigma)"
        );
    }
}

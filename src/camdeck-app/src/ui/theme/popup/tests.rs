//! Tests of the popup surface tokens and of the semibold dialog titles (H-dialogs-02, -03).

use super::*;
use crate::ui::theme::{DARK, LIGHT};

#[test]
fn the_popup_surface_is_the_raised_fill() {
    for p in [&DARK, &LIGHT] {
        assert_eq!(popup_surface(p), p.bg_raised);
        assert_eq!(popup_frame(p).fill, p.bg_raised);
    }
}

#[test]
fn the_popup_outline_is_one_hairline_border() {
    for p in [&DARK, &LIGHT] {
        let stroke = popup_stroke(p);
        assert_eq!(stroke, Stroke::new(1.0, p.border));
        assert_eq!(popup_frame(p).stroke, stroke);
    }
}

#[test]
fn the_footer_strip_is_the_panel_fill() {
    for p in [&DARK, &LIGHT] {
        assert_eq!(popup_footer_fill(p), p.bg_panel);
    }
}

/// Dialog titles and headings use the semibold font, not egui's `.strong()`, which only
/// recolours the text (H-dialogs-02). The check covers the files that draw them; other files
/// still use `.strong()` and are out of this scope.
#[test]
fn dialog_titles_do_not_use_strong() {
    let sources = [
        ("ui/modal/header.rs", include_str!("../../modal/header.rs")),
        (
            "ui/update_dialog.rs",
            include_str!("../../update_dialog.rs"),
        ),
        ("ui/menu.rs", include_str!("../../menu.rs")),
    ];
    for (name, src) in sources {
        assert!(!src.contains(".strong()"), "{name} uses .strong()");
    }
}

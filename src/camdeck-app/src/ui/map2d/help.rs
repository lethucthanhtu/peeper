//! The help line under the map (UX-78).
//!
//! It says in one short sentence what the map is (a sketch, not a floor plan) and how to use
//! it with the pointer. The keyboard shortcuts are in the hover text; keyboard and screen
//! reader users also get them from the description of each camera and area on the map.

use eframe::egui::{self, RichText};

use crate::i18n::{self, Key};
use crate::ui::theme::{self, text};

/// Draws the help line; hover shows the keyboard shortcuts.
pub(super) fn show(ui: &mut egui::Ui) {
    ui.label(
        RichText::new(i18n::t(Key::MapHelpLine))
            .font(theme::font(text::CAPTION))
            .color(theme::palette().text_muted),
    )
    .on_hover_text(i18n::t(Key::MapHelpKeys));
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::i18n::Lang;

    fn line() -> Harness<'static> {
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 60.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(show);
        h.run();
        h
    }

    #[test]
    fn the_help_line_is_drawn_and_replaces_the_old_wording() {
        let h = line();
        assert!(h.query_by_label(i18n::t(Key::MapHelpLine)).is_some());
        // The old footer wording, kept here only to prove it is gone.
        let old = "Click a camera to open · Drag to move · Arrow keys move · Shift+Arrows resize area · F2 renames area";
        assert!(h.query_by_label(old).is_none());
    }

    #[test]
    fn the_line_says_the_map_is_a_sketch_in_both_languages() {
        assert!(i18n::tr(Lang::En, Key::MapHelpLine).contains("sketch"));
        assert!(i18n::tr(Lang::Vi, Key::MapHelpLine).contains("phác"));
    }

    #[test]
    fn the_keys_are_in_the_hover_text_not_the_line() {
        for lang in [Lang::En, Lang::Vi] {
            let keys = i18n::tr(lang, Key::MapHelpKeys);
            assert!(keys.contains("F2") && keys.contains("Shift"), "{keys}");
            assert!(!i18n::tr(lang, Key::MapHelpLine).contains("F2"));
        }
    }
}

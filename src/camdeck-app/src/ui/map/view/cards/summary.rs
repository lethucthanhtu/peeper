//! The summary card of a built map: how many cameras are placed, how many need a look, and how
//! many places are Good, Fair or Low (Low ones wait in the tray, ADR-0078 M2D-06).

use eframe::egui::{self, accesskit::Role};

use super::{card, note, title};
use crate::i18n::map::map2d_cards as say;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, space, text};

/// The height of one count row.
const ROW_H: f32 = 24.0;
/// The radius of the coloured dot of a row.
const DOT_R: f32 = 4.0;

/// The counts the card shows. `good + fair + low` is every camera of the map.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// Placed by the owner.
    pub good: usize,
    /// Placed by the app.
    pub fair: usize,
    /// Too unsure to draw: in the tray.
    pub low: usize,
}

impl Counts {
    fn total(self) -> usize {
        self.good + self.fair + self.low
    }
}

/// Draws the card. `more` adds lines under the counts (how the map was measured).
pub(crate) fn show(ui: &mut egui::Ui, counts: Counts, more: impl FnOnce(&mut egui::Ui)) {
    card(ui, |ui| {
        title(ui, &say::placed(counts.good + counts.fair, counts.total()));
        if counts.low > 0 {
            note(ui, &say::need_look(counts.low));
        }
        let pal = theme::palette();
        for (row, n, colour) in [
            (say::good_rows(), counts.good, pal.success),
            (say::fair_rows(), counts.fair, pal.warning),
            (say::low_rows(), counts.low, pal.text_muted),
        ] {
            count_row(ui, row, n, colour);
        }
        more(ui);
    });
}

/// "● Good position ........ 3", painted as one node for a screen reader.
fn count_row(ui: &mut egui::Ui, row: &str, n: usize, colour: egui::Color32) {
    let pal = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ROW_H),
        egui::Sense::hover(),
    );
    let paint = ui.painter();
    let mid = rect.left_center();
    paint.circle_filled(mid + egui::vec2(DOT_R, 0.0), DOT_R, colour);
    let font = theme::font(text::BODY_SM);
    paint.text(
        mid + egui::vec2(DOT_R * 2.0 + space::SM, 0.0),
        egui::Align2::LEFT_CENTER,
        row,
        font,
        pal.text,
    );
    paint.text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        n.to_string(),
        theme::font_semibold(text::BODY_SM),
        pal.text,
    );
    set_a11y(ui, &resp, Role::Label, &say::count_a11y(row, n), None);
}

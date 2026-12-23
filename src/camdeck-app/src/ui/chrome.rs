//! The chrome of the main window: which of its parts show, and the line where the stage begins.

use eframe::egui;

use super::theme;
use crate::state::AppState;

/// Which parts of the main window frame the content. Fullscreen (mockup `#screen=full`) fills
/// the window under the title bar: no rail, no camera list, no content header and no margin.
/// Playback keeps the frame, since it has no fullscreen view of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chrome {
    pub rail: bool,
    pub list: bool,
    pub header: bool,
    pub margin: egui::Margin,
}

impl Chrome {
    /// Content area padding (blueprint 5.1): 8 above, 14 at the sides and below.
    pub(crate) const CONTENT_MARGIN: egui::Margin = egui::Margin {
        left: 14,
        right: 14,
        top: 8,
        bottom: 14,
    };

    pub(crate) fn of(state: &AppState, sidebar_open: bool) -> Self {
        let full = state.fullscreen.is_some() && state.playback.is_none();
        Self {
            rail: !full,
            list: sidebar_open && !full,
            header: !full,
            margin: if full {
                egui::Margin::ZERO
            } else {
                Self::CONTENT_MARGIN
            },
        }
    }

    /// The line between the chrome and `stage`, the area right of and below it: along the stage's
    /// top and left edge, over its padding. The chrome's own parts have no line between them, and
    /// fullscreen has no chrome to mark off.
    pub(super) fn paint_stage_edge(self, ui: &egui::Ui, stage: egui::Rect) {
        if !self.rail {
            return;
        }
        let border = theme::palette().border;
        // A whole number of pixels, or the line blurs at 125 % and 150 %.
        let ppp = ui.pixels_per_point();
        let width = ppp.round().max(1.0) / ppp;
        for edge in [
            stage.with_max_y(stage.top() + width),
            stage.with_max_x(stage.left() + width),
        ] {
            ui.painter().rect_filled(edge, 0.0, border);
        }
    }
}

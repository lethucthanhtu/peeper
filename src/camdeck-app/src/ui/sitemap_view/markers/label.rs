//! Camera names on the flat map: each on a halo of the panel colour, so it reads over cones and
//! cells, and moved a line up or down when an earlier name already sits there (audit D-map-01).

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Vec2};

use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, radius};

/// How many lines a name may move up or down to find a free place.
const NUDGES: i8 = 3;
/// Padding of the halo round the text, pixels.
pub const HALO_PX: f32 = 2.0;
/// Opacity of the halo.
const HALO_ALPHA: f32 = 0.85;
/// Space between two halos stacked at one place, pixels (touching boxes count as overlapping).
const GAP_PX: f32 = 1.0;
/// Space between the icon and the text of a name, pixels.
const ICON_GAP_PX: f32 = 3.0;

/// The places the names took this frame, so a later name moves off an earlier one.
#[derive(Default)]
pub struct Labels {
    taken: Vec<Rect>,
}

impl Labels {
    /// The halo box of a name of `size` whose left middle is at `at`: the first free place of
    /// `at` and `NUDGES` lines above and below it. `None` when every place is taken; the name
    /// then stays in the camera's screen-reader name and tooltip only.
    pub fn place(&mut self, at: Pos2, size: Vec2) -> Option<Rect> {
        let line = size.y + 2.0 * HALO_PX + GAP_PX;
        let free = (0..=2 * NUDGES)
            .map(|k| if k % 2 == 1 { -(k + 1) / 2 } else { k / 2 })
            .map(|n| {
                let at = at + Vec2::new(0.0, f32::from(n) * line);
                Align2::LEFT_CENTER.anchor_size(at, size).expand(HALO_PX)
            })
            .find(|r| !self.taken.iter().any(|t| t.intersects(*r)))?;
        self.taken.push(free);
        Some(free)
    }
}

/// Paints `text` in `colour` on its halo, after `icon` when there is one, its left middle at `at`
/// or nudged off earlier names.
pub fn paint(
    painter: &egui::Painter,
    labels: &mut Labels,
    at: Pos2,
    icon: Option<Icon>,
    text: &str,
    colour: Color32,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), theme::font(theme::text::CAPTION), colour);
    let side = galley.size().y;
    let lead = if icon.is_some() {
        side + ICON_GAP_PX
    } else {
        0.0
    };
    if let Some(halo) = labels.place(at, galley.size() + Vec2::new(lead, 0.0)) {
        paint_halo(painter, halo);
        let start = halo.min + Vec2::splat(HALO_PX);
        if let Some(icon) = icon {
            icons::paint(
                painter,
                Rect::from_min_size(start, Vec2::splat(side)),
                icon,
                colour,
            );
        }
        painter.galley(start + Vec2::new(lead, 0.0), galley, colour);
    }
}

/// The halo behind a caption on the map: a rounded box of the panel colour.
pub fn paint_halo(painter: &egui::Painter, halo: Rect) {
    let bg = theme::palette().bg_panel.gamma_multiply(HALO_ALPHA);
    painter.rect_filled(halo, radius::MD, bg);
}

#[cfg(test)]
mod tests {
    use eframe::egui::{pos2, vec2};

    use super::*;

    #[test]
    fn names_at_one_place_get_halos_that_do_not_overlap() {
        let mut labels = Labels::default();
        let size = vec2(40.0, 12.0);
        let at = pos2(100.0, 100.0);
        let placed: Vec<Rect> = (0..3).filter_map(|_| labels.place(at, size)).collect();
        assert_eq!(placed.len(), 3);
        for (i, a) in placed.iter().enumerate() {
            let text = Rect::from_min_size(a.min + Vec2::splat(HALO_PX), size);
            assert!(a.contains_rect(text), "halo {a:?} holds its text {text:?}");
            assert!(a.width() > size.x && a.height() > size.y);
            for b in &placed[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        assert_eq!(
            placed[0].center().y,
            at.y,
            "the first name stays beside its dot"
        );
    }

    #[test]
    fn a_name_with_no_free_place_is_left_out() {
        let mut labels = Labels::default();
        let size = vec2(40.0, 12.0);
        let at = pos2(100.0, 100.0);
        let room = 2 * usize::try_from(NUDGES).unwrap_or(0) + 1;
        let placed = (0..room + 2)
            .filter(|_| labels.place(at, size).is_some())
            .count();
        assert_eq!(placed, room);
    }
}

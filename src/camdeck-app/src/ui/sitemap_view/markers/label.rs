//! The pills beside a marker on the flat map: a camera's name and, when its position is not
//! sure, how sure it is; the words of a drawn blind spot; and the name of an area at its outline.
//! A block of pills goes under its marker,
//! or to another side or a corner when an earlier block already sits there (audit D-map-01) or the
//! block would be cut off at the edge of the canvas.

use eframe::egui::{self, Align2, Color32, Pos2, Rect, Vec2};

use camdeck_geo::ConfidenceLabel;
use camdeck_sitemap::model::Placement;

use crate::i18n::map::map2d_edit as say;
use crate::ui::map::view::pill;
use crate::ui::sitemap_view::iso::{Place, PlaceFrom};
use crate::ui::sitemap_view::words;
use crate::ui::theme::{self, radius, space, text};

/// Space between a marker and its block of pills, pixels.
const GAP_PX: f32 = 7.0;
/// Space between two pills of one block, pixels.
const STACK_PX: f32 = 2.0;
/// Space kept between two blocks, pixels (touching boxes count as overlapping).
const APART_PX: f32 = 1.0;
/// Opacity of a confidence pill's edge.
const EDGE_ALPHA: f32 = 0.6;
/// Opacity of the ground behind an area's name, so the faint words read on a tinted blind spot.
const GROUND_ALPHA: f32 = 0.75;

/// The places the blocks took this frame, so a later block moves off an earlier one.
pub struct Labels {
    canvas: Rect,
    taken: Vec<Rect>,
}

impl Labels {
    /// No blocks yet, on a map drawn in `canvas`.
    pub fn inside(canvas: Rect) -> Self {
        Labels {
            canvas,
            taken: Vec::new(),
        }
    }

    /// Keeps blocks off `rect`, such as another marker's chip.
    pub fn reserve(&mut self, rect: Rect) {
        self.taken.push(rect);
    }

    /// Every place taken so far.
    pub fn taken(&self) -> &[Rect] {
        &self.taken
    }

    /// The box of a block of `size` next to a marker filling `marker`: under it, else at its
    /// right, left, top or a corner, slid along the edge of the canvas when it would be cut off.
    /// `None` when every place is taken or the marker is off the canvas; the words then stay in
    /// the marker's screen-reader name and tooltip only.
    pub fn around(&mut self, marker: Rect, size: Vec2) -> Option<Rect> {
        let room = self.canvas.size();
        if !self.canvas.intersects(marker) || size.x > room.x || size.y > room.y {
            return None;
        }
        let gap = Vec2::splat(GAP_PX);
        let across = Vec2::new(GAP_PX, -GAP_PX);
        let places = [
            Align2::CENTER_TOP.anchor_size(marker.center_bottom() + Vec2::Y * GAP_PX, size),
            Align2::LEFT_CENTER.anchor_size(marker.right_center() + Vec2::X * GAP_PX, size),
            Align2::RIGHT_CENTER.anchor_size(marker.left_center() - Vec2::X * GAP_PX, size),
            Align2::CENTER_BOTTOM.anchor_size(marker.center_top() - Vec2::Y * GAP_PX, size),
            Align2::LEFT_TOP.anchor_size(marker.right_bottom() + gap, size),
            Align2::RIGHT_TOP.anchor_size(marker.left_bottom() - across, size),
            Align2::LEFT_BOTTOM.anchor_size(marker.right_top() + across, size),
            Align2::RIGHT_BOTTOM.anchor_size(marker.left_top() - gap, size),
        ];
        self.first_free(places, |r| !r.intersects(marker))
    }

    /// The box of a name of `size` at the outline of an area: just above its top left corner,
    /// else inside that corner, else at the other corners and sides. `None` when every place is
    /// taken or the area is off the canvas; the name then stays in the area's screen-reader name.
    fn at_outline(&mut self, outline: Rect, size: Vec2) -> Option<Rect> {
        let room = self.canvas.size();
        if !self.canvas.intersects(outline) || size.x > room.x || size.y > room.y {
            return None;
        }
        // Past the rounded corner.
        let along = Vec2::X * space::XS;
        let (top_left, top_right) = (outline.left_top() + along, outline.right_top() - along);
        let bottom_left = outline.left_bottom() + along;
        let bottom_right = outline.right_bottom() - along;
        let places = [
            Align2::LEFT_BOTTOM.anchor_size(top_left, size),
            Align2::LEFT_TOP.anchor_size(top_left, size),
            Align2::RIGHT_BOTTOM.anchor_size(top_right, size),
            Align2::RIGHT_TOP.anchor_size(top_right, size),
            Align2::LEFT_TOP.anchor_size(bottom_left, size),
            Align2::LEFT_BOTTOM.anchor_size(bottom_left, size),
            Align2::RIGHT_TOP.anchor_size(bottom_right, size),
            Align2::RIGHT_BOTTOM.anchor_size(bottom_right, size),
            Align2::RIGHT_TOP.anchor_size(outline.left_top(), size),
            Align2::LEFT_TOP.anchor_size(outline.right_top(), size),
        ];
        self.first_free(places, |_| true)
    }

    /// Takes the first of `places` that is free and passes `keep`, each slid into the canvas.
    fn first_free<const N: usize>(
        &mut self,
        places: [Rect; N],
        keep: impl Fn(&Rect) -> bool,
    ) -> Option<Rect> {
        let taken = |r: &Rect| self.taken.iter().any(|t| t.expand(APART_PX).intersects(*r));
        let free = places
            .into_iter()
            .map(|r| slid_into(self.canvas, r))
            .find(|r| keep(r) && !taken(r))?;
        self.taken.push(free);
        Some(free)
    }
}

/// `rect` moved the shortest way that brings it whole inside `canvas`, which is at least as big.
fn slid_into(canvas: Rect, rect: Rect) -> Rect {
    let min = rect.min.clamp(canvas.min, canvas.max - rect.size());
    Rect::from_min_size(min, rect.size())
}

/// One pill of a block: its words, their colour and the colour of its edge.
pub struct Pill<'a> {
    pub words: &'a str,
    pub ink: Color32,
    pub edge: Color32,
}

impl<'a> Pill<'a> {
    /// A pill with a name in it, `ink` dimmed for a camera that moved.
    pub fn name(words: &'a str, ink: Color32) -> Self {
        Pill {
            words,
            ink,
            edge: theme::palette().border_strong,
        }
    }

    /// The pill of a side the app guessed, in the warning colour: "Auto: outdoor".
    pub fn guess(outdoor: bool) -> Pill<'static> {
        let ink = theme::palette().warning;
        Pill {
            words: say::guess(outdoor),
            ink,
            edge: ink.gamma_multiply(EDGE_ALPHA),
        }
    }
}

/// Whether the app guessed `place` (not the owner), and then whether it guessed outdoor.
pub fn guessed(place: &Place) -> Option<bool> {
    let auto = matches!(place.from, Some(PlaceFrom::Mount | PlaceFrom::Position));
    match place.side {
        Placement::Inside if auto => Some(false),
        Placement::Outside if auto => Some(true),
        _ => None,
    }
}

/// The pill saying how sure a position at `level` is: none when Good, the warning colour when
/// Fair, the offline colour when Low.
pub fn confidence(level: ConfidenceLabel) -> Option<Pill<'static>> {
    let p = theme::palette();
    let ink = match level {
        ConfidenceLabel::Good => return None,
        ConfidenceLabel::Fair => p.warning,
        ConfidenceLabel::Low => p.offline,
    };
    Some(Pill {
        words: words::word(level),
        ink,
        edge: ink.gamma_multiply(EDGE_ALPHA),
    })
}

/// Paints `pills` stacked, centred on each other, in the first free place next to `marker`.
/// Gives back the box of the last pill, `None` when there was no free place.
pub fn paint(
    painter: &egui::Painter,
    labels: &mut Labels,
    marker: Rect,
    pills: &[Pill],
) -> Option<Rect> {
    let laid: Vec<_> = pills
        .iter()
        .map(|p| (pill::galley(painter, p.words, p.ink), p.edge))
        .collect();
    let width = laid
        .iter()
        .map(|(g, _)| pill::size(g).x)
        .fold(0.0, f32::max);
    let n = laid.len() as f32;
    let height = n * pill::H + (n - 1.0).max(0.0) * STACK_PX;
    let block = labels.around(marker, Vec2::new(width, height))?;
    let mut top = block.top();
    let mut last = None;
    for (galley, edge) in laid {
        let centre = Pos2::new(block.center().x, top + pill::H * 0.5);
        let rect = Rect::from_center_size(centre, pill::size(&galley));
        pill::paint(painter, rect, galley, edge);
        top += pill::H + STACK_PX;
        last = Some(rect);
    }
    last
}

/// The ground behind an area's name.
pub fn area_ground() -> Color32 {
    theme::palette().bg_app.gamma_multiply(GROUND_ALPHA)
}

/// Paints the name of an area, small and faint, in the first free place at its `outline`.
pub fn area(painter: &egui::Painter, labels: &mut Labels, outline: Rect, name: &str) {
    let ink = theme::palette().text_faint;
    let galley = painter.layout_no_wrap(name.to_owned(), theme::font(text::CAPTION), ink);
    // Room on every side, so a name never sits tight against a mark or a pill.
    let pad = Vec2::splat(space::XS);
    if let Some(at) = labels.at_outline(outline, galley.size() + 2.0 * pad) {
        painter.rect_filled(at, radius::MD, area_ground());
        painter.galley(at.min + pad, galley, ink);
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::{pos2, vec2};

    use super::*;

    fn labels() -> Labels {
        Labels::inside(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0)))
    }

    fn marker() -> Rect {
        Rect::from_center_size(pos2(100.0, 100.0), vec2(24.0, 24.0))
    }

    #[test]
    fn blocks_at_one_marker_do_not_overlap_and_the_first_sits_under_it() {
        let mut labels = labels();
        let size = vec2(20.0, 20.0);
        let placed: Vec<Rect> = (0..8)
            .filter_map(|_| labels.around(marker(), size))
            .collect();
        assert_eq!(placed.len(), 8);
        for (i, a) in placed.iter().enumerate() {
            assert!(!a.intersects(marker()), "{a:?} covers the marker");
            for b in &placed[i + 1..] {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
        assert!(placed[0].top() > marker().bottom());
        assert_eq!(placed[0].center().x, marker().center().x);
    }

    #[test]
    fn a_block_with_no_free_place_is_left_out() {
        let mut labels = labels();
        let size = vec2(20.0, 20.0);
        let placed = (0..10)
            .filter(|_| labels.around(marker(), size).is_some())
            .count();
        assert_eq!(placed, 8);
    }

    #[test]
    fn a_block_is_never_cut_off_by_the_edge_of_the_canvas() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        for corner in [canvas.left_top(), canvas.right_bottom()] {
            let marker = Rect::from_center_size(corner, vec2(24.0, 24.0));
            let placed = labels().around(marker, vec2(60.0, 24.0));
            let placed = placed.expect("a free place");
            assert!(canvas.contains_rect(placed), "{placed:?} is cut off");
        }
    }

    #[test]
    fn a_long_block_slides_along_the_edge_instead_of_vanishing() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let marker = Rect::from_center_size(pos2(60.0, 100.0), vec2(24.0, 24.0));
        let placed = labels().around(marker, vec2(190.0, 24.0));
        let placed = placed.expect("a free place");
        assert!(canvas.contains_rect(placed), "{placed:?} is cut off");
        assert!(!placed.intersects(marker), "{placed:?} covers the marker");
    }

    #[test]
    fn a_marker_off_the_canvas_has_no_block() {
        let marker = Rect::from_center_size(pos2(-60.0, 100.0), vec2(24.0, 24.0));
        assert!(labels().around(marker, vec2(20.0, 20.0)).is_none());
    }

    #[test]
    fn a_block_moves_off_another_marker() {
        let mut labels = labels();
        let below = Rect::from_center_size(pos2(100.0, 131.0), vec2(24.0, 24.0));
        labels.reserve(below);
        let placed = labels.around(marker(), vec2(20.0, 20.0));
        let placed = placed.expect("a free place");
        assert!(!placed.intersects(below), "{placed:?} covers {below:?}");
    }

    #[test]
    fn an_area_name_sits_above_its_top_left_corner_until_a_mark_is_there() {
        let outline = Rect::from_min_size(pos2(60.0, 60.0), vec2(80.0, 80.0));
        let size = vec2(40.0, 20.0);
        let mut labels = labels();
        let above = labels.at_outline(outline, size).expect("a free place");
        assert!(above.bottom() <= outline.top() && above.left() < outline.center().x);
        let mut labels = self::labels();
        labels.reserve(Rect::from_min_size(pos2(60.0, 34.0), vec2(24.0, 24.0)));
        let inside = labels.at_outline(outline, size).expect("a free place");
        assert!(outline.contains_rect(inside), "{inside:?} left the area");
    }

    #[test]
    fn an_area_name_stays_on_the_canvas_and_goes_when_its_area_is_off_it() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let size = vec2(40.0, 20.0);
        let bigger = canvas.expand(500.0);
        let placed = labels().at_outline(bigger, size).expect("a free place");
        assert!(canvas.contains_rect(placed), "{placed:?} is cut off");
        let off = canvas.translate(vec2(300.0, 0.0));
        assert!(labels().at_outline(off, size).is_none());
    }

    #[test]
    fn an_area_name_with_no_free_place_is_left_out() {
        let mut labels = labels();
        labels.reserve(labels.canvas);
        let outline = Rect::from_min_size(pos2(60.0, 60.0), vec2(80.0, 80.0));
        assert!(labels.at_outline(outline, vec2(40.0, 20.0)).is_none());
    }

    #[test]
    fn only_a_position_that_is_not_sure_gets_a_confidence_pill() {
        assert!(confidence(ConfidenceLabel::Good).is_none());
        let fair = confidence(ConfidenceLabel::Fair).map(|p| p.words);
        assert_eq!(fair, Some(words::word(ConfidenceLabel::Fair)));
        assert!(confidence(ConfidenceLabel::Low).is_some());
    }
}

//! Zoom for the playback timeline (audit UX-38).
//!
//! The strip shows one day. Zoomed in, it shows a window of that day: the track the mapping
//! functions use stays "one day wide", only wider than the strip and shifted so the window
//! lands on it (see [`Zoom::virtual_track`]). So `time_at_x`, `band_rect`, `marker_rect` and the
//! drag maths all work unchanged.
//!
//! The mouse wheel and a pinch zoom around the pointer, Shift+wheel or a sideways scroll pans,
//! and `+`, `-` and `0` do the same from the keyboard while the strip has focus.

use eframe::egui::{self, Pos2, Rect, Sense, Stroke};

use super::CHIP_H;
use crate::i18n::{self, Key};
use crate::ui::theme::{self, radius, space, text};

/// The most the strip zooms in: a window of 10 minutes.
pub const MAX_SCALE: f32 = 144.0;
/// The least room a ruler label gets, so labels never touch.
pub const RULER_LABEL_W: f32 = 44.0;
/// Minutes between two ruler labels, smallest first.
const STEPS_MIN: [u32; 13] = [1, 2, 5, 10, 15, 30, 60, 120, 180, 240, 360, 480, 720];
const DAY_MIN: u32 = 24 * 60;
/// Points of wheel travel per e-fold of zoom, the same speed egui uses for Ctrl+wheel.
const WHEEL_POINTS: f32 = 200.0;
/// How much one `+` or `-` key press zooms.
const KEY_FACTOR: f32 = 2.0;

/// Which part of the day the strip shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// 1 shows the whole day; 2 shows half of it, and so on.
    scale: f32,
    /// The day fraction at the strip's left edge.
    left: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            scale: 1.0,
            left: 0.0,
        }
    }
}

impl Zoom {
    pub fn is_zoomed(self) -> bool {
        self.scale > 1.0
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Zooms by `factor`, keeping the instant under `anchor` (a fraction of the strip's width,
    /// 0 at its left edge) where it is.
    pub fn zoom_at(&mut self, anchor: f32, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor = anchor.clamp(0.0, 1.0);
        let instant = self.left + anchor / self.scale;
        self.scale = (self.scale * factor).clamp(1.0, MAX_SCALE);
        self.left = instant - anchor / self.scale;
        self.clamp_left();
    }

    /// Moves the window by `dx`, a fraction of the strip's width.
    pub fn pan(&mut self, dx: f32) {
        if dx.is_finite() {
            self.left += dx / self.scale;
            self.clamp_left();
        }
    }

    fn clamp_left(&mut self) {
        self.left = self.left.clamp(0.0, 1.0 - 1.0 / self.scale);
    }

    /// The span of the day in view, as day fractions.
    #[cfg(test)]
    pub fn visible(self) -> (f32, f32) {
        (self.left, self.left + 1.0 / self.scale)
    }

    /// The 24-hour track laid out for the strip `view`: as wide as the whole day is at this
    /// zoom, placed so the window lands on `view`.
    pub fn virtual_track(self, view: Rect) -> Rect {
        let width = view.width() * self.scale;
        let left = view.left() - self.left * width;
        Rect::from_min_size(
            Pos2::new(left, view.top()),
            egui::vec2(width, view.height()),
        )
    }
}

/// Minutes between two ruler labels on a day `width` points wide.
pub fn ruler_step_mins(width: f32) -> u32 {
    STEPS_MIN
        .into_iter()
        .find(|&step| width * step as f32 / DAY_MIN as f32 >= RULER_LABEL_W)
        .unwrap_or(DAY_MIN)
}

/// The minutes of the day that get a ruler label on a day `width` points wide, for the part of
/// the day in `visible`. The first is the one at or just before the window's left edge.
pub fn tick_minutes(width: f32, visible: (f32, f32)) -> impl Iterator<Item = u32> {
    let step = ruler_step_mins(width);
    let first = (visible.0 * DAY_MIN as f32 / step as f32).floor().max(0.0) as u32 * step;
    let last = visible.1 * DAY_MIN as f32;
    (first..DAY_MIN)
        .step_by(step as usize)
        .take_while(move |&m| m as f32 <= last)
}

/// The zoom kept for this strip. A new day or camera starts on the whole day.
fn memory_id(strip: egui::Id, key: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    strip.with(("zoom", key))
}

pub fn load(
    ctx: &egui::Context,
    strip: egui::Id,
    key: impl std::hash::Hash + std::fmt::Debug,
) -> Zoom {
    ctx.data(|d| d.get_temp(memory_id(strip, key)))
        .unwrap_or_default()
}

pub fn store(
    ctx: &egui::Context,
    strip: egui::Id,
    key: impl std::hash::Hash + std::fmt::Debug,
    zoom: Zoom,
) {
    ctx.data_mut(|d| d.insert_temp(memory_id(strip, key), zoom));
}

/// Applies the wheel, a pinch and the keys to `zoom`; true when it changed.
pub fn apply_input(ui: &egui::Ui, resp: &egui::Response, zoom: &mut Zoom) -> bool {
    let before = *zoom;
    let view = resp.rect;
    if resp.hovered() {
        let (scroll, pinch, shift) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.shift));
        let anchor = resp
            .hover_pos()
            .map_or(0.5, |p| (p.x - view.left()) / view.width().max(1.0));
        let wheel = if shift { 0.0 } else { scroll.y };
        zoom.zoom_at(anchor, pinch * (wheel / WHEEL_POINTS).exp());
        let sideways = if shift { scroll.x + scroll.y } else { scroll.x };
        zoom.pan(-sideways / view.width().max(1.0));
    }
    if resp.has_focus() {
        let pressed = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        if pressed(egui::Key::Plus) || pressed(egui::Key::Equals) {
            zoom.zoom_at(0.5, KEY_FACTOR);
        }
        if pressed(egui::Key::Minus) {
            zoom.zoom_at(0.5, 1.0 / KEY_FACTOR);
        }
        if pressed(egui::Key::Num0) {
            zoom.reset();
        }
    }
    *zoom != before
}

/// The "Whole day" chip shown while zoomed in; true when clicked.
pub fn whole_day_chip(ui: &mut egui::Ui) -> bool {
    let p = theme::palette();
    let label = i18n::t(Key::PlaybackZoomReset);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), p.text);
    let size = egui::vec2((2.0 * space::SM + galley.size().x).ceil(), CHIP_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if ui.is_rect_visible(rect) {
        let bg = if resp.hovered() {
            p.bg_active
        } else {
            p.bg_hover
        };
        let r = egui::CornerRadius::same(radius::PILL);
        ui.painter().rect_filled(rect, r, bg);
        ui.painter().rect_stroke(
            rect,
            r,
            Stroke::new(1.0, p.border_strong),
            egui::StrokeKind::Inside,
        );
        let at = Pos2::new(
            rect.center().x - galley.size().x / 2.0,
            rect.center().y - galley.size().y / 2.0,
        );
        ui.painter().galley(at, galley, p.text);
    }
    theme::paint_focus_ring(ui, &resp, radius::PILL);
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::playback::{DAY_SECS, time_at_x};

    fn view() -> Rect {
        Rect::from_min_size(Pos2::new(100.0, 10.0), egui::vec2(1000.0, 56.0))
    }

    /// The day fraction under `anchor` (a fraction of the strip).
    fn instant_at(zoom: Zoom, anchor: f32) -> f32 {
        zoom.visible().0 + anchor / zoom.scale
    }

    #[test]
    fn the_whole_day_is_the_default_and_fills_the_strip() {
        let z = Zoom::default();
        assert!(!z.is_zoomed());
        assert_eq!(z.virtual_track(view()), view());
        assert_eq!(z.visible(), (0.0, 1.0));
    }

    #[test]
    fn zooming_keeps_the_instant_under_the_pointer() {
        for anchor in [0.0, 0.3, 0.5, 1.0] {
            let mut z = Zoom::default();
            z.zoom_at(0.5, 4.0);
            let before = instant_at(z, anchor);
            z.zoom_at(anchor, 1.7);
            assert!(
                (instant_at(z, anchor) - before).abs() < 1e-5,
                "anchor {anchor}"
            );
            assert!(z.is_zoomed());
        }
    }

    #[test]
    fn zoom_stops_at_the_whole_day_and_at_ten_minutes() {
        let mut z = Zoom::default();
        z.zoom_at(0.5, 0.1);
        assert_eq!(z, Zoom::default());
        z.zoom_at(0.5, 1000.0);
        assert_eq!(z.scale, MAX_SCALE);
        let (from, to) = z.visible();
        assert!(((to - from) * 1440.0 - 10.0).abs() < 1e-3);
        z.zoom_at(0.5, 1e-6);
        assert_eq!(z, Zoom::default());
    }

    #[test]
    fn nonsense_factors_change_nothing() {
        let mut z = Zoom::default();
        z.zoom_at(0.5, 3.0);
        let kept = z;
        for f in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            z.zoom_at(0.5, f);
            assert_eq!(z, kept);
        }
        z.pan(f32::NAN);
        assert_eq!(z, kept);
    }

    #[test]
    fn the_window_never_leaves_the_day() {
        let mut z = Zoom::default();
        z.zoom_at(1.0, 8.0);
        let (from, to) = z.visible();
        assert!(from >= 0.0 && (to - 1.0).abs() < 1e-6);
        z.pan(-100.0);
        assert_eq!(z.visible().0, 0.0);
        z.pan(100.0);
        assert!((z.visible().1 - 1.0).abs() < 1e-6);
        // Zooming out at the right end slides the window back inside.
        z.zoom_at(1.0, 0.5);
        assert!(z.visible().1 <= 1.0 + 1e-6);
    }

    #[test]
    fn panning_moves_by_a_fraction_of_the_strip() {
        let mut z = Zoom::default();
        z.zoom_at(0.0, 4.0);
        z.pan(1.0);
        // One strip width is a quarter of the day at 4x.
        assert!((z.visible().0 - 0.25).abs() < 1e-6);
    }

    #[test]
    fn the_virtual_track_puts_the_window_on_the_strip() {
        let mut z = Zoom::default();
        z.zoom_at(0.0, 4.0);
        z.pan(2.0);
        let track = z.virtual_track(view());
        assert_eq!(track.width(), 4000.0);
        assert_eq!(
            (track.top(), track.height()),
            (view().top(), view().height())
        );
        // The strip's left edge shows the window's left edge, its right edge the right one.
        let (from, to) = z.visible();
        let day = 1_000_000;
        let at = |x| (time_at_x(track, day, x) - day) as f64 / DAY_SECS as f64;
        assert!((at(view().left()) - f64::from(from)).abs() < 1e-4);
        assert!((at(view().right()) - f64::from(to)).abs() < 1e-4);
    }

    #[test]
    fn ruler_labels_keep_their_room_at_every_width() {
        assert_eq!(ruler_step_mins(3840.0), 30);
        assert_eq!(ruler_step_mins(1280.0), 60);
        assert_eq!(ruler_step_mins(400.0), 180);
        assert_eq!(ruler_step_mins(200.0), 360);
        assert_eq!(ruler_step_mins(10.0), DAY_MIN);
        for w in [200.0, 400.0, 640.0, 1280.0, 3840.0, 1000.0 * MAX_SCALE] {
            let step = ruler_step_mins(w);
            assert!(w * step as f32 / DAY_MIN as f32 >= RULER_LABEL_W || step == DAY_MIN);
        }
        // Fully zoomed in, labels are minutes apart.
        assert!(ruler_step_mins(1000.0 * MAX_SCALE) <= 2);
    }

    #[test]
    fn the_whole_day_has_a_label_every_hour() {
        let marks: Vec<u32> = tick_minutes(1280.0, (0.0, 1.0)).collect();
        assert_eq!(marks.len(), 24);
        assert_eq!((marks[0], marks[23]), (0, 1380));
    }

    #[test]
    fn a_zoomed_window_labels_only_what_is_in_it() {
        let mut z = Zoom::default();
        z.zoom_at(0.0, 24.0);
        z.pan(12.0);
        let (from, to) = z.visible();
        let marks: Vec<u32> = tick_minutes(1000.0 * 24.0, z.visible()).collect();
        assert!(!marks.is_empty());
        let step = ruler_step_mins(24_000.0);
        assert!(step < 60);
        // Every label is in the window, but the first may sit just left of it.
        let lo = from * 1440.0 - step as f32;
        let hi = to * 1440.0;
        assert!(marks.iter().all(|&m| m as f32 >= lo && m as f32 <= hi));
        assert!(marks.windows(2).all(|w| w[1] - w[0] == step));
    }

    /// Runs one frame of a strip at `view()` with `events`; returns the zoom afterwards.
    fn frame(zoom: &mut Zoom, events: Vec<egui::Event>, focus: bool) -> bool {
        thread_local! {
            static CTX: egui::Context = egui::Context::default();
        }
        CTX.with(|ctx| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1200.0, 200.0))),
                events,
                ..Default::default()
            };
            let mut changed = false;
            let mut out = ctx.run_ui(raw, |ui| {
                let resp = ui.allocate_rect(view(), Sense::click_and_drag());
                if focus {
                    resp.request_focus();
                }
                changed = apply_input(ui, &resp, zoom);
            });
            out.textures_delta.clear();
            changed
        })
    }

    fn wheel(delta: egui::Vec2, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            delta,
            modifiers,
        }
    }

    fn pointer_on_strip() -> egui::Event {
        egui::Event::PointerMoved(view().center())
    }

    #[test]
    fn the_wheel_over_the_strip_zooms_in_and_out() {
        let mut z = Zoom::default();
        frame(&mut z, vec![pointer_on_strip()], false);
        let moved = frame(
            &mut z,
            vec![wheel(egui::vec2(0.0, 100.0), egui::Modifiers::NONE)],
            false,
        );
        assert!(moved && z.is_zoomed());
        let zoomed = z.scale;
        frame(
            &mut z,
            vec![wheel(egui::vec2(0.0, -100.0), egui::Modifiers::NONE)],
            false,
        );
        assert!(z.scale < zoomed);
    }

    #[test]
    fn the_wheel_away_from_the_strip_does_nothing() {
        let mut z = Zoom::default();
        frame(
            &mut z,
            vec![egui::Event::PointerMoved(Pos2::new(5.0, 150.0))],
            false,
        );
        let moved = frame(
            &mut z,
            vec![wheel(egui::vec2(0.0, 100.0), egui::Modifiers::NONE)],
            false,
        );
        assert!(!moved);
    }

    #[test]
    fn shift_wheel_pans_when_zoomed() {
        let mut z = Zoom::default();
        z.zoom_at(0.0, 4.0);
        frame(&mut z, vec![pointer_on_strip()], false);
        let shift = egui::Modifiers::SHIFT;
        frame(&mut z, vec![wheel(egui::vec2(0.0, -100.0), shift)], false);
        assert_eq!(z.scale, 4.0);
        assert!(z.visible().0 > 0.0);
    }

    #[test]
    fn the_keys_zoom_and_reset_when_the_strip_has_focus() {
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let mut z = Zoom::default();
        frame(&mut z, vec![], true);
        frame(&mut z, vec![key(egui::Key::Plus)], true);
        assert_eq!(z.scale, KEY_FACTOR);
        frame(&mut z, vec![key(egui::Key::Minus)], true);
        assert_eq!(z, Zoom::default());
        frame(&mut z, vec![key(egui::Key::Equals)], true);
        frame(&mut z, vec![key(egui::Key::Num0)], true);
        assert_eq!(z, Zoom::default());
    }

    #[test]
    fn the_zoom_is_kept_per_strip_and_key() {
        let ctx = egui::Context::default();
        let strip = egui::Id::unique("strip");
        let mut z = Zoom::default();
        z.zoom_at(0.5, 3.0);
        store(&ctx, strip, ("cam", 1_i64), z);
        assert_eq!(load(&ctx, strip, ("cam", 1_i64)), z);
        assert_eq!(load(&ctx, strip, ("cam", 2_i64)), Zoom::default());
    }
}

//! App-side digital zoom, pan, and video-coordinate mapping for live tiles.
//!
//! Pure render-side UV transform: no bridge calls, aspect-ratio preserving, works in both
//! grid tiles and fullscreen. Tap-to-point maps screen clicks through the active zoom crop
//! back to normalized full-frame coordinates in `0.0..=1.0`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use camdeck_core::frame::CropRect;
use camdeck_core::ids::DeviceId;
use eframe::egui::{self, Pos2, Rect, Vec2};

use crate::i18n;

/// Minimum digital zoom factor (unzoomed full frame).
pub const MIN_ZOOM: f32 = 1.0;
/// Maximum digital zoom factor.
pub const MAX_ZOOM: f32 = 8.0;
const CROP_DEBOUNCE: Duration = Duration::from_millis(150);
const CROP_ENABLE_ZOOM: f32 = 1.25;
const CROP_DISABLE_ZOOM: f32 = 1.20;
/// Extra source decoded on each side of the view, as a share of the view, so a short pan
/// stays inside the decoded crop.
const CROP_MARGIN: f32 = 0.1;
/// How far the view's size may drift from the decoded crop's before the crop follows.
const CROP_RESIZE: f32 = 0.05;

/// `w`×`h` fitted inside `rect`, centred, keeping the aspect ratio.
pub fn fit(rect: Rect, w: u32, h: u32) -> Rect {
    if w == 0 || h == 0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let scale = (rect.width() / w as f32).min(rect.height() / h as f32);
    Rect::from_center_size(rect.center(), egui::vec2(w as f32, h as f32) * scale)
}

/// Small epsilon above [`MIN_ZOOM`] treated as zoomed.
const ZOOM_EPS: f32 = 1e-3;

/// Per-tile digital zoom and pan state in normalized video coordinates (`0.0..=1.0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileZoom {
    /// Zoom multiplier in `MIN_ZOOM..=MAX_ZOOM`.
    pub scale: f32,
    /// Centre of the visible crop in normalized video coordinates (`0.5, 0.5` when centred).
    pub center: Vec2,
}

impl Default for TileZoom {
    fn default() -> Self {
        Self {
            scale: MIN_ZOOM,
            center: Vec2::splat(0.5),
        }
    }
}

impl TileZoom {
    /// Whether this tile is digitally zoomed in past 1×.
    pub fn is_zoomed(self) -> bool {
        self.scale > MIN_ZOOM + ZOOM_EPS
    }

    /// Resets back to full-frame 1× centred view.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Clamps `scale` and `center` so the crop never leaves `0.0..=1.0`.
    pub fn clamp(&mut self) {
        if !self.scale.is_finite() {
            self.scale = MIN_ZOOM;
        }
        self.scale = self.scale.clamp(MIN_ZOOM, MAX_ZOOM);
        if !self.is_zoomed() {
            self.reset();
            return;
        }
        let half = 0.5 / self.scale;
        let cx = if self.center.x.is_finite() {
            self.center.x
        } else {
            0.5
        };
        let cy = if self.center.y.is_finite() {
            self.center.y
        } else {
            0.5
        };
        self.center = egui::vec2(cx.clamp(half, 1.0 - half), cy.clamp(half, 1.0 - half));
    }

    /// The texture UV rectangle to pass to `Painter::image`.
    pub fn uv_rect(self) -> Rect {
        let mut z = self;
        z.clamp();
        let half = 0.5 / z.scale;
        Rect::from_min_max(
            egui::pos2(
                (z.center.x - half).clamp(0.0, 1.0),
                (z.center.y - half).clamp(0.0, 1.0),
            ),
            egui::pos2(
                (z.center.x + half).clamp(0.0, 1.0),
                (z.center.y + half).clamp(0.0, 1.0),
            ),
        )
    }

    /// Applies a multiplicative zoom `factor`, keeping the video point under `cursor` fixed
    /// (or the centre of the frame when `cursor` is `None` or outside `video_rect`).
    pub fn zoom_at(&mut self, factor: f32, cursor: Option<Pos2>, video_rect: Rect) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (fx, fy) = match cursor {
            Some(pos)
                if video_rect.width() > 0.0
                    && video_rect.height() > 0.0
                    && video_rect.contains(pos) =>
            {
                (
                    ((pos.x - video_rect.min.x) / video_rect.width()).clamp(0.0, 1.0),
                    ((pos.y - video_rect.min.y) / video_rect.height()).clamp(0.0, 1.0),
                )
            }
            _ => (0.5, 0.5),
        };
        let uv = self.uv_rect();
        let anchor_u = uv.min.x + fx * uv.width();
        let anchor_v = uv.min.y + fy * uv.height();
        let next_scale = (self.scale * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if next_scale <= MIN_ZOOM + ZOOM_EPS {
            self.reset();
            return;
        }
        self.scale = next_scale;
        self.center = egui::vec2(
            anchor_u + (0.5 - fx) / next_scale,
            anchor_v + (0.5 - fy) / next_scale,
        );
        self.clamp();
    }

    /// Pans the zoomed viewport by a pointer drag delta in screen points.
    pub fn pan_by(&mut self, screen_delta: Vec2, video_rect: Rect) {
        if !self.is_zoomed() || video_rect.width() <= 0.0 || video_rect.height() <= 0.0 {
            return;
        }
        let uv = self.uv_rect();
        self.center.x -= (screen_delta.x / video_rect.width()) * uv.width();
        self.center.y -= (screen_delta.y / video_rect.height()) * uv.height();
        self.clamp();
    }

    /// Compact indicator text (for example `"2.5×"`).
    pub fn label(self) -> String {
        format!(
            "{}\u{00D7}",
            i18n::number(f64::from(self.scale.clamp(MIN_ZOOM, MAX_ZOOM)), 1)
        )
    }
}

/// Maps a full-source viewport into the UV space of a frame decoded from `crop`.
pub fn texture_uv(view: Rect, crop: CropRect) -> Rect {
    let (left, top, right, bottom) = crop.edges();
    let size = egui::vec2(
        (right - left).max(f32::EPSILON),
        (bottom - top).max(f32::EPSILON),
    );
    let min = egui::pos2((view.min.x - left) / size.x, (view.min.y - top) / size.y);
    let max = egui::pos2((view.max.x - left) / size.x, (view.max.y - top) / size.y);
    Rect::from_min_max(
        egui::pos2(min.x.clamp(0.0, 1.0), min.y.clamp(0.0, 1.0)),
        egui::pos2(max.x.clamp(0.0, 1.0), max.y.clamp(0.0, 1.0)),
    )
}

/// Where a frame decoded from `crop` paints for the full-source `view` inside the fitted
/// `video` rect: the screen part it covers and the texture UV for it. While the decoder
/// catches up with a pan the crop shows only part of the view; that part stays in its place
/// instead of stretching over the picture. `None` when the crop shows nothing of the view.
pub fn paint_mapping(view: Rect, crop: CropRect, video: Rect) -> Option<(Rect, Rect)> {
    let (left, top, right, bottom) = crop.edges();
    let shown = view.intersect(Rect::from_min_max(
        egui::pos2(left, top),
        egui::pos2(right, bottom),
    ));
    if !(shown.width() > 0.0 && shown.height() > 0.0 && view.width() > 0.0 && view.height() > 0.0) {
        return None;
    }
    let to_screen = |p: Pos2| video.min + (p - view.min) / view.size() * video.size();
    Some((
        Rect::from_min_max(to_screen(shown.min), to_screen(shown.max)),
        texture_uv(shown, crop),
    ))
}

/// The crop to decode for the full-source `view`: the view with [`CROP_MARGIN`] on each
/// side, slid back inside the picture at the edges so it keeps the view's aspect.
pub fn crop_for(view: Rect) -> CropRect {
    let axis = |lo: f32, hi: f32| {
        let size = ((hi - lo) * (1.0 + 2.0 * CROP_MARGIN)).min(1.0);
        let start = (lo - (size - (hi - lo)) / 2.0).clamp(0.0, 1.0 - size);
        (start, start + size)
    };
    let (left, right) = axis(view.min.x, view.max.x);
    let (top, bottom) = axis(view.min.y, view.max.y);
    CropRect::from_edges(left, top, right, bottom)
}

/// `crop` still serves `view`: it holds all of it and its size is within [`CROP_RESIZE`] of
/// the crop `want` the view asks for now.
fn serves(crop: CropRect, view: Rect, want: CropRect) -> bool {
    const EPS: f32 = 1e-4;
    let (l, t, r, b) = crop.edges();
    let (wl, wt, wr, wb) = want.edges();
    let inside = view.min.x >= l - EPS
        && view.min.y >= t - EPS
        && view.max.x <= r + EPS
        && view.max.y <= b + EPS;
    let close = |have: f32, want: f32| (have / want.max(f32::EPSILON) - 1.0).abs() <= CROP_RESIZE;
    inside && close(r - l, wr - wl) && close(b - t, wb - wt)
}

/// Debounces decoder crop updates while the user pans or zooms.
#[derive(Clone, Debug)]
pub struct CropDebouncer {
    requested: CropRect,
    applied: CropRect,
    changed_at: Option<Instant>,
}

impl Default for CropDebouncer {
    fn default() -> Self {
        Self {
            requested: CropRect::FULL,
            applied: CropRect::FULL,
            changed_at: None,
        }
    }
}

impl CropDebouncer {
    /// Returns a crop to send to the decoder when it is time to update.
    pub fn update(
        &mut self,
        zoom: TileZoom,
        detection_enabled: bool,
        now: Instant,
    ) -> Option<CropRect> {
        let eligible = !detection_enabled
            && if self.applied.is_full() {
                zoom.scale > CROP_ENABLE_ZOOM
            } else {
                zoom.scale > CROP_DISABLE_ZOOM
            };
        let view = zoom.uv_rect();
        let next = if eligible {
            crop_for(view)
        } else {
            CropRect::FULL
        };

        if next.is_full() {
            self.requested = CropRect::FULL;
            self.changed_at = None;
            if !self.applied.is_full() {
                self.applied = CropRect::FULL;
                return Some(CropRect::FULL);
            }
            return None;
        }
        if !self.applied.is_full() && serves(self.applied, view, next) {
            // A small pan or zoom inside the decoded margin: keep the decoder as it is.
            self.requested = self.applied;
            self.changed_at = None;
            return None;
        }
        if next != self.requested {
            self.requested = next;
            self.changed_at = Some(now);
        }
        if self.applied != self.requested
            && self
                .changed_at
                .is_some_and(|at| now.duration_since(at) >= CROP_DEBOUNCE)
        {
            self.applied = self.requested;
            self.changed_at = None;
            Some(self.applied)
        } else {
            None
        }
    }
}

impl CropDebouncer {
    /// A crop change waits for the debounce: ask for a repaint so it lands without input.
    pub fn pending(&self) -> bool {
        self.changed_at.is_some()
    }
}

/// What one tile asks its decoder for: the debounced crop and whether to scale it sharp.
#[derive(Clone, Debug)]
pub struct DecodeCrop {
    debounce: CropDebouncer,
    crop: CropRect,
    sent: (CropRect, bool),
    /// The tile is past the sharpening threshold: see [`DecodeCrop::past_threshold`].
    past: bool,
}

impl Default for DecodeCrop {
    fn default() -> Self {
        Self {
            debounce: CropDebouncer::default(),
            crop: CropRect::FULL,
            // The decoder starts full-frame and bilinear: nothing to send for an unzoomed tile.
            sent: (CropRect::FULL, false),
            past: false,
        }
    }
}

impl DecodeCrop {
    /// The `(crop, sharp)` to send to the decoder when it changed. `crop_ok` is false while
    /// local detection needs the full frame or Sharper zoom is off; `focused` marks the one
    /// zoomed tile that may use the costlier filter.
    pub fn update(
        &mut self,
        zoom: TileZoom,
        crop_ok: bool,
        focused: bool,
        now: Instant,
    ) -> Option<(CropRect, bool)> {
        if let Some(c) = self.debounce.update(zoom, !crop_ok, now) {
            self.crop = c;
        }
        let next = (self.crop, focused && !self.crop.is_full());
        (next != self.sent).then(|| {
            self.sent = next;
            next
        })
    }

    /// Whether the "Sharp" chip shows: on above 1.25x and off again below 1.20x, the same
    /// steps the crop-aware decode uses, so the chip does not flicker at the edge and does not
    /// claim a sharper picture at a zoom barely past 1x (and matches the mobile chip).
    pub fn past_threshold(&mut self, zoom: TileZoom) -> bool {
        self.past = sharp_zone(self.past, zoom.scale);
        self.past
    }

    /// See [`CropDebouncer::pending`].
    pub fn pending(&self) -> bool {
        self.debounce.pending()
    }

    /// Back to the full frame at once, without the debounce: the background paths call this
    /// while the window is hidden so local detection gets whole frames. Returns the message
    /// to send when the decoder still has a crop; the next `update` crops again from scratch.
    pub fn full_frame(&mut self) -> Option<(CropRect, bool)> {
        let was = std::mem::take(self).sent;
        (was != self.sent).then_some(self.sent)
    }
}

/// The 1.25x on / 1.20x off step for a tile that `was` past it.
fn sharp_zone(was: bool, scale: f32) -> bool {
    if was {
        scale > CROP_DISABLE_ZOOM
    } else {
        scale > CROP_ENABLE_ZOOM
    }
}

/// Converts a vertical mouse-wheel delta (in points) into a smooth zoom factor.
pub fn scroll_factor(scroll_y: f32) -> f32 {
    if !scroll_y.is_finite() || scroll_y == 0.0 {
        return 1.0;
    }
    (scroll_y * 0.003).exp().clamp(0.5, 2.0)
}

/// Maps a screen position inside the fitted (letterboxed/pillarboxed) `video_rect` through
/// the active digital `zoom` crop to normalized full-frame coordinates `(x, y)` in `0.0..=1.0`.
///
/// Returns `None` when `pos` lies outside `video_rect` (such as on letterbox/pillarbox bars)
/// or when `video_rect` has zero area.
pub fn screen_to_video(pos: Pos2, video_rect: Rect, zoom: TileZoom) -> Option<(f32, f32)> {
    if video_rect.width() <= 0.0
        || video_rect.height() <= 0.0
        || !pos.x.is_finite()
        || !pos.y.is_finite()
        || !video_rect.contains(pos)
    {
        return None;
    }
    let fx = ((pos.x - video_rect.min.x) / video_rect.width()).clamp(0.0, 1.0);
    let fy = ((pos.y - video_rect.min.y) / video_rect.height()).clamp(0.0, 1.0);
    let uv = zoom.uv_rect();
    let vx = (uv.min.x + fx * uv.width()).clamp(0.0, 1.0);
    let vy = (uv.min.y + fy * uv.height()).clamp(0.0, 1.0);
    Some((vx, vy))
}

/// Inverse of [`screen_to_video`]: maps normalized full-frame coordinates `(x, y)` to a
/// screen position inside `video_rect`, or `None` if that point is outside the zoomed view.
pub fn video_to_screen(x: f32, y: f32, video_rect: Rect, zoom: TileZoom) -> Option<Pos2> {
    if video_rect.width() <= 0.0 || video_rect.height() <= 0.0 || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let uv = zoom.uv_rect();
    let eps = 1e-4;
    if x < uv.min.x - eps || x > uv.max.x + eps || y < uv.min.y - eps || y > uv.max.y + eps {
        return None;
    }
    let fx = ((x - uv.min.x) / uv.width()).clamp(0.0, 1.0);
    let fy = ((y - uv.min.y) / uv.height()).clamp(0.0, 1.0);
    Some(egui::pos2(
        video_rect.min.x + fx * video_rect.width(),
        video_rect.min.y + fy * video_rect.height(),
    ))
}

/// Per-device digital zoom table kept in [`super::grid::GridMemory`].
#[derive(Clone, Debug, Default)]
pub struct ZoomState {
    tiles: HashMap<DeviceId, TileZoom>,
}

impl ZoomState {
    pub fn get(&self, id: &DeviceId) -> TileZoom {
        self.tiles.get(id).copied().unwrap_or_default()
    }

    pub fn get_mut(&mut self, id: &DeviceId) -> &mut TileZoom {
        self.tiles.entry(id.clone()).or_default()
    }

    pub fn reset(&mut self, id: &DeviceId) {
        self.tiles.remove(id);
    }

    pub fn retain(&mut self, keep: impl Fn(&DeviceId) -> bool) {
        self.tiles.retain(|id, _| keep(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn sharp_chip_threshold_has_hysteresis() {
        let mut d = DecodeCrop::default();
        let z = |scale| TileZoom {
            scale,
            ..TileZoom::default()
        };
        assert!(!d.past_threshold(z(1.1)));
        assert!(!d.past_threshold(z(1.25)));
        assert!(d.past_threshold(z(1.3)));
        // Between the steps it keeps its state.
        assert!(d.past_threshold(z(1.22)));
        assert!(!d.past_threshold(z(1.2)));
        assert!(!d.past_threshold(z(1.22)));
    }

    #[test]
    fn fit_keeps_aspect() {
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let f = fit(r, 1600, 900);
        assert_eq!(f.size(), egui::vec2(400.0, 225.0));
        assert_eq!(f.center(), r.center());
    }

    #[test]
    fn letterbox_click_maps_inside_and_ignores_bars() {
        // 16:9 video inside a 400x400 square tile -> 400x225 centred at y in [87.5, 312.5].
        let tile_rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let vrect = fit(tile_rect, 1920, 1080);
        assert!(approx(vrect.min.y, 87.5));
        assert!(approx(vrect.max.y, 312.5));

        // Top and bottom black bars are ignored.
        assert_eq!(
            screen_to_video(egui::pos2(200.0, 50.0), vrect, TileZoom::default()),
            None
        );
        assert_eq!(
            screen_to_video(egui::pos2(200.0, 350.0), vrect, TileZoom::default()),
            None
        );

        // Centre and corners map to normalized [0, 1].
        let (cx, cy) =
            screen_to_video(egui::pos2(200.0, 200.0), vrect, TileZoom::default()).unwrap();
        assert!(approx(cx, 0.5) && approx(cy, 0.5));
        let (tlx, tly) = screen_to_video(vrect.min, vrect, TileZoom::default()).unwrap();
        assert!(approx(tlx, 0.0) && approx(tly, 0.0));
        let (brx, bry) = screen_to_video(vrect.max, vrect, TileZoom::default()).unwrap();
        assert!(approx(brx, 1.0) && approx(bry, 1.0));
    }

    #[test]
    fn pillarbox_click_maps_inside_and_ignores_side_bars() {
        // 4:3 video inside a 600x300 wide tile -> 400x300 centred at x in [100, 500].
        let tile_rect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(600.0, 300.0));
        let vrect = fit(tile_rect, 800, 600);
        assert!(approx(vrect.min.x, 100.0));
        assert!(approx(vrect.max.x, 500.0));

        // Left and right black bars are ignored.
        assert_eq!(
            screen_to_video(egui::pos2(50.0, 150.0), vrect, TileZoom::default()),
            None
        );
        assert_eq!(
            screen_to_video(egui::pos2(550.0, 150.0), vrect, TileZoom::default()),
            None
        );

        // Quarter across the fitted video rect (x = 200) -> 0.25.
        let (x, y) = screen_to_video(egui::pos2(200.0, 225.0), vrect, TileZoom::default()).unwrap();
        assert!(approx(x, 0.25) && approx(y, 0.75));
    }

    #[test]
    fn zoomed_and_panned_click_maps_through_uv_crop() {
        let vrect = Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(400.0, 200.0));
        let mut z = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.5, 0.5),
        };
        // At 2x centred, visible UV is [0.25, 0.75] x [0.25, 0.75].
        let (x0, y0) = screen_to_video(vrect.min, vrect, z).unwrap();
        assert!(approx(x0, 0.25) && approx(y0, 0.25));
        let (x1, y1) = screen_to_video(vrect.max, vrect, z).unwrap();
        assert!(approx(x1, 0.75) && approx(y1, 0.75));

        // Pan right by 100pt (quarter of 400pt width -> shifts UV left by 0.25 * 0.5 = 0.125).
        z.pan_by(egui::vec2(100.0, -50.0), vrect);
        assert!(approx(z.center.x, 0.375));
        assert!(approx(z.center.y, 0.625));
        let (cx, cy) = screen_to_video(vrect.center(), vrect, z).unwrap();
        assert!(approx(cx, 0.375) && approx(cy, 0.625));

        // Round-trip inverse back to screen centre.
        let back = video_to_screen(cx, cy, vrect, z).unwrap();
        assert!(approx(back.x, vrect.center().x) && approx(back.y, vrect.center().y));
        // A point outside the zoomed UV crop returns None from video_to_screen.
        assert_eq!(video_to_screen(0.99, 0.01, vrect, z), None);
    }

    #[test]
    fn texture_uv_maps_full_frame_view_into_the_stamped_crop() {
        let source_view = Rect::from_min_max(egui::pos2(0.375, 0.375), egui::pos2(0.625, 0.625));
        let crop = CropRect::from_edges(0.25, 0.25, 0.75, 0.75);
        let local = texture_uv(source_view, crop);
        assert!(approx(local.min.x, 0.25) && approx(local.min.y, 0.25));
        assert!(approx(local.max.x, 0.75) && approx(local.max.y, 0.75));
        assert_eq!(
            texture_uv(TileZoom::default().uv_rect(), CropRect::FULL),
            TileZoom::default().uv_rect()
        );
    }

    #[test]
    fn crop_debounce_waits_for_stability_and_detection_disables_crop() {
        let start = Instant::now();
        let mut debounce = CropDebouncer::default();
        let zoom = TileZoom {
            scale: 2.0,
            center: egui::vec2(0.5, 0.5),
        };
        assert_eq!(debounce.update(zoom, false, start), None);
        assert_eq!(
            debounce.update(zoom, false, start + Duration::from_millis(149)),
            None
        );
        assert!(
            debounce
                .update(zoom, false, start + Duration::from_millis(150))
                .is_some()
        );
        assert_eq!(
            debounce.update(zoom, true, start + Duration::from_millis(151)),
            Some(CropRect::FULL)
        );
        assert_eq!(
            debounce.update(zoom, true, start + Duration::from_secs(1)),
            None
        );
    }

    #[test]
    fn the_crop_has_a_margin_and_follows_only_big_moves() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let z = |scale: f32, x: f32| TileZoom {
            scale,
            center: egui::vec2(x, 0.5),
        };
        let mut d = CropDebouncer::default();
        d.update(z(2.0, 0.5), false, start);
        let crop = d.update(z(2.0, 0.5), false, start + ms(150)).unwrap();
        // A 0.5 view plus 10 % of it on each side: 0.6 wide, centred.
        let (l, t, r, b) = crop.edges();
        assert!(approx(l, 0.2) && approx(r, 0.8) && approx(t, 0.2) && approx(b, 0.8));
        // A pan that stays inside the margin keeps the decoder as it is.
        assert_eq!(d.update(z(2.0, 0.54), false, start + ms(200)), None);
        assert_eq!(d.update(z(2.0, 0.54), false, start + ms(400)), None);
        // A pan past it follows once it settles.
        assert_eq!(d.update(z(2.0, 0.6), false, start + ms(500)), None);
        let moved = d.update(z(2.0, 0.6), false, start + ms(650)).unwrap();
        assert!(approx(moved.edges().0, 0.3));
        // Zooming further in past the size tolerance follows as well.
        d.update(z(2.5, 0.6), false, start + ms(700));
        let tighter = d.update(z(2.5, 0.6), false, start + ms(850)).unwrap();
        assert!(approx(tighter.edges().2 - tighter.edges().0, 0.48));
    }

    #[test]
    fn an_unzoomed_tile_never_talks_to_its_decoder() {
        let start = Instant::now();
        let mut d = DecodeCrop::default();
        for i in 0..10 {
            let at = start + Duration::from_millis(i * 100);
            assert_eq!(d.update(TileZoom::default(), true, true, at), None);
            assert!(!d.pending());
        }
    }

    #[test]
    fn the_decode_crop_is_sharp_only_on_the_focused_tile_and_off_with_detection() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let z = TileZoom {
            scale: 3.0,
            center: egui::vec2(0.5, 0.5),
        };
        let mut d = DecodeCrop::default();
        assert_eq!(d.update(z, true, true, start), None);
        assert!(d.pending());
        let (crop, sharp) = d.update(z, true, true, start + ms(150)).unwrap();
        assert!(!crop.is_full() && sharp);
        // Another tile took the focus: same crop, bilinear.
        assert_eq!(
            d.update(z, true, false, start + ms(160)),
            Some((crop, false))
        );
        assert_eq!(d.update(z, true, false, start + ms(170)), None);
        // Detection turned on: back to the full frame at once.
        assert_eq!(
            d.update(z, false, true, start + ms(180)),
            Some((CropRect::FULL, false))
        );
    }

    #[test]
    fn full_frame_drops_the_crop_at_once_and_the_next_update_crops_again() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let z = TileZoom {
            scale: 3.0,
            center: egui::vec2(0.5, 0.5),
        };
        let mut d = DecodeCrop::default();
        assert_eq!(
            d.full_frame(),
            None,
            "an unzoomed decoder is already full-frame"
        );
        d.update(z, true, true, start);
        let (crop, _) = d.update(z, true, true, start + ms(150)).unwrap();
        assert!(!crop.is_full());
        // Hidden with detection on: no debounce, straight back to the full frame, once.
        assert_eq!(d.full_frame(), Some((CropRect::FULL, false)));
        assert_eq!(d.full_frame(), None);
        assert!(!d.pending());
        // Shown again: the crop comes back after the usual debounce.
        assert_eq!(d.update(z, true, true, start + ms(200)), None);
        assert_eq!(d.update(z, true, true, start + ms(350)), Some((crop, true)));
    }

    #[test]
    fn the_crop_slides_inside_the_picture_at_the_edges() {
        let view = Rect::from_min_max(egui::pos2(0.0, 0.5), egui::pos2(0.5, 1.0));
        let (l, t, r, b) = crop_for(view).edges();
        assert!(approx(l, 0.0) && approx(r, 0.6), "{l} {r}");
        assert!(approx(t, 0.4) && approx(b, 1.0), "{t} {b}");
    }

    #[test]
    fn the_paint_mapping_keeps_the_picture_in_place_while_the_crop_lags() {
        let video = Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 200.0));
        let view = Rect::from_min_max(egui::pos2(0.25, 0.25), egui::pos2(0.75, 0.75));
        // Full-frame decode: the whole picture shows the view.
        let (screen, uv) = paint_mapping(view, CropRect::FULL, video).unwrap();
        assert_eq!(screen, video);
        assert!(approx(uv.min.x, 0.25) && approx(uv.max.x, 0.75));
        // A crop that covers only the left part of the view: it paints on the left 60 %.
        let crop = CropRect::from_edges(0.0, 0.0, 0.55, 1.0);
        let (screen, uv) = paint_mapping(view, crop, video).unwrap();
        // Crop edges are u16-quantized: compare screen points to a hundredth of a pixel.
        let px = |a: f32, b: f32| (a - b).abs() < 0.01;
        assert!(px(screen.min.x, 10.0) && px(screen.max.x, 10.0 + 400.0 * 0.6));
        assert!(px(screen.min.y, 20.0) && px(screen.max.y, 220.0));
        assert!(approx(uv.min.x, 0.25 / 0.55) && approx(uv.max.x, 1.0));
        assert!(approx(uv.min.y, 0.25) && approx(uv.max.y, 0.75));
        // A crop that misses the view paints nothing.
        let away = CropRect::from_edges(0.8, 0.0, 1.0, 1.0);
        assert_eq!(paint_mapping(view, away, video), None);
    }

    #[test]
    fn zoom_at_keeps_cursor_anchor_fixed_and_clamps_edges() {
        let vrect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 200.0));
        let cursor = egui::pos2(300.0, 50.0); // (0.75, 0.25) in unzoomed frame
        let mut z = TileZoom::default();
        z.zoom_at(2.0, Some(cursor), vrect);
        assert!(approx(z.scale, 2.0));
        // The video point under cursor must remain (0.75, 0.25).
        let (vx, vy) = screen_to_video(cursor, vrect, z).unwrap();
        assert!(approx(vx, 0.75) && approx(vy, 0.25));

        // Extreme pan clamps to UV boundaries [0, 1].
        z.pan_by(egui::vec2(10_000.0, 10_000.0), vrect);
        let uv = z.uv_rect();
        assert!(approx(uv.min.x, 0.0) && approx(uv.min.y, 0.0));
        assert!(approx(uv.max.x, 0.5) && approx(uv.max.y, 0.5));

        // Extreme zoom clamps to MAX_ZOOM.
        z.zoom_at(100.0, Some(vrect.center()), vrect);
        assert!(approx(z.scale, MAX_ZOOM));

        // Zooming back below MIN_ZOOM resets cleanly to 1.0x centred.
        z.zoom_at(0.01, Some(vrect.center()), vrect);
        assert!(!z.is_zoomed());
        assert_eq!(z, TileZoom::default());
    }

    #[test]
    fn empty_or_non_finite_inputs_are_safe() {
        let empty = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(0.0, 0.0));
        assert_eq!(
            screen_to_video(egui::pos2(0.0, 0.0), empty, TileZoom::default()),
            None
        );
        let vrect = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
        assert_eq!(
            screen_to_video(egui::pos2(f32::NAN, 50.0), vrect, TileZoom::default()),
            None
        );
        let mut z = TileZoom {
            scale: f32::NAN,
            center: egui::vec2(f32::INFINITY, -5.0),
        };
        z.clamp();
        assert_eq!(z, TileZoom::default());
        assert_eq!(scroll_factor(0.0), 1.0);
        assert_eq!(scroll_factor(f32::NAN), 1.0);
        assert!(scroll_factor(40.0) > 1.0);
        assert!(scroll_factor(-40.0) < 1.0);
    }

    #[test]
    fn zoom_state_tracks_resets_and_retains() {
        let a = DeviceId::lan("a");
        let b = DeviceId::lan("b");
        let mut zs = ZoomState::default();
        assert!(!zs.get(&a).is_zoomed());
        zs.get_mut(&a).scale = 2.5;
        zs.get_mut(&b).scale = 3.0;
        i18n::set_lang(i18n::Lang::En);
        assert_eq!(zs.get(&a).label(), "2.5\u{00D7}");
        i18n::set_lang(i18n::Lang::Vi);
        assert_eq!(zs.get(&a).label(), "2,5\u{00D7}");
        zs.reset(&a);
        assert!(!zs.get(&a).is_zoomed());
        assert!(zs.get(&b).is_zoomed());
        zs.retain(|id| id == &a);
        assert!(!zs.get(&b).is_zoomed());
    }
}

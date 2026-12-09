//! Card mode of the camera sidebar (ADR-0058): each camera as a card with a 16:9 preview, its
//! source badge, a status dot, its name and its status word. Grouping, search, selection and the
//! context menu are the list's own; this module only draws a card and keeps its preview.
//!
//! A preview never opens a stream (RAM goal G1). It is, in order: the newest frame of a tile
//! that already decodes; else the newest picture Peeper already holds for the camera (a ready
//! alarm thumbnail, else a preset thumbnail), uploaded once and checked again at most every
//! [`REFRESH`]; else a camera icon. Only cards on screen ask, so a hidden sidebar or a card
//! scrolled out of view costs nothing.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use camdeck_core::ids::DeviceId;
use eframe::egui::{self, Sense, Stroke};

use super::icons::{self, Icon};
use super::motion;
use super::theme::{self, radius, space, text};
use super::tile::TileState;
use crate::state::{AppState, ThumbPixels, ThumbState};

/// How often a card checks for a newer still picture. This is a throttle on the work done when
/// a card is drawn, not a repaint clock: nothing here asks the UI to wake up every `REFRESH`.
/// A card shows a newer picture the next time something else repaints.
pub const REFRESH: Duration = Duration::from_secs(3);
/// The most still previews kept as textures; the least recently checked goes first.
pub const MAX_PREVIEWS: usize = 64;
/// Height of a card's caption under the preview.
const CAPTION_H: f32 = 40.0;

/// A live frame to show: the texture of a tile that already decodes and its pixel size.
pub type LiveFrame = Option<(egui::TextureId, egui::Vec2)>;

struct Entry {
    tex: egui::TextureHandle,
    /// The pixels the texture holds (their buffer address), so an unchanged picture is never
    /// uploaded again.
    src: usize,
    checked: Instant,
}

/// The still previews of card mode, by camera.
#[derive(Default)]
pub struct PreviewCache {
    entries: HashMap<DeviceId, Entry>,
}

impl PreviewCache {
    /// Drops every preview (list mode needs none).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The still preview of `id`, uploading a newer picture at most every [`REFRESH`].
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        state: &AppState,
        id: &DeviceId,
        now: Instant,
    ) -> LiveFrame {
        let fresh = self
            .entries
            .get(id)
            .is_some_and(|e| now.duration_since(e.checked) < REFRESH);
        if !fresh {
            match still_of(state, id) {
                None => {
                    self.entries.remove(id);
                }
                Some(px) => {
                    let src = Arc::as_ptr(&px.rgba) as *const u8 as usize;
                    match self.entries.get_mut(id) {
                        Some(e) if e.src == src => e.checked = now,
                        _ => {
                            let img = egui::ColorImage::from_rgba_unmultiplied(px.size, &px.rgba);
                            let tex = ctx.load_texture(
                                "camdeck.side.card",
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            self.entries.insert(
                                id.clone(),
                                Entry {
                                    tex,
                                    src,
                                    checked: now,
                                },
                            );
                            self.evict();
                        }
                    }
                }
            }
        }
        self.entries
            .get(id)
            .map(|e| (e.tex.id(), e.tex.size_vec2()))
    }

    fn evict(&mut self) {
        while self.entries.len() > MAX_PREVIEWS {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.checked)
                .map(|(k, _)| k.clone())
            else {
                return;
            };
            self.entries.remove(&oldest);
        }
    }
}

/// The newest still picture Peeper already holds for `id`: the latest alarm whose thumbnail is
/// ready, else the most recent preset thumbnail. Never fetches anything.
pub fn still_of<'a>(state: &'a AppState, id: &DeviceId) -> Option<&'a ThumbPixels> {
    let alarm = state
        .notifications
        .alarms
        .iter()
        .filter(|a| &a.device_id == id)
        .filter_map(
            |a| match state.notifications.thumbs.get(&(id.clone(), a.id.clone())) {
                Some(ThumbState::Ready(px)) => Some((a.at, px)),
                _ => None,
            },
        )
        .max_by_key(|(at, _)| *at)
        .map(|(_, px)| px);
    alarm.or_else(|| {
        state
            .preset_thumbs
            .iter()
            .filter(|((dev, _), _)| dev == id)
            .max_by_key(|(_, (stamp, _))| *stamp)
            .map(|(_, (_, px))| px)
    })
}

/// The height of a card `w` wide: a 16:9 preview and the caption.
pub fn card_height(w: f32) -> f32 {
    w * 9.0 / 16.0 + CAPTION_H
}

/// What one card shows.
pub struct Card<'a> {
    pub name: &'a str,
    /// The provider's name on the preview's corner chip ("EZVIZ", "LAN / ONVIF").
    pub source: &'a str,
    pub state: TileState,
    pub selected: bool,
    pub in_grid: bool,
    /// The texture of `preview`, or `None` for the placeholder.
    pub preview: LiveFrame,
}

/// Allocates one card, full width. The response is announced as a list item (as a list row is),
/// named "name, status". `preview` is asked only when the card is on screen.
pub fn card(
    ui: &mut egui::Ui,
    name: &str,
    state: TileState,
    selected: bool,
    paint: impl FnOnce(&egui::Ui, egui::Rect, &egui::Response),
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, card_height(w)), Sense::click());
    let status = state.label();
    resp.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::ListItem,
            true,
            selected,
            format!("{name}, {status}"),
        )
    });
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if ui.is_rect_visible(rect) {
        paint(ui, rect, &resp);
    }
    resp
}

/// The strength of a card's hover tint, 0 to 1: it eases over the shared [`motion::FADE`], or
/// snaps when motion is reduced.
fn hover_fade(ui: &egui::Ui, id: egui::Id, hovered: bool) -> f32 {
    motion::animate_bool(ui.ctx(), id.with("camdeck.card.hover"), hovered)
}

/// Draws `c` into `rect`.
pub fn paint_card(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, c: &Card<'_>) {
    let pal = theme::palette();
    let p = ui.painter();
    let r = egui::CornerRadius::same(radius::MD);
    let hover = hover_fade(ui, resp.id, resp.hovered());
    if c.selected {
        p.rect_filled(rect, r, pal.accent_soft);
    } else if hover > 0.0 {
        p.rect_filled(rect, r, pal.bg_hover.gamma_multiply(hover));
    }

    // The preview, letterboxed on the tile ground as the grid shows video.
    let inner = rect.shrink(space::XS);
    let pv = egui::Rect::from_min_size(
        inner.min,
        egui::vec2(inner.width(), inner.width() * 9.0 / 16.0),
    );
    let pr = egui::CornerRadius::same(radius::MD);
    let dark = theme::dark();
    p.rect_filled(pv, pr, dark.bg_tile);
    match c.preview {
        Some((tex, size)) if size.x > 0.0 && size.y > 0.0 => {
            let scale = (pv.width() / size.x).min(pv.height() / size.y);
            let fitted = egui::Rect::from_center_size(pv.center(), size * scale);
            egui::Image::new((tex, size))
                .corner_radius(pr)
                .paint_at(ui, fitted);
        }
        _ => icons::paint(
            p,
            egui::Rect::from_center_size(pv.center(), egui::vec2(22.0, 22.0)),
            Icon::Camera,
            dark.text_faint,
        ),
    }
    // The source chip on the preview's corner, always light on the dark ground.
    let chip = p.layout_no_wrap(c.source.to_owned(), theme::font(text::CAPTION), dark.text);
    let chip_rect = egui::Rect::from_min_size(
        pv.left_top() + egui::vec2(space::XS, space::XS),
        chip.size() + egui::vec2(2.0 * space::XS, 2.0),
    );
    if chip_rect.right() < pv.right() {
        p.rect_filled(
            chip_rect,
            egui::CornerRadius::same(radius::MD),
            dark.scrim_soft,
        );
        p.galley(chip_rect.min + egui::vec2(space::XS, 1.0), chip, dark.text);
    }

    // The caption: status dot and name, then the status word.
    let cap = egui::Rect::from_min_max(egui::pos2(inner.left(), pv.bottom()), inner.max);
    let tone = c.state.tone().color_for(pal);
    let name_y = cap.top() + 12.0;
    p.circle_filled(egui::pos2(cap.left() + 6.0, name_y), 4.0, tone);
    let left = cap.left() + 16.0;
    let width = (cap.right() - left).max(0.0);
    let mut job = egui::text::LayoutJob::single_section(
        c.name.to_owned(),
        egui::TextFormat::simple(
            theme::font(text::BODY_SM),
            if c.in_grid { pal.text } else { pal.text_muted },
        ),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    let galley = p.layout_job(job);
    p.galley(
        egui::pos2(left, name_y - galley.size().y / 2.0),
        galley,
        pal.text,
    );
    let word = p.layout_no_wrap(
        c.state.label().to_owned(),
        theme::font(text::CAPTION),
        pal.text_muted,
    );
    p.galley(
        egui::pos2(left, cap.top() + 28.0 - word.size().y / 2.0),
        word,
        pal.text_muted,
    );

    if c.selected {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(1.5, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            r,
            Stroke::new(2.0, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_is_a_16_by_9_preview_over_its_caption() {
        assert_eq!(card_height(160.0), 90.0 + CAPTION_H);
    }

    /// The hover fade of one card after `frames` frames of hover, 0.05 s apart, from t = 1.
    fn hover_after(ctx: &egui::Context, hovered: bool, frames: u32) -> f32 {
        let id = egui::Id::unique("test.card");
        let mut last = 0.0;
        for n in 0..=frames {
            let input = egui::RawInput {
                time: Some(1.0 + 0.05 * f64::from(n)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                last = hover_fade(ui, id, hovered && n > 0);
            });
            out.textures_delta.clear();
        }
        last
    }

    #[test]
    fn the_hover_tint_eases_in_over_the_shared_fade() {
        let ctx = egui::Context::default();
        let one = hover_after(&ctx, true, 1);
        assert!(one > 0.0 && one < 1.0, "part-way after 0.05 s: {one}");
        let done = hover_after(&egui::Context::default(), true, 4);
        assert_eq!(done, 1.0, "full once {} s have passed", motion::FADE);
    }

    #[test]
    fn the_hover_tint_snaps_when_motion_is_reduced() {
        let ctx = egui::Context::default();
        motion::set_from_config(&ctx, true);
        assert_eq!(hover_after(&ctx, true, 1), 1.0, "no part-way tint");
    }
}

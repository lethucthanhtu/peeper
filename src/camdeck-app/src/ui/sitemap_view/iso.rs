//! The 3D (isometric) view of the built map (ADR-0073): the same map seen from above at an
//! angle, with the walls and buildings drawn up to their heights and each camera at its height.
//!
//! A Flat / 3D toggle sits on top of the canvas. The flat map keeps all its state while the 3D
//! view shows, so going back to it rebuilds nothing. A map built before walls and heights were
//! found has no spatial section and shows a calm note in 3D instead.
//!
//! - `project` maps metres to the isometric screen;
//! - `scene` paints the ground and the blind cells and caches the whole scene;
//! - `solid` draws the structures, `eye` the cameras;
//! - `question` asks the one inside-or-outside question.

use std::collections::BTreeSet;

use eframe::egui::{self, Rect, Role, Sense, Vec2, WidgetInfo};

use camdeck_sitemap::CameraKey;

use super::markers::{Ctx, set_a11y};
use super::{ViewState, mark, panels};
use crate::i18n::map::iso::{self as say, Word};
use crate::state::Msg;
use crate::ui::theme::{self, radius, space};

mod eye;
mod project;
mod question;
mod scene;
mod solid;

/// Below this free height the legend is left out, so the map keeps its room.
const LEGEND_MIN_H: f32 = 300.0;
/// The side of the area a camera can be hit in, pixels.
const HIT_PX: f32 = 26.0;
/// How far the selection ring sits outside a camera's lens, pixels.
const RING_PX: f32 = 10.0;

/// What the 3D view remembers between frames.
#[derive(Debug, Default)]
pub struct IsoState {
    /// The 3D view is showing; off (the flat map) at start.
    pub(super) on: bool,
    /// The last map seen and its painted scene.
    cache: Option<scene::Cache>,
    /// Where the owner put each camera on the flat map, kept while the layout does not change.
    sketches: question::Sketches,
    /// The cameras whose inside-or-outside question was skipped while the app runs.
    skipped: BTreeSet<CameraKey>,
}

/// The Flat / 3D toggle, named "Map view" for a screen reader.
pub fn toggle(ui: &mut egui::Ui, mem: &mut IsoState) {
    let items = [
        (false, None, say::t(Word::Flat)),
        (true, None, say::t(Word::Iso)),
    ];
    let name = say::t(Word::Toggle);
    if let Some(on) =
        theme::segmented_control_named(ui, "sitemap.iso.toggle", name, Some(mem.on), &items)
    {
        mem.on = on;
    }
    ui.add_space(space::XS);
}

/// The 3D canvas, with the question above it when the build is unsure of a camera.
pub fn canvas(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if cx.site.spatial.is_none() {
        panels::note(ui, say::t(Word::Empty));
        return msgs;
    }
    let sketch = mem.iso.sketches.of(cx.state);
    let mut cache = scene::sync(mem.iso.cache.take(), cx.site, sketch);
    if !cx.state.sitemap.read_only {
        cards(ui, cx, mem, &cache, &mut msgs);
    }
    let legend = say::t(Word::Legend);
    let roomy = ui.available_height() >= LEGEND_MIN_H;
    if roomy {
        panels::note(ui, legend);
        ui.add_space(space::XS);
    }
    let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    if !roomy {
        // Too short for the legend above the map: it shows on hover instead, and a screen
        // reader still hears it in the group's name.
        resp.on_hover_text(legend);
    }
    let scene = cache.scene(look(cx, rect));
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .accessibility_role(Role::Group)
        .accessibility_label(format!("{} {legend}", scene.label));
    ui.scope_builder(builder, |ui| {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, radius::MD, theme::palette().bg_panel);
        scene.paint(&painter);
        for item in &scene.items {
            let id = ui.scope_id().with(("sitemap.iso.structure", item.id));
            let resp = ui.interact(item.rect, id, Sense::focusable_noninteractive());
            resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &item.label));
            theme::paint_focus_ring(ui, &resp, radius::MD);
        }
        for eye in &scene.eyes {
            let rect = Rect::from_center_size(eye.at, Vec2::splat(HIT_PX));
            let id = ui.scope_id().with(("sitemap.iso.camera", &eye.view));
            let resp = ui.interact(rect, id, Sense::click());
            set_a11y(ui, &resp, Role::Button, &eye.label, None);
            let resp = resp.on_hover_text(&eye.label);
            // Only a click or Enter selects; moving focus with Tab does not.
            if resp.clicked() {
                mem.selected = Some(eye.view.clone());
            }
            if mem.selected.as_ref() == Some(&eye.view) {
                let ring = egui::Stroke::new(2.0, theme::palette().accent);
                painter.circle_stroke(eye.at, RING_PX, ring);
            }
            theme::paint_focus_ring(ui, &resp, radius::MD);
        }
    });
    mem.iso.cache = Some(cache);
    msgs
}

/// The card above the map: for the selected camera the answer the owner gave, else what the app
/// estimated, each with a way to change it; else the question about the next unsure camera.
fn cards(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    cache: &scene::Cache,
    msgs: &mut Vec<Msg>,
) {
    question::forget_gone(&mut mem.iso.skipped, cx.site);
    let selected = mem.selected.as_ref().map(|v| &v.camera);
    let shown = cache.shown();
    if let Some((cam, said)) = selected.and_then(|cam| Some((cam, question::answer(shown, cam)?))) {
        question::answered(ui, cam, &cx.name(cam), said, msgs);
    } else if let Some((cam, called)) =
        selected.and_then(|cam| Some((cam, question::estimate(shown, cam)?)))
    {
        question::estimated(ui, cam, &cx.name(cam), called, msgs);
    } else if let Some(cam) = question::next(&cache.asks, &mem.iso.skipped) {
        question::card(ui, cam, &cx.name(cam), &mut mem.iso.skipped, msgs);
    } else {
        return;
    }
    ui.add_space(space::XS);
}

/// What the scene is drawn from this frame, besides the map.
fn look(cx: &Ctx, rect: Rect) -> scene::Look {
    let sights = cx
        .site
        .cameras
        .iter()
        .filter_map(|(view, pose)| {
            Some(scene::Sight {
                view: view.clone(),
                cone: mark::cone(cx, view, pose)?,
                name: cx.name(&view.camera),
            })
        })
        .collect::<Vec<_>>();
    // Only the cameras drawn (and so reachable by Tab) are named in the group.
    let mut cameras: Vec<String> = sights.iter().map(|s| s.name.clone()).collect();
    cameras.sort();
    cameras.dedup();
    scene::Look {
        rect,
        palette: *theme::palette(),
        lang: crate::i18n::current(),
        sights,
        cameras,
    }
}

//! "Place by hand": while it is on, the outline of a camera follows the pointer or the arrow keys
//! over the map, and one click or Enter puts the camera there. Escape, Cancel, another camera,
//! another area, a build or leaving the map ends it with the map unchanged.

use std::time::Duration;

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::model::OwnerEdit;
use eframe::egui::{self, Pos2, Rect, Role, Sense, Vec2};

use super::ViewState;
use super::canvas::Frame;
use super::markers::{Ctx, set_a11y, zoom};
use crate::i18n::map::map2d_place as say;
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::map::{placing, take};

mod keys;
mod look;

/// How long the line that says the camera could not be placed stays, seconds.
const FAILED_S: f64 = 6.0;
/// Radius of the outline, pixels.
const RADIUS_PX: f32 = 16.0;

/// A camera being placed by hand.
#[derive(Debug)]
pub(super) struct Place {
    view: ViewKey,
    name: String,
    /// Where it would land, metres; the middle of the map until the first frame drew it.
    at: Option<[f32; 2]>,
    /// The outline follows the pointer; an arrow key takes over until the pointer moves.
    follows: bool,
    pointer: Option<Pos2>,
    /// The outline should take the keyboard focus on the next frame.
    focus: bool,
    /// The area that was picked at the start.
    area: Option<String>,
    /// The button that gets the focus back after a cancel.
    back: egui::Id,
    /// It was cancelled; all that is left is the focus.
    cancelled: bool,
    /// The last pass that drew the map; a gap means the map was hidden.
    pass: u64,
    /// When placing failed (egui time).
    failed: Option<f64>,
}

/// The ground as it was just painted.
#[derive(Clone, Copy)]
struct Ground {
    frame: Frame,
    rect: Rect,
}

fn ground_key() -> egui::Id {
    egui::Id::unique(("map2d", "place", "ground"))
}

/// Keeps how the ground was painted, for [`show`] later in the same frame.
pub(super) fn remember(painter: &egui::Painter, frame: &Frame) {
    let ground = Ground {
        frame: *frame,
        rect: painter.clip_rect(),
    };
    painter
        .ctx()
        .data_mut(|d| d.insert_temp(ground_key(), ground));
}

/// Starts placing `view`; a cancel gives the focus back to the button `back`.
pub(super) fn start(
    ctx: &egui::Context,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    back: egui::Id,
) {
    mem.selected = Some(view.clone());
    mem.placing = Some(Place {
        view: view.clone(),
        name: cx.name(&view.camera),
        at: None,
        follows: false,
        pointer: ctx.input(|i| i.pointer.latest_pos()),
        focus: true,
        area: area(mem),
        back,
        cancelled: false,
        pass: ctx.cumulative_pass_nr(),
        failed: None,
    });
    placing(ctx, true);
    ctx.request_repaint();
}

/// Ends placing with the map unchanged.
pub(super) fn stop(ctx: &egui::Context, mem: &mut ViewState) {
    if mem.placing.take().is_some() {
        placing(ctx, false);
    }
}

fn area(mem: &ViewState) -> Option<String> {
    mem.zone.as_ref().map(|z| z.area_id().to_owned())
}

/// Draws the outline and the hint over the map while placing is on, and takes the click or key
/// that ends it.
pub(super) fn show(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, msgs: &mut Vec<Msg>) {
    let Some(mut place) = mem.placing.take() else {
        return;
    };
    let ctx = ui.ctx().clone();
    // Escape is the map's again unless placing is still on at the end of this frame.
    placing(&ctx, false);
    let pass = ctx.cumulative_pass_nr();
    let hidden = pass > place.pass + 1;
    place.pass = pass;
    let ground = ctx.data(|d| d.get_temp::<Ground>(ground_key()));
    let (false, Some(ground)) = (hidden, ground) else {
        return;
    };
    if place.cancelled {
        ctx.memory_mut(|m| m.request_focus(place.back));
        return;
    }
    // Before the check for the camera: picking an area can also take it off the screen.
    if area(mem) != place.area {
        return;
    }
    let now = ui.input(|i| i.time);
    if cx.state.sitemap.read_only || !cx.site.cameras.contains_key(&place.view) {
        place.failed.get_or_insert(now);
    }
    if let Some(since) = place.failed {
        let left = since + FAILED_S - now;
        if left > 0.0 {
            look::bar(ui, ground.rect, &say::failed(&place.name), false);
            ctx.request_repaint_after(Duration::from_secs_f64(left));
            mem.placing = Some(place);
        }
        return;
    }
    if mem.selected.as_ref() != Some(&place.view) {
        return;
    }
    let escaped = cx.state.dialogs.open.is_none() && take(&ctx, None);
    let clicked = pick(ui, ground.rect);
    let entered = outline(ui, &ground, &mut place);
    place.cancelled = escaped | look::bar(ui, ground.rect, &say::hint(&place.name), true);
    if place.cancelled {
        // On the frame of the click egui takes the focus away from all but the clicked button.
        ctx.request_repaint();
        mem.placing = Some(place);
        return;
    }
    if let Some(to) = clicked.map(|p| ground.frame.to_site(p)).or(entered) {
        let edit = OwnerEdit::CameraPosition(to);
        msgs.push(Msg::Sitemap(SitemapMsg::Edit(place.view.clone(), edit)));
        mem.focus_camera = Some(place.view);
        return;
    }
    placing(&ctx, true);
    mem.placing = Some(place);
}

/// The parts of the map a click can pick: all of it but the zoom buttons.
fn open_parts(rect: Rect) -> [Rect; 2] {
    let stack = zoom::stack(rect);
    [
        Rect::from_min_max(rect.min, egui::pos2(stack.left(), rect.bottom())),
        Rect::from_min_max(egui::pos2(stack.left(), stack.bottom()), rect.max),
    ]
}

/// Where the owner clicked the map. It lies over the cameras and zones and takes drags too, so
/// a click that slips cannot move another camera. It is no stop for the Tab key.
fn pick(ui: &egui::Ui, rect: Rect) -> Option<Pos2> {
    let mut picked = None;
    for (i, part) in open_parts(rect).into_iter().enumerate() {
        let id = egui::Id::unique(("map2d", "place", "pick", i));
        let resp = ui
            .interact(part, id, Sense::CLICK | Sense::DRAG)
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        if resp.clicked() {
            picked = resp.interact_pointer_pos();
        }
    }
    picked
}

/// Moves and draws the outline; returns its place when Enter or Space puts the camera there.
fn outline(ui: &egui::Ui, ground: &Ground, place: &mut Place) -> Option<[f32; 2]> {
    let Ground { frame, rect } = *ground;
    let pointer = ui.input(|i| i.pointer.latest_pos());
    if pointer != place.pointer {
        place.pointer = pointer;
        place.follows = true;
    }
    let mut at = place.at.unwrap_or_else(|| frame.to_site(rect.center()));
    let over = pointer.filter(|p| open_parts(rect).iter().any(|r| r.contains(*p)));
    if let (true, Some(p)) = (place.follows, over) {
        at = frame.to_site(p);
    }
    // The pointer left the map: nothing is drawn, and Enter first brings the outline back.
    let away = place.follows && over.is_none();
    let id = egui::Id::unique(("map2d", "place", &place.view.camera.0));
    let spot = Rect::from_center_size(frame.to_screen(at), Vec2::splat(2.0 * RADIUS_PX));
    let sense = if away {
        Sense::focusable_noninteractive()
    } else {
        Sense::CLICK | Sense::FOCUSABLE
    };
    let resp = ui.interact(spot, id, sense);
    set_a11y(ui, &resp, Role::Button, &say::ghost(&place.name), None);
    if std::mem::take(&mut place.focus) {
        resp.request_focus();
    }
    if away && resp.has_focus() && ui.input(keys::entered) {
        place.follows = false;
    }
    if let Some(to) = keys::stepped(ui, &resp, &place.view, at) {
        place.follows = false;
        let inside = rect.shrink(RADIUS_PX).clamp(frame.to_screen(to));
        at = frame.to_site(inside);
    }
    place.at = Some(at);
    if !place.follows || over.is_some() {
        look::paint(ui, rect, frame.to_screen(at), &place.name, resp.has_focus());
    }
    // The outline is under the pointer, so it gets most clicks; they count where the pointer is.
    if resp.clicked_by(egui::PointerButton::Primary) {
        return resp.interact_pointer_pos().map(|p| frame.to_site(p));
    }
    (resp.clicked() && !ui.input(keys::held)).then_some(at)
}

//! "Change" on the heading row: an arrow from the camera follows the pointer or the arrow keys,
//! and one click or Enter saves the way it points as the camera's heading at its saved position.
//! It changes the map only: nothing here is sent to a camera.

use camdeck_sitemap::model::OwnerEdit;
use camdeck_sitemap::{ViewKey, facing::Facing};
use eframe::egui::{self, Key, Pos2, Rect, Role, Sense, Vec2};

use super::super::ViewState;
use super::super::bearing::{self, Way, shown_deg};
use super::super::facing::way_word;
use super::super::mark;
use super::super::markers::{Ctx, set_a11y};
use super::{Ground, Place, begin, keys, look};
use crate::i18n::map::facing as facing_say;
use crate::i18n::map::map2d_place::turn as say;

/// One arrow key turns the arrow by this much, degrees; more with Shift, see [`keys::pace`].
const STEP_DEG: f32 = 5.0;
/// Length of the arrow, pixels.
const ARROW_PX: f32 = 72.0;
/// Closer to the camera than this the pointer gives no clear direction, pixels.
const DEAD_PX: f32 = 8.0;

/// A heading being changed.
#[derive(Clone, Copy, Debug)]
pub(super) struct Turn {
    /// The way the arrow points, degrees clockwise from map up.
    yaw: f32,
    /// The camera looks another way now than at its saved position.
    elsewhere: bool,
}

/// Starts changing the heading of `view`, from the one the map holds; a cancel gives the focus
/// back to the button `back`.
pub(in crate::ui::sitemap_view) fn start(
    ctx: &egui::Context,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    back: egui::Id,
) {
    let Some(pose) = cx.site.cameras.get(view) else {
        return;
    };
    let turn = Turn {
        yaw: pose.yaw_deg.value,
        elsewhere: match mark::of(cx, view) {
            Some(Facing::Known(h)) => shown_deg(h.yaw_deg) != shown_deg(pose.yaw_deg.value),
            Some(Facing::Unknown) => true,
            None => false,
        },
    };
    begin(ctx, cx, mem, view, back, Some(turn));
}

impl Turn {
    /// The line over the map.
    pub(super) fn hint(self, name: &str) -> String {
        if self.elsewhere {
            say::hint_elsewhere(name)
        } else {
            say::hint(name)
        }
    }

    /// "left · 270°"
    fn words(self) -> String {
        words(self.yaw)
    }
}

/// The heading `yaw` in words: "left · 270°".
pub(super) fn words(yaw: f32) -> String {
    facing_say::facing(way_word(Way::of(yaw)), shown_deg(yaw))
}

/// Turns and draws the arrow; returns the edit when a click on the map (`clicked`), Enter or Space
/// saves it.
pub(super) fn arrow(
    ui: &mut egui::Ui,
    cx: &Ctx,
    ground: &Ground,
    place: &mut Place,
    clicked: Option<Pos2>,
) -> Option<OwnerEdit> {
    let Ground { frame, rect } = *ground;
    let pose = cx.site.cameras.get(&place.view)?;
    let mut turn = place.turn?;
    let centre = frame.to_screen(pose.xy.value);
    let pointer = ui.input(|i| i.pointer.latest_pos());
    if pointer != place.pointer {
        place.pointer = pointer;
        place.follows = true;
    }
    // On the camera itself a click gives no direction, so it saves nothing.
    let clicked = clicked.filter(|p| centre.distance(*p) > DEAD_PX);
    let over = pointer.filter(|p| place.follows && super::on_map(rect, *p));
    if let Some(p) = clicked.or(over)
        && centre.distance(p) > DEAD_PX
    {
        turn.yaw = bearing::towards(centre, p).round();
    }

    let id = egui::Id::unique(("map2d", "turn", &place.view.camera.0));
    let tip = bearing::tip(centre, turn.yaw, ARROW_PX);
    // Only the keyboard uses it: a click anywhere on the map goes to the map.
    let resp = ui.interact(
        Rect::from_center_size(tip, Vec2::splat(2.0 * super::RADIUS_PX)),
        id,
        Sense::focusable_noninteractive(),
    );
    if std::mem::take(&mut place.focus) {
        resp.request_focus();
    }
    if let Some(by) = stepped(ui, &resp) {
        place.follows = false;
        turn.yaw = f32::from(shown_deg(turn.yaw + by));
    }
    let name = say::arrow(&place.name);
    set_a11y(ui, &resp, Role::Button, &name, Some(say::keys()));
    let focused = resp.has_focus();
    look::arrow(ui, rect, centre, turn.yaw, ARROW_PX, &turn.words(), focused);
    place.turn = Some(turn);

    let entered = focused && ui.input(|i| keys::entered(i) && !keys::held(i));
    (clicked.is_some() || entered).then_some(OwnerEdit::CameraYaw(turn.yaw))
}

/// How far the arrow keys turn the arrow in this frame, degrees.
fn stepped(ui: &egui::Ui, resp: &egui::Response) -> Option<f32> {
    if !resp.has_focus() {
        return None;
    }
    let filter = egui::EventFilter {
        horizontal_arrows: true,
        vertical_arrows: true,
        ..Default::default()
    };
    ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
    let way = ui.input(|i| {
        f32::from(i.key_pressed(Key::ArrowRight)) - f32::from(i.key_pressed(Key::ArrowLeft))
    });
    let by = STEP_DEG * way * keys::pace(ui);
    (by != 0.0).then_some(by)
}

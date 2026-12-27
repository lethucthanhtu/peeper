//! The popover that asks whether a camera is indoors or outdoors. It opens at the camera's chip,
//! from the guess pill on the canvas or from Change in the camera card, and saves the answer with
//! the existing `SetMountFact`. Esc and Skip close it and give the focus back to the control that
//! opened it; Confirm gives it to the camera's chip, as the pill or button that opened it changes.

use camdeck_sitemap::CameraKey;
use camdeck_sitemap::model::{Mount, SiteFile};
use eframe::egui::{self, Id, Key, Rect, Sense, accesskit::Role};

use super::toast::Toast;
use crate::i18n::map::map2d_edit as say;
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::map::a11y::set_a11y;
use crate::ui::theme::{self, ButtonKind, radius, space, text};
use answer::{answer, arrows};

mod answer;
mod side;

/// Width of the popover, pixels (mockup `.pop`).
const WIDTH: f32 = 282.0;
/// Its height until it was drawn once, pixels: the question on one line.
const FIRST_HEIGHT: f32 = 150.0;

/// The correction in progress, its anchor this frame and the Undo toast after it. Kept by the
/// view, so it lives as long as the map screen and never past an app restart.
#[derive(Debug, Default)]
pub(crate) struct Correct {
    open: Option<Open>,
    anchor: Option<Rect>,
    /// The map on screen this frame, without the legend under it.
    map: Option<Rect>,
    /// What the popover must not cover this frame: the chips and the names.
    avoid: Vec<Rect>,
    toast: Option<Toast>,
    /// The camera whose chip takes the focus next frame.
    refocus: Option<CameraKey>,
}

/// The open popover: the camera, the answer picked so far and who opened it.
#[derive(Debug)]
pub(super) struct Open {
    camera: CameraKey,
    pub(super) choice: Mount,
    trigger: Option<Id>,
    /// Where the chip was last seen, kept for frames it is not drawn in.
    at: Option<Rect>,
    /// Set until the popover is open in egui's memory.
    fresh: bool,
    /// Set until the checked answer took the keyboard focus.
    pub(super) focus: bool,
}

impl Correct {
    /// Opens the popover for `camera` with `choice` picked; `trigger` gets the focus back.
    pub(crate) fn open(&mut self, camera: CameraKey, choice: Mount, trigger: Option<Id>) {
        self.open = Some(Open {
            camera,
            choice,
            trigger,
            at: None,
            fresh: true,
            focus: true,
        });
    }

    /// Notes where `camera`'s chip is on screen this frame, the popover's anchor.
    pub(crate) fn note_anchor(&mut self, camera: &CameraKey, rect: Rect) {
        if self.open.as_ref().is_some_and(|o| &o.camera == camera) {
            self.anchor = Some(rect);
        }
    }

    /// Notes where the `map` is this frame, and the places on it the popover keeps off: the chips
    /// and the names.
    pub(crate) fn note_taken(&mut self, map: Rect, taken: &[Rect]) {
        self.map = Some(map);
        if self.is_editing() {
            self.avoid = taken.to_vec();
        }
    }

    /// Whether `camera`'s chip should take the focus now; true once.
    pub(crate) fn take_focus(&mut self, camera: &CameraKey) -> bool {
        let take = self.refocus.as_ref() == Some(camera);
        if take {
            self.refocus = None;
        }
        take
    }

    /// Whether the popover is open.
    pub(crate) fn is_editing(&self) -> bool {
        self.open.is_some()
    }

    /// Whether the Undo toast of a correction is up.
    pub(crate) fn is_corrected(&self) -> bool {
        self.toast.is_some()
    }

    /// The camera whose correction the Undo toast is about.
    pub(crate) fn corrected(&self) -> Option<&CameraKey> {
        self.toast.as_ref().map(Toast::camera)
    }

    /// Shows the Undo toast for `camera`, just `set` by the owner, `previous` before.
    pub(crate) fn arm(&mut self, camera: CameraKey, set: Mount, previous: Mount) {
        self.toast = Some(Toast::new(camera, set, previous));
    }

    /// Draws the popover and the toast over the map, or over `area` while no map is drawn, and
    /// gives back the messages they send.
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        area: Rect,
        site: &SiteFile,
        name: &dyn Fn(&CameraKey) -> String,
    ) -> Vec<Msg> {
        let mut msgs = Vec::new();
        let anchor = self.anchor.take();
        let canvas = self.map.take().unwrap_or(area);
        let avoid = std::mem::take(&mut self.avoid);
        if let Some(open) = &mut self.open {
            let previous = owner_fact(site, &open.camera);
            match popover(ui, open, anchor, (canvas, &avoid), &name(&open.camera)) {
                Shut::Still => {}
                Shut::Confirm => {
                    let (camera, choice) = (open.camera.clone(), open.choice.clone());
                    msgs.push(set(&camera, choice.clone()));
                    self.close(ui, false);
                    self.refocus = Some(camera.clone());
                    if choice != previous {
                        self.arm(camera, choice, previous);
                    }
                }
                Shut::Back => self.close(ui, true),
                Shut::Away => self.close(ui, false),
            }
        }
        if let Some(toast) = &mut self.toast {
            let (undo, done) = toast.show(ui, canvas, &name(toast.camera()));
            msgs.extend(undo.map(|(camera, mount)| set(&camera, mount)));
            if done {
                self.toast = None;
            }
        }
        msgs
    }

    fn close(&mut self, ui: &egui::Ui, give_back: bool) {
        let trigger = self.open.take().and_then(|o| o.trigger);
        if let Some(id) = trigger.filter(|_| give_back) {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
}

/// How the popover closed this frame: not at all, by Confirm, by Esc or Skip (the focus goes
/// back), or by a click elsewhere (the focus stays where it landed).
enum Shut {
    Still,
    Confirm,
    Back,
    Away,
}

/// The owner's fact for `camera`, `Mount::Unknown` when there is none.
fn owner_fact(site: &SiteFile, camera: &CameraKey) -> Mount {
    site.spatial
        .as_ref()
        .and_then(|s| s.mount_facts.get(camera))
        .cloned()
        .unwrap_or(Mount::Unknown)
}

fn set(camera: &CameraKey, mount: Mount) -> Msg {
    Msg::Sitemap(SitemapMsg::SetMountFact {
        camera: camera.clone(),
        mount,
    })
}

/// The popover itself, kept open in egui's memory so the map's Esc leaves it be.
///
/// `room` is the canvas and the places on it that the popover keeps off.
fn popover(
    ui: &mut egui::Ui,
    open: &mut Open,
    anchor: Option<Rect>,
    room: (Rect, &[Rect]),
    name: &str,
) -> Shut {
    let id = Id::unique(("map2d", "correct", &open.camera));
    open.at = anchor.or(open.at);
    let Some(anchor) = open.at else {
        // The chip was not drawn yet (the side card opened it): look again next frame.
        ui.ctx().request_repaint();
        return Shut::Still;
    };
    let command = open.fresh.then_some(egui::SetOpenCommand::Bool(true));
    open.fresh = false;
    let p = theme::palette();
    let frame = theme::popup_frame(p)
        .corner_radius(radius::POPUP)
        .inner_margin(space::S14)
        .shadow(theme::toast_shadow());
    let question = say::question(name);
    let mut pressed = None;
    let popup = egui::Popup::new(id, ui.ctx().clone(), anchor, ui.layer_id())
        .open_memory(command)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(WIDTH)
        .frame(frame)
        .accessible_name(question.clone());
    let size = popup.get_expected_size();
    let size = size.unwrap_or(egui::vec2(WIDTH, FIRST_HEIGHT));
    let (side, gap) = side::pick_side(anchor, size, room.1, room.0, ui.ctx().content_rect());
    let shown = popup
        .align(side)
        .gap(gap)
        .align_alternatives(&[])
        .show(|ui| pressed = body(ui, open, &question));
    if shown.is_none() || !egui::Popup::is_id_open(ui.ctx(), id) {
        return if ui.input(|i| i.key_pressed(Key::Escape)) {
            Shut::Back
        } else {
            Shut::Away
        };
    }
    match pressed {
        Some(true) => Shut::Confirm,
        Some(false) => Shut::Back,
        None => Shut::Still,
    }
}

/// The question, the two answers and the buttons. `Some(true)` on Confirm, `Some(false)` on Skip.
fn body(ui: &mut egui::Ui, open: &mut Open, question: &str) -> Option<bool> {
    let p = theme::palette();
    ui.set_width(WIDTH - 2.0 * space::S14);
    ui.spacing_mut().item_spacing.y = space::SM;
    let title = egui::RichText::new(question)
        .font(theme::font_semibold(text::BODY))
        .color(p.text);
    ui.add(egui::Label::new(title).wrap());
    let group = egui::UiBuilder::new()
        .accessibility_role(Role::RadioGroup)
        .accessibility_label(question);
    ui.scope_builder(group, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S6;
            let w = (ui.available_width() - space::S6) / 2.0;
            let first = answer(ui, open, Mount::Indoor, say::indoors(), w);
            let second = answer(ui, open, Mount::Outdoor, say::outdoors(), w);
            arrows(ui, open, &[first, second]);
        });
    });
    ui.add_space(space::XS);
    let mut pressed = None;
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if theme::add_button(ui, ButtonKind::Primary, say::confirm(), true).clicked() {
            pressed = Some(true);
        }
        if theme::add_button(ui, ButtonKind::Ghost, say::skip(), true).clicked() {
            pressed = Some(false);
        }
    });
    pressed
}

/// The guess pill drawn at `rect` under a camera whose side the app guessed: a button named with
/// the guess that opens the popover with the other side picked.
pub(crate) fn guess(
    ui: &egui::Ui,
    rect: Rect,
    camera: &CameraKey,
    name: &str,
    outdoor: bool,
    correct: &mut Correct,
) {
    let id = ui.scope_id().with(("map2d", "guess", camera));
    let resp = ui.interact(rect, id, Sense::click());
    set_a11y(
        ui,
        &resp,
        Role::Button,
        &say::guess_a11y(name, outdoor),
        None,
    );
    if resp.clicked() {
        let other = if outdoor {
            Mount::Indoor
        } else {
            Mount::Outdoor
        };
        correct.open(camera.clone(), other, Some(id));
    }
    theme::paint_focus_ring(ui, &resp, radius::PILL);
}

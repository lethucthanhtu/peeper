//! What you can touch on the map: the cameras (focus, click, drag, arrow keys) and the blind
//! spots (focus, click). Each has an AccessKit label, so a screen reader hears the same map.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use eframe::egui::{self, Key, Rect, Role, Sense, Vec2};

use camdeck_geo::ConfidenceLabel;
use camdeck_geo::grid::CELL_M;
use camdeck_sitemap::facing::Facing;
use camdeck_sitemap::model::{OwnerEdit, SiteFile};
use camdeck_sitemap::pose::{CameraPose, PoseState};
use camdeck_sitemap::{CameraKey, ViewKey};

use super::canvas::{self, Frame};
use super::iso::Place;
use super::prediction;
use super::{ViewState, badge, mark, place_label, turn_range, words};
use crate::i18n::map::{map2d_canvas as say, map2d_sweep};
use crate::i18n::{self, Key as Text};
use crate::sitemap::zones::Zone;
use crate::sitemap::{SitemapMsg, key_of};
use crate::state::{AppState, Msg};
use crate::story::site::Site;
pub(super) use crate::ui::map::a11y::set_a11y;
use crate::ui::map::view::{frame as framed, popover, summary_list};
use crate::ui::map::zone_bar::ZoneEdit;
use crate::ui::map::zones;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, radius};

pub(super) mod glyph;
pub(super) mod label;
mod legend;
mod scale;
#[cfg(test)]
mod tests;
pub(super) mod zoom;

/// The side of the area a camera or a blind spot can be hit in, pixels.
const HIT_PX: f32 = 26.0;

/// What the markers need to know: the app state, the map and the camera names.
pub struct Ctx<'a> {
    /// The app state (poses, read-only flag, camera names).
    pub state: &'a AppState,
    /// The map being shown.
    pub site: &'a SiteFile,
    /// The display name of each camera.
    pub names: &'a HashMap<CameraKey, String>,
    /// The areas drawn on the map, worked out once per frame.
    pub zones: &'a [Zone],
    /// The names of the areas with no camera on the map.
    pub unplaced: &'a [String],
    /// Which way each camera looks now, by the view carrying its facing mark.
    pub facings: &'a BTreeMap<ViewKey, Facing>,
    /// Inside or outside, per camera, as both views show it.
    pub places: &'a BTreeMap<CameraKey, Place>,
    /// The cameras that can turn, worked out once per frame by [`ptz_keys`].
    pub ptz: &'a BTreeSet<CameraKey>,
}

/// The cameras that can turn (PTZ).
pub fn ptz_keys(state: &AppState) -> BTreeSet<CameraKey> {
    let turns = state.sitemap.ptz_caps.iter().filter(|(_, caps)| {
        caps.continuous || caps.presets || caps.absolute || caps.relative || caps.tap_to_point
    });
    turns.map(|(id, _)| key_of(state, id)).collect()
}

impl Ctx<'_> {
    /// Whether the camera can turn (PTZ).
    pub fn turns(&self, camera: &CameraKey) -> bool {
        self.ptz.contains(camera)
    }

    /// Whether the owner can change the map now: not a read-only one, nor during a scan.
    pub fn editable(&self) -> bool {
        self.state.sitemap.editable()
    }

    /// Whether the pose of `view` still applies (a missing entry counts as known).
    pub fn known(&self, view: &ViewKey) -> bool {
        self.state
            .sitemap
            .poses
            .get(view)
            .is_none_or(PoseState::is_known)
    }

    /// Whether `view` at `pose` is drawn on the map; a camera that is not is in the tray.
    pub fn on_map(&self, view: &ViewKey, pose: &CameraPose) -> bool {
        badge::linked(self.site, &view.camera, pose)
    }

    /// Inside or outside for camera `key`.
    pub fn place(&self, key: &CameraKey) -> Place {
        self.places.get(key).copied().unwrap_or(Place::UNSURE)
    }

    /// The name of camera `key`, or the key itself when it has no name.
    pub fn name(&self, key: &CameraKey) -> String {
        self.names
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.0.clone())
    }
}

/// The canvas: the ground plane and, on top of it, the blind spots and the
/// cameras; the zoom stack at its top right; the legend, the caption and the scale under it.
pub fn canvas(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    stories: &Site,
    prediction_state: &crate::story::PredictionState,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let (whole, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let ranges = turn_range::ranges(cx);
    let entries = legend::entries(cx, !ranges.is_empty());
    let (rect, foot) = framed::split(ui, whole, &entries);
    let cone = |v: &ViewKey, p: &CameraPose| cx.on_map(v, p).then(|| mark::cone(cx, v, p))?;
    let fit = canvas::fitted(rect, cx.site);
    let site = zoom::site_key(cx.site);
    let frame = zoom::frame(ui, rect, fit, site);
    let mut focused = None;
    let label = group_label(cx);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .accessibility_role(Role::Group)
            .accessibility_label(label),
        |ui| {
            // Zoomed in, the cameras and their names stay inside the canvas.
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            let painter = ui.painter_at(rect);
            canvas::paint(&painter, &frame, cx.site, &ranges, cone, stories);
            prediction::paint(&painter, &frame, prediction_state);
            let to_screen = |p| frame.to_screen(p);
            let selected = mem.zone.as_ref().map(ZoneEdit::area_id);
            let picked = zones::draw(ui, cx.zones, to_screen, selected);
            if let Some((zone, opener)) = picked {
                mem.zone = Some(ZoneEdit::new(zone, opener));
                // The zone bar above the map is drawn before the canvas: show it next frame.
                ui.ctx().request_repaint();
            }
            // Spots first, so a camera on a spot takes the click; their pills come after the
            // cameras' pills, which keep the best places.
            let spot_pills = blind_spots(ui, cx, &frame, mem);
            let mut labels = label::Labels::inside(rect);
            labels.reserve(zoom::stack(rect));
            let mut named = Vec::new();
            msgs.extend(cameras(ui, cx, &frame, mem, &mut named, &mut focused));
            // After every chip is drawn and reserved, so no pill hides under a later chip.
            for chip in &named {
                labels.reserve(chip.rect);
            }
            let no_room = prediction::chips(&painter, &frame, prediction_state, cx, |camera| {
                cx.name(camera)
            });
            if mem.prediction_no_room != no_room {
                // The toolbar lists these and is drawn before the canvas.
                mem.prediction_no_room = no_room;
                ui.ctx().request_repaint();
            }
            for chip in &named {
                let mut pills = vec![label::Pill::name(&chip.name, chip.ink)];
                pills.extend(label::confidence(chip.level));
                pills.extend(chip.guess.map(label::Pill::guess));
                let last = label::paint(ui.painter(), &mut labels, chip.rect, &pills);
                let below = last.map_or(chip.rect, |at| chip.rect.union(at));
                mem.correct.note_anchor(&chip.camera, below);
                if let (Some(out), Some(at)) = (chip.guess, last) {
                    popover::guess(ui, at, &chip.camera, &chip.name, out, &mut mem.correct);
                }
            }
            // After the pills of the cameras, which keep their places beside an arrow.
            for mark in named.iter().filter_map(|chip| chip.facing) {
                labels.reserve(mark);
            }
            // Before the pills of the spots, so an area name stays where it is when a spot is picked.
            for zone in cx.zones {
                let outline = zones::outline(zone, to_screen);
                label::area(ui.painter(), &mut labels, outline, &zone.name);
            }
            let p = theme::palette();
            for (rect, words) in spot_pills {
                let pill = label::Pill {
                    words: &words,
                    ink: p.text,
                    edge: p.warning,
                };
                label::paint(ui.painter(), &mut labels, rect, &[pill]);
            }
            mem.correct.note_taken(rect, labels.taken());
            let said: Vec<_> = named.into_iter().map(|c| (c.name, c.spoken)).collect();
            summary_list::show(ui, rect, &said);
        },
    );
    // Stored on the outer ui: the view's id is not the same inside the scope.
    if let Some(point) = focused {
        zoom::reveal(ui, rect, &frame, site, point);
    }
    zoom::controls(ui, rect, fit, site);
    framed::legend(ui, foot, &entries);
    scale::paint(ui, foot, &frame, &cx.site.scale);
    msgs
}

/// "Map. Cameras: Gate, Shed, Yard. Blind spots: 2."
fn group_label(cx: &Ctx) -> String {
    let mut names: Vec<String> = cx
        .site
        .cameras
        .iter()
        .filter(|(view, pose)| cx.on_map(view, pose))
        .map(|(view, _)| cx.name(&view.camera))
        .collect();
    names.sort();
    names.dedup();
    fill(
        Text::SmCanvasA11y,
        &[
            ("cams", &names.join(", ")),
            ("spots", &cx.site.blind_spots.len().to_string()),
        ],
    )
}

/// One focusable, clickable box per blind spot, with a name and a size for a screen reader.
/// Gives back the boxes that get a pill and its words: a spot the owner named ("Drawn blind spot ·
/// Porch") and the picked one. The others keep a faint tint, or the map would fill with pills.
fn blind_spots(
    ui: &mut egui::Ui,
    cx: &Ctx,
    frame: &Frame,
    mem: &mut ViewState,
) -> Vec<(Rect, String)> {
    let map = ui.max_rect();
    let mut pills = Vec::new();
    for (i, entry) in cx.site.blind_spots.iter().enumerate() {
        // A spot outside the map would take the focus unseen; the side pane lists it.
        let rect = spot_rect(frame, &entry.spot.cells).filter(|rect| rect.intersects(map));
        let Some(rect) = rect else {
            continue;
        };
        let id = ui.scope_id().with(("map2d", "spot", entry.key));
        let resp = ui.interact(rect, id, Sense::click());
        set_a11y(
            ui,
            &resp,
            Role::Button,
            &words::blind_label(entry, i + 1),
            None,
        );
        if resp.clicked() {
            mem.spot = Some(entry.key);
        }
        let picked = mem.spot == Some(entry.key);
        // A spot without a pill shows under the pointer that it can be picked.
        if picked || resp.hovered() {
            let width = if picked { 2.0 } else { 1.0 };
            ui.painter().rect_stroke(
                rect,
                radius::MD,
                egui::Stroke::new(width, theme::palette().warning),
                egui::StrokeKind::Inside,
            );
        }
        let words = match canvas::spot_name(entry) {
            Some(name) => Some(format!("{} · {name}", say::drawn_spot())),
            None => picked.then(|| words::blind_name(entry, i + 1)),
        };
        pills.extend(words.map(|words| (rect, words)));
        theme::paint_focus_ring(ui, &resp, radius::MD);
    }
    pills
}

/// The screen box around `cells`, never smaller than a finger.
fn spot_rect(frame: &Frame, cells: &[(i32, i32)]) -> Option<Rect> {
    let mut it = cells.iter();
    let &(x, y) = it.next()?;
    let mut rect = cell_box(frame, x, y);
    for &(x, y) in it {
        rect = rect.union(cell_box(frame, x, y));
    }
    let grow = Vec2::splat((HIT_PX - rect.width().min(rect.height())).max(0.0) * 0.5);
    Some(rect.expand2(grow))
}

fn cell_box(frame: &Frame, x: i32, y: i32) -> Rect {
    let a = frame.to_screen(canvas::cell_corner(x, y));
    let b = frame.to_screen(canvas::cell_corner(x + 1, y + 1));
    Rect::from_two_pos(a, b)
}

/// A camera chip drawn on the canvas, with what its pills say: its name, how sure its position
/// is and, on the selected camera, the side the app guessed. `spoken` is its screen-reader name;
/// the chip and its pills are the anchor of the correction popover. `facing` is the box of its
/// arrow or "?", when it has one.
struct Named {
    rect: Rect,
    facing: Option<Rect>,
    name: String,
    ink: egui::Color32,
    level: ConfidenceLabel,
    spoken: String,
    camera: CameraKey,
    guess: Option<bool>,
}

/// One chip per camera view on the map: focusable, selectable, draggable and movable with the
/// arrow keys, named with how sure its position is. Each chip goes into `named`, for its name
/// pill and, when not sure, its confidence pill. A camera in the tray is left out. `focused`
/// gets the place (metres) of a camera that took the keyboard focus this frame.
fn cameras(
    ui: &mut egui::Ui,
    cx: &Ctx,
    frame: &Frame,
    mem: &mut ViewState,
    named: &mut Vec<Named>,
    focused: &mut Option<[f32; 2]>,
) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let p = theme::palette();
    let editable = cx.editable();
    for (view, pose) in &cx.site.cameras {
        let Ok(position) = badge::position(cx.site, &view.camera, pose) else {
            continue;
        };
        let known = cx.known(view);
        let facing = mark::of(cx, view);
        let at = match &mem.drag {
            Some((v, m)) if v == view => *m,
            _ => pose.xy.value,
        };
        let centre = frame.to_screen(at);
        let rect = Rect::from_center_size(centre, Vec2::splat(HIT_PX));
        let sense = if editable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let resp = ui.interact(rect, ui.scope_id().with(("map2d", "camera", view)), sense);
        let name = cx.name(&view.camera);
        let place = cx.place(&view.camera);
        let tag = place_label::tag(&name, &position, &place);
        let hint = if editable {
            format!("{}\n{}", tag.tip, i18n::t(Text::SmEditHint))
        } else {
            tag.tip.clone()
        };
        let ptz = cx.turns(&view.camera);
        let mut label = mark::label(&name, known, facing);
        if ptz {
            label.push_str(map2d_sweep::spoken_ptz());
        }
        let spoken = mark::a11y_name(&label, &position);
        set_a11y(ui, &resp, Role::Button, &spoken, Some(&hint));
        if mem.focus_camera.as_ref() == Some(view) || mem.correct.take_focus(&view.camera) {
            mem.focus_camera = None;
            resp.request_focus();
        }
        let resp = resp.on_hover_text(format!("{label}\n{}\n{}", tag.text, tag.tip));
        if resp.clicked() || resp.drag_started() || resp.gained_focus() {
            mem.selected = Some(view.clone());
        }
        if resp.gained_focus() {
            *focused = Some(at);
        }
        if editable {
            msgs.extend(drag(ui, &resp, frame, view, mem));
            msgs.extend(arrow_keys(ui, &resp, view, at));
        }
        let shown = mark::shown_known(cx, view);
        let (colour, square) = legend::chip(place.side, shown);
        let painter = ui.painter();
        let selected = mem.selected.as_ref() == Some(view);
        let rings = glyph::Rings { ptz, selected };
        let chip = glyph::rect(centre, rings);
        let facing = facing.and_then(|facing| mark::paint(painter, chip, facing));
        glyph::paint(painter, centre, square, colour, rings);
        theme::paint_focus_ring(ui, &resp, radius::MD);
        named.push(Named {
            rect: chip,
            facing,
            name,
            ink: if shown { p.text } else { p.text_muted },
            level: position.level,
            spoken,
            camera: view.camera.clone(),
            guess: label::guessed(&place)
                .filter(|_| editable && selected && mem.correct.is_editing()),
        });
    }
    msgs
}

/// Follows the pointer while a camera is dragged and sends the new place when it is let go.
fn drag(
    ui: &egui::Ui,
    resp: &egui::Response,
    frame: &Frame,
    view: &ViewKey,
    mem: &mut ViewState,
) -> Option<Msg> {
    if resp.dragged() {
        if let Some(pointer) = resp.interact_pointer_pos() {
            mem.drag = Some((view.clone(), frame.to_site(pointer)));
        }
        ui.ctx().request_repaint();
    }
    if resp.drag_stopped() {
        let (_, to) = mem.drag.take()?;
        return Some(edit_position(view, to));
    }
    None
}

/// With a camera focused, an arrow key moves it by one grid cell (up is +y).
pub(super) fn arrow_keys(
    ui: &egui::Ui,
    resp: &egui::Response,
    view: &ViewKey,
    at: [f32; 2],
) -> Option<Msg> {
    if !resp.has_focus() {
        return None;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            resp.id,
            egui::EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        );
    });
    let step = |key: Key| ui.input(|i| i.key_pressed(key));
    let dx = f32::from(step(Key::ArrowRight)) - f32::from(step(Key::ArrowLeft));
    let dy = f32::from(step(Key::ArrowUp)) - f32::from(step(Key::ArrowDown));
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    Some(edit_position(
        view,
        [at[0] + dx * CELL_M, at[1] + dy * CELL_M],
    ))
}

fn edit_position(view: &ViewKey, to: [f32; 2]) -> Msg {
    Msg::Sitemap(SitemapMsg::Edit(
        view.clone(),
        OwnerEdit::CameraPosition(to),
    ))
}

//! What the owner can do about a camera that is not on the map yet: take new pictures from every
//! camera, or say by hand where it stands. A button that cannot work says why under it.

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::build::{STILL_SPACING_S, STILLS_PER_CAMERA};
use eframe::egui::{self, RichText};

use super::super::super::markers::{Ctx, set_a11y};
use super::super::super::{ViewState, place};
use crate::i18n::map::map2d_place as say;
use crate::sitemap::{SitemapMsg, all_offline};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, ButtonKind, size, space, text};

/// Draws "Take more photos" and "Place by hand", each with one line under it.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    msgs: &mut Vec<Msg>,
) {
    ui.add_space(space::SM);
    let off = photos_off(cx.state);
    let help = say::more_photos_help(minutes());
    if action(ui, ButtonKind::Primary, say::more_photos(), &help, off).clicked() {
        msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
    }
    ui.add_space(space::SM);
    let off = cx.state.sitemap.read_only.then(say::read_only);
    let help = say::by_hand_help();
    let resp = action(ui, ButtonKind::Secondary, say::by_hand(), help, off);
    if resp.clicked() {
        place::start(ui.ctx(), cx, mem, view, resp.id);
    }
}

/// A button as wide as the card and, under it, `help` or the reason it is `off`.
fn action(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    help: &str,
    off: Option<&str>,
) -> egui::Response {
    let line = off.unwrap_or(help);
    let wide = egui::vec2(ui.available_width(), size::MIN_HIT);
    let button = theme::button(kind, label).min_size(wide);
    let resp = theme::add_kind(ui, kind, button, off.is_none());
    theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    set_a11y(ui, &resp, egui::Role::Button, label, Some(line));
    if off.is_some() {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_disabled());
    }
    let muted = theme::palette().text_muted;
    let line = RichText::new(line).size(text::BODY_SM).color(muted);
    // The card shortens long words; these lines must be read whole.
    ui.add(egui::Label::new(line).wrap());
    resp
}

/// Why no new pictures can be taken now; `None` when they can.
fn photos_off(state: &AppState) -> Option<&'static str> {
    let map = &state.sitemap;
    if map.read_only {
        Some(say::read_only())
    } else if map.sweep.is_active() || map.build.is_busy() {
        Some(say::busy())
    } else if all_offline(state) {
        Some(say::all_offline())
    } else {
        None
    }
}

/// How long the pictures take, in whole minutes, rounded up.
fn minutes() -> u32 {
    (u32::from(STILLS_PER_CAMERA) * u32::from(STILL_SPACING_S)).div_ceil(60)
}

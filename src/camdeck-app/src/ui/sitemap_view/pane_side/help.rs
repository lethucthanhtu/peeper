//! What the owner can do about a camera that is not on the map yet, or that the map is unsure of:
//! take new pictures from every camera, or say by hand where it stands. Each button says what it
//! does in its tooltip; the reason a button is off stands under them.

use camdeck_sitemap::ViewKey;
use camdeck_sitemap::build::{STILL_SPACING_S, STILLS_PER_CAMERA};
use eframe::egui::{self, RichText};

use super::super::super::markers::{Ctx, set_a11y};
use super::super::super::{ViewState, place};
use crate::i18n::map::{map2d_place as say, map2d_sweep};
use crate::sitemap::{SitemapMsg, all_offline};
use crate::state::Msg;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, ButtonKind, size, space, text};

/// The side of the camera icon on "Take more photos".
const ICON: f32 = 14.0;
/// The space left and right of a label, small enough for both English labels on one line.
const PAD_X: f32 = 8.0;

/// One of the two buttons.
struct Help<'a> {
    kind: ButtonKind,
    icon: Option<Icon>,
    label: &'static str,
    /// What it does: its tooltip and its screen-reader description.
    help: &'a str,
    /// Why it cannot work now.
    off: Option<&'static str>,
}

/// Draws "Take more photos" and "Place by hand" side by side (one under the other in a narrow
/// window), and under them why one is off.
pub(super) fn show(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    view: &ViewKey,
    msgs: &mut Vec<Msg>,
) {
    ui.add_space(space::SM);
    let photos = Help {
        kind: ButtonKind::Primary,
        icon: Some(Icon::Camera),
        label: say::more_photos(),
        help: &say::more_photos_help(minutes()),
        off: photos_off(cx),
    };
    let by_hand = Help {
        kind: ButtonKind::Secondary,
        icon: None,
        label: say::by_hand(),
        help: say::by_hand_help(),
        off: locked(cx),
    };
    let room = ui.available_width();
    let needs = [&photos, &by_hand].map(|it| needed(ui, it));
    let spare = room - space::SM - needs[0] - needs[1];
    let (dir, widths) = if spare >= 0.0 {
        (egui::Direction::LeftToRight, needs.map(|w| w + spare / 2.0))
    } else {
        (egui::Direction::TopDown, [room; 2])
    };
    ui.with_layout(
        egui::Layout::from_main_dir_and_cross_align(dir, egui::Align::Min),
        |ui| {
            let spacing = ui.spacing_mut();
            spacing.item_spacing = egui::Vec2::splat(space::SM);
            spacing.button_padding.x = PAD_X;
            spacing.icon_spacing = 0.0;
            if button(ui, &photos, widths[0]).clicked() {
                msgs.push(Msg::Sitemap(SitemapMsg::StartBuild));
            }
            let resp = button(ui, &by_hand, widths[1]);
            if resp.clicked() {
                place::start(ui.ctx(), cx, mem, view, resp.id, msgs);
            }
        },
    );
    let mut reasons: Vec<&str> = photos.off.into_iter().chain(by_hand.off).collect();
    reasons.dedup();
    for why in reasons {
        let muted = theme::palette().text_muted;
        let line = RichText::new(why).size(text::BODY_SM).color(muted);
        // The card shortens long words; a reason must be read whole.
        ui.add(egui::Label::new(line).wrap());
    }
    ui.add_space(space::SM);
}

/// How wide the button of `it` must be to show its whole label.
fn needed(ui: &egui::Ui, it: &Help) -> f32 {
    let font = theme::font_semibold(text::BODY_SM);
    let ink = theme::palette().text;
    let label = ui.painter().layout_no_wrap(it.label.to_owned(), font, ink);
    let icon = it.icon.map_or(0.0, |_| ICON + space::XS);
    (label.size().x + icon + 2.0 * PAD_X).ceil()
}

/// A button `width` wide.
fn button(ui: &mut egui::Ui, it: &Help, width: f32) -> egui::Response {
    let on = it.off.is_none();
    let ink = match it.kind {
        ButtonKind::Primary => theme::palette().on_accent,
        _ => theme::palette().text,
    };
    // The themed button has one text size; the smaller label goes in beside an empty one.
    // `left_text` leaves the spare room right of the label and puts each atom left of the one
    // before it, so a second spacer, added last, centres the icon and the label.
    let font = theme::font_semibold(text::BODY_SM);
    let mut atoms = egui::Atoms::new(RichText::new(it.label).font(font).color(ink));
    if let Some(icon) = it.icon {
        let room = egui::vec2(ICON + space::XS, ICON);
        atoms.push_right(egui::Atom::paint(room, move |ui: &egui::Ui, args| {
            let at = egui::Rect::from_min_size(args.rect.min, egui::Vec2::splat(ICON));
            icons::paint(ui.painter(), at, icon, ink);
        }));
    }
    atoms.push_right(egui::Atom::grow());
    let button = theme::button(it.kind, "")
        .left_text(atoms)
        .min_size(egui::vec2(width, size::MIN_HIT));
    let resp = theme::add_kind(ui, it.kind, button, on);
    theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    let line = it.off.unwrap_or(it.help);
    set_a11y(ui, &resp, egui::Role::Button, it.label, Some(line));
    if !on {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_disabled());
    }
    resp.on_hover_text(line).on_disabled_hover_text(line)
}

/// Why no new pictures can be taken now; `None` when they can.
fn photos_off(cx: &Ctx) -> Option<&'static str> {
    locked(cx).or_else(|| all_offline(cx.state).then(say::all_offline))
}

/// Why the map cannot be changed now; `None` when it can.
fn locked(cx: &Ctx) -> Option<&'static str> {
    if cx.editable() {
        None
    } else if cx.state.sitemap.read_only {
        Some(say::read_only())
    } else {
        Some(map2d_sweep::kept_while_scanning())
    }
}

/// How long the pictures take, in whole minutes, rounded up.
fn minutes() -> u32 {
    (u32::from(STILLS_PER_CAMERA) * u32::from(STILL_SPACING_S)).div_ceil(60)
}

//! The screens around the map: the empty state, the build in progress, the failure banner and
//! the shared heading, note and button helpers of the side cards.

use eframe::egui::{self, RichText};

use camdeck_sitemap::build::BuildState;

use super::markers::set_a11y;
use crate::i18n::map::map2d;
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, ButtonKind, radius, space};

fn send(msgs: &mut Vec<Msg>, m: SitemapMsg) {
    msgs.push(Msg::Sitemap(m));
}

/// A button that also tells a screen reader its name.
pub(super) fn button(ui: &mut egui::Ui, kind: ButtonKind, label: &str) -> egui::Response {
    button_if(ui, kind, label, true)
}

/// Like [`button`], but greyed out and marked disabled for a screen reader when `enabled` is false.
pub(super) fn button_if(
    ui: &mut egui::Ui,
    kind: ButtonKind,
    label: &str,
    enabled: bool,
) -> egui::Response {
    let resp = theme::add_button(ui, kind, label, enabled);
    set_a11y(ui, &resp, egui::Role::Button, label, None);
    if !enabled {
        ui.ctx()
            .accesskit_node_builder(resp.id, |node| node.set_disabled());
    }
    resp
}

/// A wrapped paragraph in the muted body colour.
pub(super) fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .size(theme::text::BODY_SM)
            .color(theme::palette().text_muted),
    );
}

/// A section title.
pub(super) fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(space::MD);
    ui.label(RichText::new(text).font(theme::font_semibold(theme::text::BODY)));
    ui.add_space(space::XS);
}

/// No map yet: a banner above the area sketch with what a built map adds (or that a camera is
/// missing first). There is no Build button: the build starts by itself once a camera is live.
pub fn empty(ui: &mut egui::Ui, has_cameras: bool) {
    note(ui, map2d::empty_body());
    note(ui, map2d::how_local());
    if has_cameras {
        note(ui, i18n::t(Key::SmEmptyHint));
    } else {
        note(ui, i18n::t(Key::SmNoCameras));
    }
}

/// The saved map could not be read: say so and offer nothing that would replace the file.
pub fn unreadable(ui: &mut egui::Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        note(ui, i18n::t(Key::SmUnreadable));
    });
}

/// The build is running: one line of progress and a Cancel button.
pub fn building(ui: &mut egui::Ui, build: &BuildState, msgs: &mut Vec<Msg>) {
    let line = match build {
        BuildState::Analysing { done, of } => fill(
            Key::SmFinding,
            &[("done", &done.to_string()), ("n", &of.to_string())],
        ),
        BuildState::Draft => i18n::t(Key::SmPlacing).to_owned(),
        _ => i18n::t(Key::SmCapturing).to_owned(),
    };
    ui.vertical_centered(|ui| {
        ui.add_space(space::LG * 2.0);
        ui.label(
            RichText::new(i18n::t(Key::SmBuildingTitle))
                .font(theme::font_semibold(theme::text::TITLE)),
        );
        ui.add_space(space::SM);
        note(ui, &line);
        ui.add_space(space::MD);
        if button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel)).clicked() {
            send(msgs, SitemapMsg::CancelBuild);
        }
    });
}

/// The build failed. The text is always the same kind sentence; the raw error stays in the log.
/// `offer_build` adds the Build map button to try again (when there is no map to rebuild from
/// the side panel).
pub fn failed(ui: &mut egui::Ui, offer_build: bool, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(egui::Stroke::new(1.0, p.danger))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(i18n::t(Key::SmFailed)).color(p.text));
            if !offer_build {
                return;
            }
            if button(ui, ButtonKind::Primary, i18n::t(Key::SmBuild)).clicked() {
                send(msgs, SitemapMsg::StartBuild);
            }
        });
}

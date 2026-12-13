//! The first 3D build on the Map screen (ADR-0073), a section of the side panel.
//!
//! It shows what the hardware gate says first. Start is off, with the reason in plain words,
//! when the gate says no (or there is no map to build from, or the map file is read-only). A
//! running build shows its stage, a progress bar and Cancel; a build that did not finish says
//! why and that the 2D map is as it was.

use eframe::egui::{self, RichText};

use super::markers::{Ctx, set_a11y};
use super::panels::{button, button_if, heading, note};
use crate::build3d::{Build3dError, Build3dMsg, Build3dState};
use crate::i18n::map::build3d::{self as say, Word};
use crate::sitemap::SitemapMsg;
use crate::state::Msg;
use crate::ui::theme::{self, ButtonKind, radius, space};

fn send(msgs: &mut Vec<Msg>, m: Build3dMsg) {
    msgs.push(Msg::Sitemap(SitemapMsg::Build3d(m)));
}

/// The 3D build section. The gate has been asked about this PC when the map appeared (see
/// `sitemap::update`), so until it answers the section says it is looking.
pub(super) fn section(ui: &mut egui::Ui, cx: &Ctx, msgs: &mut Vec<Msg>) {
    let state = &cx.state.sitemap.build3d.state;
    heading(ui, say::t(Word::Title));
    match state {
        Build3dState::Starting => {
            note(ui, say::t(Word::Starting));
            cancel(ui, msgs);
        }
        Build3dState::Running {
            stage,
            fraction,
            eta_s,
        } => {
            running(ui, stage, *fraction, *eta_s);
            cancel(ui, msgs);
        }
        Build3dState::Installing => note(ui, say::t(Word::Installing)),
        _ => idle(ui, cx, msgs),
    }
}

/// Nothing runs: the offer, the last result and the start button.
fn idle(ui: &mut egui::Ui, cx: &Ctx, msgs: &mut Vec<Msg>) {
    let b = &cx.state.sitemap.build3d;
    note(ui, say::t(Word::Intro));
    match &b.state {
        Build3dState::Done { .. } => {
            ui.add_space(space::XS);
            ui.label(
                RichText::new(say::t(Word::Done))
                    .size(theme::text::BODY_SM)
                    .color(theme::palette().success),
            );
        }
        Build3dState::Failed { error, .. } => failure(ui, error),
        _ => {}
    }
    let blocker = b.blocker(cx.state.sitemap.site.is_some(), cx.state.sitemap.read_only);
    let reason = blocker.map(say::blocker);
    match &reason {
        Some(text) => note(ui, text),
        None => note(ui, say::t(Word::Ready)),
    }
    ui.add_space(space::SM);
    let failed = matches!(b.state, Build3dState::Failed { .. });
    let label = say::t(if failed { Word::Retry } else { Word::Start });
    let resp = button_if(ui, ButtonKind::Secondary, label, reason.is_none());
    if let Some(text) = &reason {
        set_a11y(ui, &resp, egui::Role::Button, label, Some(text));
    }
    if resp.clicked() && reason.is_none() {
        send(msgs, Build3dMsg::Start);
    }
}

/// A run that ended without a map. A stop the owner asked for is calm; the rest stand out.
fn failure(ui: &mut egui::Ui, error: &Build3dError) {
    let text = say::failure(error);
    if matches!(error, Build3dError::Cancelled) {
        ui.add_space(space::XS);
        note(ui, &text);
        return;
    }
    let p = theme::palette();
    ui.add_space(space::XS);
    egui::Frame::new()
        .fill(p.danger_bg)
        .stroke(egui::Stroke::new(1.0, p.danger))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(&text).color(p.text));
        });
}

/// The stage, its progress bar and the time left.
fn running(ui: &mut egui::Ui, stage: &str, fraction: f32, eta_s: Option<u32>) {
    let p = theme::palette();
    let line = say::progress_line(say::stage(stage), fraction);
    ui.label(RichText::new(&line).color(p.text));
    let bar = ui.add(
        egui::ProgressBar::new(fraction.clamp(0.0, 1.0))
            .desired_height(6.0)
            .fill(p.accent),
    );
    set_a11y(
        ui,
        &bar,
        egui::Role::ProgressIndicator,
        say::t(Word::ProgressName),
        Some(&line),
    );
    if let Some(s) = eta_s {
        note(ui, &say::eta(s));
    }
}

/// Cancel, and what it keeps.
fn cancel(ui: &mut egui::Ui, msgs: &mut Vec<Msg>) {
    ui.add_space(space::SM);
    if button(ui, ButtonKind::Secondary, say::t(Word::Cancel)).clicked() {
        send(msgs, Build3dMsg::Cancel);
    }
    note(ui, say::t(Word::CancelHint));
}

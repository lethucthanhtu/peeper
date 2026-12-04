//! UI: the update dialog (ADR-0035, Hearth `screen=update`).
//!
//! Release notes first, then the SHA-256 notice, a progress bar while the installer downloads, and
//! one primary action, "Install and restart", next to "Later". The state lives in
//! [`AppState::update`]; this file only draws it and turns clicks into [`Msg`]s.

use eframe::egui;

use super::icons::{self, Icon};
use super::{modal, theme};
use crate::brand;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, UpdateStatus};
use crate::update::Release;

const LOGO_SIZE: f32 = 44.0;
const NOTES_MAX_HEIGHT: f32 = 220.0;
const CHECK_SIZE: f32 = 12.0;

/// The logo texture, made on first use.
#[derive(Default)]
pub struct UpdateDialogState {
    logo: Option<egui::TextureHandle>,
}

impl UpdateDialogState {
    pub fn request_focus(&mut self) {}
}

/// The release the dialog is about, if any.
fn release(state: &AppState) -> Option<&Release> {
    match &state.update {
        UpdateStatus::Available(r)
        | UpdateStatus::Ready(r, _)
        | UpdateStatus::Downloading { release: r, .. } => Some(r),
        _ => None,
    }
}

/// The release notes as bullet lines: Markdown list markers and headings are dropped.
pub fn note_lines(notes: &str) -> Vec<&str> {
    notes
        .lines()
        .map(|l| l.trim())
        .map(|l| l.trim_start_matches(['-', '*', '+']).trim_start())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

pub fn show_body(ui: &mut egui::Ui, state: &AppState, mem: &mut UpdateDialogState) -> Vec<Msg> {
    if mem.logo.is_none()
        && let Some(img) = brand::logo_image()
    {
        mem.logo = Some(ui.ctx().load_texture(
            "peeper-logo-update",
            img,
            egui::TextureOptions::LINEAR,
        ));
    }
    let p = theme::palette();
    let muted = |ui: &mut egui::Ui, text: &str| {
        ui.label(
            egui::RichText::new(text)
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_muted),
        )
    };
    let Some(r) = release(state) else {
        let text = match &state.update {
            UpdateStatus::Installing => i18n::t(Key::UpdateInstalling).to_owned(),
            UpdateStatus::Failed(e) => i18n::update_failed(e),
            _ => i18n::t(Key::UpdateUpToDate).to_owned(),
        };
        ui.label(text);
        return Vec::new();
    };
    let version = r.version.to_string();
    ui.horizontal(|ui| {
        if let Some(logo) = &mem.logo {
            ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(LOGO_SIZE, LOGO_SIZE)));
        }
        ui.add_space(theme::space::MD);
        ui.vertical(|ui| {
            let title = match &state.update {
                UpdateStatus::Ready(..) => i18n::update_ready(&version),
                _ => i18n::update_available(&version),
            };
            ui.label(
                egui::RichText::new(title)
                    .font(theme::font(theme::text::TITLE))
                    .strong()
                    .color(p.text),
            );
            muted(ui, &i18n::about_version(env!("CARGO_PKG_VERSION")));
        });
    });
    ui.add_space(theme::space::MD);
    let lines = note_lines(&r.notes);
    if !lines.is_empty() {
        ui.label(
            egui::RichText::new(i18n::t(Key::UpdateNotes).to_uppercase())
                .font(theme::font(theme::text::CAPTION))
                .strong()
                .color(p.text_muted),
        );
        ui.add_space(theme::space::XS);
        egui::ScrollArea::vertical()
            .max_height(NOTES_MAX_HEIGHT)
            .id_salt("camdeck.update.notes")
            .show(ui, |ui| {
                for line in lines {
                    ui.horizontal_top(|ui| {
                        check_mark(ui, p.success);
                        ui.add_space(theme::space::XS);
                        ui.add(egui::Label::new(egui::RichText::new(line).color(p.text)).wrap());
                    });
                }
            });
        ui.add_space(theme::space::SM);
    }
    ui.horizontal(|ui| {
        icons::glyph(ui, Icon::Shield, CHECK_SIZE, p.text_muted);
        ui.add_space(theme::space::XS);
        muted(ui, i18n::t(Key::UpdateVerified));
    });
    match &state.update {
        UpdateStatus::Downloading { done, .. } => {
            ui.add_space(theme::space::SM);
            let total = r.msi.size.max(1);
            let fraction = (*done as f32 / total as f32).clamp(0.0, 1.0);
            ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_height(6.0)
                    .fill(p.accent),
            );
            muted(ui, &i18n::update_progress(*done, r.msi.size));
        }
        UpdateStatus::Failed(e) => {
            ui.add_space(theme::space::SM);
            ui.label(
                egui::RichText::new(i18n::update_failed(e))
                    .font(theme::font(theme::text::CAPTION))
                    .color(p.danger),
            );
        }
        _ => {}
    }
    Vec::new()
}

/// A small check mark drawn with lines (fonts may lack the glyph).
fn check_mark(ui: &mut egui::Ui, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(CHECK_SIZE, CHECK_SIZE + 4.0),
        egui::Sense::hover(),
    );
    let r = egui::Rect::from_min_size(
        rect.min + egui::vec2(0.0, 3.0),
        egui::vec2(CHECK_SIZE, CHECK_SIZE),
    );
    let pt = |x: f32, y: f32| r.min + egui::vec2(x * r.width(), y * r.height());
    ui.painter().line(
        vec![pt(0.15, 0.55), pt(0.4, 0.8), pt(0.85, 0.25)],
        egui::Stroke::new(1.5, color),
    );
}

/// "Later" and "Install and restart". The primary button stays off while an install the user
/// asked for is already on its way.
pub fn show_footer(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let primary = match &state.update {
        UpdateStatus::Ready(..) => Some(Msg::InstallUpdate),
        UpdateStatus::Available(_) | UpdateStatus::Downloading { install: false, .. } => {
            Some(Msg::DownloadUpdate)
        }
        _ => None,
    };
    let actions = [
        theme::DialogAction::secondary(i18n::t(Key::UpdateLater)),
        theme::DialogAction::primary(i18n::t(Key::UpdateInstallRestart)).enabled(primary.is_some()),
    ];
    match theme::dialog_actions(ui, &actions) {
        Some(0) => vec![Msg::CloseDialog],
        Some(1) => primary.into_iter().collect(),
        _ => Vec::new(),
    }
}

/// The update dialog as a modal window. `ModalSpec` comes from the caller.
pub fn show(
    ctx: &egui::Context,
    popups: &mut modal::PopupManager,
    spec: modal::ModalSpec<'_>,
    state: &AppState,
    mem: &mut UpdateDialogState,
) -> (Vec<Msg>, bool) {
    let out = modal::show_window(
        ctx,
        popups,
        spec,
        mem,
        |ui, mem| show_body(ui, state, mem),
        |ui, _mem, mut body_msgs| {
            body_msgs.extend(show_footer(ui, state));
            body_msgs
        },
    );
    (out.value.unwrap_or_default(), out.closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Asset, UpdateError, VerifiedMsi, Version};

    #[test]
    fn notes_become_bullet_lines() {
        let notes = "## What's new\n- PTZ schedules\n* Bigger pictures\n\n  + Battery cameras\n";
        assert_eq!(
            note_lines(notes),
            ["PTZ schedules", "Bigger pictures", "Battery cameras"]
        );
    }

    fn rel() -> Release {
        let asset = |name: &str| Asset {
            name: name.into(),
            url: format!("https://example.invalid/{name}"),
            size: 2048,
        };
        Release {
            version: Version::parse("9.9.9").unwrap().0,
            notes: "- One\n- Two".into(),
            page_url: String::new(),
            msi: asset("Peeper-9.9.9-x64.msi"),
            sha256: asset("Peeper-9.9.9-x64.msi.sha256"),
        }
    }

    fn render(status: UpdateStatus) -> Vec<Msg> {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.update = status;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = UpdateDialogState::default();
        let mut msgs = Vec::new();
        for _ in 0..2 {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                msgs = show_body(ui, &state, &mut mem);
                msgs.extend(show_footer(ui, &state));
            });
        }
        msgs
    }

    #[test]
    fn the_dialog_renders_in_every_state_without_messages() {
        let msi = VerifiedMsi {
            path: "E:\\unused\\Peeper-9.9.9-x64.msi".into(),
            size: 2048,
            sha256: "ab".repeat(32),
        };
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Available(rel()),
            UpdateStatus::Downloading {
                release: rel(),
                done: 1024,
                install: false,
            },
            UpdateStatus::Ready(rel(), msi),
            UpdateStatus::Installing,
            UpdateStatus::Failed(UpdateError::HashMismatch),
        ] {
            assert!(render(status).is_empty());
        }
    }
}

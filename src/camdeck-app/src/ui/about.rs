//! UI: About Peeper and the update check.
//!
//! Shows the logo, the version, who made Peeper with links, the licence and notices, and the
//! "Check for updates" flow. The state of the check lives in [`AppState::update`]; this file only
//! draws it and turns clicks into [`Msg`]s. Every user-visible string goes through
//! [`crate::i18n`].

use eframe::egui;

use super::{modal, theme};
use crate::brand;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, UpdateStatus};

pub const AUTHOR_EMAIL: &str = "lethucthanhtu@gmail.com";
pub const AUTHOR_WEBSITE: &str = "https://lttt.dev";
pub const AUTHOR_GITHUB: &str = "https://github.com/lethucthanhtu";
/// The licence text on the SPDX site (the repository has no LICENSE file yet).
pub const LICENSE_URL: &str = "https://spdx.org/licenses/MIT.html";
const LOGO_SIZE: f32 = 72.0;
const NOTES_MAX_HEIGHT: f32 = 160.0;

/// The `mailto:` link of the author.
pub fn mailto() -> String {
    format!("mailto:{AUTHOR_EMAIL}")
}

/// The logo texture, made on first use.
#[derive(Default)]
pub struct AboutState {
    logo: Option<egui::TextureHandle>,
}

impl AboutState {
    pub fn reset(&mut self) {}

    pub fn request_focus(&mut self) {}
}

pub fn show_footer(ui: &mut egui::Ui) -> Vec<Msg> {
    let clicked = theme::dialog_actions(ui, &[theme::DialogAction::secondary(i18n::t(Key::Close))]);
    if clicked == Some(0) {
        vec![Msg::CloseDialog]
    } else {
        Vec::new()
    }
}

pub fn show_body(ui: &mut egui::Ui, state: &AppState, mem: &mut AboutState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if mem.logo.is_none()
        && let Some(img) = brand::logo_image()
    {
        mem.logo = Some(
            ui.ctx()
                .load_texture("peeper-logo", img, egui::TextureOptions::LINEAR),
        );
    }
    ui.horizontal(|ui| {
        if let Some(logo) = &mem.logo {
            ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(LOGO_SIZE, LOGO_SIZE)));
        }
        ui.vertical(|ui| {
            ui.heading(brand::APP_NAME);
            ui.label(i18n::about_version(env!("CARGO_PKG_VERSION")));
            ui.label(i18n::t(Key::AboutMadeBy));
        });
    });
    ui.add_space(theme::space::SM);
    egui::Grid::new("camdeck.about.links")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label(i18n::t(Key::AboutEmail));
            ui.hyperlink_to(AUTHOR_EMAIL, mailto());
            ui.end_row();
            ui.label(i18n::t(Key::AboutWebsite));
            ui.hyperlink_to(AUTHOR_WEBSITE, AUTHOR_WEBSITE);
            ui.end_row();
            ui.label(i18n::t(Key::AboutGithub));
            ui.hyperlink_to(AUTHOR_GITHUB, AUTHOR_GITHUB);
            ui.end_row();
        });
    ui.add_space(theme::space::SM);
    ui.hyperlink_to(i18n::t(Key::AboutLicense), LICENSE_URL);
    if ui.link(i18n::t(Key::AboutNotices)).clicked() {
        msgs.push(Msg::OpenNotices);
    }
    ui.separator();
    msgs.extend(update_section(ui, state));
    msgs
}

fn update_section(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let busy = matches!(
        state.update,
        UpdateStatus::Checking | UpdateStatus::Downloading(_) | UpdateStatus::Installing
    );
    if ui
        .add_enabled(
            !busy,
            theme::button(theme::ButtonKind::Secondary, i18n::t(Key::UpdateCheck)),
        )
        .clicked()
    {
        msgs.push(Msg::CheckForUpdates);
    }
    ui.add_space(theme::space::XS);
    match &state.update {
        UpdateStatus::Idle => {}
        UpdateStatus::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(i18n::t(Key::UpdateChecking));
            });
        }
        UpdateStatus::UpToDate => {
            ui.label(i18n::t(Key::UpdateUpToDate));
        }
        UpdateStatus::NoReleases => {
            ui.label(i18n::t(Key::UpdateNoReleases));
        }
        UpdateStatus::Available(r) => {
            ui.strong(i18n::update_available(&r.version.to_string()));
            notes(ui, &r.notes);
            ui.horizontal(|ui| {
                if ui
                    .add(theme::button(
                        theme::ButtonKind::Primary,
                        i18n::t(Key::UpdateDownload),
                    ))
                    .clicked()
                {
                    msgs.push(Msg::DownloadUpdate);
                }
                ui.hyperlink_to(i18n::t(Key::UpdateReleasePage), &r.page_url);
            });
        }
        UpdateStatus::Downloading(r) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(i18n::update_downloading(&r.version.to_string()));
            });
        }
        UpdateStatus::Installing => {
            ui.label(i18n::t(Key::UpdateInstalling));
        }
        UpdateStatus::Failed(e) => {
            ui.colored_label(theme::palette().danger, i18n::update_failed(e));
        }
    }
    msgs
}

fn notes(ui: &mut egui::Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.add_space(theme::space::XS);
    ui.label(egui::RichText::new(i18n::t(Key::UpdateNotes)).strong());
    egui::ScrollArea::vertical()
        .max_height(NOTES_MAX_HEIGHT)
        .id_salt("camdeck.about.notes")
        .show(ui, |ui| {
            ui.label(text);
        });
}

/// The About dialog as a modal window. `ModalSpec` comes from the caller.
pub fn show(
    ctx: &egui::Context,
    popups: &mut modal::PopupManager,
    spec: modal::ModalSpec<'_>,
    state: &AppState,
    mem: &mut AboutState,
) -> (Vec<Msg>, bool) {
    let out = modal::show_window(
        ctx,
        popups,
        spec,
        mem,
        |ui, mem| show_body(ui, state, mem),
        |ui, _mem, mut body_msgs| {
            body_msgs.extend(show_footer(ui));
            body_msgs
        },
    );
    (out.value.unwrap_or_default(), out.closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_credit_links_are_the_ones_the_owner_gave() {
        assert_eq!(mailto(), "mailto:lethucthanhtu@gmail.com");
        assert_eq!(AUTHOR_WEBSITE, "https://lttt.dev");
        assert_eq!(AUTHOR_GITHUB, "https://github.com/lethucthanhtu");
    }

    #[test]
    fn the_credit_is_in_both_languages() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            assert!(i18n::tr(lang, Key::AboutMadeBy).contains("Le Thuc Thanh Tu"));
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
        let mut mem = AboutState::default();
        let mut msgs = Vec::new();
        for _ in 0..2 {
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                msgs = show_body(ui, &state, &mut mem);
            });
        }
        msgs
    }

    #[test]
    fn the_about_body_renders_in_every_update_state_without_messages() {
        use crate::update::UpdateError;
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::NoReleases,
            UpdateStatus::Installing,
            UpdateStatus::Failed(UpdateError::HashMismatch),
        ] {
            assert!(render(status).is_empty());
        }
    }
}

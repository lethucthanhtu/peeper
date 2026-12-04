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
    let p = theme::palette();
    ui.horizontal(|ui| {
        if let Some(logo) = &mem.logo {
            ui.add(egui::Image::new(logo).fit_to_exact_size(egui::vec2(LOGO_SIZE, LOGO_SIZE)));
        }
        ui.add_space(theme::space::MD);
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(brand::APP_NAME)
                    .font(theme::font(theme::text::DISPLAY))
                    .strong()
                    .color(p.text),
            );
            caption(ui, &i18n::about_version(env!("CARGO_PKG_VERSION")));
            caption(ui, i18n::t(Key::AboutMadeBy));
        });
    });
    ui.add_space(theme::space::LG);
    theme::settings_group(ui, |ui| {
        theme::settings_row(ui, i18n::t(Key::AboutEmail), None, |ui| {
            ui.hyperlink_to(AUTHOR_EMAIL, mailto());
        });
        theme::settings_divider(ui);
        theme::settings_row(ui, i18n::t(Key::AboutWebsite), None, |ui| {
            ui.hyperlink_to(AUTHOR_WEBSITE, AUTHOR_WEBSITE);
        });
        theme::settings_divider(ui);
        theme::settings_row(ui, i18n::t(Key::AboutGithub), None, |ui| {
            ui.hyperlink_to(AUTHOR_GITHUB, AUTHOR_GITHUB);
        });
    });
    ui.add_space(theme::space::SM);
    ui.horizontal(|ui| {
        ui.hyperlink_to(i18n::t(Key::AboutLicense), LICENSE_URL);
        ui.add_space(theme::space::MD);
        if ui.link(i18n::t(Key::AboutNotices)).clicked() {
            msgs.push(Msg::OpenNotices);
        }
    });
    ui.add_space(theme::space::LG);
    theme::settings_group(ui, |ui| {
        msgs.extend(update_section(ui, state));
    });
    msgs
}

/// A caption-sized, muted line of text.
fn caption(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(
        egui::RichText::new(text)
            .font(theme::font(theme::text::CAPTION))
            .color(theme::palette().text_muted),
    )
}

fn update_section(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let busy = matches!(
        state.update,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    );
    let status: Option<String> = match &state.update {
        UpdateStatus::Idle
        | UpdateStatus::Available(_)
        | UpdateStatus::Ready(..)
        | UpdateStatus::Failed(_) => None,
        UpdateStatus::Checking => Some(i18n::t(Key::UpdateChecking).to_owned()),
        UpdateStatus::UpToDate => Some(i18n::t(Key::UpdateUpToDate).to_owned()),
        UpdateStatus::NoReleases => Some(i18n::t(Key::UpdateNoReleases).to_owned()),
        UpdateStatus::Downloading { release, .. } => {
            Some(i18n::update_downloading(&release.version.to_string()))
        }
        UpdateStatus::Installing => Some(i18n::t(Key::UpdateInstalling).to_owned()),
    };
    ui.add_space(theme::space::XS);
    ui.horizontal(|ui| {
        if theme::add_button(
            ui,
            theme::ButtonKind::Secondary,
            i18n::t(Key::UpdateCheck),
            !busy,
        )
        .clicked()
        {
            msgs.push(Msg::CheckForUpdates);
        }
        if busy {
            ui.add_space(theme::space::SM);
            ui.spinner();
        }
        if let Some(status) = &status {
            ui.add_space(theme::space::SM);
            caption(ui, status);
        }
    });
    ui.add_space(theme::space::XS);
    match &state.update {
        UpdateStatus::Available(r) => {
            theme::settings_divider(ui);
            ui.add_space(theme::space::XS);
            ui.label(
                egui::RichText::new(i18n::update_available(&r.version.to_string()))
                    .font(theme::font(theme::text::TITLE))
                    .strong(),
            );
            notes(ui, &r.notes);
            ui.add_space(theme::space::SM);
            ui.horizontal(|ui| {
                if theme::add_button(
                    ui,
                    theme::ButtonKind::Primary,
                    i18n::t(Key::UpdateDownload),
                    true,
                )
                .clicked()
                {
                    msgs.push(Msg::DownloadUpdate);
                }
                ui.add_space(theme::space::SM);
                ui.hyperlink_to(i18n::t(Key::UpdateReleasePage), &r.page_url);
            });
            ui.add_space(theme::space::XS);
        }
        UpdateStatus::Ready(r, _) => {
            theme::settings_divider(ui);
            ui.add_space(theme::space::XS);
            ui.label(
                egui::RichText::new(i18n::update_ready(&r.version.to_string()))
                    .font(theme::font(theme::text::TITLE))
                    .strong(),
            );
            ui.add_space(theme::space::SM);
            if theme::add_button(
                ui,
                theme::ButtonKind::Primary,
                i18n::t(Key::UpdateView),
                true,
            )
            .clicked()
            {
                msgs.push(Msg::OpenUpdate);
            }
            ui.add_space(theme::space::XS);
        }
        UpdateStatus::Failed(e) => {
            theme::settings_divider(ui);
            ui.add_space(theme::space::XS);
            ui.label(
                egui::RichText::new(i18n::update_failed(e))
                    .font(theme::font(theme::text::CAPTION))
                    .color(theme::palette().danger),
            );
            ui.add_space(theme::space::XS);
        }
        _ => {}
    }
    msgs
}

fn notes(ui: &mut egui::Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.add_space(theme::space::XS);
    caption(ui, i18n::t(Key::UpdateNotes));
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

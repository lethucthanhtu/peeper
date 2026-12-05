//! UI: About Peeper and the update check.
//!
//! Hearth centred layout: 72 px brand mark, wordmark, version + live status chip, tagline,
//! centred update/notices/licence actions, subtle author links, "Built with" technology chips,
//! and local-privacy footer. The state of the update check lives in [`AppState::update`]; this
//! module only draws it and turns clicks into [`Msg`]s. Every user-visible string goes through
//! [`crate::i18n`].

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};

use super::icons::{self, Icon};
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
const NOTES_MAX_HEIGHT: f32 = 150.0;
const STACK_CHIPS: [&str; 5] = ["egui", "tract", "YOLOX-nano", "FFmpeg", "Rust"];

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

    ui.vertical_centered(|ui| {
        ui.add_space(theme::space::MD);
        if let Some(logo) = &mem.logo {
            ui.add(
                egui::Image::new(logo)
                    .fit_to_exact_size(egui::vec2(LOGO_SIZE, LOGO_SIZE))
                    .corner_radius(CornerRadius::same(16)),
            );
        }
        ui.add_space(theme::space::MD);
        ui.label(
            RichText::new(brand::APP_NAME)
                .font(theme::font(26.0))
                .strong()
                .color(p.text),
        );
        ui.add_space(theme::space::XS);

        // Version + status chip row.
        version_row(ui, state);

        ui.add_space(theme::space::MD);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width().min(330.0), 0.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(i18n::t(Key::AboutTagline))
                        .font(theme::font(theme::text::BODY))
                        .color(p.text),
                );
            },
        );

        ui.add_space(theme::space::LG);
        action_rows(ui, state, &mut msgs);
    });

    // Inline update-available or failure detail card when relevant.
    update_details(ui, state, &mut msgs);

    ui.add_space(theme::space::LG);
    theme::settings_divider(ui);
    ui.add_space(theme::space::MD);

    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new(i18n::t(Key::AboutBuiltWith).to_uppercase())
                .font(theme::font(theme::text::CAPTION))
                .strong()
                .color(p.text_muted),
        );
        ui.add_space(theme::space::SM);
        centered_stack_chips(ui);

        ui.add_space(theme::space::MD);
        ui.label(
            RichText::new(i18n::t(Key::AboutFooterPrivacy))
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_muted),
        );

        ui.add_space(theme::space::SM);
        ui.label(
            RichText::new(i18n::t(Key::AboutMadeBy))
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_faint),
        );
        ui.add_space(2.0);
        centered_author_links(ui);
        ui.add_space(theme::space::SM);
    });

    msgs
}

fn version_row(ui: &mut egui::Ui, state: &AppState) {
    let p = theme::palette();
    let version = i18n::about_version(env!("CARGO_PKG_VERSION"));
    let busy = matches!(
        state.update,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    );
    let chip_text: Option<(Option<Icon>, String)> = match &state.update {
        UpdateStatus::UpToDate => Some((
            Some(Icon::Check),
            i18n::t(Key::AboutUpToDateChip).to_owned(),
        )),
        UpdateStatus::Checking => Some((None, i18n::t(Key::UpdateChecking).to_owned())),
        UpdateStatus::NoReleases => Some((None, i18n::t(Key::UpdateNoReleases).to_owned())),
        UpdateStatus::Downloading { release, .. } => {
            Some((None, i18n::update_downloading(&release.version.to_string())))
        }
        UpdateStatus::Installing => Some((None, i18n::t(Key::UpdateInstalling).to_owned())),
        UpdateStatus::Idle
        | UpdateStatus::Available(_)
        | UpdateStatus::Ready(..)
        | UpdateStatus::Failed(_) => None,
    };

    let ver_galley = ui.painter().layout_no_wrap(
        version.clone(),
        theme::font(theme::text::BODY),
        p.text_muted,
    );
    let chip_w = chip_text.as_ref().map_or(0.0, |(ic, t)| {
        let g = ui
            .painter()
            .layout_no_wrap(t.clone(), theme::font(theme::text::CAPTION), p.text);
        let ic_w = if ic.is_some() { 18.0 } else { 0.0 };
        let spin_w = if busy { 18.0 } else { 0.0 };
        theme::space::SM + 20.0 + ic_w + spin_w + g.size().x
    });
    let total_w = (ver_galley.size().x + chip_w).min(ui.available_width());

    ui.allocate_ui_with_layout(
        egui::vec2(total_w, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            ui.label(
                RichText::new(&version)
                    .font(theme::font(theme::text::BODY))
                    .color(p.text_muted),
            );
            if busy {
                ui.spinner();
            }
            if let Some((ic, text)) = chip_text {
                theme::static_chip(ui, ic, &text, false);
            }
        },
    );
}

fn action_rows(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    let busy = matches!(
        state.update,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    );

    // Measure first row: "Check for updates" button + "Third-party notices" link.
    let btn_label = i18n::t(Key::UpdateCheck);
    let notices_label = i18n::t(Key::AboutNotices);
    let license_label = i18n::t(Key::AboutLicenseShort);

    let btn_w = ui
        .painter()
        .layout_no_wrap(btn_label.to_owned(), theme::font(theme::text::BODY), p.text)
        .size()
        .x
        + 42.0;
    let notices_w = ui
        .painter()
        .layout_no_wrap(
            notices_label.to_owned(),
            theme::font(theme::text::BODY),
            p.accent,
        )
        .size()
        .x
        + 24.0;
    let row1_w = (btn_w + theme::space::MD + notices_w).min(ui.available_width());

    ui.allocate_ui_with_layout(
        egui::vec2(row1_w, theme::size::DIALOG_BUTTON_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            if theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                Some(Icon::Refresh),
                btn_label,
                false,
                !busy,
            )
            .clicked()
            {
                msgs.push(Msg::CheckForUpdates);
            }
            if icon_link(ui, NOTICES_ICON, notices_label).clicked() {
                msgs.push(Msg::OpenNotices);
            }
        },
    );

    ui.add_space(theme::space::SM);
    let license_w = ui
        .painter()
        .layout_no_wrap(
            license_label.to_owned(),
            theme::font(theme::text::BODY),
            p.accent,
        )
        .size()
        .x
        + 24.0;
    ui.allocate_ui_with_layout(
        egui::vec2(license_w.min(ui.available_width()), 22.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            if icon_link(ui, LICENCE_ICON, license_label).clicked() {
                ui.ctx()
                    .open_url(egui::OpenUrl::new_tab(LICENSE_URL.to_owned()));
            }
        },
    );
}

/// "Third-party notices" opens a local file: an info glyph.
const NOTICES_ICON: Icon = Icon::Info;
/// "Licences" opens the licence page on the web: the link glyph.
const LICENCE_ICON: Icon = Icon::Link;

fn icon_link(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let p = theme::palette();
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::font(theme::text::BODY), p.accent);
    let size = egui::vec2(
        14.0 + 6.0 + galley.size().x + 4.0,
        galley.size().y.max(20.0),
    );
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, label));
    if ui.is_rect_visible(rect) {
        let fg = if resp.hovered() {
            p.accent_fill_hover
        } else {
            p.accent
        };
        let ic_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 7.0, rect.center().y),
            egui::vec2(13.0, 13.0),
        );
        icons::paint(ui.painter(), ic_rect, icon, fg);
        let text_pos = egui::pos2(rect.left() + 20.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, fg);
        if resp.hovered() {
            let y = rect.bottom() - 1.0;
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 20.0, y),
                    egui::pos2(rect.right() - 4.0, y),
                ],
                Stroke::new(1.0, fg),
            );
        }
        theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn update_details(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    match &state.update {
        UpdateStatus::Available(r) => {
            ui.add_space(theme::space::MD);
            egui::Frame::new()
                .fill(p.bg_rail)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(theme::radius::MODAL)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(i18n::update_available(&r.version.to_string()))
                            .font(theme::font(theme::text::TITLE))
                            .strong()
                            .color(p.text),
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
                });
        }
        UpdateStatus::Ready(r, _) => {
            ui.add_space(theme::space::MD);
            egui::Frame::new()
                .fill(p.bg_rail)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(theme::radius::MODAL)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(i18n::update_ready(&r.version.to_string()))
                            .font(theme::font(theme::text::TITLE))
                            .strong()
                            .color(p.text),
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
                });
        }
        UpdateStatus::Failed(e) => {
            ui.add_space(theme::space::MD);
            egui::Frame::new()
                .fill(p.danger_bg)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(theme::radius::CONTROL)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(i18n::update_failed(e))
                            .font(theme::font(theme::text::CAPTION))
                            .color(p.danger),
                    );
                });
        }
        _ => {}
    }
}

fn centered_stack_chips(ui: &mut egui::Ui) {
    let p = theme::palette();
    let gap = 6.0;
    let total_w: f32 = STACK_CHIPS
        .iter()
        .map(|tech| {
            let g = ui.painter().layout_no_wrap(
                (*tech).to_owned(),
                theme::font(theme::text::CAPTION),
                p.text,
            );
            (g.size().x + 20.0).ceil()
        })
        .sum::<f32>()
        + gap * (STACK_CHIPS.len().saturating_sub(1) as f32);

    if total_w <= ui.available_width() {
        ui.allocate_ui_with_layout(
            egui::vec2(total_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for tech in STACK_CHIPS {
                    theme::static_chip(ui, None, tech, false);
                }
            },
        );
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
            for tech in STACK_CHIPS {
                theme::static_chip(ui, None, tech, false);
            }
        });
    }
}

fn centered_author_links(ui: &mut egui::Ui) {
    let p = theme::palette();
    let items = [
        (i18n::t(Key::AboutEmail), mailto()),
        (i18n::t(Key::AboutWebsite), AUTHOR_WEBSITE.to_owned()),
        (i18n::t(Key::AboutGithub), AUTHOR_GITHUB.to_owned()),
    ];
    let sep = " · ";
    let sep_w = ui
        .painter()
        .layout_no_wrap(
            sep.to_owned(),
            theme::font(theme::text::CAPTION),
            p.text_faint,
        )
        .size()
        .x;
    let total_w: f32 = items
        .iter()
        .map(|(label, _)| {
            ui.painter()
                .layout_no_wrap(
                    (*label).to_owned(),
                    theme::font(theme::text::CAPTION),
                    p.accent,
                )
                .size()
                .x
                + 2.0
        })
        .sum::<f32>()
        + sep_w * 2.0
        + 12.0;

    ui.allocate_ui_with_layout(
        egui::vec2(total_w.min(ui.available_width()), 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, (label, url)) in items.iter().enumerate() {
                if i > 0 {
                    ui.label(
                        RichText::new(sep)
                            .font(theme::font(theme::text::CAPTION))
                            .color(p.text_faint),
                    );
                }
                ui.hyperlink_to(
                    RichText::new(*label)
                        .font(theme::font(theme::text::CAPTION))
                        .color(p.accent),
                    url,
                );
            }
        },
    );
}

fn notes(ui: &mut egui::Ui, text: &str) {
    if text.is_empty() {
        return;
    }
    ui.add_space(theme::space::XS);
    ui.label(
        RichText::new(i18n::t(Key::UpdateNotes))
            .font(theme::font(theme::text::CAPTION))
            .color(theme::palette().text_muted),
    );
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
    let show_footer_bar = spec.show_footer;
    let out = modal::show_window(
        ctx,
        popups,
        spec,
        mem,
        |ui, mem| show_body(ui, state, mem),
        |ui, _mem, mut body_msgs| {
            if show_footer_bar {
                body_msgs.extend(show_footer(ui));
            }
            body_msgs
        },
    );
    (out.value.unwrap_or_default(), out.closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notices_and_licence_links_use_different_glyphs() {
        assert_ne!(NOTICES_ICON, LICENCE_ICON);
    }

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

    #[test]
    fn about_renders_hearth_chips_and_up_to_date_badge() {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.update = UpdateStatus::UpToDate;
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut mem = AboutState::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(440.0, 580.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let _ = show_body(ui, &state, &mut mem);
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in &out.shapes {
            if let egui::epaint::Shape::Text(t) = &clipped.shape {
                texts.push(t.galley.text().to_owned());
            }
        }
        for tech in STACK_CHIPS {
            assert!(
                texts.iter().any(|t| t == tech),
                "expected stack chip {tech:?} in {texts:?}"
            );
        }
        assert!(
            texts.iter().any(|t| t == i18n::t(Key::AboutUpToDateChip)),
            "expected up-to-date chip in {texts:?}"
        );
    }
}

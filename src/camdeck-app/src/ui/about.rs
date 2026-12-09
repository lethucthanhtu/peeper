//! UI: About Peeper and the update check.
//!
//! Hearth layout: centred hero (72 px decorative brand mark, wordmark, version + copy version info
//! button + live update status, licence name, tagline, Check for updates action), grouped project
//! and policy link cards (all external URLs live in [`crate::links`] and open through the
//! HTTPS-only opener), "Built with" technology chips, and local-privacy footer. The state of the
//! update check lives in [`AppState::update`]; this module only draws it and turns clicks into
//! [`Msg`]s. A found or downloaded update gets one compact card here with a "View update" button
//! that opens the update dialog, the single place with notes, progress and the install button. Every user-visible string goes through [`crate::i18n`].

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};

use super::copy_button;
use super::icons::{self, Icon};
use super::{modal, theme};
use crate::brand;
use crate::i18n::{self, Key};
use crate::links::{self, ProjectLink};
use crate::state::{AppState, Msg, UpdateStatus};

/// SPDX licence expression declared in the workspace manifest.
pub const LICENCE_NAME: &str = env!("CARGO_PKG_LICENSE");

/// Brand mark size in the About hero (Hearth design spec).
const LOGO_SIZE: f32 = 72.0;
/// Maximum text measure for the centred hero tagline so lines stay readable.
const TAGLINE_MAX_W: f32 = 340.0;
/// Full-width link row height: matches `DIALOG_BUTTON_H` (34 px), exceeding WCAG 2.5.8 (24 px)
/// and UI DNA (28 px).
const LINK_ROW_H: f32 = theme::size::DIALOG_BUTTON_H;
/// Minimum width reserved for a link row label before hiding its optional trailing hint.
const MIN_LINK_LABEL_W: f32 = 96.0;
/// Trailing navigation chevron size inside a link row (matches `close_icon_button` glyph).
const ROW_CHEVRON_SIDE: f32 = 12.0;
/// Height of `theme::static_chip` (`theme.rs`).
const STATIC_CHIP_H: f32 = 26.0;
/// Horizontal padding (`10 * 2`) of `theme::static_chip` (`theme.rs`).
const STATIC_CHIP_PAD_X2: f32 = 20.0;
/// Leading icon slot (`13 + 5`) of `theme::static_chip` (`theme.rs`).
const STATIC_CHIP_ICON_W: f32 = 18.0;
/// Horizontal padding (`14 * 2`) + icon slot (`15 + 6`) of regular `theme::icon_text_button`.
const ICON_BTN_CHROME_W: f32 = 49.0;

const STACK_CHIPS: [&str; 5] = ["egui", "tract", "YOLOX-nano", "FFmpeg", "Rust"];

/// "Third-party licences" opens the local notices file: an info glyph.
const NOTICES_ICON: Icon = Icon::Info;
/// "Licence" opens the licence overview on the web: the link glyph.
const LICENCE_ICON: Icon = Icon::Link;

/// Plain-text version summary copied by the "Copy version info" button for bug reports.
///
/// Includes only version, OS/architecture, build profile, and optional compile-time commit/date
/// metadata. Never includes user paths, usernames, hostnames, IP addresses, or secrets.
pub fn version_info_text() -> String {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        other => other,
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let mut lines = vec![
        format!("{} {}", brand::APP_NAME, env!("CARGO_PKG_VERSION")),
        format!("OS: {os} ({})", std::env::consts::ARCH),
        format!("Build: {profile}"),
    ];
    if let Some(commit) = option_env!("PEEPER_GIT_SHA").filter(|s| !s.is_empty()) {
        lines.push(format!("Commit: {commit}"));
    }
    if let Some(date) = option_env!("PEEPER_BUILD_DATE").filter(|s| !s.is_empty()) {
        lines.push(format!("Build date: {date}"));
    }
    lines.join("\n")
}

/// Human-readable version line shown under the wordmark, including compile-time commit or build
/// date when provided.
pub fn display_version() -> String {
    let mut text = i18n::about_version(env!("CARGO_PKG_VERSION"));
    let commit = option_env!("PEEPER_GIT_SHA").filter(|s| !s.is_empty());
    let date = option_env!("PEEPER_BUILD_DATE").filter(|s| !s.is_empty());
    match (commit, date) {
        (Some(c), Some(d)) => text.push_str(&format!(" ({c}, {d})")),
        (Some(c), None) => text.push_str(&format!(" ({c})")),
        (None, Some(d)) => text.push_str(&format!(" ({d})")),
        (None, None) => {}
    }
    text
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
        ui.add_space(theme::space::SM);
        if let Some(logo) = &mem.logo {
            // Painted decoratively so AccessKit does not expose an unnamed Role::Image directly
            // above the "Peeper" heading (WCAG 1.1.1).
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(LOGO_SIZE, LOGO_SIZE), egui::Sense::hover());
            if ui.is_rect_visible(rect) {
                egui::Image::new(logo)
                    .corner_radius(CornerRadius::same(theme::radius::MODAL))
                    .paint_at(ui, rect);
            }
        }
        ui.add_space(theme::space::MD);
        let title_resp = ui.label(
            RichText::new(brand::APP_NAME)
                .font(theme::font_semibold(theme::text::DISPLAY))
                .color(p.text),
        );
        set_heading(ui.ctx(), title_resp.id, HEADING_TITLE, brand::APP_NAME);
        ui.add_space(theme::space::XS);

        // Version + copy version info button + concise live status chip row.
        version_row(ui, state);

        // Longer update status sentences wrap cleanly under the version row and announce politely.
        if let Some(status_line) = long_update_status(state) {
            ui.add_space(theme::space::XS);
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(&status_line)
                        .font(theme::font(theme::text::BODY_SM))
                        .color(p.text_muted),
                )
                .wrap(),
            );
            set_polite_status(ui.ctx(), resp.id, &status_line);
        }

        ui.add_space(theme::space::XS);
        ui.label(
            RichText::new(i18n::t(Key::AboutLicense))
                .font(theme::font(theme::text::BODY_SM))
                .color(p.text_muted),
        );

        ui.add_space(theme::space::SM);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width().min(TAGLINE_MAX_W), 0.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(i18n::t(Key::AboutTagline))
                        .font(theme::font(theme::text::BODY))
                        .color(p.text),
                );
            },
        );

        ui.add_space(theme::space::MD);
        check_updates_row(ui, state, &mut msgs);
    });

    // Inline update-available, ready, or failure detail card when relevant.
    update_details(ui, state, &mut msgs);

    ui.add_space(theme::space::LG);
    link_sections(ui, &mut msgs);

    ui.add_space(theme::space::LG);
    theme::settings_divider(ui);
    ui.add_space(theme::space::MD);

    ui.vertical_centered(|ui| {
        let built_resp = ui.label(
            RichText::new(i18n::t(Key::AboutBuiltWith))
                .font(theme::font_semibold(theme::text::CAPTION))
                .color(p.text_muted),
        );
        set_heading(
            ui.ctx(),
            built_resp.id,
            HEADING_SECTION,
            i18n::t(Key::AboutBuiltWith),
        );
        ui.add_space(theme::space::SM);
        centered_stack_chips(ui);

        ui.add_space(theme::space::MD);
        ui.label(
            RichText::new(i18n::t(Key::AboutFooterPrivacy))
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_muted),
        );

        ui.add_space(theme::space::XS);
        ui.label(
            RichText::new(i18n::t(Key::AboutMadeBy))
                .font(theme::font(theme::text::CAPTION))
                .color(p.text_faint),
        );
        ui.add_space(theme::space::SM);
    });

    msgs
}

/// AccessKit heading level of the dialog title ("Peeper").
const HEADING_TITLE: usize = 1;
/// AccessKit heading level of every section under the title (update card, links, "Built with").
const HEADING_SECTION: usize = 2;

fn set_heading(ctx: &egui::Context, id: egui::Id, level: usize, label: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_level(level);
        node.set_label(label.to_owned());
    });
}

fn set_polite_status(ctx: &egui::Context, id: egui::Id, label: &str) {
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        node.set_label(label.to_owned());
        node.set_live(egui::accesskit::Live::Polite);
    });
}

fn long_update_status(state: &AppState) -> Option<String> {
    match &state.update {
        UpdateStatus::NoReleases => Some(i18n::t(Key::UpdateNoReleases).to_owned()),
        UpdateStatus::Downloading { release, .. } => {
            Some(i18n::update_downloading(&release.version.to_string()))
        }
        UpdateStatus::Installing => Some(i18n::t(Key::UpdateInstalling).to_owned()),
        UpdateStatus::Idle
        | UpdateStatus::Checking
        | UpdateStatus::UpToDate
        | UpdateStatus::Available(_)
        | UpdateStatus::Ready(..)
        | UpdateStatus::Failed(_) => None,
    }
}

fn measure_static_chip(ui: &egui::Ui, icon: Option<Icon>, label: &str) -> f32 {
    let p = theme::palette();
    let g =
        ui.painter()
            .layout_no_wrap(label.to_owned(), theme::font(theme::text::BODY_SM), p.text);
    let ic_w = if icon.is_some() {
        STATIC_CHIP_ICON_W
    } else {
        0.0
    };
    (STATIC_CHIP_PAD_X2 + ic_w + g.size().x).ceil()
}

fn version_row(ui: &mut egui::Ui, state: &AppState) {
    let p = theme::palette();
    let version = display_version();
    let chip_text: Option<(Option<Icon>, String)> = match &state.update {
        UpdateStatus::UpToDate => Some((
            Some(Icon::Check),
            i18n::t(Key::AboutUpToDateChip).to_owned(),
        )),
        UpdateStatus::Checking => Some((None, i18n::t(Key::UpdateChecking).to_owned())),
        UpdateStatus::Idle
        | UpdateStatus::NoReleases
        | UpdateStatus::Available(_)
        | UpdateStatus::Downloading { .. }
        | UpdateStatus::Ready(..)
        | UpdateStatus::Installing
        | UpdateStatus::Failed(_) => None,
    };

    let ver_galley = ui.painter().layout_no_wrap(
        version.clone(),
        theme::font(theme::text::BODY),
        p.text_muted,
    );
    let copy_w = theme::space::SM + theme::size::ICON_BUTTON;
    let chip_w = chip_text.as_ref().map_or(0.0, |(ic, t)| {
        theme::space::SM + measure_static_chip(ui, *ic, t)
    });
    let total_w = ver_galley.size().x + copy_w + chip_w;

    let draw_items = |ui: &mut egui::Ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        ui.label(
            RichText::new(&version)
                .font(theme::font(theme::text::BODY))
                .color(p.text_muted),
        );
        let ctx = ui.ctx().clone();
        copy_button::show(
            ui,
            "about.version_info",
            Some(i18n::t(Key::AboutCopyVersionInfo)),
            || {
                ctx.copy_text(version_info_text());
                true
            },
        );
        if let Some((ic, text)) = chip_text {
            let chip_resp = theme::static_chip(ui, ic, &text, false);
            set_polite_status(ui.ctx(), chip_resp.id, &text);
        }
    };

    if total_w <= ui.available_width() {
        ui.allocate_ui_with_layout(
            egui::vec2(total_w, theme::size::ICON_BUTTON),
            egui::Layout::left_to_right(egui::Align::Center),
            draw_items,
        );
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(theme::space::SM, theme::space::XS);
            draw_items(ui);
        });
    }
}

fn check_updates_row(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    let busy = matches!(
        state.update,
        UpdateStatus::Checking | UpdateStatus::Downloading { .. } | UpdateStatus::Installing
    );
    let btn_label = i18n::t(Key::UpdateCheck);
    let btn_w = (ui
        .painter()
        .layout_no_wrap(
            btn_label.to_owned(),
            theme::font_semibold(theme::text::BODY),
            p.text,
        )
        .size()
        .x
        + ICON_BTN_CHROME_W)
        .ceil();
    ui.allocate_ui_with_layout(
        egui::vec2(
            btn_w.min(ui.available_width()),
            theme::size::DIALOG_BUTTON_H,
        ),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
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
        },
    );
}

fn section_heading(ui: &mut egui::Ui, label: &str) {
    let p = theme::palette();
    ui.horizontal(|ui| {
        ui.add_space(theme::space::XS);
        let resp = ui.label(
            RichText::new(label)
                .font(theme::font_semibold(theme::text::CAPTION))
                .color(p.text_muted),
        );
        set_heading(ui.ctx(), resp.id, HEADING_SECTION, label);
    });
    ui.add_space(theme::space::S6);
}

fn link_sections(ui: &mut egui::Ui, msgs: &mut Vec<Msg>) {
    section_heading(ui, i18n::t(Key::AboutSectionProject));
    theme::settings_group(ui, |ui| {
        let project_rows = [
            (Icon::Stack, Key::AboutRepository, ProjectLink::Repository),
            (
                Icon::Info,
                Key::AboutDocumentation,
                ProjectLink::Documentation,
            ),
            (
                Icon::ListRows,
                Key::AboutReleaseNotes,
                ProjectLink::Releases,
            ),
            (Icon::Warning, Key::AboutReportBug, ProjectLink::ReportBug),
            (
                Icon::Bulb,
                Key::AboutRequestFeature,
                ProjectLink::RequestFeature,
            ),
        ];
        for (idx, (icon, key, target)) in project_rows.into_iter().enumerate() {
            if idx > 0 {
                theme::settings_divider(ui);
            }
            if link_row(ui, icon, i18n::t(key), None, Some(target.url())).clicked() {
                links::open_project_link(ui.ctx(), target);
            }
        }
    });

    ui.add_space(theme::space::MD);
    section_heading(ui, i18n::t(Key::AboutSectionLegal));
    theme::settings_group(ui, |ui| {
        if link_row(
            ui,
            Icon::Shield,
            i18n::t(Key::AboutSecurityPolicy),
            None,
            Some(ProjectLink::SecurityPolicy.url()),
        )
        .clicked()
        {
            links::open_project_link(ui.ctx(), ProjectLink::SecurityPolicy);
        }
        theme::settings_divider(ui);
        if link_row(
            ui,
            Icon::Lock,
            i18n::t(Key::AboutPrivacy),
            None,
            Some(ProjectLink::PrivacyPolicy.url()),
        )
        .clicked()
        {
            links::open_project_link(ui.ctx(), ProjectLink::PrivacyPolicy);
        }
        theme::settings_divider(ui);
        if link_row(
            ui,
            LICENCE_ICON,
            i18n::t(Key::AboutLicenseShort),
            Some(LICENCE_NAME),
            Some(ProjectLink::License.url()),
        )
        .clicked()
        {
            links::open_project_link(ui.ctx(), ProjectLink::License);
        }
        theme::settings_divider(ui);
        if link_row(ui, NOTICES_ICON, i18n::t(Key::AboutNotices), None, None).clicked() {
            msgs.push(Msg::OpenNotices);
        }
    });
}

/// Full-width accessible link row inside a Hearth card.
///
/// Height is [`LINK_ROW_H`] (34 px), exceeding WCAG 2.5.8 (24 px) and UI DNA (28 px). Announced
/// to AccessKit as [`egui::Role::Link`] with `label` as its accessible name and any trailing
/// hint/destination URL as its description, painted with palette tokens only and
/// [`theme::paint_focus_ring`] on keyboard focus.
fn link_row(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    trailing_hint: Option<&str>,
    url_tip: Option<&str>,
) -> egui::Response {
    let p = theme::palette();
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, LINK_ROW_H), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, label));
    let description = match (trailing_hint, url_tip) {
        (Some(hint), Some(url)) => Some(format!("{hint} — {url}")),
        (Some(hint), None) => Some(hint.to_owned()),
        (None, Some(url)) => Some(url.to_owned()),
        (None, None) => None,
    };
    if let Some(desc) = description {
        ui.ctx().accesskit_node_builder(resp.id, |node| {
            node.set_description(desc);
        });
    }

    let active = resp.hovered() || resp.has_focus();
    let mut truncated = false;

    if ui.is_rect_visible(rect) {
        if resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::radius::MD), p.bg_active);
        } else if active {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::radius::MD), p.bg_hover);
        }

        let inset = theme::space::SM;
        let icon_side = theme::size::MENU_ICON;
        let ic_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + inset + icon_side / 2.0, rect.center().y),
            egui::vec2(icon_side, icon_side),
        );
        let icon_fg = if active { p.text } else { p.text_muted };
        icons::paint(ui.painter(), ic_rect, icon, icon_fg);

        let chevron_rect = egui::Rect::from_center_size(
            egui::pos2(
                rect.right() - inset - ROW_CHEVRON_SIDE / 2.0,
                rect.center().y,
            ),
            egui::vec2(ROW_CHEVRON_SIDE, ROW_CHEVRON_SIDE),
        );
        let chevron_fg = if active { p.text_muted } else { p.text_faint };
        icons::paint(ui.painter(), chevron_rect, Icon::ChevronRight, chevron_fg);

        let text_left = rect.left() + inset + icon_side + theme::space::SM;
        let mut text_right = chevron_rect.left() - theme::space::SM;

        if let Some(hint) = trailing_hint {
            let hint_galley = ui.painter().layout_no_wrap(
                hint.to_owned(),
                theme::font(theme::text::CAPTION),
                p.text_muted,
            );
            if text_right - hint_galley.size().x - theme::space::SM - text_left >= MIN_LINK_LABEL_W
            {
                let hint_pos = egui::pos2(
                    text_right - hint_galley.size().x,
                    rect.center().y - hint_galley.size().y / 2.0,
                );
                ui.painter()
                    .galley(hint_pos, hint_galley.clone(), p.text_muted);
                text_right -= hint_galley.size().x + theme::space::SM;
            }
        }

        let max_label_w = (text_right - text_left).max(0.0);
        let mut job = egui::text::LayoutJob::single_section(
            label.to_owned(),
            egui::TextFormat::simple(theme::font(theme::text::BODY), p.text),
        );
        job.wrap = egui::text::TextWrapping {
            max_width: max_label_w,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        };
        let galley = ui.painter().layout_job(job);
        truncated = galley.elided;
        let text_pos = egui::pos2(text_left, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_pos, galley, p.text);

        theme::paint_focus_ring(ui, &resp, theme::radius::MD);
    }

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    match (truncated, url_tip) {
        (true, Some(url)) => resp.on_hover_text(format!("{label}\n{url}")),
        (true, None) => resp.on_hover_text(label),
        (false, Some(url)) => resp.on_hover_text(url),
        (false, None) => resp,
    }
}

/// The update card (found or downloaded) or the failure notice, when relevant.
fn update_details(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    match &state.update {
        UpdateStatus::Available(r) => {
            update_card(ui, &i18n::update_available(&r.version.to_string()), msgs);
        }
        UpdateStatus::Ready(r, _) => {
            update_card(ui, &i18n::update_ready(&r.version.to_string()), msgs);
        }
        UpdateStatus::Failed(e) => {
            ui.add_space(theme::space::MD);
            theme::error_alert(ui, &i18n::update_failed(e));
        }
        _ => {}
    }
}

/// A compact card: the polite title and one "View update" button that opens the update dialog.
fn update_card(ui: &mut egui::Ui, title: &str, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    ui.add_space(theme::space::MD);
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(theme::radius::MODAL)
        .inner_margin(Margin::same(theme::space::MD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title_resp = ui.label(
                RichText::new(title)
                    .font(theme::font_semibold(theme::text::TITLE))
                    .color(p.text),
            );
            ui.ctx().accesskit_node_builder(title_resp.id, |node| {
                node.set_role(egui::accesskit::Role::Heading);
                node.set_level(HEADING_SECTION);
                node.set_label(title.to_owned());
                node.set_live(egui::accesskit::Live::Polite);
            });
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

fn centered_stack_chips(ui: &mut egui::Ui) {
    let gap = theme::space::S6;
    let total_w: f32 = STACK_CHIPS
        .iter()
        .map(|tech| measure_static_chip(ui, None, tech))
        .sum::<f32>()
        + gap * (STACK_CHIPS.len().saturating_sub(1) as f32);

    if total_w <= ui.available_width() {
        ui.allocate_ui_with_layout(
            egui::vec2(total_w, STATIC_CHIP_H),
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

/// The About dialog window. `ModalSpec` comes from the caller.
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
    fn the_credit_is_in_both_languages() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            assert!(i18n::tr(lang, Key::AboutMadeBy).contains("Le Thuc Thanh Tu"));
        }
    }

    #[test]
    fn version_info_contains_version_os_build_and_no_personal_data() {
        let info = version_info_text();
        assert!(info.contains(brand::APP_NAME), "missing app name: {info}");
        assert!(
            info.contains(env!("CARGO_PKG_VERSION")),
            "missing version: {info}"
        );
        assert!(info.contains("OS:"), "missing OS line: {info}");
        assert!(
            info.contains(std::env::consts::ARCH),
            "missing arch: {info}"
        );
        assert!(info.contains("Build:"), "missing Build line: {info}");
        assert!(
            !info.contains('@')
                && !info.contains('\\')
                && !info.contains(":/")
                && !info.contains("/Users/")
                && !info.contains("/home/"),
            "version info must not contain emails or paths: {info}"
        );
        for env_key in ["USERNAME", "USER", "USERPROFILE", "HOME", "COMPUTERNAME"] {
            if let Ok(val) = std::env::var(env_key)
                && val.len() >= 3
            {
                assert!(
                    !info
                        .to_ascii_lowercase()
                        .contains(&val.to_ascii_lowercase()),
                    "version info leaked {env_key}: {info}"
                );
            }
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
        i18n::install_fonts(&ctx);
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
    fn about_renders_hearth_chips_licence_and_up_to_date_badge_without_email() {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.update = UpdateStatus::UpToDate;
        let ctx = egui::Context::default();
        i18n::install_fonts(&ctx);
        theme::install(&ctx);
        let mut mem = AboutState::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(440.0, 1200.0),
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
        assert!(
            texts.iter().any(|t| t.contains(LICENCE_NAME)),
            "expected licence name {LICENCE_NAME:?} in {texts:?}"
        );
        assert!(
            texts.iter().all(|t| !t.contains('@')),
            "About page must not publish any email address: {texts:?}"
        );
    }

    fn release() -> crate::update::Release {
        use crate::update::{Asset, Release, Version};
        let asset = |name: &str| Asset {
            name: name.into(),
            url: format!("https://example.invalid/{name}"),
            size: 2048,
        };
        Release {
            version: Version::parse("9.9.9").unwrap().0,
            notes: "## What's new\n- **Bold** note".into(),
            page_url: "https://example.invalid/release".into(),
            msi: asset("Peeper-9.9.9-x64.msi"),
            sha256: asset("Peeper-9.9.9-x64.msi.sha256"),
        }
    }

    fn state_with(status: UpdateStatus) -> AppState {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.update = status;
        state
    }

    fn harness(status: UpdateStatus) -> egui_kittest::Harness<'static, (AppState, Vec<Msg>)> {
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(460.0, 1400.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, (st, sent): &mut (AppState, Vec<Msg>)| {
                    let mut mem = AboutState::default();
                    sent.extend(show_body(ui, st, &mut mem));
                },
                (state_with(status), Vec::new()),
            );
        h.run();
        h
    }

    fn ready() -> UpdateStatus {
        use crate::update::VerifiedMsi;
        UpdateStatus::Ready(
            release(),
            VerifiedMsi {
                path: "E:\\unused\\Peeper-9.9.9-x64.msi".into(),
                size: 2048,
                sha256: "ab".repeat(32),
            },
        )
    }

    #[test]
    fn a_found_update_points_to_the_update_dialog_instead_of_duplicating_it() {
        use egui_kittest::kittest::Queryable;

        for status in [UpdateStatus::Available(release()), ready()] {
            let mut h = harness(status);
            // One button, "View update"; no second download button, release link or raw notes.
            assert!(h.query_by_label(i18n::t(Key::UpdateDownload)).is_none());
            assert!(h.query_by_label(i18n::t(Key::UpdateReleasePage)).is_none());
            assert!(h.query_by_label("What's new").is_none());
            assert!(h.query_by_label("## What's new").is_none());
            h.get_by_label(i18n::t(Key::UpdateView)).click();
            h.run();
            assert!(matches!(h.state().1.as_slice(), [Msg::OpenUpdate]));
        }
    }

    #[test]
    fn headings_nest_under_one_level_one_title() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let h = harness(UpdateStatus::Available(release()));
        let levels: Vec<(String, Option<usize>)> = h
            .query_all_by_role(Role::Heading)
            .map(|n| {
                (
                    n.accesskit_node().label().unwrap_or_default(),
                    n.accesskit_node().level(),
                )
            })
            .collect();
        let level_of = |label: &str| {
            levels
                .iter()
                .find(|(l, _)| l == label)
                .unwrap_or_else(|| panic!("no heading {label:?} in {levels:?}"))
                .1
        };
        assert_eq!(level_of(brand::APP_NAME), Some(HEADING_TITLE));
        assert_eq!(
            level_of(i18n::t(Key::AboutSectionProject)),
            Some(HEADING_SECTION)
        );
        assert_eq!(
            level_of(i18n::t(Key::AboutSectionLegal)),
            Some(HEADING_SECTION)
        );
        assert_eq!(
            level_of(i18n::t(Key::AboutBuiltWith)),
            Some(HEADING_SECTION)
        );
        assert_eq!(
            level_of(&i18n::update_available("9.9.9")),
            Some(HEADING_SECTION)
        );
        let titles = levels.iter().filter(|(_, l)| *l == Some(HEADING_TITLE));
        assert_eq!(titles.count(), 1, "{levels:?}");
    }
}

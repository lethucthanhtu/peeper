//! UI: the update dialog (ADR-0039, Hearth `screen=update`).
//!
//! Release notes first, then the signature and SHA-256 notice, a progress bar while the installer downloads, and
//! one primary action, "Install and restart", next to the secondary "Later" and "Skip this version"
//! buttons. The button downloads, verifies, installs and restarts in one go ([`Msg::DownloadUpdate`]
//! installs once the download ends); while it works it reads "Downloading..." or "Restarting...".
//! A developer build gets a "Download" link to the release page instead. This is the one update
//! surface: About only points here. The state lives in
//! [`AppState::update`]; this file only draws it and turns clicks into [`Msg`]s. An update refused
//! for its signature (ADR-0057) offers a link to the release page instead of installing.

use eframe::egui;

use super::icons::{self, Icon};
use super::{modal, raw_details, theme};
use crate::brand;
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg, UpdateStatus};
use crate::update::{REPO, Release, UpdateError};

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

/// Whether `e` refused the update for its signature, so the user is sent to the release page.
fn needs_release_page(e: &UpdateError) -> bool {
    e.is_signature_refusal()
}

/// The page of the latest release, for a failure that no longer knows its release.
fn latest_release_page() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

/// The release notes as plain bullet lines: Markdown headings, list markers, bold, code ticks
/// and link targets are dropped, so the text reads as written.
pub fn note_lines(notes: &str) -> Vec<String> {
    notes
        .lines()
        .map(|l| l.trim())
        .map(|l| l.trim_start_matches(['-', '*', '+']).trim_start())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(plain_inline)
        .filter(|l| !l.is_empty())
        .collect()
}

/// `line` without inline Markdown: `**bold**`, `__bold__`, `` `code` `` and `[text](url)` (the
/// text stays, the address goes).
fn plain_inline(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if let Some(tail) = rest.strip_prefix("**").or_else(|| rest.strip_prefix("__")) {
            rest = tail;
        } else if c == '`' {
            rest = &rest[1..];
        } else if let Some((text, tail)) = link_parts(rest) {
            out.push_str(&plain_inline(text));
            rest = tail;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// The text and the remainder after a leading `[text](url)`, if `s` starts with one.
fn link_parts(s: &str) -> Option<(&str, &str)> {
    let inner = s.strip_prefix('[')?;
    let close = inner.find("](")?;
    let text = &inner[..close];
    if text.contains(['[', ']']) {
        return None;
    }
    let after = &inner[close + 2..];
    let end = after.find(')')?;
    Some((text, &after[end + 1..]))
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
        let resp = ui.label(text.clone());
        if let UpdateStatus::Failed(e) = &state.update
            && needs_release_page(e)
        {
            // A refused update is announced at once: a screen reader reads the reason out.
            ui.ctx().accesskit_node_builder(resp.id, |node| {
                node.set_role(egui::accesskit::Role::Alert);
                node.set_label(text);
                node.set_live(egui::accesskit::Live::Assertive);
            });
            ui.hyperlink_to(i18n::t(Key::UpdateOpenReleasePage), latest_release_page());
        }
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
            muted(
                ui,
                &i18n::update_subtitle(env!("CARGO_PKG_VERSION"), r.msi.size),
            );
        });
    });
    ui.add_space(theme::space::MD);
    let lines = note_lines(&r.notes);
    if !lines.is_empty() {
        ui.label(
            egui::RichText::new(i18n::t(Key::UpdateNotes))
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
    if state.dev_build {
        ui.add_space(theme::space::SM);
        muted(ui, i18n::t(Key::UpdateDevBuild));
        ui.hyperlink_to(i18n::t(Key::UpdateDownloadPage), &r.page_url);
    }
    match &state.update {
        UpdateStatus::Downloading { done, .. } => {
            ui.add_space(theme::space::SM);
            let total = r.msi.size.max(1);
            let fraction = (*done as f32 / total as f32).clamp(0.0, 1.0);
            let bar = ui.add(
                egui::ProgressBar::new(fraction)
                    .desired_height(6.0)
                    .fill(p.accent),
            );
            let progress = i18n::update_progress(*done, r.msi.size);
            ui.ctx().accesskit_node_builder(bar.id, |node| {
                node.set_label(i18n::update_downloading(&version));
                node.set_description(progress.clone());
            });
            muted(ui, &progress);
        }
        UpdateStatus::Failed(e) => {
            ui.add_space(theme::space::SM);
            ui.label(
                egui::RichText::new(i18n::update_failed(e))
                    .font(theme::font(theme::text::CAPTION))
                    .color(p.danger),
            );
            if let Some(raw) = i18n::update_failed_details(e) {
                raw_details::show(ui, "camdeck.update.details", raw);
            }
            if needs_release_page(e) {
                let page = if r.page_url.is_empty() {
                    latest_release_page()
                } else {
                    r.page_url.clone()
                };
                ui.hyperlink_to(i18n::t(Key::UpdateOpenReleasePage), page);
            }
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

/// What "Install and restart" sends: nothing while an install the user asked for is already on
/// its way, or in a developer build, which never installs itself.
fn primary(state: &AppState) -> Option<Msg> {
    if state.dev_build {
        return None;
    }
    match &state.update {
        UpdateStatus::Ready(..) => Some(Msg::InstallUpdate),
        UpdateStatus::Available(_) | UpdateStatus::Downloading { install: false, .. } => {
            Some(Msg::DownloadUpdate)
        }
        _ => None,
    }
}

/// The words on the primary button: what it does, or what it is doing now.
fn primary_label(state: &AppState) -> &'static str {
    i18n::t(match &state.update {
        UpdateStatus::Downloading { install: true, .. } => Key::UpdateDownloadingButton,
        UpdateStatus::Installing => Key::UpdateRestartingButton,
        _ => Key::UpdateInstallRestart,
    })
}

/// "Skip this version", "Later" and "Install and restart", all real buttons, the primary on the
/// right. A developer build shows only "Later" (and "Skip this version").
pub fn show_footer(ui: &mut egui::Ui, state: &AppState) -> Vec<Msg> {
    let installing = matches!(
        state.update,
        UpdateStatus::Downloading { install: true, .. }
    );
    let mut actions = Vec::new();
    let mut sends: Vec<Option<Msg>> = Vec::new();
    if release(state).is_some() && !installing {
        actions.push(theme::DialogAction::secondary(i18n::t(Key::UpdateSkip)));
        sends.push(Some(Msg::SkipUpdate));
    }
    actions.push(theme::DialogAction::secondary(i18n::t(Key::UpdateLater)));
    sends.push(Some(Msg::CloseDialog));
    if !state.dev_build {
        let primary = primary(state);
        actions.push(theme::DialogAction::primary(primary_label(state)).enabled(primary.is_some()));
        sends.push(primary);
    }
    theme::dialog_actions(ui, &actions)
        .and_then(|i| sends.get_mut(i).and_then(Option::take))
        .into_iter()
        .collect()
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
    use crate::update::{Asset, VerifiedMsi, Version};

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

    fn app_state(status: UpdateStatus, dev_build: bool) -> AppState {
        use std::path::Path;

        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        state.update = status;
        state.dev_build = dev_build;
        state
    }

    fn render(status: UpdateStatus) -> Vec<Msg> {
        render_as(status, false)
    }

    fn render_as(status: UpdateStatus, dev_build: bool) -> Vec<Msg> {
        let state = app_state(status, dev_build);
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
            UpdateStatus::Failed(UpdateError::BadSignature),
            UpdateStatus::Failed(UpdateError::MissingSignature),
            UpdateStatus::Failed(UpdateError::NoReleaseKey),
        ] {
            assert!(render(status.clone()).is_empty());
            assert!(render_as(status, true).is_empty());
        }
    }

    #[test]
    fn a_dev_build_offers_no_install_button() {
        let available = || UpdateStatus::Available(rel());
        assert!(matches!(
            primary(&app_state(available(), false)),
            Some(Msg::DownloadUpdate)
        ));
        assert!(primary(&app_state(available(), true)).is_none());
        let ready = UpdateStatus::Downloading {
            release: rel(),
            done: 0,
            install: true,
        };
        assert!(primary(&app_state(ready, false)).is_none());
    }

    fn dialog_harness(status: UpdateStatus) -> egui_kittest::Harness<'static, AppState> {
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(480.0, 400.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, st: &mut AppState| {
                    let mut mem = UpdateDialogState::default();
                    show_body(ui, st, &mut mem);
                },
                app_state(status, false),
            );
        h.run();
        h
    }

    #[test]
    fn notes_lose_their_inline_markdown() {
        let notes = "- **Faster** start, see [the guide](https://example.invalid/g)\n- Use `eco` mode\n- __Bold__ [not a link";
        assert_eq!(
            note_lines(notes),
            [
                "Faster start, see the guide",
                "Use eco mode",
                "Bold [not a link"
            ]
        );
        assert!(note_lines("## Only a heading\n\n   \n").is_empty());
    }

    /// The footer harness: renders the footer and returns what a click on `label` sends.
    fn click_footer(status: UpdateStatus, label: &str) -> Vec<Msg> {
        use egui_kittest::kittest::Queryable;

        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(480.0, 200.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, (st, sent): &mut (AppState, Vec<Msg>)| {
                    sent.extend(show_footer(ui, st));
                },
                (app_state(status, false), Vec::new()),
            );
        h.run();
        h.get_by_label(label).click();
        h.run();
        std::mem::take(&mut h.state_mut().1)
    }

    #[test]
    fn the_buttons_send_what_they_say() {
        let msi = || VerifiedMsi {
            path: "E:\\unused\\Peeper-9.9.9-x64.msi".into(),
            size: 2048,
            sha256: "ab".repeat(32),
        };
        let install = i18n::t(Key::UpdateInstallRestart);
        // Available: the one button downloads, and the download installs when it ends.
        let sent = click_footer(UpdateStatus::Available(rel()), install);
        assert!(matches!(sent.as_slice(), [Msg::DownloadUpdate]));
        // Ready: the same button installs and restarts.
        let sent = click_footer(UpdateStatus::Ready(rel(), msi()), install);
        assert!(matches!(sent.as_slice(), [Msg::InstallUpdate]));
        // Skip and Later are ordinary buttons.
        let sent = click_footer(UpdateStatus::Available(rel()), i18n::t(Key::UpdateSkip));
        assert!(matches!(sent.as_slice(), [Msg::SkipUpdate]));
        let sent = click_footer(UpdateStatus::Available(rel()), i18n::t(Key::UpdateLater));
        assert!(matches!(sent.as_slice(), [Msg::CloseDialog]));
    }

    #[test]
    fn the_primary_button_says_what_it_is_doing() {
        let working = UpdateStatus::Downloading {
            release: rel(),
            done: 10,
            install: true,
        };
        let label = |status| primary_label(&app_state(status, false));
        assert_eq!(label(working), i18n::t(Key::UpdateDownloadingButton));
        assert_eq!(
            label(UpdateStatus::Installing),
            i18n::t(Key::UpdateRestartingButton)
        );
        assert_eq!(
            label(UpdateStatus::Available(rel())),
            i18n::t(Key::UpdateInstallRestart)
        );
    }

    #[test]
    fn skip_is_hidden_while_installing() {
        use egui_kittest::kittest::Queryable;

        let skip = i18n::t(Key::UpdateSkip);
        let footer = |status| {
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(480.0, 200.0))
                .with_context_setup(|ctx| {
                    i18n::install_fonts(ctx);
                    theme::install(ctx);
                })
                .build_ui_state(
                    |ui, st: &mut AppState| {
                        show_footer(ui, st);
                    },
                    app_state(status, false),
                );
            h.run();
            h.query_by_label(skip).is_some()
        };
        assert!(footer(UpdateStatus::Available(rel())));
        assert!(!footer(UpdateStatus::Downloading {
            release: rel(),
            done: 0,
            install: true
        }));
        assert!(!footer(UpdateStatus::Idle));
    }

    #[test]
    fn the_notes_heading_is_sentence_case_and_the_progress_bar_is_named() {
        use egui::accesskit::Role;
        use egui_kittest::kittest::{NodeT, Queryable};

        let h = dialog_harness(UpdateStatus::Downloading {
            release: rel(),
            done: 1024,
            install: true,
        });
        assert!(h.query_by_label(i18n::t(Key::UpdateNotes)).is_some());
        let name = i18n::update_downloading("9.9.9");
        let bar = h.get_by_label(&name);
        assert_eq!(bar.accesskit_node().role(), Role::ProgressIndicator);
    }

    #[test]
    fn a_signature_failure_offers_the_release_page() {
        use egui_kittest::kittest::Queryable;

        let link = i18n::t(Key::UpdateOpenReleasePage);
        for e in [
            UpdateError::MissingSignature,
            UpdateError::BadSignature,
            UpdateError::NoReleaseKey,
        ] {
            let h = dialog_harness(UpdateStatus::Failed(e.clone()));
            assert!(h.query_by_label(link).is_some(), "{e:?}");
            assert!(
                h.query_by_label(&i18n::update_failed(&e)).is_some(),
                "{e:?}"
            );
        }
        // Other failures do not send the user away.
        let h = dialog_harness(UpdateStatus::Failed(UpdateError::Offline));
        assert!(h.query_by_label(link).is_none());
    }

    #[test]
    fn a_signature_refusal_is_announced_as_an_assertive_alert() {
        use egui::accesskit::{Live, Role};
        use egui_kittest::kittest::{NodeT, Queryable};

        let e = UpdateError::BadSignature;
        let h = dialog_harness(UpdateStatus::Failed(e.clone()));
        let text = i18n::update_failed(&e);
        let node = h.query_by_label(&text).expect("the refusal has a node");
        assert_eq!(node.accesskit_node().role(), Role::Alert);
        assert_eq!(node.accesskit_node().live(), Live::Assertive);
        // Any other outcome is not an alert.
        let e = UpdateError::Offline;
        let h = dialog_harness(UpdateStatus::Failed(e.clone()));
        let text = i18n::update_failed(&e);
        let node = h.query_by_label(&text).expect("the failure has a node");
        assert_ne!(node.accesskit_node().role(), Role::Alert);
    }

    #[test]
    fn only_signature_failures_need_the_release_page() {
        assert!(needs_release_page(&UpdateError::MissingSignature));
        assert!(needs_release_page(&UpdateError::BadSignature));
        assert!(needs_release_page(&UpdateError::NoReleaseKey));
        assert!(!needs_release_page(&UpdateError::HashMismatch));
        assert!(!needs_release_page(&UpdateError::Offline));
        assert_eq!(
            latest_release_page(),
            "https://github.com/lethucthanhtu/peeper/releases/latest"
        );
    }
}

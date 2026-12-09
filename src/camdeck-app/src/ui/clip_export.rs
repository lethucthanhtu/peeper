//! Clip export UI: the range dialog, the progress card and the "clip saved" notice. The state lives in [`crate::clip::ClipState`].

use std::path::Path;

use eframe::egui::{self, Align2, RichText, Stroke};

use super::modal::{self, ModalSpec};
use super::status_line::{Severity, status_line};
use super::system_drive::is_on_system_drive;
use super::theme::{self, DialogAction, radius, space, text};
use crate::clip::{ClipDialog, ClipMsg, ClipState};
use crate::i18n::{self, Key};
use crate::state::Msg;

/// What the clip export UI shows this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum ClipView<'a> {
    None,
    Dialog(&'a ClipDialog),
    /// A running export with its progress text and fraction.
    Saving {
        label: String,
        fraction: f32,
    },
    Saved {
        label: String,
    },
}

/// The dialog wins over the notices; a running export wins over the saved notice.
pub fn view(clip: &ClipState) -> ClipView<'_> {
    if let Some(d) = &clip.dialog {
        return ClipView::Dialog(d);
    }
    if let Some(job) = &clip.job {
        let fraction = job.fraction();
        return ClipView::Saving {
            label: i18n::clip_saving(fraction),
            fraction,
        };
    }
    match &clip.saved {
        Some(path) => ClipView::Saved {
            label: i18n::clip_saved(path),
        },
        None => ClipView::None,
    }
}

/// Draws the clip export UI and returns what the user did.
pub fn show(ctx: &egui::Context, clip: &ClipState, popups: &mut modal::PopupManager) -> Vec<Msg> {
    let msgs = match view(clip) {
        ClipView::None => Vec::new(),
        ClipView::Dialog(d) => dialog(ctx, d, popups),
        ClipView::Saving { label, fraction } => saving_card(ctx, &label, fraction),
        ClipView::Saved { label } => saved_card(ctx, &label),
    };
    msgs.into_iter().map(Msg::Clip).collect()
}

fn dialog(ctx: &egui::Context, d: &ClipDialog, popups: &mut modal::PopupManager) -> Vec<ClipMsg> {
    let spec = ModalSpec::new(
        egui::Id::unique(("camdeck.dialog", "clip_export")),
        "clip_export",
        i18n::clip_export(),
    )
    .widths(360.0, 460.0)
    .default_size(440.0, 310.0)
    .min_size(360.0, 230.0)
    .resizable(false);
    let outcome = modal::show_window(
        ctx,
        popups,
        spec,
        &mut (),
        |ui, ()| body(ui, d, is_on_system_drive),
        |ui, (), (mut out, field_enter): (Vec<ClipMsg>, bool)| {
            let save = DialogAction::primary(i18n::clip_save());
            let cancel = DialogAction::ghost(i18n::cancel());
            match theme::dialog_actions(ui, &[cancel, save]) {
                Some(0) => out.push(ClipMsg::Close),
                Some(_) => out.push(ClipMsg::Confirm),
                None if theme::dialog_enter(ui, field_enter, false) => out.push(ClipMsg::Confirm),
                None => {}
            }
            out
        },
    );
    let mut msgs = outcome.value.unwrap_or_default();
    if outcome.closed {
        msgs.push(ClipMsg::Close);
    }
    msgs
}

/// The three fields; returns their edits and whether one was submitted with Enter. `on_system_drive`
/// tells whether the typed folder is on the system drive: the dialog then warns but still saves
/// there (D1).
fn body(
    ui: &mut egui::Ui,
    d: &ClipDialog,
    on_system_drive: impl Fn(&Path) -> bool,
) -> (Vec<ClipMsg>, bool) {
    let p = theme::palette();
    let mut out = Vec::new();
    let mut enter = false;
    ui.spacing_mut().item_spacing.y = space::SM;
    let mut field = |ui: &mut egui::Ui, label: &str, value: &str, width: f32| {
        let caption = ui.label(RichText::new(label).size(text::CAPTION).color(p.text_muted));
        let mut buf = value.to_owned();
        let resp = ui
            .add(egui::TextEdit::singleline(&mut buf).desired_width(width))
            .labelled_by(caption.id);
        enter |= theme::text_edit_enter(ui, &resp);
        (resp.changed()).then_some(buf)
    };
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            if let Some(v) = field(ui, i18n::clip_from(), &d.from, 120.0) {
                out.push(ClipMsg::SetFrom(v));
            }
        });
        ui.vertical(|ui| {
            if let Some(v) = field(ui, i18n::clip_to(), &d.to, 120.0) {
                out.push(ClipMsg::SetTo(v));
            }
        });
    });
    if let Some(v) = field(ui, i18n::clip_folder(), &d.dir, ui.available_width()) {
        out.push(ClipMsg::SetDir(v));
    }
    if on_system_drive(Path::new(d.dir.trim())) {
        status_line(
            ui,
            Severity::Warning,
            i18n::t(Key::SettingsDirOnSystemDrive),
        );
    }
    let (msg, color) = match d.error {
        Some(e) => (i18n::clip_input_error(e), p.danger),
        None => (i18n::clip_hint(), p.text_faint),
    };
    ui.label(RichText::new(msg).size(text::CAPTION).color(color));
    (out, enter)
}

/// A card in the bottom-left corner, above the playback timeline's chips.
fn card(ctx: &egui::Context, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let p = theme::palette();
    egui::Area::new(egui::Id::unique(("camdeck.clip", id)))
        .anchor(Align2::LEFT_BOTTOM, egui::vec2(space::LG, -space::LG))
        .order(egui::Order::Foreground)
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                .show(ui, |ui| {
                    ui.set_width(320.0);
                    add(ui);
                });
        });
}

fn saving_card(ctx: &egui::Context, label: &str, fraction: f32) -> Vec<ClipMsg> {
    let p = theme::palette();
    let mut out = Vec::new();
    card(ctx, "saving", |ui| {
        ui.label(RichText::new(label).color(p.text));
        ui.add(
            egui::ProgressBar::new(fraction)
                .desired_height(6.0)
                .fill(p.accent),
        );
        if theme::add_button(ui, theme::ButtonKind::Secondary, i18n::cancel(), true).clicked() {
            out.push(ClipMsg::Cancel);
        }
    });
    out
}

fn saved_card(ctx: &egui::Context, label: &str) -> Vec<ClipMsg> {
    let p = theme::palette();
    let mut out = Vec::new();
    card(ctx, "saved", |ui| {
        ui.add(egui::Label::new(RichText::new(label).color(p.text)).wrap());
        ui.horizontal(|ui| {
            let kind = theme::ButtonKind::Primary;
            if theme::add_button(ui, kind, i18n::clip_open_folder(), true).clicked() {
                out.push(ClipMsg::OpenSavedFolder);
            }
            let kind = theme::ButtonKind::Secondary;
            if theme::add_button(ui, kind, i18n::dismiss(), true).clicked() {
                out.push(ClipMsg::DismissSaved);
            }
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use camdeck_core::ids::DeviceId;

    #[cfg(windows)]
    use egui_kittest::Harness;
    #[cfg(windows)]
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::clip::{ClipInputError, ClipJob};
    #[cfg(windows)]
    use crate::ui::system_drive::is_on_drive;

    fn dialog_state() -> ClipDialog {
        ClipDialog {
            device: DeviceId::new("cam"),
            day_start_unix: 0,
            from: "10:00:00".into(),
            to: "10:00:30".into(),
            dir: r"E:\Clips".into(),
            error: Some(ClipInputError::Order),
        }
    }

    fn job() -> ClipJob {
        ClipJob {
            seq: 1,
            device: DeviceId::new("cam"),
            from_unix: 0,
            to_unix: 40,
            written: Duration::from_secs(10),
        }
    }

    #[test]
    fn the_view_follows_the_clip_state() {
        let mut clip = ClipState::default();
        assert_eq!(view(&clip), ClipView::None);

        clip.saved = Some(PathBuf::from(r"E:\Clips\a.mp4"));
        let ClipView::Saved { label } = view(&clip) else {
            panic!("saved notice expected");
        };
        assert!(label.contains(r"E:\Clips\a.mp4"));

        clip.job = Some(job());
        let ClipView::Saving { label, fraction } = view(&clip) else {
            panic!("progress expected");
        };
        assert!((fraction - 0.25).abs() < 1e-6);
        assert!(label.contains("25"));

        clip.dialog = Some(dialog_state());
        assert!(matches!(view(&clip), ClipView::Dialog(_)));
    }

    #[test]
    fn every_view_draws_without_input_or_messages() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut clip = ClipState::default();
        let mut frames = vec![clip.clone()];
        clip.dialog = Some(dialog_state());
        frames.push(clip.clone());
        clip.dialog = None;
        clip.job = Some(job());
        frames.push(clip.clone());
        clip.job = None;
        clip.saved = Some(PathBuf::from(r"E:\Clips\a.mp4"));
        frames.push(clip.clone());
        let mut popups = modal::PopupManager::default();
        for clip in frames {
            // Two frames: the first lays out, the second may react to it.
            for _ in 0..2 {
                let mut msgs = Vec::new();
                theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                    msgs = show(ui.ctx(), &clip, &mut popups);
                });
                assert!(msgs.is_empty(), "{msgs:?}");
            }
        }
    }

    /// Draws the dialog body with drive C: as the system drive, so the result does not depend on
    /// this machine's `%SystemDrive%`, and tells whether the drive warning is on screen.
    #[cfg(windows)]
    fn warns_for(dir: &str) -> bool {
        let mut d = dialog_state();
        d.dir = dir.into();
        let mut h = Harness::builder()
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .allow_missing_glyphs()
            .build_ui(move |ui| {
                body(ui, &d, |p| is_on_drive(p, b'C'));
            });
        h.run();
        let line = format!(
            "{}: {}",
            i18n::t(Key::SettingsStatusWarning),
            i18n::t(Key::SettingsDirOnSystemDrive)
        );
        h.query_by(|n| {
            n.role() == egui::accesskit::Role::Status && n.value().as_deref() == Some(&line)
        })
        .is_some()
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_on_drive_c_shows_the_warning_and_one_on_e_does_not() {
        assert!(warns_for(r"C:\Users\x\Videos"));
        assert!(warns_for(r"c:\clips"));
        assert!(!warns_for(r"E:\Clips"));
        assert!(!warns_for(r"\\server\share\clips"));
    }
}

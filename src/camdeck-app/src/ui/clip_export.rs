//! Clip export UI: the range dialog, the progress card and the "clip saved" notice. The state lives in [`crate::clip::ClipState`].

use std::path::Path;

use eframe::egui::{self, Align2, RichText, Stroke};

mod browse;

use super::modal::{self, ModalSpec};
use super::status_line::{Severity, status_line};
use super::theme::{self, ButtonKind, DialogAction, radius, space, text};
use crate::clip::{ClipDialog, ClipMsg, ClipState};
use crate::i18n::{self, Key};
use crate::state::Msg;
use crate::storage_drive::{self, is_on_system_drive};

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
    let view = view(clip);
    if !matches!(view, ClipView::Dialog(_)) {
        // A folder dialog left open when this one closed must not fill the next one.
        browse::abandon(ctx);
    }
    let msgs = match view {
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
    if let Some(dir) = browse::take(ctx) {
        msgs.push(ClipMsg::SetDir(dir));
    }
    if outcome.closed {
        msgs.push(ClipMsg::Close);
    }
    msgs
}

/// Width of the Browse button next to the folder field.
const BROWSE_WIDTH: f32 = 96.0;

/// A small caption above a field; the field takes it as its accessible name.
fn caption(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let muted = theme::palette().text_muted;
    ui.label(RichText::new(label).size(text::CAPTION).color(muted))
}

/// A one-line field named by `caption`. Returns the new text when it changed.
fn edit(
    ui: &mut egui::Ui,
    caption: &egui::Response,
    value: &str,
    width: f32,
    enter: &mut bool,
) -> Option<String> {
    let mut buf = value.to_owned();
    let field = egui::TextEdit::singleline(&mut buf).desired_width(width);
    let resp = ui.add(field).labelled_by(caption.id);
    *enter |= theme::text_edit_enter(ui, &resp);
    resp.changed().then_some(buf)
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
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            let c = caption(ui, i18n::clip_from());
            if let Some(v) = edit(ui, &c, &d.from, 120.0, &mut enter) {
                out.push(ClipMsg::SetFrom(v));
            }
        });
        ui.vertical(|ui| {
            let c = caption(ui, i18n::clip_to());
            if let Some(v) = edit(ui, &c, &d.to, 120.0, &mut enter) {
                out.push(ClipMsg::SetTo(v));
            }
        });
    });
    let c = caption(ui, i18n::clip_folder());
    ui.horizontal(|ui| {
        let width = (ui.available_width() - BROWSE_WIDTH - ui.spacing().item_spacing.x).max(80.0);
        if let Some(v) = edit(ui, &c, &d.dir, width, &mut enter) {
            out.push(ClipMsg::SetDir(v));
        }
        let idle = !browse::busy(ui.ctx());
        let label = i18n::t(Key::SettingsBrowse);
        if theme::add_button(ui, ButtonKind::Secondary, label, idle).clicked() {
            browse::start(ui.ctx(), &d.dir);
        }
    });
    if on_system_drive(Path::new(d.dir.trim())) {
        status_line(ui, Severity::Warning, storage_drive::system_drive_warning());
    }
    match d.error {
        Some(e) => {
            theme::danger_line(ui, i18n::clip_input_error(e), text::CAPTION);
        }
        None => {
            ui.label(
                RichText::new(i18n::clip_hint())
                    .size(text::CAPTION)
                    .color(p.text_faint),
            );
        }
    }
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
    use crate::storage_drive::is_on_drive;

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

    // ---- UX-40: labels and Browse button; UX-06: the system-drive warning ----

    use std::sync::Arc;

    use eframe::egui::accesskit::Role;

    use crate::ui::folder_picker::{FolderPicker, Owner};

    /// A folder dialog that answers at once with a fixed folder.
    struct Answering(PathBuf);

    impl FolderPicker for Answering {
        fn pick(&self, _start: Option<&Path>, _owner: Option<Owner>) -> Option<PathBuf> {
            Some(self.0.clone())
        }
    }

    struct DialogHs {
        clip: ClipState,
        popups: modal::PopupManager,
        msgs: Vec<Msg>,
    }

    fn dialog_harness(picker: Arc<dyn FolderPicker>) -> Harness<'static, DialogHs> {
        let mut hs = DialogHs {
            clip: ClipState::default(),
            popups: modal::PopupManager::default(),
            msgs: Vec::new(),
        };
        hs.clip.dialog = Some(dialog_state());
        let mut h = Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .allow_missing_glyphs()
            .with_context_setup(move |ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
                browse::use_picker(ctx, picker);
            })
            .build_ui_state(
                |ui, hs: &mut DialogHs| {
                    let msgs = show(ui.ctx(), &hs.clip, &mut hs.popups);
                    hs.msgs.extend(msgs);
                },
                hs,
            );
        h.run();
        h
    }

    #[test]
    fn each_field_is_named_by_its_visible_label() {
        let h = dialog_harness(Arc::new(Answering(PathBuf::new())));
        let from = h.get_by_role_and_label(Role::TextInput, i18n::clip_from());
        assert_eq!(from.value().as_deref(), Some("10:00:00"));
        let to = h.get_by_role_and_label(Role::TextInput, i18n::clip_to());
        assert_eq!(to.value().as_deref(), Some("10:00:30"));
        let dir = h.get_by_role_and_label(Role::TextInput, i18n::clip_folder());
        assert_eq!(dir.value().as_deref(), Some(r"E:\Clips"));
    }

    #[test]
    fn browse_puts_the_chosen_folder_in_the_folder_field() {
        let chosen = std::env::temp_dir().join("clips");
        let mut h = dialog_harness(Arc::new(Answering(chosen.clone())));
        h.get_by_role_and_label(Role::Button, i18n::t(Key::SettingsBrowse))
            .click();
        let want = chosen.display().to_string();
        let picked = |hs: &DialogHs| {
            hs.msgs
                .iter()
                .any(|m| matches!(m, Msg::Clip(ClipMsg::SetDir(d)) if *d == want))
        };
        for _ in 0..200 {
            h.step();
            if picked(h.state()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(picked(h.state()), "{:?}", h.state().msgs);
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
                body(ui, &d, |p| is_on_drive(p, Some(b'C')));
            });
        h.run();
        let line = format!(
            "{}: {}",
            i18n::t(Key::SettingsStatusWarning),
            storage_drive::system_drive_warning()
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

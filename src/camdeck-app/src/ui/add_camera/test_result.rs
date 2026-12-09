//! How the result of Test connection is shown: an icon and words, never colour alone, in the test
//! row and in the banner at the top of the Finish step.

use eframe::egui::{self, Margin, RichText, Stroke};

use super::TestState;
use crate::i18n::{self, Key};
use crate::ui::icons::{self, Icon};
use crate::ui::raw_details;
use crate::ui::theme;

/// What the Finish banner says, decided from the test result alone.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Banner {
    /// The test passed; carries the stream summary.
    Connected(String),
    /// The test failed; carries the reason.
    Failed(String),
    /// A test is running.
    Testing,
    /// No test was run: the form is valid and can be added as it is.
    Ready,
}

pub(super) fn banner_for(test: &TestState) -> Banner {
    match test {
        TestState::Done(Ok(summary)) => Banner::Connected(summary.clone()),
        TestState::Done(Err(e)) => Banner::Failed(e.clone()),
        TestState::Running => Banner::Testing,
        TestState::Idle => Banner::Ready,
    }
}

/// The result next to the Test button: a spinner while it runs, then a check or a warning icon
/// with the words. The words are a polite live region, so a screen reader announces the result.
pub(super) fn show_result(ui: &mut egui::Ui, test: &TestState) {
    let p = theme::palette();
    let (icon, color, words) = match test {
        TestState::Idle => return,
        TestState::Running => {
            ui.spinner();
            ui.label(
                RichText::new(i18n::t(Key::AddCamTesting))
                    .font(theme::font(theme::text::BODY_SM))
                    .color(p.text_muted),
            );
            return;
        }
        TestState::Done(Ok(summary)) => (Icon::Check, p.online, i18n::add_cam_test_ok(summary)),
        TestState::Done(Err(_)) => (
            Icon::Warning,
            p.danger,
            i18n::add_cam_test_failed().to_owned(),
        ),
    };
    icons::glyph(ui, icon, 14.0, color);
    let label = ui.label(
        RichText::new(words)
            .font(theme::font(theme::text::BODY_SM))
            .color(color),
    );
    ui.ctx().accesskit_node_builder(label.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

/// The banner at the top of the Finish step.
pub(super) fn show_banner(ui: &mut egui::Ui, banner: &Banner) {
    let p = theme::palette();
    let (icon, fill, edge, title, detail, hint) = match banner {
        Banner::Connected(summary) => (
            Icon::Check,
            p.info_bg,
            p.online,
            i18n::t(Key::AddCamConnectedTitle),
            summary.as_str(),
            None,
        ),
        Banner::Failed(_) => (
            Icon::Warning,
            p.danger_bg,
            p.danger,
            i18n::t(Key::AddCamTestFailedTitle),
            "",
            Some(i18n::t(Key::AddCamTestFailedHint)),
        ),
        Banner::Testing => (
            Icon::Refresh,
            p.accent_soft,
            p.accent,
            i18n::t(Key::AddCamTesting),
            "",
            None,
        ),
        Banner::Ready => (
            Icon::Check,
            p.accent_soft,
            p.accent,
            i18n::t(Key::AddCamReadyTitle),
            i18n::t(Key::AddCamReadyDesc),
            None,
        ),
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(theme::radius::MODAL)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                icons::glyph(ui, icon, 20.0, edge);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(theme::font(theme::text::BODY))
                            .strong()
                            .color(p.text),
                    );
                    for line in [Some(detail), hint].into_iter().flatten() {
                        if !line.is_empty() {
                            ui.label(
                                RichText::new(line)
                                    .font(theme::font(theme::text::BODY_SM))
                                    .color(p.text_muted),
                            );
                        }
                    }
                    if let Banner::Failed(reason) = banner {
                        raw_details::show(ui, "camdeck.add_cam.banner.details", reason);
                    }
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banner_follows_the_real_test_result() {
        assert_eq!(banner_for(&TestState::Idle), Banner::Ready);
        assert_eq!(banner_for(&TestState::Running), Banner::Testing);
        assert_eq!(
            banner_for(&TestState::Done(Ok("H.264 1080p".into()))),
            Banner::Connected("H.264 1080p".into())
        );
        assert_eq!(
            banner_for(&TestState::Done(Err("timed out".into()))),
            Banner::Failed("timed out".into())
        );
    }
}

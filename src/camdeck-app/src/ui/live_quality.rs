//! UI: the per-camera live quality row in a tile's More menu.
//!
//! EZVIZ and Imou cameras give two physical streams, so the row offers Auto, Smooth (sub
//! stream) and HD (main stream). The choice only steers which stream the tile plays; the
//! runner still opens on the main stream and upgrades in the background.

use eframe::egui::{self, CornerRadius, RichText, Stroke};

use camdeck_core::caps::LiveQuality;
use camdeck_core::ids::DeviceId;

use super::theme::{self, radius, text};
use crate::i18n;
use crate::state::{AppState, Msg};

/// Draws the title and the segmented Auto / Smooth / HD control; returns the pick.
pub fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    let p = theme::palette();
    let active = state.live_quality(id);
    let mut out = Vec::new();
    ui.label(
        RichText::new(i18n::live_quality_title())
            .size(text::CAPTION)
            .color(p.text_muted)
            .strong(),
    );
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius::MD))
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for q in LiveQuality::ALL {
                    let selected = q == active;
                    let (fill, fg) = if selected {
                        (p.accent_fill, p.on_accent)
                    } else {
                        (p.transparent, p.text_muted)
                    };
                    let btn = egui::Button::new(
                        RichText::new(i18n::live_quality_label(q))
                            .size(text::CAPTION)
                            .color(fg),
                    )
                    .fill(fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(radius::SM))
                    .min_size(egui::vec2(0.0, 24.0));
                    let resp = ui.add(btn);
                    theme::paint_focus_ring(ui, &resp, radius::SM);
                    if resp.clicked() && !selected {
                        out.push(Msg::SetLiveQuality(id.clone(), q));
                    }
                }
            });
        });
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};

    use super::*;
    use crate::ui::theme::ThemeMode;

    #[test]
    fn the_row_renders_in_both_themes_without_messages() {
        let id = DeviceId::lan("cam-1");
        let dir = DataDir::resolve(Some(r"E:\unused".into()), Path::new(r"E:\unused"));
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let st = AppState::new(&dir, &cfg, Layout::default());
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // The language is a process-wide atomic that other tests flip, so this test leaves it
        // alone; the per-language key coverage lives in the i18n tests.
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            theme::set_mode(mode);
            theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
                assert!(show(ui, &st, &id).is_empty());
            });
        }
        theme::set_mode(ThemeMode::Dark);
    }
}

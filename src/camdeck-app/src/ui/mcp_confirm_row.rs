//! The "Confirm MCP requests" row of Settings > MCP: three modes as a segmented control
//! (ADR-0062). The page only places the row; the choice travels as [`Msg::SetMcpConfirmation`].

use eframe::egui;

use camdeck_config::model::McpConfirmation;

use super::theme;
use crate::i18n::{self, Key};
use crate::state::Msg;

/// Draws the row for the current `mode`; returns the message when the user picks another one.
pub fn show(ui: &mut egui::Ui, mode: McpConfirmation) -> Option<Msg> {
    let options = [
        (McpConfirmation::Never, None, i18n::t(Key::McpConfirmNever)),
        (
            McpConfirmation::Control,
            None,
            i18n::t(Key::McpConfirmControl),
        ),
        (McpConfirmation::All, None, i18n::t(Key::McpConfirmAll)),
    ];
    let width = theme::segmented_width(ui, &options.map(|(_, _, label)| (None, label)));
    let mut picked = None;
    theme::settings_row_fit(
        ui,
        i18n::t(Key::McpConfirmation),
        Some(i18n::t(Key::McpConfirmationHint)),
        width,
        |ui, _rev| {
            picked = theme::segmented_control_named(
                ui,
                "camdeck.settings.mcp_confirmation",
                i18n::t(Key::McpConfirmation),
                Some(mode),
                &options,
            );
        },
    );
    picked.map(Msg::SetMcpConfirmation)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;

    use super::*;
    use crate::state::{AppState, Effect, update};

    #[test]
    fn the_row_shows_its_label_hint_and_three_modes_in_both_languages() {
        for lang in [i18n::Lang::En, i18n::Lang::Vi] {
            i18n::set_lang(lang);
            let mut harness = egui_kittest::Harness::builder()
                .with_size(egui::vec2(700.0, 120.0))
                .with_context_setup(|ctx| {
                    i18n::install_fonts(ctx);
                    theme::install(ctx);
                })
                .build_ui(|ui| {
                    show(ui, McpConfirmation::Control);
                });
            harness.run();
            use egui_kittest::kittest::Queryable;
            for key in [
                Key::McpConfirmation,
                Key::McpConfirmationHint,
                Key::McpConfirmNever,
                Key::McpConfirmControl,
                Key::McpConfirmAll,
            ] {
                // The group is named like its visible label, so more than one node may match.
                assert!(
                    harness.query_all_by_label(i18n::t(key)).next().is_some(),
                    "{key:?}"
                );
            }
        }
    }

    #[test]
    fn the_mode_saves_and_survives_a_reload() {
        let dir = DataDir::resolve(Some("E:\\unused".into()), Path::new("E:\\unused"));
        let mut st = AppState::new(&dir, &Config::default(), Layout::default());
        assert_eq!(st.settings.mcp_confirmation, McpConfirmation::Control);
        assert!(matches!(
            update(&mut st, Msg::SetMcpConfirmation(McpConfirmation::All)).as_slice(),
            [Effect::SaveConfig]
        ));
        assert!(update(&mut st, Msg::SetMcpConfirmation(McpConfirmation::All)).is_empty());
        let cfg = st.to_config();
        assert_eq!(cfg.mcp.confirmation, McpConfirmation::All);
        let again = AppState::new(&dir, &cfg, Layout::default());
        assert_eq!(again.settings.mcp_confirmation, McpConfirmation::All);
    }
}

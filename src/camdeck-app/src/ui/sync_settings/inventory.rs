//! The sync status of each cloud account and camera on the Peeper account page (ADR-0084): one
//! line per item that names the account or the step it waits for, and a "Sign in" button on an
//! account that needs one. Folded when the list is long.

use camdeck_config::model::Config;
use eframe::egui::{self, RichText};

use super::super::theme::{self, ButtonKind, space, text};
use super::widgets::hint;
use crate::i18n::sync_round::status as words;
use crate::i18n::{self, Key};
use crate::record_sync::status::{
    self, Facts, ItemStatus, account_status, camera_status, unsynced_account,
};
use crate::state::{AppState, Msg};

/// More rows than this start folded.
const OPEN_UP_TO: usize = 6;

/// The section, below the last round. Shows why when the statuses cannot be worked out.
pub(super) fn section(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
    let cfg = match status::config_of(state) {
        Ok(cfg) => cfg,
        Err(why) => {
            hint(ui, &words::line(&ItemStatus::Unsupported(why)));
            ui.add_space(space::SM);
            return;
        }
    };
    let rows = cfg.camera.len()
        + cfg
            .bridges
            .values()
            .map(|b| b.accounts.len())
            .sum::<usize>();
    if rows == 0 {
        return;
    }
    let p = theme::palette();
    egui::CollapsingHeader::new(
        RichText::new(words::title())
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    )
    .id_salt("camdeck.sync.inventory")
    .default_open(rows <= OPEN_UP_TO)
    .show(ui, |ui| rows_of(ui, state, &cfg, msgs));
    ui.add_space(space::SM);
}

fn rows_of(ui: &mut egui::Ui, state: &AppState, cfg: &Config, msgs: &mut Vec<Msg>) {
    let f = Facts::of(state, cfg);
    for (bridge, b) in &cfg.bridges {
        for a in &b.accounts {
            let s = account_status(&f, bridge, a);
            let mut line = words::line(&s);
            if unsynced_account(&s) && state.sync_anomaly.flagged() {
                line = format!("{line}. {}", words::anomaly(state.sync_anomaly.rounds()));
            }
            let title = format!("{bridge} · {}", status::label(a));
            let sign_in = theme::settings_row(ui, &title, Some(&line), |ui| {
                unsynced_account(&s)
                    && theme::add_button(ui, ButtonKind::Primary, i18n::t(Key::BridgeSignIn), true)
                        .clicked()
            });
            if sign_in {
                msgs.extend([
                    Msg::OpenBridge(bridge.clone()),
                    Msg::BridgeLoginStart(bridge.clone()),
                ]);
            }
        }
    }
    for cam in &cfg.camera {
        let line = words::line(&camera_status(&f, cam));
        theme::settings_row(ui, &cam.name, Some(&line), |_| {});
    }
}

#[cfg(test)]
#[path = "inventory_tests.rs"]
mod tests;

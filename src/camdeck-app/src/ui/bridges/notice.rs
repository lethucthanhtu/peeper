//! The host notice for an EZVIZ account that keeps no sign-in for sync.
//!
//! EZVIZ keeps only session tokens, so a sign-in made before sign-ins synced cannot reach the
//! user's other devices. While such an account exists the host asks for one sign-in here.
//! "Later" hides the notice for this run only; it returns at the next start, and it goes away
//! by itself once a sign-in is kept or the account is removed.

use eframe::egui::{self, Align2, RichText, Stroke};

use super::BridgesState;
use crate::i18n::{self, Key};
use crate::record_sync::bridge_login_store::UnsyncedSignIn;
use crate::state::{AppState, Msg};
use crate::ui::confirm;
use crate::ui::theme::{self, ButtonKind, radius, space, text};

/// The only bridge whose old sign-ins cannot be copied without the user (Imou copies silently).
const EZVIZ: &str = "ezviz";
const WIDTH: f32 = 420.0;

/// The accounts the notice asks about: EZVIZ, synced passwords on, signed in to the Peeper
/// account, and not put off with "Later".
fn pending<'a>(state: &'a AppState, mem: &BridgesState) -> Vec<&'a UnsyncedSignIn> {
    let s = &state.settings;
    if s.cloud_off || !s.sync_passwords || state.sync.account.is_none() {
        return Vec::new();
    }
    state
        .unsynced_sign_ins
        .iter()
        .filter(|u| u.bridge == EZVIZ && !mem.notice_later.contains(&u.account_id))
        .collect()
}

/// Shows the notice for the first pending account, at the top centre of the window.
/// "Sign in" opens that bridge's sign-in in the bridges dialog.
pub fn show(ctx: &egui::Context, state: &AppState, mem: &mut BridgesState) -> Vec<Msg> {
    let Some(u) = pending(state, mem).into_iter().next() else {
        return Vec::new();
    };
    let p = theme::palette();
    let top = ctx.content_rect().center_top() + egui::vec2(0.0, space::XL);
    let (mut sign_in, mut later) = (false, false);
    egui::Area::new(egui::Id::unique("camdeck.bridges.sign_in_notice"))
        .fixed_pos(top)
        .pivot(Align2::CENTER_TOP)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(p.bg_panel)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(radius::LG)
                .inner_margin(egui::Margin::symmetric(space::MD as i8, space::SM as i8))
                .show(ui, |ui| {
                    ui.set_max_width(WIDTH);
                    let head = ui.label(
                        RichText::new(i18n::sync_passwords::sign_in_to_sync(&u.label))
                            .font(theme::font(text::BODY_SM))
                            .color(p.text),
                    );
                    confirm::polite(ui, &head);
                    ui.add_space(space::XS);
                    ui.horizontal(|ui| {
                        let label = i18n::t(Key::BridgeSignIn);
                        sign_in = theme::add_button(ui, ButtonKind::Primary, label, true).clicked();
                        let label = i18n::t(Key::UpdateLater);
                        later = theme::add_button(ui, ButtonKind::Secondary, label, true).clicked();
                    });
                });
        });
    if later {
        mem.notice_later.insert(u.account_id.clone());
    }
    if sign_in {
        let b = u.bridge.clone();
        return vec![Msg::OpenBridge(b.clone()), Msg::BridgeLoginStart(b)];
    }
    Vec::new()
}

#[cfg(test)]
#[path = "notice_tests.rs"]
mod tests;

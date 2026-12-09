//! The token row: reveal, copy and regenerate. A revealed token lives only in egui's temporary
//! memory and goes away on a timer or when the page is left.

use std::time::{Duration, Instant};

use camdeck_core::secret::SecretStore;
use eframe::egui::{self, RichText};
use secrecy::{ExposeSecret as _, SecretString};

use super::{Copied, HttpView, copy};
use crate::i18n::{self, Key};
use crate::mcp_http;
use crate::state::Msg;
use crate::ui::theme::{self, space, text};

/// How long a revealed token stays on screen.
pub const REVEAL_FOR: Duration = Duration::from_secs(30);
/// A revealed token is also hidden once the panel has not been drawn for this long: the user
/// went to another page or closed Settings. While it is on screen the panel asks for a repaint
/// at least every [`REVEAL_TICK`], which is well inside this.
pub const LEFT_AFTER: Duration = Duration::from_secs(3);
const REVEAL_TICK: Duration = Duration::from_secs(1);

/// True once a token revealed at `since` has been shown long enough.
pub fn revealed_expired(since: Instant, now: Instant) -> bool {
    now.saturating_duration_since(since) >= REVEAL_FOR
}

/// True when the panel was last drawn at `seen`, so long ago that the user must have left it.
pub fn panel_left(seen: Instant, now: Instant) -> bool {
    now.saturating_duration_since(seen) > LEFT_AFTER
}

/// A token that is on screen: when it was revealed and when the panel last drew it.
#[derive(Clone)]
struct Revealed {
    token: SecretString,
    since: Instant,
    seen: Instant,
}

impl Default for Revealed {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            token: SecretString::from(String::new()),
            since: now,
            seen: now,
        }
    }
}

impl Revealed {
    fn gone(&self, now: Instant) -> bool {
        revealed_expired(self.since, now) || panel_left(self.seen, now)
    }
}

/// Where the revealed token is kept while it is on screen: egui's temporary memory only.
fn revealed_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.http.revealed")
}

/// Forgets a revealed token (the memory is zeroed as the value drops).
fn hide(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<Revealed>(revealed_id()));
}

/// Forgets a revealed token and an open Regenerate question; called while the HTTP panel is not
/// shown.
pub fn forget_revealed(ui: &egui::Ui) {
    hide(ui.ctx());
    ui.data_mut(|d| d.remove_temp::<RegenerateAsk>(regenerate_ask_id()));
}

/// Where the Regenerate button is: its own button, or the question with Cancel and Confirm.
/// Kept in egui's temporary memory.
#[derive(Clone, Copy, Debug, Default)]
struct RegenerateAsk {
    /// The question is on screen.
    asking: bool,
    /// Move the focus to Cancel when the question is drawn.
    focus_cancel: bool,
    /// Move the focus back to Regenerate when its button is drawn.
    focus_regenerate: bool,
}

fn regenerate_ask_id() -> egui::Id {
    egui::Id::unique("camdeck.settings.mcp.http.regenerate_ask")
}

/// Marks a label as a live region: a screen reader reads it out when it appears.
pub(super) fn live(ui: &egui::Ui, resp: &egui::Response, mode: egui::accesskit::Live) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(mode);
    });
}

/// Gives a widget an accessible description, read after its name.
pub(super) fn describe(ui: &egui::Ui, resp: &egui::Response, description: &str) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(description);
    });
}

/// The Regenerate button, or its inline question with Cancel and Confirm. Regenerating cuts off
/// every connected AI app, so it asks first (as "Reset all shortcuts" does). Only Confirm returns
/// true; Cancel and Esc change nothing and send the focus back to the Regenerate button.
fn regenerate(ui: &mut egui::Ui) -> bool {
    let p = theme::palette();
    let mut ask: RegenerateAsk = ui
        .data(|d| d.get_temp(regenerate_ask_id()))
        .unwrap_or_default();
    let before = ask;
    let mut confirmed = false;
    // Esc answers the question with Cancel.
    if ask.asking
        && ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        ask.asking = false;
        ask.focus_regenerate = true;
    }
    if !ask.asking {
        let button = theme::icon_text_button(
            ui,
            theme::ButtonKind::Danger,
            None,
            i18n::t(Key::McpHttpRegenerate),
            true,
            true,
        );
        if std::mem::take(&mut ask.focus_regenerate) {
            button.request_focus();
        }
        if button.clicked() {
            ask.asking = true;
            ask.focus_cancel = true;
        }
    } else {
        let question = ui.label(
            RichText::new(i18n::t(Key::McpHttpRegenerateAsk))
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        );
        live(ui, &question, egui::accesskit::Live::Polite);
        // Cancel is first in the focus order and holds the focus: Enter is the safe answer.
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        describe(ui, &cancel, i18n::t(Key::McpHttpRegenerateAsk));
        if std::mem::take(&mut ask.focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            ask.asking = false;
            ask.focus_regenerate = true;
        }
        let confirm = theme::add_button(
            ui,
            theme::ButtonKind::DangerSolid,
            i18n::t(Key::Confirm),
            true,
        );
        describe(ui, &confirm, i18n::t(Key::McpHttpRegenerateAsk));
        if confirm.clicked() {
            ask.asking = false;
            ask.focus_regenerate = true;
            confirmed = true;
        }
    }
    if (ask.asking, ask.focus_cancel, ask.focus_regenerate)
        != (before.asking, before.focus_cancel, before.focus_regenerate)
    {
        ui.data_mut(|d| d.insert_temp(regenerate_ask_id(), ask));
        ui.ctx().request_repaint();
    }
    confirmed
}

/// The toast that answers a token replacement, shown once the Credential Manager has answered.
pub fn regenerate_toast(saved: bool) -> (crate::ui::toast::ToastKind, Key) {
    if saved {
        (
            crate::ui::toast::ToastKind::Success,
            Key::McpHttpRegenerated,
        )
    } else {
        (
            crate::ui::toast::ToastKind::Error,
            Key::McpHttpRegenerateFailed,
        )
    }
}

/// Hides a revealed token that has been on screen too long or whose page is no longer drawn.
/// The app calls it every frame, also while Settings is closed or the window is hidden.
pub fn sweep_revealed(ctx: &egui::Context) {
    let now = Instant::now();
    let revealed = ctx.data(|d| d.get_temp::<Revealed>(revealed_id()));
    match revealed {
        Some(revealed) if revealed.gone(now) => hide(ctx),
        Some(_) => ctx.request_repaint_after(REVEAL_TICK),
        None => {}
    }
}

/// What a copy of a text that holds the token came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TokenCopy {
    /// The text is on the clipboard.
    Done,
    /// The clipboard would not take it.
    ClipboardRefused,
    /// There is no token to put in it: the Credential Manager has none or would not answer.
    NoToken,
}

/// Builds a text from the stored token with `make` and hands it to `put` (the clipboard). The
/// token is read only now, when the user asked, never made here, so the text always matches the
/// token the server checks. The text leaves as a [`SecretString`] so it is wiped after use.
pub(super) fn copy_with_token(
    store: &dyn SecretStore,
    make: impl FnOnce(&str) -> String,
    put: impl FnOnce(SecretString) -> bool,
) -> TokenCopy {
    let Ok(token) = mcp_http::stored_token(store) else {
        return TokenCopy::NoToken;
    };
    let text = SecretString::from(make(token.expose_secret()));
    if put(text) {
        TokenCopy::Done
    } else {
        TokenCopy::ClipboardRefused
    }
}

/// Tells the user how a [`copy_with_token`] went with a toast; `done` is the success sentence.
/// True when the text was copied.
pub(super) fn announce_copy(ctx: &egui::Context, outcome: TokenCopy, done: Key) -> bool {
    use crate::ui::toast::{ToastKind, notify};
    match outcome {
        TokenCopy::Done => notify(ctx, ToastKind::Success, i18n::t(done)),
        TokenCopy::ClipboardRefused => {
            notify(ctx, ToastKind::Error, i18n::t(Key::McpHttpCopyFailed));
        }
        TokenCopy::NoToken => notify(ctx, ToastKind::Error, i18n::t(Key::McpHttpStatusNoToken)),
    }
    outcome == TokenCopy::Done
}

/// The token, masked or revealed, with Reveal/Hide, Copy token and Regenerate.
pub(super) fn token_row(ui: &mut egui::Ui, view: &HttpView<'_>, msgs: &mut Vec<Msg>) {
    let p = theme::palette();
    ui.add_space(space::SM);
    ui.label(
        RichText::new(i18n::t(Key::McpHttpToken))
            .font(theme::font(text::BODY_SM))
            .color(p.text_muted),
    );
    ui.add_space(space::XS);
    sweep_revealed(ui.ctx());
    let now = Instant::now();
    let revealed: Option<Revealed> = ui.data(|d| d.get_temp(revealed_id()));
    if let Some(on_screen) = &revealed {
        let mut seen = on_screen.clone();
        seen.seen = now;
        ui.data_mut(|d| d.insert_temp(revealed_id(), seen));
        let left = REVEAL_FOR.saturating_sub(now.saturating_duration_since(on_screen.since));
        ui.ctx().request_repaint_after(left.min(REVEAL_TICK));
    }
    let shown = revealed.as_ref().map_or_else(
        || "\u{2022}".repeat(12),
        |on_screen| on_screen.token.expose_secret().to_owned(),
    );
    ui.label(
        RichText::new(shown)
            .monospace()
            .size(text::BODY_SM)
            .color(p.text),
    );
    ui.add_space(space::XS);
    ui.horizontal_wrapped(|ui| {
        // The Settings page zeroes the item spacing; keep the three buttons a token apart.
        ui.spacing_mut().item_spacing.x = space::SM;
        let reveal_label = i18n::t(if revealed.is_some() {
            Key::McpHttpHide
        } else {
            Key::McpHttpReveal
        });
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            reveal_label,
            true,
            true,
        )
        .clicked()
        {
            if revealed.is_some() {
                hide(ui.ctx());
            } else if let Ok(token) = mcp_http::stored_token(view.store.as_ref()) {
                let now = Instant::now();
                let shown = Revealed {
                    token,
                    since: now,
                    seen: now,
                };
                ui.data_mut(|d| d.insert_temp(revealed_id(), shown));
                ui.ctx().request_repaint_after(REVEAL_TICK);
            } else {
                crate::ui::toast::notify(
                    ui.ctx(),
                    crate::ui::toast::ToastKind::Error,
                    i18n::t(Key::McpHttpStatusNoToken),
                );
            }
        }
        let ctx = ui.ctx().clone();
        crate::ui::copy_button::show(ui, "token", Some(i18n::t(Key::McpHttpCopyToken)), || {
            let outcome = copy_with_token(view.store.as_ref(), str::to_owned, |token| {
                copy(&ctx, Copied::Secret(token))
            });
            announce_copy(&ctx, outcome, Key::SettingsMcpCopied)
        });
        if regenerate(ui) {
            hide(ui.ctx());
            msgs.push(Msg::McpHttpRegenerate);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revealed_token_expires_after_the_reveal_time() {
        let start = Instant::now();
        assert!(!revealed_expired(start, start));
        assert!(!revealed_expired(
            start,
            start + REVEAL_FOR - Duration::from_millis(1)
        ));
        assert!(revealed_expired(start, start + REVEAL_FOR));
        assert!(
            !revealed_expired(start + REVEAL_FOR, start),
            "a clock step back is not expiry"
        );
    }

    #[test]
    fn a_panel_that_stopped_drawing_counts_as_left() {
        let seen = Instant::now();
        assert!(!panel_left(seen, seen + LEFT_AFTER));
        assert!(panel_left(
            seen,
            seen + LEFT_AFTER + Duration::from_millis(1)
        ));
        assert!(
            LEFT_AFTER > REVEAL_TICK,
            "a redraw tick must land inside the gap"
        );
    }

    #[test]
    fn a_revealed_token_is_gone_when_either_clock_runs_out() {
        let start = Instant::now();
        let shown = Revealed {
            token: SecretString::from("pmcp_test_not_a_real_token".to_owned()),
            since: start,
            seen: start,
        };
        assert!(!shown.gone(start + Duration::from_secs(1)));
        assert!(shown.gone(start + LEFT_AFTER + Duration::from_secs(1)));
        let watched = Revealed {
            seen: start + REVEAL_FOR,
            ..shown.clone()
        };
        assert!(
            watched.gone(start + REVEAL_FOR),
            "30 s is the cap even when watched"
        );
        assert!(!watched.gone(start + REVEAL_FOR - Duration::from_secs(1)));
    }

    #[test]
    fn sweeping_hides_a_stale_token_and_keeps_a_fresh_one() {
        let ctx = egui::Context::default();
        let now = Instant::now();
        let put = |since: Instant, seen: Instant| {
            ctx.data_mut(|d| {
                d.insert_temp(
                    revealed_id(),
                    Revealed {
                        token: SecretString::from("pmcp_test_not_a_real_token".to_owned()),
                        since,
                        seen,
                    },
                );
            });
        };
        let held = || {
            ctx.data(|d| d.get_temp::<Revealed>(revealed_id()))
                .is_some()
        };
        put(now, now);
        sweep_revealed(&ctx);
        assert!(held());
        let Some(old) = now.checked_sub(REVEAL_FOR + Duration::from_secs(1)) else {
            return;
        };
        put(old, now);
        sweep_revealed(&ctx);
        assert!(!held(), "past the reveal time");
        put(now, old);
        sweep_revealed(&ctx);
        assert!(!held(), "the page was not drawn for a while");
    }

    #[test]
    fn the_regenerate_toast_follows_the_credential_manager_answer() {
        use crate::ui::toast::ToastKind;
        assert_eq!(
            regenerate_toast(true),
            (ToastKind::Success, Key::McpHttpRegenerated)
        );
        assert_eq!(
            regenerate_toast(false),
            (ToastKind::Error, Key::McpHttpRegenerateFailed)
        );
    }

    /// Draws the open Regenerate question and returns what it painted.
    fn asking_frame() -> (egui::Context, egui::FullOutput) {
        let ctx = crate::ui::mcp_connect::test_support::app_ctx();
        ctx.data_mut(|d| {
            d.insert_temp(
                regenerate_ask_id(),
                RegenerateAsk {
                    asking: true,
                    ..RegenerateAsk::default()
                },
            );
        });
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            regenerate(ui);
        });
        out.textures_delta.clear();
        (ctx, out)
    }

    #[test]
    fn the_regenerate_confirm_is_the_solid_danger_button() {
        let (_ctx, out) = asking_frame();
        let danger = theme::palette().danger_fill;
        let solid = crate::ui::mcp_connect::test_support::filled_rects(&out)
            .into_iter()
            .filter(|(fill, _)| *fill == danger)
            .count();
        assert_eq!(solid, 1, "only Confirm is solid danger; Cancel is not");
    }

    #[test]
    fn the_regenerate_question_offers_cancel_and_confirm_by_name() {
        use egui_kittest::kittest::Queryable;
        let mut harness = crate::ui::mcp_connect::test_support::app_harness(|ui| {
            ui.data_mut(|d| {
                d.insert_temp(
                    regenerate_ask_id(),
                    RegenerateAsk {
                        asking: true,
                        ..RegenerateAsk::default()
                    },
                );
            });
            regenerate(ui);
        });
        harness.run();
        assert!(harness.query_by_label(i18n::t(Key::Cancel)).is_some());
        assert!(harness.query_by_label(i18n::t(Key::Confirm)).is_some());
    }

    /// What `copy_with_token` put on the clipboard, or `None` when `put` was never called.
    fn copied_with(
        store: &dyn SecretStore,
        make: impl FnOnce(&str) -> String,
        accept: bool,
    ) -> (TokenCopy, Option<String>) {
        let mut put_text = None;
        let outcome = copy_with_token(store, make, |text| {
            put_text = Some(text.expose_secret().to_owned());
            accept
        });
        (outcome, put_text)
    }

    #[test]
    fn a_copy_builds_its_text_from_the_stored_token() {
        let store = crate::ui::mcp_connect::test_support::store_with_token("pmcp_fake_token_a");
        let (outcome, text) = copied_with(store.as_ref(), |t| format!("Bearer {t}"), true);
        assert_eq!(outcome, TokenCopy::Done);
        assert_eq!(text.as_deref(), Some("Bearer pmcp_fake_token_a"));
    }

    #[test]
    fn a_copy_without_a_token_puts_nothing_on_the_clipboard() {
        let store = camdeck_core::secret::InMemorySecretStore::new();
        let (outcome, text) = copied_with(&store, str::to_owned, true);
        assert_eq!(outcome, TokenCopy::NoToken);
        assert_eq!(text, None);
        store.set_unavailable(true);
        assert_eq!(
            copied_with(&store, str::to_owned, true).0,
            TokenCopy::NoToken,
            "a Credential Manager that will not answer"
        );
    }

    #[test]
    fn a_refused_clipboard_is_not_reported_as_copied() {
        let store = crate::ui::mcp_connect::test_support::store_with_token("pmcp_fake_token_b");
        let (outcome, _) = copied_with(store.as_ref(), str::to_owned, false);
        assert_eq!(outcome, TokenCopy::ClipboardRefused);
    }
}

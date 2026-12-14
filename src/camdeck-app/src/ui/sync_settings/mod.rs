//! UI: the "Peeper account" group of Settings > Accounts & bridges (ADR-0061).
//!
//! Without an account the group says "Local mode": the data stays on this device and no account is
//! needed. Where the build has a sync backend, "Sign in with Google" is an optional, quiet action
//! under that text; it opens the system browser, and while the browser is open the group says so and
//! offers Cancel. The "Cloud sync" switch (signed out only), when turned off, hides sign-in and keeps
//! the client from ever calling the backend. Signed in it shows who, what the account holds, a quiet
//! "Sync now" and, after a failure, the reason with Try again; "Sign out" asks first and can also
//! forget the sync data on this PC. Sync itself runs by itself after sign-in and on start. Every
//! string goes through [`crate::i18n`]; the status is a polite live region so a screen reader hears
//! it change.
//!
//! The account keys (ADR-0051, decision A) need the user only at a few moments: the recovery code
//! is shown once on the first device and must be confirmed as saved; a new device shows a code to
//! approve on a device that is already signed in, or takes the recovery code; a signed-in device
//! lists the devices, approves or denies new ones, removes old ones and makes a new recovery code.

mod approval;
mod devices;
mod first_mode;
#[cfg(test)]
mod first_mode_tests;
mod form;
#[cfg(test)]
mod kittest_tests;
mod mode;
#[cfg(test)]
mod mode_tests;
mod recovery;
mod save_code;
mod status;
mod widgets;

use eframe::egui::{self, RichText};

use super::google_button;
use super::icons::Icon;
use super::theme::{self, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::sync_flow::{KeyPhase, SyncFlow, SyncReport, SyncStatus, SyncStatusText};

use approval::approval_card;
use devices::devices;
pub use form::SyncForm;
use mode::mode_section;
use recovery::recovery_card;
pub use status::{error_text, status_icon, status_text, tone};
use status::{needs_key_note, status};
use widgets::{confirm, describe, forget_box, hint};

/// The group: draws it and returns what the user asked for.
pub fn show(ui: &mut egui::Ui, state: &AppState, form: &mut SyncForm) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let sync = &state.sync;
    let code_on_screen = sync.account.is_some()
        && sync.available
        && matches!(sync.keys, KeyPhase::ShowRecovery { .. });
    if !code_on_screen {
        // A folder answer that comes late must never write a code that is gone, or the next one.
        form.save.reset();
    }
    theme::settings_group(ui, |ui| match &sync.account {
        Some(account) if sync.available => {
            form.confirm_forget = false;
            theme::settings_row(ui, i18n::t(Key::SyncAccount), None, |ui| status(ui, state));
            signed_in(ui, state, form, &account.email, &mut msgs);
        }
        _ => {
            form.close_sign_out();
            local_mode(ui, state, form, &mut msgs);
        }
    });
    msgs
}

/// No account: "Local mode", the default and fully featured way to use Peeper. Sign-in is an
/// optional extra where the build has a sync backend, and the switch below it turns cloud sync off
/// for good. A build without a backend shows the text alone, with nothing to turn on or off.
/// "Forget sync data on this device" works here too, signed out or with cloud sync off: it only
/// deletes what this PC keeps and sends nothing.
fn local_mode(ui: &mut egui::Ui, state: &AppState, form: &mut SyncForm, msgs: &mut Vec<Msg>) {
    let sync = &state.sync;
    let cloud_off = state.settings.cloud_off;
    // Local mode is a calm state, not a status: the dot only appears while something is going on
    // (the browser is open, a sign-in failed).
    let quiet = cloud_off
        || matches!(
            sync.indicator().1,
            SyncStatusText::Unavailable | SyncStatusText::SignedOut
        );
    theme::settings_row(
        ui,
        i18n::t(Key::SyncLocalMode),
        Some(i18n::t(Key::SyncLocalModeHint)),
        |ui| {
            if !quiet {
                status(ui, state);
            }
        },
    );
    if !sync.available {
        return;
    }
    if !cloud_off {
        sign_in_form(ui, state, form, msgs);
    }
    theme::settings_divider(ui);
    // The switch waits while a sign-in is running; the state refuses it then too.
    ui.add_enabled_ui(!sync.busy(), |ui| {
        // A positive switch: on means cloud sync is allowed, so the message carries the opposite.
        let mut on = !cloud_off;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SyncCloudSwitchTitle),
            Some(i18n::t(Key::SyncCloudSwitchHint)),
            &mut on,
        )
        .changed()
        {
            msgs.push(Msg::SetCloudOff(!on));
        }
    });
    forget_local(ui, form, msgs);
}

/// The signed-out "Forget sync data on this device": a button, then a question with Cancel first.
fn forget_local(ui: &mut egui::Ui, form: &mut SyncForm, msgs: &mut Vec<Msg>) {
    let hint_words = i18n::t(Key::SyncForgetDataHint);
    theme::settings_divider(ui);
    theme::settings_row(ui, i18n::t(Key::SyncForgetLocal), Some(hint_words), |ui| {
        // While the question is open it carries the only "Forget" button.
        if !form.confirm_forget {
            let resp = theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                None,
                i18n::t(Key::SyncForgetLocalButton),
                true,
                true,
            );
            describe(ui, &resp, i18n::t(Key::SyncForgetLocal));
            if resp.clicked() {
                form.ask_forget();
            }
        }
    });
    if form.confirm_forget {
        match confirm(
            ui,
            &mut form.focus_cancel,
            i18n::t(Key::SyncForgetLocalAsk),
            i18n::t(Key::SyncForgetLocalButton),
            |_| {},
        ) {
            Some(true) => {
                form.confirm_forget = false;
                msgs.push(Msg::SyncSignOut { forget_data: true });
            }
            Some(false) => form.confirm_forget = false,
            None => {}
        }
    }
}

fn sign_in_form(ui: &mut egui::Ui, state: &AppState, form: &mut SyncForm, msgs: &mut Vec<Msg>) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    if state.sync.status == SyncStatus::SigningIn {
        // The browser is open; the app waits for it and says so, with a way out.
        let p = theme::palette();
        ui.label(
            RichText::new(i18n::t(Key::SyncWaitingForBrowser))
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted),
        );
        ui.add_space(space::SM);
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            i18n::t(Key::SyncCancelSignIn),
            false,
            true,
        )
        .clicked()
        {
            msgs.push(Msg::SyncCancelSignIn);
        }
        ui.add_space(space::SM);
        return;
    }
    if let SyncStatus::Failed(e) = state.sync.status {
        theme::error_alert(ui, error_text(e));
        ui.add_space(space::SM);
    }
    hint(ui, i18n::t(Key::SyncAccountHint));
    ui.add_space(space::SM);
    // Signing in may create the account, so the user picks its mode before the button works.
    let picked = first_mode::first_mode_choice(ui, form);
    ui.add_space(space::SM);
    let ready = picked.filter(|_| !state.sync.busy());
    let google = google_button::google_button(ui, ready.is_some());
    if picked.is_none() {
        describe(ui, &google, i18n::sync_mode::mode_pick_first());
    }
    if google.clicked()
        && let Some(mode) = ready
    {
        msgs.push(Msg::SyncSignIn(mode));
    }
    ui.add_space(space::XS);
    ui.label(
        RichText::new(i18n::t(Key::SyncSignInBrowserHint))
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    );
    ui.add_space(space::SM);
}

fn signed_in(
    ui: &mut egui::Ui,
    state: &AppState,
    form: &mut SyncForm,
    email: &str,
    msgs: &mut Vec<Msg>,
) {
    let sync = &state.sync;
    theme::settings_divider(ui);
    theme::settings_row(ui, &i18n::sync_signed_in_as(email), None, |ui| {
        // While the question is open it carries the only "Sign out" button.
        // It waits while a key action runs: the state refuses it then too.
        if !form.confirm_sign_out
            && theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                None,
                i18n::t(Key::SyncSignOut),
                true,
                !sync.key_busy,
            )
            .clicked()
        {
            form.ask_sign_out();
        }
    });
    if form.confirm_sign_out {
        match confirm(
            ui,
            &mut form.focus_cancel,
            i18n::t(Key::SyncSignOutAsk),
            i18n::t(Key::SyncSignOut),
            |ui| forget_box(ui, &mut form.forget_data),
        ) {
            Some(true) => {
                let forget_data = form.forget_data;
                form.close_sign_out();
                msgs.push(Msg::SyncSignOut { forget_data });
            }
            Some(false) => form.close_sign_out(),
            None => {}
        }
    }
    if let Some(preview) = sync.preview {
        theme::settings_divider(ui);
        theme::settings_row(
            ui,
            i18n::t(Key::SyncPreviewTitle),
            Some(&i18n::sync_preview_counts(
                preview.cameras,
                preview.accounts,
                preview.preferences,
            )),
            |_| {},
        );
    }
    if sync.status == SyncStatus::NeedsKey {
        needs_key_note(ui, sync, msgs);
    }
    keys(ui, sync, form, msgs);
    if sync.status == SyncStatus::NeedsKey {
        // Nothing syncs until the keys are usable here; the card above says what to do.
        return;
    }
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    // The status line above already announces "Sync failed"; the details stay a plain notice so
    // the screen reader does not say the failure twice.
    if let SyncStatus::Failed(e) = sync.status {
        theme::error_notice(ui, error_text(e));
        ui.add_space(space::SM);
    }
    if let SyncStatus::UpToDate(report) = &sync.status {
        last_round(ui, report);
    }
    let failed = matches!(sync.status, SyncStatus::Failed(_));
    let label = if failed {
        i18n::t(Key::SyncRetry)
    } else {
        i18n::t(Key::SyncNow)
    };
    // Sync runs by itself; the button is the secondary way, and the main one after a failure.
    let kind = if failed {
        theme::ButtonKind::Primary
    } else {
        theme::ButtonKind::Secondary
    };
    if theme::icon_text_button(ui, kind, Some(Icon::Refresh), label, true, !sync.busy()).clicked() {
        msgs.push(Msg::SyncNow);
    }
    ui.add_space(space::SM);
}

/// When the last good round ran, and what it could not settle quietly.
fn last_round(ui: &mut egui::Ui, report: &SyncReport) {
    if let Ok(secs) = u64::try_from(report.at)
        && secs > 0
    {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        hint(ui, &i18n::sync_last_synced(&i18n::format_relative_time(at)));
        ui.add_space(space::SM);
    }
    // Settled by itself, so a plain line, not a red box.
    if report.conflicts > 0 {
        hint(ui, &i18n::sync_conflict_notice(report.conflicts));
        ui.add_space(space::SM);
    }
    let skipped = report.unreadable + report.too_large;
    if skipped > 0 {
        theme::error_notice(ui, &i18n::sync_skipped_notice(skipped));
        ui.add_space(space::SM);
    }
}

/// The key part of the group: whatever the keys need from the user right now.
fn keys(ui: &mut egui::Ui, sync: &SyncFlow, form: &mut SyncForm, msgs: &mut Vec<Msg>) {
    match &sync.keys {
        KeyPhase::ShowRecovery { code, replaced } => {
            recovery_card(ui, code, *replaced, form, msgs);
        }
        KeyPhase::AwaitingApproval { code, confirmed } => {
            approval_card(ui, sync, form, code.as_deref(), *confirmed, msgs);
        }
        KeyPhase::Ready => {
            mode_section(ui, sync, form, msgs);
            if let Some(view) = &sync.key_view {
                devices(ui, sync, view, form, msgs);
            }
        }
        KeyPhase::Unknown => {}
    }
    // The answer to something the user just did (approve, remove, unlock): announced at once.
    if let Some(e) = sync.key_error {
        ui.add_space(space::SM);
        theme::error_alert(ui, error_text(e));
    }
}

//! UI: the "Peeper account" group of Settings > Accounts & bridges (ADR-0061).
//!
//! Signed out it is an e-mail field, a password field and one Sign in button. Signed in it shows
//! who, what the first sign-in brought down, a quiet "Sync now" and, after a failure, the reason
//! with Try again. Sync itself runs by itself after sign-in and on start. Every string goes
//! through [`crate::i18n`]; the status is a polite live region so a screen reader hears it change.

use eframe::egui::{self, RichText};
use secrecy::SecretString;

use super::icons::Icon;
use super::theme::{self, StatusTone, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::sync_flow::{SyncError, SyncStatus, SyncStatusText, Tone};

/// What the sign-in form holds between frames. The password is cleared on submit.
#[derive(Default)]
pub struct SyncForm {
    pub email: String,
    password: String,
}

impl std::fmt::Debug for SyncForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncForm")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .finish()
    }
}

impl SyncForm {
    /// Sets the password text, for tests that cannot type into the field.
    pub fn set_password(&mut self, password: &str) {
        self.password = password.to_owned();
    }

    /// The submit message, when both fields are filled. Empties the password either way.
    fn submit(&mut self) -> Option<Msg> {
        let password = std::mem::take(&mut self.password);
        let email = self.email.trim().to_owned();
        if email.is_empty() || password.is_empty() {
            self.password = password;
            return None;
        }
        Some(Msg::SyncSignIn {
            email,
            password: SecretString::from(password),
        })
    }
}

/// The translated words of a status.
pub fn status_text(text: SyncStatusText) -> &'static str {
    i18n::t(match text {
        SyncStatusText::Unavailable => Key::SyncStatusUnavailable,
        SyncStatusText::SignedOut => Key::SyncStatusSignedOut,
        SyncStatusText::SigningIn => Key::SyncStatusSigningIn,
        SyncStatusText::Syncing => Key::SyncStatusSyncing,
        SyncStatusText::UpToDate => Key::SyncStatusUpToDate,
        SyncStatusText::Failed => Key::SyncStatusFailed,
    })
}

/// The sentence for a failure.
pub fn error_text(e: SyncError) -> &'static str {
    i18n::t(match e {
        SyncError::Unavailable => Key::SyncErrorUnavailable,
        SyncError::BadCredentials => Key::SyncErrorBadCredentials,
        SyncError::Network => Key::SyncErrorNetwork,
        SyncError::Key => Key::SyncErrorKey,
    })
}

/// The status-dot colour of a tone.
pub fn tone(t: Tone) -> StatusTone {
    match t {
        Tone::Good => StatusTone::Good,
        Tone::Warn => StatusTone::Warn,
        Tone::Bad => StatusTone::Bad,
        Tone::Idle => StatusTone::Idle,
    }
}

/// The status as a dot and a word, a polite live region.
fn status(ui: &mut egui::Ui, state: &AppState) {
    let p = theme::palette();
    let (t, words) = state.sync.indicator();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        theme::status_dot(ui, tone(t));
        let label = ui.label(
            RichText::new(status_text(words))
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted),
        );
        ui.ctx().accesskit_node_builder(label.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
    });
}

/// The group: draws it and returns what the user asked for.
pub fn show(ui: &mut egui::Ui, state: &AppState, form: &mut SyncForm) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let sync = &state.sync;
    theme::settings_group(ui, |ui| {
        if !sync.available {
            theme::settings_row(
                ui,
                i18n::t(Key::SyncAccount),
                Some(i18n::t(Key::SyncUnavailableHint)),
                |ui| status(ui, state),
            );
            return;
        }
        theme::settings_row(
            ui,
            i18n::t(Key::SyncAccount),
            Some(i18n::t(Key::SyncAccountHint)),
            |ui| status(ui, state),
        );
        match &sync.account {
            None => sign_in_form(ui, state, form, &mut msgs),
            Some(account) => signed_in(ui, state, &account.email, &mut msgs),
        }
    });
    msgs
}

fn field(ui: &mut egui::Ui, label: &str, buf: &mut String, password: bool) -> egui::Response {
    let p = theme::palette();
    let name = ui.label(
        RichText::new(label)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    );
    ui.add_space(space::XS);
    let edit = ui
        .add(
            egui::TextEdit::singleline(buf)
                .password(password)
                .desired_width(f32::INFINITY),
        )
        .labelled_by(name.id);
    ui.add_space(space::SM);
    edit
}

fn sign_in_form(ui: &mut egui::Ui, state: &AppState, form: &mut SyncForm, msgs: &mut Vec<Msg>) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let busy = state.sync.busy();
    let email = field(ui, i18n::t(Key::SyncEmail), &mut form.email, false);
    let password = field(ui, i18n::t(Key::SyncPassword), &mut form.password, true);
    if let SyncStatus::Failed(e) = state.sync.status {
        theme::error_notice(ui, error_text(e));
        ui.add_space(space::SM);
    }
    let enter =
        (theme::text_edit_enter(ui, &email) || theme::text_edit_enter(ui, &password)) && !busy;
    let clicked = theme::icon_text_button(
        ui,
        theme::ButtonKind::Primary,
        Some(Icon::Link),
        i18n::t(Key::SyncSignIn),
        false,
        !busy,
    )
    .clicked();
    if (clicked || enter)
        && let Some(msg) = form.submit()
    {
        msgs.push(msg);
    }
    ui.add_space(space::SM);
}

fn signed_in(ui: &mut egui::Ui, state: &AppState, email: &str, msgs: &mut Vec<Msg>) {
    let sync = &state.sync;
    theme::settings_divider(ui);
    theme::settings_row(ui, &i18n::sync_signed_in_as(email), None, |ui| {
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            None,
            i18n::t(Key::SyncSignOut),
            true,
            true,
        )
        .clicked()
        {
            msgs.push(Msg::SyncSignOut);
        }
    });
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
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    if let SyncStatus::Failed(e) = sync.status {
        theme::error_notice(ui, error_text(e));
        ui.add_space(space::SM);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_submits_only_when_both_fields_are_filled_and_clears_the_password() {
        let mut f = SyncForm::default();
        assert!(f.submit().is_none());
        f.email = " a@b.c ".into();
        assert!(f.submit().is_none(), "no password yet");
        f.set_password("pw");
        let Some(Msg::SyncSignIn { email, .. }) = f.submit() else {
            panic!("expected a sign-in message");
        };
        assert_eq!(email, "a@b.c");
        assert!(
            f.password.is_empty(),
            "the password does not stay in the form"
        );
    }

    #[test]
    fn the_form_never_prints_the_password() {
        let mut f = SyncForm::default();
        f.set_password("FAKE-PASSWORD");
        assert!(!format!("{f:?}").contains("FAKE-PASSWORD"));
    }

    #[test]
    fn every_status_and_error_has_a_sentence() {
        for t in [
            SyncStatusText::Unavailable,
            SyncStatusText::SignedOut,
            SyncStatusText::SigningIn,
            SyncStatusText::Syncing,
            SyncStatusText::UpToDate,
            SyncStatusText::Failed,
        ] {
            assert!(!status_text(t).is_empty());
        }
        for e in [
            SyncError::Unavailable,
            SyncError::BadCredentials,
            SyncError::Network,
            SyncError::Key,
        ] {
            assert!(!error_text(e).is_empty());
        }
    }
}

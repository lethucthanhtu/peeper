//! UI: the "Peeper account" group of Settings > Accounts & bridges (ADR-0061).
//!
//! Signed out it is an e-mail field, a password field and one Sign in button. Signed in it shows
//! who, what the first sign-in brought down, a quiet "Sync now" and, after a failure, the reason
//! with Try again. Sync itself runs by itself after sign-in and on start. Every string goes
//! through [`crate::i18n`]; the status is a polite live region so a screen reader hears it change.
//!
//! The account keys (ADR-0051, decision A) need the user only at a few moments: the recovery code
//! is shown once on the first device and must be confirmed as saved; a new device shows a code to
//! approve on a device that is already signed in, or takes the recovery code; a signed-in device
//! lists the devices, approves or denies new ones, removes old ones and makes a new recovery code.

use eframe::egui::{self, RichText};
use secrecy::SecretString;

use super::icons::Icon;
use super::theme::{self, StatusTone, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::sync_flow::{
    DeviceNotice, KeyAction, KeyPhase, KeyView, RecoveryText, SyncError, SyncFlow, SyncStatus,
    SyncStatusText, Tone,
};

/// What the sign-in form holds between frames. The password and the typed recovery code are
/// cleared on submit.
#[derive(Default)]
pub struct SyncForm {
    pub email: String,
    password: String,
    /// The recovery code typed on a device that waits for approval.
    recovery: String,
    /// The device whose removal waits for "Remove" or "Cancel".
    confirm_remove: Option<String>,
    /// "Make a new code" waits for an answer.
    confirm_regenerate: bool,
    /// Focus Cancel on the next frame, when a confirmation has just opened.
    focus_cancel: bool,
    /// The recovery code could not be copied safely; the card says so.
    copy_failed: bool,
}

impl std::fmt::Debug for SyncForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncForm")
            .field("email", &self.email)
            .field("password", &"<redacted>")
            .field("recovery", &"<redacted>")
            .field("confirm_remove", &self.confirm_remove)
            .field("confirm_regenerate", &self.confirm_regenerate)
            .field("copy_failed", &self.copy_failed)
            .finish()
    }
}

impl SyncForm {
    /// Sets the password text, for tests that cannot type into the field.
    pub fn set_password(&mut self, password: &str) {
        self.password = password.to_owned();
    }

    /// Sets the typed recovery code, for tests that cannot type into the field.
    pub fn set_recovery(&mut self, code: &str) {
        self.recovery = code.to_owned();
    }

    /// The unlock message, when a recovery code was typed. Empties the field either way.
    fn submit_recovery(&mut self) -> Option<Msg> {
        let code = std::mem::take(&mut self.recovery);
        if code.trim().is_empty() {
            return None;
        }
        Some(Msg::SyncKeyAction(KeyAction::Recover(SecretString::from(
            code,
        ))))
    }

    fn ask_remove(&mut self, id: &str) {
        self.confirm_remove = Some(id.to_owned());
        self.confirm_regenerate = false;
        self.focus_cancel = true;
    }

    fn ask_regenerate(&mut self) {
        self.confirm_regenerate = true;
        self.confirm_remove = None;
        self.focus_cancel = true;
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
        SyncStatusText::NeedsKey => Key::SyncStatusNeedsKey,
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
        SyncError::BadRecoveryCode => Key::SyncErrorBadRecoveryCode,
        SyncError::LastDevice => Key::SyncErrorLastDevice,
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

/// The icon of a status, so the state reads from its shape and not only its colour: a check when
/// up to date, arrows while signing in or syncing, a lock when the keys need the user, a warning
/// on failure, a crossed-out cloud when signed out or unavailable.
pub fn status_icon(text: SyncStatusText) -> Icon {
    match text {
        SyncStatusText::UpToDate => Icon::Check,
        SyncStatusText::SigningIn | SyncStatusText::Syncing => Icon::Refresh,
        SyncStatusText::NeedsKey => Icon::Lock,
        SyncStatusText::Failed => Icon::Warning,
        SyncStatusText::SignedOut | SyncStatusText::Unavailable => Icon::CloudOff,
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
            Some(account) => signed_in(ui, state, form, &account.email, &mut msgs),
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
        theme::error_alert(ui, error_text(e));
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

fn heading(ui: &mut egui::Ui, words: &str) -> egui::Response {
    let p = theme::palette();
    ui.label(
        RichText::new(words)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    )
}

fn hint(ui: &mut egui::Ui, words: &str) {
    let p = theme::palette();
    ui.add(
        egui::Label::new(
            RichText::new(words)
                .font(theme::font(text::BODY_SM))
                .color(p.text_muted),
        )
        .wrap(),
    );
}

/// A code the user reads or copies: large monospace, spoken as `spoken`.
fn code_text(ui: &mut egui::Ui, code: &str, spoken: &str) -> egui::Response {
    let p = theme::palette();
    let resp = ui.add(
        egui::Label::new(
            RichText::new(code)
                .font(egui::FontId::new(text::BODY, egui::FontFamily::Monospace))
                .color(p.text),
        )
        .wrap(),
    );
    let spoken = spoken.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_label(spoken);
    });
    resp
}

fn polite(ui: &egui::Ui, resp: &egui::Response) {
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
}

fn describe(ui: &egui::Ui, resp: &egui::Response, words: &str) {
    let words = words.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_description(words);
    });
}

/// The recovery code, shown this once. Sync waits until the user says it is saved. A code that
/// replaces an older one says the old one no longer works.
fn recovery_card(
    ui: &mut egui::Ui,
    code: &RecoveryText,
    replaced: bool,
    form: &mut SyncForm,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let title = heading(ui, i18n::t(Key::SyncRecoveryTitle));
    polite(ui, &title);
    ui.add_space(space::XS);
    hint(ui, i18n::t(Key::SyncRecoveryHint));
    if replaced {
        ui.add_space(space::XS);
        hint(ui, i18n::t(Key::SyncRecoveryReplaced));
    }
    ui.add_space(space::SM);
    code_text(ui, code.reveal(), code.reveal());
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            Some(Icon::Copy),
            i18n::t(Key::SyncRecoveryCopy),
            true,
            true,
        )
        .clicked()
        {
            form.copy_failed = !copy_secret(code);
        }
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Primary,
            Some(Icon::Check),
            i18n::t(Key::SyncRecoverySaved),
            true,
            true,
        )
        .clicked()
        {
            form.copy_failed = false;
            msgs.push(Msg::SyncRecoverySaved);
        }
    });
    if form.copy_failed {
        ui.add_space(space::SM);
        theme::error_alert(ui, i18n::t(Key::SyncRecoveryCopyFailed));
    }
    ui.add_space(space::SM);
}

/// Copies the recovery code, kept out of the clipboard history and cleared again after a while.
/// `false` when that is not possible: the code is then not copied at all, because a plain copy
/// would sit in the clipboard history and in cloud clipboard sync.
fn copy_secret(code: &RecoveryText) -> bool {
    let secret = SecretString::from(code.reveal().to_owned());
    if crate::mcp_clipboard::put_secret(&secret) {
        crate::mcp_clipboard::clear_later(secret);
        true
    } else {
        tracing::warn!("recovery code not copied: the private clipboard is not available");
        false
    }
}

/// This PC waits for another device to approve it; or the user types the recovery code.
fn approval_card(
    ui: &mut egui::Ui,
    sync: &SyncFlow,
    form: &mut SyncForm,
    code: Option<&str>,
    confirmed: bool,
    msgs: &mut Vec<Msg>,
) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let title = heading(ui, i18n::t(Key::SyncApprovalTitle));
    polite(ui, &title);
    ui.add_space(space::XS);
    match code {
        // The code exists only once the other device has answered the request.
        Some(code) => {
            hint(ui, i18n::t(Key::SyncApprovalHint));
            ui.add_space(space::SM);
            code_text(ui, code, &i18n::sync_approval_code(code));
            ui.add_space(space::SM);
            // This PC trusts the other device only after the user compared the codes here too.
            if confirmed {
                hint(ui, i18n::t(Key::SyncCodesConfirmed));
            } else {
                hint(ui, i18n::t(Key::SyncCodesMatchHint));
                ui.add_space(space::XS);
                let matched = theme::icon_text_button(
                    ui,
                    theme::ButtonKind::Primary,
                    Some(Icon::Check),
                    i18n::t(Key::SyncCodesMatch),
                    true,
                    !sync.busy() && !sync.key_busy,
                );
                describe(
                    ui,
                    &matched,
                    &format!(
                        "{}. {}",
                        i18n::t(Key::SyncCodesMatch),
                        i18n::sync_approval_code(code)
                    ),
                );
                if matched.clicked() {
                    msgs.push(Msg::SyncKeyAction(KeyAction::ConfirmPairing));
                }
            }
        }
        None => hint(ui, i18n::t(Key::SyncApprovalWaiting)),
    }
    ui.add_space(space::SM);
    if theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        Some(Icon::Refresh),
        i18n::t(Key::SyncApprovalCheck),
        true,
        !sync.busy() && !sync.key_busy,
    )
    .clicked()
    {
        msgs.push(Msg::SyncCheckApproval);
    }
    ui.add_space(space::SM);
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    heading(ui, i18n::t(Key::SyncRecoverTitle));
    ui.add_space(space::XS);
    let field = field(
        ui,
        i18n::t(Key::SyncRecoverField),
        &mut form.recovery,
        false,
    );
    let enter = theme::text_edit_enter(ui, &field) && !sync.key_busy;
    let clicked = theme::icon_text_button(
        ui,
        theme::ButtonKind::Primary,
        Some(Icon::Lock),
        i18n::t(Key::SyncRecoverButton),
        true,
        !sync.key_busy && !form.recovery.trim().is_empty(),
    )
    .clicked();
    if (clicked || enter)
        && let Some(msg) = form.submit_recovery()
    {
        msgs.push(msg);
    }
    ui.add_space(space::SM);
}

/// The devices on the account: new ones to approve, the ones that sync, and the recovery code.
fn devices(
    ui: &mut egui::Ui,
    sync: &SyncFlow,
    view: &KeyView,
    form: &mut SyncForm,
    msgs: &mut Vec<Msg>,
) {
    let idle = !sync.key_busy;
    if let Some(notice) = &sync.device_notice {
        device_notice(ui, notice, msgs);
    }
    for pending in &view.pending {
        theme::settings_divider(ui);
        let title = i18n::sync_pending_title(&pending.name);
        // Approving needs the code: until the new device shows it, there is nothing to match.
        let words = match &pending.code {
            Some(code) => i18n::sync_pending_hint(code),
            None => i18n::t(Key::SyncPendingWaiting).to_owned(),
        };
        theme::settings_row(ui, &title, Some(&words), |ui| {
            // Right to left: Approve sits rightmost and is placed first.
            let approve = theme::add_button(
                ui,
                theme::ButtonKind::Primary,
                i18n::t(Key::SyncApprove),
                idle && pending.code.is_some(),
            );
            describe(ui, &approve, &format!("{title}. {words}"));
            if approve.clicked() {
                msgs.push(Msg::SyncKeyAction(KeyAction::Approve(pending.id.clone())));
            }
            if pending.code.is_none() {
                let check = theme::add_button(
                    ui,
                    theme::ButtonKind::Secondary,
                    i18n::t(Key::SyncApprovalCheck),
                    idle,
                );
                describe(ui, &check, &title);
                if check.clicked() {
                    msgs.push(Msg::SyncRefreshDevices);
                }
            }
            let deny = theme::add_button(
                ui,
                theme::ButtonKind::Secondary,
                i18n::t(Key::SyncDeny),
                idle,
            );
            describe(ui, &deny, &title);
            if deny.clicked() {
                msgs.push(Msg::SyncKeyAction(KeyAction::Deny(pending.id.clone())));
            }
        });
    }
    theme::settings_divider(ui);
    theme::settings_row(
        ui,
        i18n::t(Key::SyncDevicesTitle),
        Some(i18n::t(Key::SyncDevicesHint)),
        |_| {},
    );
    for device in &view.devices {
        if device.this_device {
            theme::settings_row(ui, &i18n::sync_this_device(&device.name), None, |_| {});
            continue;
        }
        theme::settings_row(ui, &device.name, None, |ui| {
            let remove = theme::icon_text_button(
                ui,
                theme::ButtonKind::Ghost,
                Some(Icon::Trash),
                i18n::t(Key::SyncRemoveDevice),
                true,
                idle,
            );
            describe(ui, &remove, &device.name);
            if remove.clicked() {
                form.ask_remove(&device.id);
            }
        });
        if form.confirm_remove.as_deref() == Some(device.id.as_str()) {
            match confirm(
                ui,
                form,
                &i18n::sync_remove_ask(&device.name),
                i18n::t(Key::SyncRemoveDevice),
            ) {
                Some(true) => {
                    form.confirm_remove = None;
                    msgs.push(Msg::SyncKeyAction(KeyAction::Remove(device.id.clone())));
                }
                Some(false) => form.confirm_remove = None,
                None => {}
            }
        }
    }
    theme::settings_divider(ui);
    theme::settings_row(
        ui,
        i18n::t(Key::SyncRecoverField),
        Some(i18n::t(Key::SyncRegenerateHint)),
        |ui| {
            if theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                Some(Icon::Refresh),
                i18n::t(Key::SyncRegenerate),
                true,
                idle,
            )
            .clicked()
            {
                form.ask_regenerate();
            }
        },
    );
    if form.confirm_regenerate {
        match confirm(
            ui,
            form,
            i18n::t(Key::SyncRegenerateAsk),
            i18n::t(Key::SyncRegenerateConfirm),
        ) {
            Some(true) => {
                form.confirm_regenerate = false;
                msgs.push(Msg::SyncKeyAction(KeyAction::RegenerateRecovery));
            }
            Some(false) => form.confirm_regenerate = false,
            None => {}
        }
    }
}

/// "Devices changed": a device left or joined since this PC last looked. A removal nobody here
/// made may mean a key fork (ADR-0051), so it stays until the user dismisses it.
fn device_notice(ui: &mut egui::Ui, notice: &DeviceNotice, msgs: &mut Vec<Msg>) {
    theme::settings_divider(ui);
    ui.add_space(space::SM);
    let mut lines = Vec::new();
    if !notice.removed.is_empty() {
        lines.push(i18n::sync_devices_removed(&notice.removed.join(", ")));
    }
    if !notice.added.is_empty() {
        lines.push(i18n::sync_devices_added(&notice.added.join(", ")));
    }
    let words = lines.join(" ");
    let p = theme::palette();
    let label = ui.add(
        egui::Label::new(
            RichText::new(&words)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    polite(ui, &label);
    ui.add_space(space::XS);
    let seen = theme::icon_text_button(
        ui,
        theme::ButtonKind::Secondary,
        None,
        i18n::t(Key::SyncNoticeSeen),
        true,
        true,
    );
    describe(
        ui,
        &seen,
        &format!("{}. {words}", i18n::t(Key::SyncNoticeSeen)),
    );
    if seen.clicked() {
        msgs.push(Msg::SyncDeviceNoticeSeen);
    }
    ui.add_space(space::SM);
}

/// An inline "are you sure" with Cancel first in Tab order and focused when it opens, so Enter is
/// the safe answer (UI DNA §3.7). `Some(true)` confirms, `Some(false)` cancels.
fn confirm(ui: &mut egui::Ui, form: &mut SyncForm, question: &str, yes: &str) -> Option<bool> {
    let p = theme::palette();
    let mut answer = None;
    ui.add_space(space::SM);
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    polite(ui, &q);
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        describe(ui, &cancel, question);
        if std::mem::take(&mut form.focus_cancel) {
            cancel.request_focus();
        }
        if cancel.clicked() {
            answer = Some(false);
        }
        let ok = theme::add_button(ui, theme::ButtonKind::DangerSolid, yes, true);
        describe(ui, &ok, question);
        if ok.clicked() {
            answer = Some(true);
        }
    });
    ui.add_space(space::SM);
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tone_of_status_has_its_own_icon_shape() {
        // One status per tone; the four must not share a shape, so colour is never the only cue.
        let shown = [
            SyncStatusText::UpToDate,
            SyncStatusText::Syncing,
            SyncStatusText::NeedsKey,
            SyncStatusText::Failed,
            SyncStatusText::SignedOut,
        ];
        for (i, a) in shown.iter().enumerate() {
            for b in &shown[i + 1..] {
                assert_ne!(status_icon(*a), status_icon(*b), "{a:?} and {b:?}");
            }
        }
    }

    #[test]
    fn the_recovery_field_submits_once_and_never_prints_the_code() {
        let mut f = SyncForm::default();
        assert!(f.submit_recovery().is_none());
        f.set_recovery("FAKE-RECOVERY");
        assert!(!format!("{f:?}").contains("FAKE-RECOVERY"));
        assert!(matches!(
            f.submit_recovery(),
            Some(Msg::SyncKeyAction(KeyAction::Recover(_)))
        ));
        assert!(f.recovery.is_empty(), "the code does not stay in the form");
    }

    #[test]
    fn only_one_confirmation_is_open_at_a_time() {
        let mut f = SyncForm::default();
        f.ask_remove("d2");
        f.ask_regenerate();
        assert!(f.confirm_regenerate);
        assert_eq!(f.confirm_remove, None);
        f.ask_remove("d2");
        assert!(!f.confirm_regenerate);
        assert!(f.focus_cancel, "Cancel gets the focus");
    }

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
            SyncStatusText::NeedsKey,
            SyncStatusText::Failed,
        ] {
            assert!(!status_text(t).is_empty());
        }
        for e in [
            SyncError::Unavailable,
            SyncError::BadCredentials,
            SyncError::Network,
            SyncError::Key,
            SyncError::BadRecoveryCode,
            SyncError::LastDevice,
        ] {
            assert!(!error_text(e).is_empty());
        }
    }
}

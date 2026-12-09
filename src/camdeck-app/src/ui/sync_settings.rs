//! UI: the "Peeper account" group of Settings > Accounts & bridges (ADR-0061).
//!
//! Without an account the group says "Local mode": the data stays on this device and no account is
//! needed. Where the build has a sync backend, "Sign in with Google" is an optional, quiet action
//! under that text; it opens the system browser, and while the browser is open the group says so and
//! offers Cancel. "Turn off cloud sync completely" (signed out only) hides sign-in and keeps the
//! client from ever calling the backend. Signed in it shows who, what the account holds, a quiet
//! "Sync now" and, after a failure, the reason with Try again; "Sign out" asks first and can also
//! forget the sync data on this PC. Sync itself runs by itself after sign-in and on start. Every
//! string goes through [`crate::i18n`]; the status is a polite live region so a screen reader hears
//! it change.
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
    DeviceNotice, KeyAction, KeyPhase, KeyView, RecoveryText, SyncError, SyncFlow, SyncReport,
    SyncStatus, SyncStatusText, Tone,
};

/// What the group holds between frames. The typed recovery code is cleared on submit.
#[derive(Default)]
pub struct SyncForm {
    /// The recovery code typed on a device that waits for approval.
    recovery: String,
    /// The device whose removal waits for "Remove" or "Cancel".
    confirm_remove: Option<String>,
    /// "Make a new code" waits for an answer.
    confirm_regenerate: bool,
    /// "Sign out" waits for an answer.
    confirm_sign_out: bool,
    /// "Also forget sync data on this device" is ticked in the sign-out question.
    forget_data: bool,
    /// "Forget sync data on this device" (signed out) waits for an answer.
    confirm_forget: bool,
    /// Focus Cancel on the next frame, when a confirmation has just opened.
    focus_cancel: bool,
    /// The recovery code could not be copied safely; the card says so.
    copy_failed: bool,
}

impl std::fmt::Debug for SyncForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncForm")
            .field("recovery", &"<redacted>")
            .field("confirm_remove", &self.confirm_remove)
            .field("confirm_regenerate", &self.confirm_regenerate)
            .field("confirm_sign_out", &self.confirm_sign_out)
            .field("confirm_forget", &self.confirm_forget)
            .field("copy_failed", &self.copy_failed)
            .finish()
    }
}

impl SyncForm {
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
        self.close_questions();
        self.confirm_remove = Some(id.to_owned());
        self.focus_cancel = true;
    }

    fn ask_regenerate(&mut self) {
        self.close_questions();
        self.confirm_regenerate = true;
        self.focus_cancel = true;
    }

    /// Opens the sign-out question with the "forget" box unticked: forgetting is never the default.
    fn ask_sign_out(&mut self) {
        self.close_questions();
        self.confirm_sign_out = true;
        self.focus_cancel = true;
    }

    /// Closes the sign-out question and unticks its box.
    fn close_sign_out(&mut self) {
        self.confirm_sign_out = false;
        self.forget_data = false;
    }

    /// Opens the signed-out "forget sync data" question.
    fn ask_forget(&mut self) {
        self.close_questions();
        self.confirm_forget = true;
        self.focus_cancel = true;
    }

    fn close_questions(&mut self) {
        self.confirm_remove = None;
        self.confirm_regenerate = false;
        self.confirm_forget = false;
        self.close_sign_out();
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
        SyncStatusText::Offline => Key::SyncStatusOffline,
        SyncStatusText::NeedsKey => Key::SyncStatusNeedsKey,
        SyncStatusText::Failed => Key::SyncStatusFailed,
    })
}

/// The sentence for a failure.
pub fn error_text(e: SyncError) -> &'static str {
    i18n::t(match e {
        SyncError::Unavailable => Key::SyncErrorUnavailable,
        SyncError::BadCredentials => Key::SyncErrorBadCredentials,
        SyncError::Cancelled => Key::SyncErrorCancelled,
        SyncError::Network => Key::SyncErrorNetwork,
        SyncError::Key => Key::SyncErrorKey,
        SyncError::BadRecoveryCode => Key::SyncErrorBadRecoveryCode,
        SyncError::LastDevice => Key::SyncErrorLastDevice,
        SyncError::StorageFull => Key::SyncErrorStorageFull,
        SyncError::Refused => Key::SyncErrorRefused,
        SyncError::Clock => Key::SyncErrorClock,
        SyncError::Disk => Key::SyncErrorDisk,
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
/// on failure, a crossed-out cloud when offline, signed out or unavailable.
pub fn status_icon(text: SyncStatusText) -> Icon {
    match text {
        SyncStatusText::UpToDate => Icon::Check,
        SyncStatusText::SigningIn | SyncStatusText::Syncing => Icon::Refresh,
        SyncStatusText::NeedsKey => Icon::Lock,
        SyncStatusText::Failed => Icon::Warning,
        SyncStatusText::Offline | SyncStatusText::SignedOut | SyncStatusText::Unavailable => {
            Icon::CloudOff
        }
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
        sign_in_form(ui, state, msgs);
    }
    theme::settings_divider(ui);
    // The switch waits while a sign-in is running; the state refuses it then too.
    ui.add_enabled_ui(!sync.busy(), |ui| {
        let mut off = cloud_off;
        if theme::toggle_row(
            ui,
            i18n::t(Key::SyncCloudOffTitle),
            Some(i18n::t(Key::SyncCloudOffHint)),
            &mut off,
        )
        .changed()
        {
            msgs.push(Msg::SetCloudOff(off));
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

fn field(ui: &mut egui::Ui, label: &str, buf: &mut String) -> egui::Response {
    let p = theme::palette();
    let name = ui.label(
        RichText::new(label)
            .font(theme::font_semibold(text::BODY))
            .color(p.text),
    );
    ui.add_space(space::XS);
    let edit = ui
        .add(egui::TextEdit::singleline(buf).desired_width(f32::INFINITY))
        .labelled_by(name.id);
    ui.add_space(space::SM);
    edit
}

fn sign_in_form(ui: &mut egui::Ui, state: &AppState, msgs: &mut Vec<Msg>) {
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
    if google_button(ui, !state.sync.busy()).clicked() {
        msgs.push(Msg::SyncSignIn);
    }
    ui.add_space(space::XS);
    ui.label(
        RichText::new(i18n::t(Key::SyncSignInBrowserHint))
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text_muted),
    );
    ui.add_space(space::SM);
}

/// "Sign in with Google": Google's own button (white or near-black, a thin border, the four-colour
/// G), painted here because no theme button may carry another brand's colours. A button to a
/// screen reader, with the same focus ring as every other control.
fn google_button(ui: &mut egui::Ui, enabled: bool) -> egui::Response {
    let label = i18n::t(Key::SyncSignInGoogle);
    let (fill, border, ink) = theme::google_button_colors(theme::current_mode());
    let font = theme::font_semibold(text::BODY);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let logo = 18.0;
    let pad = 12.0;
    let width = pad + logo + 10.0 + galley.size().x + pad;
    let height = theme::size::DIALOG_BUTTON_H.max(40.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(width, height), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let radius = egui::CornerRadius::same(theme::radius::CONTROL);
        let fill = if resp.hovered() && enabled {
            fill.lerp_to_gamma(ink, 0.06)
        } else {
            fill
        };
        let fade = |c: egui::Color32| if enabled { c } else { c.gamma_multiply(0.5) };
        painter.rect(
            rect,
            radius,
            fade(fill),
            egui::Stroke::new(1.0, fade(border)),
            egui::StrokeKind::Inside,
        );
        let logo_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + pad + logo / 2.0, rect.center().y),
            egui::vec2(logo, logo),
        );
        paint_google_g(painter, logo_rect, enabled);
        let text_pos = egui::pos2(
            logo_rect.right() + 10.0,
            rect.center().y - galley.size().y / 2.0,
        );
        painter.galley(text_pos, galley, fade(ink));
    }
    theme::paint_focus_ring(ui, &resp, theme::radius::CONTROL);
    resp.on_hover_cursor(if enabled {
        egui::CursorIcon::PointingHand
    } else {
        egui::CursorIcon::NotAllowed
    })
}

/// The four-colour "G", drawn as four arcs of a ring and the crossbar.
fn paint_google_g(painter: &egui::Painter, rect: egui::Rect, enabled: bool) {
    use egui::Color32;
    use std::f32::consts::PI;
    let [blue, green, yellow, red] = theme::GOOGLE_G.map(|col| {
        if enabled {
            col
        } else {
            col.gamma_multiply(0.5)
        }
    });
    let center = rect.center();
    let stroke_w = rect.width() * 0.2;
    let r = rect.width() / 2.0 - stroke_w / 2.0;
    // Angles in screen space: 0 points right, positive turns clockwise (y grows down).
    let arc = |from: f32, to: f32, color: Color32| {
        let steps = 16;
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = from + (to - from) * i as f32 / steps as f32;
                center + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        painter.add(egui::Shape::line(
            points,
            egui::Stroke::new(stroke_w, color),
        ));
    };
    arc(-0.25 * PI, -0.75 * PI, red); // top
    arc(-0.75 * PI, -1.25 * PI, yellow); // left
    arc(0.75 * PI, 0.25 * PI, green); // bottom
    arc(0.25 * PI, 0.0, blue); // lower right, up to the crossbar
    painter.line_segment(
        [center, egui::pos2(rect.right() - stroke_w * 0.1, center.y)],
        egui::Stroke::new(stroke_w, blue),
    );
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
        if !form.confirm_sign_out
            && theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                None,
                i18n::t(Key::SyncSignOut),
                true,
                true,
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
    let field = field(ui, i18n::t(Key::SyncRecoverField), &mut form.recovery);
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
                &mut form.focus_cancel,
                &i18n::sync_remove_ask(&device.name),
                i18n::t(Key::SyncRemoveDevice),
                |_| {},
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
            &mut form.focus_cancel,
            i18n::t(Key::SyncRegenerateAsk),
            i18n::t(Key::SyncRegenerateConfirm),
            |_| {},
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
/// the safe answer (UI DNA §3.7). `extra` draws what belongs to the question between the words and
/// the buttons. `Some(true)` confirms, `Some(false)` cancels.
fn confirm(
    ui: &mut egui::Ui,
    focus_cancel: &mut bool,
    question: &str,
    yes: &str,
    extra: impl FnOnce(&mut egui::Ui),
) -> Option<bool> {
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
    extra(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let cancel =
            theme::add_button(ui, theme::ButtonKind::Secondary, i18n::t(Key::Cancel), true);
        describe(ui, &cancel, question);
        if std::mem::take(focus_cancel) {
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

/// "Also forget sync data on this device": a checkbox (role and label for a screen reader) with
/// the consequence in words under it. Unticked when the question opens.
fn forget_box(ui: &mut egui::Ui, forget: &mut bool) {
    let p = theme::palette();
    let label = i18n::t(Key::SyncForgetData);
    let hint_words = i18n::t(Key::SyncForgetDataHint);
    let resp = ui.add(egui::Checkbox::new(
        forget,
        RichText::new(label)
            .font(theme::font(text::BODY_SM))
            .color(p.text),
    ));
    describe(ui, &resp, hint_words);
    ui.add_space(space::XS);
    hint(ui, hint_words);
    ui.add_space(space::SM);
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
        f.ask_sign_out();
        assert!(f.confirm_sign_out);
        assert_eq!(f.confirm_remove, None);
        f.ask_regenerate();
        assert!(!f.confirm_sign_out);
    }

    #[test]
    fn the_forget_box_starts_unticked_and_closing_the_question_unticks_it() {
        let mut f = SyncForm::default();
        f.ask_sign_out();
        assert!(!f.forget_data, "forgetting is never the default");
        f.forget_data = true;
        f.close_sign_out();
        assert!(!f.forget_data && !f.confirm_sign_out);
        f.ask_sign_out();
        assert!(
            !f.forget_data,
            "a new question does not remember the last tick"
        );
    }

    #[test]
    fn the_forget_question_closes_the_others_and_starts_on_cancel() {
        let mut f = SyncForm::default();
        f.ask_regenerate();
        f.ask_forget();
        assert!(f.confirm_forget && f.focus_cancel);
        assert!(!f.confirm_regenerate);
        f.ask_sign_out();
        assert!(!f.confirm_forget, "one question at a time");
    }

    #[test]
    fn every_status_and_error_has_a_sentence() {
        for t in [
            SyncStatusText::Unavailable,
            SyncStatusText::SignedOut,
            SyncStatusText::SigningIn,
            SyncStatusText::Syncing,
            SyncStatusText::UpToDate,
            SyncStatusText::Offline,
            SyncStatusText::NeedsKey,
            SyncStatusText::Failed,
        ] {
            assert!(!status_text(t).is_empty());
        }
        for e in [
            SyncError::Unavailable,
            SyncError::BadCredentials,
            SyncError::Cancelled,
            SyncError::Network,
            SyncError::Key,
            SyncError::BadRecoveryCode,
            SyncError::LastDevice,
            SyncError::StorageFull,
            SyncError::Refused,
            SyncError::Clock,
            SyncError::Disk,
        ] {
            assert!(!error_text(e).is_empty());
        }
    }
}

//! The words, tone and icon of the sync status, and the status line itself.

use eframe::egui::{self, RichText};

use super::super::icons::Icon;
use super::super::theme::{self, StatusTone, space, text};
use super::widgets::hint;
use crate::cloud::diag::{self, Reason};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::sync_flow::{KeyPhase, SyncError, SyncFlow, SyncStatusText, Tone};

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

/// The failure sentence, with the reason code of the last failure when it explains this one.
pub fn error_line(e: SyncError) -> String {
    with_code(
        error_text(e),
        diag::LAST.reason_for(e),
        i18n::sync_diag::code_label(),
    )
}

/// `sentence`, then "(label: code)" when there is a reason.
fn with_code(sentence: &str, reason: Option<Reason>, label: &str) -> String {
    match reason {
        Some(reason) => format!("{sentence} ({label}: {reason})"),
        None => sentence.to_owned(),
    }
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
pub(super) fn status(ui: &mut egui::Ui, state: &AppState) {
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

/// Under "Needs your attention": one sentence on why nothing syncs yet and what ends it. While this
/// PC waits for approval a button asks the other device's answer again; after a fresh recovery code
/// the card right below holds every action, so no second button competes with it.
pub(super) fn needs_key_note(ui: &mut egui::Ui, sync: &SyncFlow, msgs: &mut Vec<Msg>) {
    let (words, can_check) = match sync.keys {
        KeyPhase::ShowRecovery { .. } => (Key::SyncNeedsKeyRecovery, false),
        KeyPhase::AwaitingApproval { .. } => (Key::SyncNeedsKeyApproval, true),
        KeyPhase::Unknown | KeyPhase::Ready => return,
    };
    ui.add_space(space::XS);
    hint(ui, i18n::t(words));
    if can_check {
        ui.add_space(space::XS);
        if theme::icon_text_button(
            ui,
            theme::ButtonKind::Secondary,
            Some(Icon::Refresh),
            i18n::t(Key::SyncNeedsKeyCheck),
            true,
            !sync.busy() && !sync.key_busy,
        )
        .clicked()
        {
            msgs.push(Msg::SyncCheckApproval);
        }
    }
    ui.add_space(space::XS);
}

#[cfg(test)]
#[path = "status_code_tests.rs"]
mod code_tests;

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

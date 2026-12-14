//! What the sync group holds between frames: the typed recovery code and which question is open.

use secrecy::SecretString;

use super::save_code::SaveCode;
use crate::state::Msg;
use crate::sync_escrow::EscrowMode;
use crate::sync_flow::KeyAction;

/// What the group holds between frames. The typed recovery code is cleared on submit.
#[derive(Default)]
pub struct SyncForm {
    /// The recovery code typed on a device that waits for approval.
    pub(super) recovery: String,
    /// The device whose removal waits for "Remove" or "Cancel".
    pub(super) confirm_remove: Option<String>,
    /// The pending device whose "Deny" waits for "Deny" or "Cancel".
    pub(super) confirm_deny: Option<String>,
    /// "Make a new code" waits for an answer.
    pub(super) confirm_regenerate: bool,
    /// The switch to this recovery mode waits for an answer.
    pub(super) confirm_mode: Option<EscrowMode>,
    /// "Sign out" waits for an answer.
    pub(super) confirm_sign_out: bool,
    /// "Also forget sync data on this device" is ticked in the sign-out question.
    pub(super) forget_data: bool,
    /// "Forget sync data on this device" (signed out) waits for an answer.
    pub(super) confirm_forget: bool,
    /// Focus Cancel on the next frame, when a confirmation has just opened.
    pub(super) focus_cancel: bool,
    /// The recovery code could not be copied safely; the card says so.
    pub(super) copy_failed: bool,
    /// "Save to file" for the recovery code: the folder dialog and the file it writes.
    pub(super) save: SaveCode,
    /// The mode picked on the sign-in form for a new account. None until the user picks.
    pub(super) first_mode: Option<EscrowMode>,
}

impl std::fmt::Debug for SyncForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncForm")
            .field("recovery", &"<redacted>")
            .field("confirm_remove", &self.confirm_remove)
            .field("confirm_deny", &self.confirm_deny)
            .field("confirm_regenerate", &self.confirm_regenerate)
            .field("confirm_mode", &self.confirm_mode)
            .field("confirm_sign_out", &self.confirm_sign_out)
            .field("confirm_forget", &self.confirm_forget)
            .field("copy_failed", &self.copy_failed)
            .field("first_mode", &self.first_mode)
            .finish()
    }
}

impl SyncForm {
    /// Sets the typed recovery code, for tests that cannot type into the field.
    pub fn set_recovery(&mut self, code: &str) {
        self.recovery = code.to_owned();
    }

    /// The unlock message, when a recovery code was typed. Empties the field either way.
    pub(super) fn submit_recovery(&mut self) -> Option<Msg> {
        let code = std::mem::take(&mut self.recovery);
        if code.trim().is_empty() {
            return None;
        }
        Some(Msg::SyncKeyAction(KeyAction::Recover(SecretString::from(
            code,
        ))))
    }

    pub(super) fn ask_remove(&mut self, id: &str) {
        self.close_questions();
        self.confirm_remove = Some(id.to_owned());
        self.focus_cancel = true;
    }

    /// Opens the "Deny this device?" question, with Cancel focused.
    pub(super) fn ask_deny(&mut self, id: &str) {
        self.close_questions();
        self.confirm_deny = Some(id.to_owned());
        self.focus_cancel = true;
    }

    /// Opens the question before switching to `to`, with Cancel focused.
    pub(super) fn ask_mode(&mut self, to: EscrowMode) {
        self.close_questions();
        self.confirm_mode = Some(to);
        self.focus_cancel = true;
    }

    pub(super) fn ask_regenerate(&mut self) {
        self.close_questions();
        self.confirm_regenerate = true;
        self.focus_cancel = true;
    }

    /// Opens the sign-out question with the "forget" box unticked: forgetting is never the default.
    pub(super) fn ask_sign_out(&mut self) {
        self.close_questions();
        self.confirm_sign_out = true;
        self.focus_cancel = true;
    }

    /// Closes the sign-out question and unticks its box.
    pub(super) fn close_sign_out(&mut self) {
        self.confirm_sign_out = false;
        self.forget_data = false;
    }

    /// Opens the signed-out "forget sync data" question.
    pub(super) fn ask_forget(&mut self) {
        self.close_questions();
        self.confirm_forget = true;
        self.focus_cancel = true;
    }

    /// Closes every open question unanswered: before a new one opens, after an unrelated action
    /// (Approve, Check), and when Settings leaves the section or reopens.
    pub fn close_questions(&mut self) {
        self.focus_cancel = false;
        self.confirm_remove = None;
        self.confirm_deny = None;
        self.confirm_regenerate = false;
        self.confirm_mode = None;
        self.confirm_forget = false;
        self.close_sign_out();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn closing_the_questions_drops_the_open_one_and_its_focus() {
        let mut f = SyncForm::default();
        f.ask_deny("d3");
        f.close_questions();
        assert_eq!(f.confirm_deny, None);
        assert!(!f.focus_cancel);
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
    fn denying_a_device_is_a_question_that_closes_the_others() {
        let mut f = SyncForm::default();
        f.ask_remove("d2");
        f.ask_deny("d3");
        assert_eq!(f.confirm_deny.as_deref(), Some("d3"));
        assert_eq!(f.confirm_remove, None, "one question at a time");
        assert!(f.focus_cancel, "Cancel gets the focus");
        f.ask_regenerate();
        assert_eq!(f.confirm_deny, None);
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
    fn the_mode_question_is_one_at_a_time_and_closes_with_the_others() {
        let mut f = SyncForm::default();
        f.ask_mode(EscrowMode::Easy);
        assert_eq!(f.confirm_mode, Some(EscrowMode::Easy));
        assert!(f.focus_cancel, "Cancel gets the focus");
        f.ask_regenerate();
        assert_eq!(f.confirm_mode, None, "one question at a time");
        f.ask_mode(EscrowMode::Strict);
        assert!(!f.confirm_regenerate);
        f.close_questions();
        assert_eq!(f.confirm_mode, None);
    }
}

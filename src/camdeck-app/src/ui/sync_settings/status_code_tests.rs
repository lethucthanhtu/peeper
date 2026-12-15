//! The failure sentence in Settings > Sync ends with the reason code, in both languages.

use super::*;
use crate::i18n::Lang;
use crate::i18n::sync_diag::code_label_in;

/// Every reason a sign-in or round can fail with, with its code.
const CODES: [(Reason, &str); 15] = [
    (Reason::RandomSource, "random_source"),
    (Reason::ListenerBind, "listener_bind"),
    (Reason::BrowserLaunch, "browser_launch"),
    (Reason::Timeout, "timeout"),
    (Reason::Cancelled, "cancelled"),
    (Reason::Denied, "denied"),
    (Reason::CallbackIo, "callback_io"),
    (Reason::ExchangeHttp(400), "exchange_http_400"),
    (Reason::ExchangeAnswer, "exchange_answer"),
    (Reason::Tls, "tls"),
    (Reason::Offline, "offline"),
    (Reason::Network, "network"),
    (Reason::ClockSkew, "clock_skew"),
    (Reason::StoreWrite, "store_write"),
    (Reason::AwaitingApproval, "awaiting_approval"),
];

#[test]
fn the_sentence_ends_with_the_code_in_english_and_vietnamese() {
    for (reason, code) in CODES {
        let en = with_code("Sign-in failed.", Some(reason), code_label_in(Lang::En));
        assert_eq!(en, format!("Sign-in failed. (code: {code})"));
        let vi = with_code("Đăng nhập thất bại.", Some(reason), code_label_in(Lang::Vi));
        assert_eq!(vi, format!("Đăng nhập thất bại. (mã lỗi: {code})"));
    }
}

#[test]
fn without_a_reason_the_sentence_is_unchanged() {
    assert_eq!(with_code("Offline.", None, "code"), "Offline.");
}

#[test]
fn a_recorded_failure_shows_its_code_only_on_the_same_error() {
    // A local slot: the process-wide one is cleared by other tests that run at the same time.
    let last = diag::LastFailure::new();
    last.record("store", SyncError::Disk, Reason::StoreWrite);
    let line = |e| with_code(error_text(e), last.reason_for(e), "code");
    assert_eq!(
        line(SyncError::Disk),
        format!("{} (code: store_write)", error_text(SyncError::Disk))
    );
    assert_eq!(line(SyncError::Key), error_text(SyncError::Key));
}

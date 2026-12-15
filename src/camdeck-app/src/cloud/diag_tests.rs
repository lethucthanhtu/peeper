use std::io;
use std::sync::{Arc, Mutex};

use super::*;

/// The `sync` log lines written while `f` runs on this thread.
pub(crate) fn capture<R>(f: impl FnOnce() -> R) -> (R, String) {
    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let buf = Buf::default();
    let out = buf.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || out.clone())
        .finish();
    let r = tracing::subscriber::with_default(subscriber, f);
    let text = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
    (r, text)
}

#[test]
fn every_reason_has_a_short_stable_code() {
    let all = [
        (Reason::RandomSource, "random_source"),
        (Reason::ListenerBind, "listener_bind"),
        (Reason::BrowserLaunch, "browser_launch"),
        (Reason::Timeout, "timeout"),
        (Reason::Cancelled, "cancelled"),
        (Reason::Denied, "denied"),
        (Reason::CallbackIo, "callback_io"),
        (Reason::ExchangeHttp(503), "exchange_http_503"),
        (Reason::ExchangeAnswer, "exchange_answer"),
        (Reason::Tls, "tls"),
        (Reason::Offline, "offline"),
        (Reason::Network, "network"),
        (Reason::ClockSkew, "clock_skew"),
        (Reason::StoreWrite, "store_write"),
        (Reason::AwaitingApproval, "awaiting_approval"),
    ];
    for (reason, code) in all {
        assert_eq!(reason.to_string(), code);
    }
}

#[test]
fn a_reason_only_explains_the_same_error() {
    let last = LastFailure::new();
    assert_eq!(last.reason_for(SyncError::Network), None);
    last.set(SyncError::Network, Reason::Tls);
    assert_eq!(last.reason_for(SyncError::Network), Some(Reason::Tls));
    assert_eq!(last.reason_for(SyncError::Cancelled), None);
    last.clear();
    assert_eq!(last.reason_for(SyncError::Network), None);
}

#[test]
fn a_failure_is_logged_with_its_step_and_code() {
    let (error, log) = capture(|| fail("browser", SyncError::Network, Reason::BrowserLaunch));
    assert_eq!(error, SyncError::Network);
    assert!(log.contains("WARN"), "{log}");
    assert!(log.contains("step=\"browser\""), "{log}");
    assert!(log.contains("reason=browser_launch"), "{log}");
}

#[test]
fn status_classes_hide_the_exact_status() {
    assert_eq!(status_class(200), "2xx");
    assert_eq!(status_class(404), "4xx");
    assert_eq!(status_class(503), "5xx");
}

#[test]
fn a_clock_far_off_is_logged_as_clock_skew() {
    let (skew, log) = capture(|| clock_check(10_000, 10_030));
    assert_eq!(skew, -30);
    assert!(
        log.contains("skew_secs=-30") && !log.contains("clock_skew"),
        "{log}"
    );
    let (skew, log) = capture(|| clock_check(10_000, 9_000));
    assert_eq!(skew, 1000);
    assert!(
        log.contains("WARN") && log.contains("reason=clock_skew"),
        "{log}"
    );
    assert_eq!(clock_check(u64::MAX, 0), i64::MAX);
}

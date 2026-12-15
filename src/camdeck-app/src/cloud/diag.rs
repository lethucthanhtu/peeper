//! Sign-in and sync diagnostics: a short, stable reason code for each failure, logged with
//! `tracing` (target `sync`) and shown after the failure sentence in Settings > Sync, so a log
//! line or a screenshot is enough to tell why sign-in or the first round failed.
//!
//! Only codes and numbers go out: never an address, a query, the OAuth `state` or `code`, a
//! token, the anon key, the server host, an e-mail, a user id or a recovery code.

use std::fmt;
use std::sync::Mutex;

use crate::sync_flow::SyncError;

/// Why a sign-in or sync step failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The OS gave no random bytes for the PKCE verifier or the `state`.
    RandomSource,
    /// The loopback listener on `127.0.0.1` could not be bound.
    ListenerBind,
    /// The default browser could not be started.
    BrowserLaunch,
    /// The browser did not come back before the sign-in wait ended.
    Timeout,
    /// The user (or the app) cancelled the sign-in.
    Cancelled,
    /// The provider sent an error back (the user said no, or the sign-in failed there).
    Denied,
    /// The loopback listener failed while waiting.
    CallbackIo,
    /// The token exchange got this HTTP status.
    ExchangeHttp(u16),
    /// The token exchange answer could not be read.
    ExchangeAnswer,
    /// The TLS handshake or the certificate check failed.
    Tls,
    /// The server could not be reached (no connection, DNS failure or timeout).
    Offline,
    /// Any other transport failure.
    Network,
    /// This PC's clock is too far from the server's.
    ClockSkew,
    /// The session could not be written to the credential store.
    StoreWrite,
    /// A Strict account waits for another device to approve this PC.
    AwaitingApproval,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = match self {
            Reason::RandomSource => "random_source",
            Reason::ListenerBind => "listener_bind",
            Reason::BrowserLaunch => "browser_launch",
            Reason::Timeout => "timeout",
            Reason::Cancelled => "cancelled",
            Reason::Denied => "denied",
            Reason::CallbackIo => "callback_io",
            Reason::ExchangeHttp(status) => return write!(f, "exchange_http_{status}"),
            Reason::ExchangeAnswer => "exchange_answer",
            Reason::Tls => "tls",
            Reason::Offline => "offline",
            Reason::Network => "network",
            Reason::ClockSkew => "clock_skew",
            Reason::StoreWrite => "store_write",
            Reason::AwaitingApproval => "awaiting_approval",
        };
        f.write_str(code)
    }
}

/// A clock further off than this is logged as `clock_skew`.
pub const MAX_SKEW_SECS: i64 = 300;

/// The last failure and its reason. A reason only shows next to the same error, so an older
/// reason never explains a newer, different failure.
pub struct LastFailure(Mutex<Option<(SyncError, Reason)>>);

impl LastFailure {
    pub const fn new() -> LastFailure {
        LastFailure(Mutex::new(None))
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<(SyncError, Reason)>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn set(&self, error: SyncError, reason: Reason) {
        *self.slot() = Some((error, reason));
    }

    pub fn clear(&self) {
        *self.slot() = None;
    }

    /// Logs a failed `step` with its reason and remembers the reason for the UI sentence.
    pub fn record(&self, step: &'static str, error: SyncError, reason: Reason) -> SyncError {
        tracing::warn!(target: "sync", step, reason = %reason, "sync step failed");
        self.set(error, reason);
        error
    }

    /// The reason of the last failure, when it is the one the UI shows now.
    pub fn reason_for(&self, error: SyncError) -> Option<Reason> {
        self.slot().filter(|(e, _)| *e == error).map(|(_, r)| r)
    }
}

impl Default for LastFailure {
    fn default() -> LastFailure {
        LastFailure::new()
    }
}

/// The process-wide last failure the Settings > Sync sentence reads.
pub static LAST: LastFailure = LastFailure::new();

/// Logs a failed `step` with its reason and remembers the reason for the UI sentence.
pub fn fail(step: &'static str, error: SyncError, reason: Reason) -> SyncError {
    LAST.record(step, error, reason)
}

/// "2xx", "4xx", ...: the class of an HTTP status, for the log.
pub fn status_class(status: u16) -> String {
    format!("{}xx", status / 100)
}

/// Logs the difference between the server's clock and this PC's, in seconds (positive when the
/// server is ahead), and returns it. Only logs: it never fails a sign-in.
pub fn clock_check(server_now: u64, local_now: u64) -> i64 {
    let skew = i64::try_from(server_now)
        .unwrap_or(i64::MAX)
        .saturating_sub(i64::try_from(local_now).unwrap_or(i64::MAX));
    if skew.abs() > MAX_SKEW_SECS {
        tracing::warn!(target: "sync", skew_secs = skew, reason = %Reason::ClockSkew, "clock check");
    } else {
        tracing::info!(target: "sync", skew_secs = skew, "clock check");
    }
    skew
}

#[cfg(test)]
#[path = "diag_tests.rs"]
pub(crate) mod tests;

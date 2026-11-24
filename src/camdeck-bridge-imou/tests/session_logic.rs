//! Tests for token refresh, daily rate limit counter, and alarm interval calculations.

use std::sync::Arc;
use std::time::Duration;

use camdeck_bridge_imou::alarms::{POLL_INITIAL, POLL_MAX, POLL_MIN, next_interval};
use camdeck_bridge_imou::api::client::HttpApi;
use camdeck_bridge_imou::api::{ApiError, CloudApi, DAILY_TOKEN_LIMIT, Session};
use secrecy::SecretString;

#[test]
fn alarm_interval_backoff_and_reset() {
    assert_eq!(POLL_MIN, Duration::from_secs(60));
    assert_eq!(POLL_INITIAL, Duration::from_secs(120));
    assert_eq!(POLL_MAX, Duration::from_secs(300));

    // When new alarms arrive, reset to initial (120 s)
    let reset = next_interval(Duration::from_secs(240), true);
    assert_eq!(reset, Duration::from_secs(120));

    // When idle or failing, back off by 30 s up to 300 s
    let backoff1 = next_interval(Duration::from_secs(120), false);
    assert_eq!(backoff1, Duration::from_secs(150));

    let backoff2 = next_interval(Duration::from_secs(270), false);
    assert_eq!(backoff2, Duration::from_secs(300));

    let backoff_capped = next_interval(Duration::from_secs(300), false);
    assert_eq!(backoff_capped, Duration::from_secs(300));
}

#[tokio::test]
async fn daily_token_request_limit_enforced() {
    camdeck_bridge_imou::api::client::install_crypto_provider();

    let now = time::OffsetDateTime::now_utc();
    let today = format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        now.month() as u8,
        now.day()
    );

    let session = Session {
        account_id: "imo-test".into(),
        app_id: "test-app".into(),
        app_secret: SecretString::from("test-secret"),
        access_token: SecretString::from("test-token"),
        token_expires_at: 0,
        api_domain: "https://openapi.easy4ip.com".into(),
        daily_token_requests: Arc::new(std::sync::atomic::AtomicU32::new(DAILY_TOKEN_LIMIT)),
        daily_token_reset_date: Arc::new(std::sync::Mutex::new(today)),
    };

    let api = HttpApi::new().unwrap();

    // When request counter reaches limit (2000), refresh must fail with TokenRateLimit
    let err = api.refresh_token(&session).await.unwrap_err();
    assert!(matches!(err, ApiError::TokenRateLimit));
}

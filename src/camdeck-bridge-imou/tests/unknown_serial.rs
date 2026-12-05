//! A serial that no connected account lists is an error, never routed through some other
//! account's session. With no account connected at all the bridge is simply offline.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use camdeck_bridge::proto::codes::{INVALID_PARAMS, OFFLINE};
use camdeck_bridge::proto::methods::{LoginValue, SecretValue};
use camdeck_bridge_imou::api::fake::{FakeApi, FakeFixture};
use camdeck_bridge_imou::api::{ApiError, BoxFut};
use camdeck_bridge_imou::session::Accounts;
use camdeck_bridge_sdk::Notify;
use serde_json::Value;

struct NoNotify;

impl Notify for NoNotify {
    fn notify<'a>(&'a self, _method: &'static str, _params: Value) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
}

const KNOWN: &str = "9H03FA9PAZ5E821";
const SECOND: &str = "9H03FA9PAZ5E822";

/// Logs `app_id` in and registers the account. Returns the future that fetches its device
/// list, which the caller may await or leave unpolled.
async fn start_connect(accounts: &Arc<Accounts>, app_id: &str) -> BoxFut<'static, ()> {
    let start = accounts.login_start();
    let login_id = start["loginId"].as_str().unwrap().to_string();
    let mut values = BTreeMap::new();
    values.insert("appId".to_string(), LoginValue::Text(app_id.into()));
    values.insert(
        "appSecret".to_string(),
        LoginValue::Secret(SecretValue {
            secret: "fake-app-secret".into(),
        }),
    );
    let done = accounts.login_submit(&login_id, &values).await.unwrap();
    let account_id = done["accountId"].as_str().unwrap().to_string();
    let credentials: HashMap<String, SecretValue> =
        serde_json::from_value(done["credentials"].clone()).unwrap();
    accounts.connect(&account_id, &credentials.into_iter().collect())
}

/// A fake cloud where each account has its own login, so ids differ per `appId`.
fn per_app_api() -> Arc<FakeApi> {
    let mut fixture = FakeFixture::standard();
    fixture.account_id = None;
    Arc::new(FakeApi::from_fixture(fixture))
}

async fn connected() -> (Arc<FakeApi>, Arc<Accounts>) {
    let api = Arc::new(FakeApi::standard());
    let accounts = Accounts::new(api.clone(), Arc::new(NoNotify));
    start_connect(&accounts, "fake-app-id").await.await;
    (api, accounts)
}

#[tokio::test]
async fn a_listed_serial_reaches_its_account() {
    let (api, accounts) = connected().await;
    accounts.reboot(KNOWN).await.unwrap();
    assert_eq!(api.reboots(), vec![KNOWN.to_string()]);
}

#[tokio::test]
async fn an_unlisted_serial_is_an_unknown_device_not_the_first_account() {
    let (api, accounts) = connected().await;
    let err = accounts.reboot("NOT-A-LISTED-SERIAL").await.unwrap_err();
    assert!(matches!(err, ApiError::UnknownDevice), "{err}");
    assert_eq!(err.rpc_code(), INVALID_PARAMS);
    assert!(api.reboots().is_empty(), "the call went to the cloud");
}

#[tokio::test]
async fn no_account_at_all_stays_offline() {
    let accounts = Accounts::new(Arc::new(FakeApi::standard()), Arc::new(NoNotify));
    let err = accounts.storage(KNOWN).await.unwrap_err();
    assert!(matches!(err, ApiError::Offline(_)), "{err}");
    assert_eq!(err.rpc_code(), OFFLINE);
}

#[tokio::test]
async fn a_serial_of_the_second_account_goes_through_the_second_account() {
    let api = per_app_api();
    api.list_only("app-a", &[KNOWN]);
    api.list_only("app-b", &[SECOND]);
    let accounts = Accounts::new(api.clone(), Arc::new(NoNotify));
    start_connect(&accounts, "app-a").await.await;
    start_connect(&accounts, "app-b").await.await;

    accounts.reboot(SECOND).await.unwrap();
    accounts.reboot(KNOWN).await.unwrap();

    assert_eq!(api.reboots(), vec![SECOND.to_string(), KNOWN.to_string()]);
    assert_eq!(
        api.reboot_apps(),
        vec!["app-b".to_string(), "app-a".to_string()]
    );

    // A serial neither account lists still goes nowhere.
    let err = accounts.reboot("NOT-A-LISTED-SERIAL").await.unwrap_err();
    assert!(matches!(err, ApiError::UnknownDevice), "{err}");
    assert_eq!(api.reboots().len(), 2);
}

#[tokio::test]
async fn a_fresh_account_is_not_unknown_before_its_first_device_fetch_finishes() {
    let api = per_app_api();
    api.list_only("app-a", &[KNOWN]);
    api.list_only("app-b", &[SECOND]);
    let accounts = Accounts::new(api.clone(), Arc::new(NoNotify));
    start_connect(&accounts, "app-a").await.await;
    // The second account is registered, but its first fetch has not been polled: its device
    // book is still empty when the first RPC for its camera arrives.
    let first_fetch = start_connect(&accounts, "app-b").await;

    accounts.reboot(SECOND).await.unwrap();
    assert_eq!(api.reboot_apps(), vec!["app-b".to_string()]);
    drop(first_fetch);
}

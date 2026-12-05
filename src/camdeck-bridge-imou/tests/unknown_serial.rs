//! A serial that no connected account lists is an error, never routed through some other
//! account's session.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use camdeck_bridge::proto::codes::INVALID_PARAMS;
use camdeck_bridge::proto::methods::{LoginValue, SecretValue};
use camdeck_bridge_imou::api::fake::FakeApi;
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

async fn connected() -> (Arc<FakeApi>, Arc<Accounts>) {
    let api = Arc::new(FakeApi::standard());
    let accounts = Accounts::new(api.clone(), Arc::new(NoNotify));
    let start = accounts.login_start();
    let login_id = start["loginId"].as_str().unwrap().to_string();
    let mut values = BTreeMap::new();
    values.insert("appId".to_string(), LoginValue::Text("fake-app-id".into()));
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
    accounts
        .connect(&account_id, &credentials.into_iter().collect())
        .await;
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
async fn no_account_at_all_is_also_an_unknown_device() {
    let accounts = Accounts::new(Arc::new(FakeApi::standard()), Arc::new(NoNotify));
    let err = accounts.storage(KNOWN).await.unwrap_err();
    assert!(matches!(err, ApiError::UnknownDevice), "{err}");
}

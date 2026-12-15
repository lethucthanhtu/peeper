//! AccessKit-level tests of the account and camera statuses on the Peeper account page.

use camdeck_config::model::{AccountMeta, BridgeConfig};
use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;

use super::super::kittest_tests::{keys_state, open};
use crate::i18n::sync_round::status as words;
use crate::i18n::{self, Key};
use crate::record_sync::status::{Inventory, ItemStatus, Unsupported};
use crate::state::AppState;
use crate::sync_flow::{KeyOutcome, KeyView};

fn signed_in(inv: Option<Inventory>) -> impl FnOnce(&mut AppState) {
    move |s| {
        keys_state(s, KeyOutcome::Ready);
        s.sync.key_view = Some(KeyView {
            devices: Vec::new(),
            pending: Vec::new(),
        });
        s.sync_inventory = inv;
    }
}

/// An EZVIZ account pulled from another device: no sign-in here yet.
fn pulled_account() -> Inventory {
    let account = AccountMeta {
        account_id: "a1".into(),
        display_name: Some("Home".into()),
        credential_refs: Vec::new(),
    };
    let bridge = BridgeConfig {
        enabled: true,
        accounts: vec![account],
    };
    Inventory {
        bridges: [("ezviz".to_owned(), bridge)].into(),
        ..Inventory::default()
    }
}

#[test]
fn an_account_that_needs_a_sign_in_names_itself_and_its_button_opens_the_sign_in() {
    let mut h = open(signed_in(Some(pulled_account())));
    let _ = h.get_by_label_contains("sign in to Home");
    h.get_by_role_and_label(Role::Button, i18n::t(Key::BridgeSignIn))
        .click();
    h.run();
    assert_eq!(
        h.state().sent,
        vec![
            "OpenBridge(\"ezviz\")".to_owned(),
            "BridgeLoginStart(\"ezviz\")".to_owned()
        ]
    );
}

#[test]
fn without_a_readable_config_the_reason_shows_instead_of_a_blank() {
    let unreadable = Inventory {
        unreadable: true,
        ..Inventory::default()
    };
    let h = open(signed_in(Some(unreadable)));
    let _ = h.get_by_label(&words::line(&ItemStatus::Unsupported(
        Unsupported::ConfigUnreadable,
    )));
    let h = open(signed_in(None));
    let _ = h.get_by_label(&words::line(&ItemStatus::Unsupported(
        Unsupported::NotChecked,
    )));
}

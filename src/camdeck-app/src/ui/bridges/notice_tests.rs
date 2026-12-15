//! AccessKit tests of the EZVIZ sign-in notice, driven by `egui_kittest`. Every value is fake.

use std::path::Path;

use camdeck_config::model::{Config, Layout};
use camdeck_config::paths::DataDir;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

use super::*;
use crate::sync_flow::Account;

const SIGN_IN: &str = "Sign in";
const LATER: &str = "Later";

struct Hs {
    state: AppState,
    mem: BridgesState,
    msgs: Vec<Msg>,
}

fn notice(bridge: &str, id: &str) -> UnsyncedSignIn {
    UnsyncedSignIn {
        bridge: bridge.into(),
        account_id: id.into(),
        label: "f***@example.com".into(),
    }
}

fn harness(list: Vec<UnsyncedSignIn>) -> Harness<'static, Hs> {
    i18n::set_lang(i18n::Lang::En);
    let dir = DataDir::resolve(
        Some("E:\\test-camdeck".into()),
        Path::new("E:\\test-camdeck"),
    );
    let mut state = AppState::new(&dir, &Config::default(), Layout::default());
    state.settings.sync_passwords = true;
    state.sync.account = Some(Account {
        email: "user@example.com".into(),
    });
    state.unsynced_sign_ins = list;
    let hs = Hs {
        state,
        mem: BridgesState::default(),
        msgs: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(800.0, 400.0))
        .allow_missing_glyphs()
        .with_context_setup(|ctx| {
            i18n::install_fonts(ctx);
            theme::install(ctx);
        })
        .build_ui_state(
            |ui, hs: &mut Hs| {
                let msgs = show(ui.ctx(), &hs.state, &mut hs.mem);
                hs.msgs.extend(msgs);
            },
            hs,
        );
    h.run();
    h
}

fn has_button(h: &Harness<'static, Hs>, label: &str) -> bool {
    h.query_by_role_and_label(Role::Button, label).is_some()
}

#[test]
fn sign_in_opens_the_ezviz_sign_in() {
    let mut h = harness(vec![notice("ezviz", "ezv-0123456789ab")]);
    assert!(h.query_by_label_contains("f***@example.com").is_some());
    h.get_by_role_and_label(Role::Button, SIGN_IN).click();
    h.run();
    let msgs = &h.state().msgs;
    assert!(
        matches!(&msgs[..], [Msg::OpenBridge(a), Msg::BridgeLoginStart(b)] if a == "ezviz" && b == "ezviz"),
        "{msgs:?}"
    );
}

#[test]
fn later_hides_the_notice_until_the_next_start() {
    let mut h = harness(vec![notice("ezviz", "ezv-0123456789ab")]);
    h.get_by_role_and_label(Role::Button, LATER).click();
    h.run();
    assert!(!has_button(&h, SIGN_IN) && !has_button(&h, LATER));
    assert!(h.state().msgs.is_empty());
    // A new start has fresh dialog memory: the notice is back.
    let h = harness(vec![notice("ezviz", "ezv-0123456789ab")]);
    assert!(has_button(&h, SIGN_IN) && has_button(&h, LATER));
}

#[test]
fn no_notice_for_imou_or_without_a_pending_account() {
    let h = harness(vec![notice("imou", "imo-0123456789ab")]);
    assert!(!has_button(&h, LATER));
    let h = harness(Vec::new());
    assert!(!has_button(&h, LATER));
}

#[test]
fn no_notice_while_passwords_do_not_sync_or_nobody_is_signed_in() {
    let mut h = harness(vec![notice("ezviz", "ezv-0123456789ab")]);
    h.state_mut().state.settings.sync_passwords = false;
    h.run();
    assert!(!has_button(&h, LATER));
    let mut h = harness(vec![notice("ezviz", "ezv-0123456789ab")]);
    h.state_mut().state.sync.account = None;
    h.run();
    assert!(!has_button(&h, LATER));
}

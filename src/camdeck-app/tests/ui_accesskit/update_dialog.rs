//! AccessKit name, role and focus tests for the update dialog (UX-63): every state of the
//! dialog exposes named buttons, a refusal is announced as an alert, and Tab reaches the
//! primary action. The dialog is drawn through `update_dialog::show` in its embedded window.

use std::path::PathBuf;

use camdeck_app::i18n::{self, Key};
use camdeck_app::state::{AppState, Msg, UpdateStatus};
use camdeck_app::ui::modal::{ModalSpec, PopupManager};
use camdeck_app::ui::update_dialog::{self, UpdateDialogState};
use camdeck_app::update::{Asset, Release, UpdateError, VerifiedMsi, Version};
use camdeck_config::model::{Config, Layout};
use eframe::egui;
use eframe::egui::accesskit::{Live, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use super::common::{assert_every_interactive_node_is_named, tab_to};
use super::{Env, install_app_look, setup_english_dark};

struct Hs {
    state: AppState,
    mem: UpdateDialogState,
    popups: PopupManager,
    open: bool,
    msgs: Vec<Msg>,
}

/// A synthetic release; nothing in it names a real host.
fn release() -> Release {
    let asset = |name: &str| Asset {
        name: name.into(),
        url: format!("https://example.invalid/{name}"),
        size: 4096,
    };
    Release {
        version: Version {
            major: 9,
            minor: 9,
            patch: 9,
        },
        notes: "- First change\n- Second change".into(),
        page_url: "https://example.invalid/release".into(),
        msi: asset("Peeper-9.9.9-x64.msi"),
        sha256: asset("Peeper-9.9.9-x64.msi.sha256"),
    }
}

fn verified() -> VerifiedMsi {
    VerifiedMsi {
        path: PathBuf::from("staged.msi"),
        size: 4096,
        sha256: "0".repeat(64),
    }
}

/// The dialog in `status`, drawn as the app draws it, after one settled frame.
fn open_dialog(env: &Env, status: UpdateStatus, dev_build: bool) -> Harness<'static, Hs> {
    let mut state = AppState::new(&env.data_dir, &Config::default(), Layout::default());
    state.update = status;
    state.dev_build = dev_build;
    let mut popups = PopupManager::default();
    popups.set_embed_fallback(true);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 640.0))
        .allow_missing_glyphs()
        .with_context_setup(install_app_look)
        .build_ui_state(
            |ui, hs: &mut Hs| {
                if !hs.open {
                    return;
                }
                let spec = ModalSpec::new(
                    egui::Id::unique(("camdeck.dialog", "update")),
                    "update",
                    i18n::t(Key::UpdateTitle),
                )
                .widths(420.0, 560.0)
                .default_size(500.0, 430.0)
                .min_size(420.0, 320.0)
                .resizable(true);
                let (emitted, closed) =
                    update_dialog::show(ui.ctx(), &mut hs.popups, spec, &hs.state, &mut hs.mem);
                hs.msgs.extend(emitted);
                if closed {
                    hs.open = false;
                }
            },
            Hs {
                state,
                mem: UpdateDialogState::default(),
                popups,
                open: true,
                msgs: Vec::new(),
            },
        );
    harness.run();
    harness
}

/// Every state of the dialog, with a label for the failure message.
fn every_state() -> Vec<(&'static str, UpdateStatus, bool)> {
    vec![
        ("available", UpdateStatus::Available(release()), false),
        (
            "downloading, staged only",
            UpdateStatus::Downloading {
                release: release(),
                done: 1024,
                install: false,
            },
            false,
        ),
        (
            "downloading, then install",
            UpdateStatus::Downloading {
                release: release(),
                done: 1024,
                install: true,
            },
            false,
        ),
        ("ready", UpdateStatus::Ready(release(), verified()), false),
        ("installing", UpdateStatus::Installing, false),
        ("up to date", UpdateStatus::UpToDate, false),
        (
            "failed, offline",
            UpdateStatus::Failed(UpdateError::Offline),
            false,
        ),
        (
            "failed, bad signature",
            UpdateStatus::Failed(UpdateError::BadSignature),
            false,
        ),
        ("developer build", UpdateStatus::Available(release()), true),
    ]
}

#[test]
fn every_state_of_the_update_dialog_names_all_its_interactive_nodes() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for (what, status, dev_build) in every_state() {
        let harness = open_dialog(&env, status, dev_build);
        assert_every_interactive_node_is_named(&harness, &format!("update dialog, {what}"));
        // Later is the one action every state offers.
        assert!(
            harness
                .query_by_role_and_label(Role::Button, i18n::t(Key::UpdateLater))
                .is_some(),
            "update dialog, {what}: no Later button"
        );
    }
}

#[test]
fn the_update_dialog_footer_buttons_have_the_button_role_and_the_primary_is_last() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = open_dialog(&env, UpdateStatus::Available(release()), false);
    let x_of = |label: &str| {
        harness
            .get_by_role_and_label(Role::Button, label)
            .rect()
            .center()
            .x
    };
    let skip = x_of(i18n::t(Key::UpdateSkip));
    let later = x_of(i18n::t(Key::UpdateLater));
    let primary = x_of(i18n::t(Key::UpdateInstallRestart));
    assert!(
        skip < later && later < primary,
        "the primary action sits on the right: skip={skip} later={later} primary={primary}"
    );
}

#[test]
fn a_developer_build_offers_no_install_button() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = open_dialog(&env, UpdateStatus::Available(release()), true);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, i18n::t(Key::UpdateInstallRestart))
            .is_none(),
        "a developer build must not offer to install"
    );
    // The page it points to instead is a named link.
    assert!(
        harness
            .query_by_role_and_label(Role::Link, i18n::t(Key::UpdateDownloadPage))
            .is_some(),
        "the download page link is exposed as a named link"
    );
}

#[test]
fn tab_reaches_the_install_button_and_enter_presses_it() {
    let _restore = setup_english_dark();
    let env = Env::new();
    for (status, want) in [
        (UpdateStatus::Available(release()), "download"),
        (UpdateStatus::Ready(release(), verified()), "install"),
    ] {
        let mut harness = open_dialog(&env, status, false);
        let stops = tab_to(
            &mut harness,
            Role::Button,
            i18n::t(Key::UpdateInstallRestart),
            12,
        );
        assert!(
            stops.is_ok(),
            "{want}: Tab never reached the primary button: {stops:?}"
        );
        harness.key_press(egui::Key::Enter);
        harness.run();
        let sent = &harness.state().msgs;
        let ok = match want {
            "download" => sent.iter().any(|m| matches!(m, Msg::DownloadUpdate)),
            _ => sent.iter().any(|m| matches!(m, Msg::InstallUpdate)),
        };
        assert!(ok, "{want}: Enter on the primary button sent {sent:?}");
    }
}

#[test]
fn a_busy_install_button_is_named_and_disabled() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = open_dialog(
        &env,
        UpdateStatus::Downloading {
            release: release(),
            done: 10,
            install: true,
        },
        false,
    );
    let button = harness.get_by_role_and_label(Role::Button, i18n::t(Key::UpdateDownloadingButton));
    assert!(
        button.accesskit_node().is_disabled(),
        "the install button is disabled while the download runs"
    );
}

#[test]
fn a_signature_refusal_is_an_assertive_alert_with_a_named_link_out() {
    let _restore = setup_english_dark();
    let env = Env::new();
    let harness = open_dialog(&env, UpdateStatus::Failed(UpdateError::BadSignature), false);
    let alert = harness.get_by_role(Role::Alert);
    assert_eq!(alert.accesskit_node().live(), Live::Assertive);
    assert!(
        alert
            .accesskit_node()
            .label()
            .is_some_and(|l| !l.trim().is_empty()),
        "the alert reads out the reason"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Link, i18n::t(Key::UpdateOpenReleasePage))
            .is_some(),
        "the release page is a named link"
    );
}

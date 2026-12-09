//! The "AI assistants" block: a plain sentence and one-click copies of a ready setup, with the
//! token already in it, for the two assistants that take a pasted configuration.

use std::sync::Arc;

use camdeck_core::secret::SecretStore;
use eframe::egui;

use super::setup::HttpSetup;
use super::token::{announce_copy, copy_with_token};
use super::{Copied, copy};
use crate::i18n::{self, Key};
use crate::ui::icons::Icon;
use crate::ui::theme::{self, space, text};

/// An assistant whose setup can be copied with the token in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Assistant {
    ClaudeDesktop,
    VsCode,
}

impl Assistant {
    const ALL: [Self; 2] = [Self::ClaudeDesktop, Self::VsCode];

    /// The button's label.
    fn label(self) -> Key {
        match self {
            Self::ClaudeDesktop => Key::McpCopySetupClaudeDesktop,
            Self::VsCode => Key::McpCopySetupVsCode,
        }
    }

    /// The setup text for `setup`, with `token` in it.
    fn setup_with_token(self, setup: &HttpSetup, token: &str) -> String {
        match self {
            Self::ClaudeDesktop => setup.claude_desktop_with_token(token),
            Self::VsCode => setup.vscode_with_token(token),
        }
    }
}

/// The intro sentence and the two copy buttons. The "AI assistants" heading belongs to the
/// settings section that hosts this block, so the page has one heading.
pub(super) fn assistants(ui: &mut egui::Ui, port: u16, store: &Arc<dyn SecretStore>) {
    let p = theme::palette();
    ui.add_space(space::MD);
    ui.label(
        egui::RichText::new(i18n::t(Key::McpAssistantsIntro))
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    ui.add_space(space::XS);
    let setup = HttpSetup::new(port);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        for assistant in Assistant::ALL {
            let button = theme::icon_text_button(
                ui,
                theme::ButtonKind::Secondary,
                Some(Icon::Copy),
                i18n::t(assistant.label()),
                true,
                true,
            );
            if button.clicked() {
                let ctx = ui.ctx().clone();
                let outcome = copy_with_token(
                    store.as_ref(),
                    |token| assistant.setup_with_token(&setup, token),
                    |text| copy(&ctx, Copied::Secret(text)),
                );
                announce_copy(&ctx, outcome, Key::McpSetupCopied);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::mcp_connect::test_support::{app_harness, store_with_token};
    use egui_kittest::kittest::Queryable;
    use secrecy::ExposeSecret as _;

    const FAKE: &str = "pmcp_test_not_a_real_token";

    #[test]
    fn each_assistant_has_a_copy_button_named_after_it() {
        let store = store_with_token(FAKE);
        let mut h = app_harness(move |ui| assistants(ui, 50000, &store));
        h.run();
        for assistant in Assistant::ALL {
            assert!(
                h.query_by_label(i18n::t(assistant.label())).is_some(),
                "{assistant:?}"
            );
        }
    }

    #[test]
    fn the_block_has_a_plain_intro_and_leaves_the_heading_to_its_section() {
        let store = store_with_token(FAKE);
        let mut h = app_harness(move |ui| assistants(ui, 50000, &store));
        h.run();
        assert!(h.query_by_label(i18n::t(Key::McpAssistantsTitle)).is_none());
        assert!(
            h.query_by_label_contains(i18n::t(Key::McpAssistantsIntro))
                .is_some()
        );
    }

    /// The text each assistant would put on the clipboard, with the clipboard faked.
    fn copied(assistant: Assistant, port: u16) -> String {
        let store = store_with_token(FAKE);
        let setup = HttpSetup::new(port);
        let mut text = String::new();
        let outcome = copy_with_token(
            store.as_ref(),
            |token| assistant.setup_with_token(&setup, token),
            |secret| {
                text = secret.expose_secret().to_owned();
                true
            },
        );
        assert_eq!(outcome, crate::ui::mcp_connect::token::TokenCopy::Done);
        text
    }

    #[test]
    fn the_copied_setups_hold_the_url_of_the_page_and_the_stored_token() {
        for assistant in Assistant::ALL {
            let text = copied(assistant, 50123);
            assert!(text.contains("http://127.0.0.1:50123"), "{assistant:?}");
            assert!(text.contains(FAKE), "{assistant:?}");
            assert!(
                serde_json::from_str::<serde_json::Value>(&text).is_ok(),
                "{assistant:?} is valid JSON"
            );
        }
    }

    #[test]
    fn the_buttons_never_show_the_token_on_screen() {
        let store = store_with_token(FAKE);
        let mut h = app_harness(move |ui| assistants(ui, 50000, &store));
        h.run();
        assert!(h.query_by_label_contains(FAKE).is_none());
    }
}

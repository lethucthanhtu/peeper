//! The approval prompt for AI agent tool calls (ADR-0062). It draws the oldest waiting prompt and
//! records the user's choice; the queue, the timeout and the policy live in `crate::mcp_confirm`.

use eframe::egui;

use crate::i18n::{self, Key};

/// One call waiting for the user's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: u64,
    /// The agent's name, already cleaned for display.
    pub client: String,
    /// What the call would do, in plain words.
    pub action: String,
    /// Whether "Allow for this session" may be offered. It is not when other agents share the
    /// connection, because one answer would then cover all of them.
    pub can_remember: bool,
}

/// What the user chose for a prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Once,
    Session,
    Deny,
}

/// The prompts on screen and the answer the user just gave.
#[derive(Default)]
pub struct State {
    pub prompts: Vec<Prompt>,
    pub choice: Option<(u64, Choice)>,
    focused: Option<u64>,
}

/// Draws the oldest prompt as a modal dialog. Deny holds the focus first, so a stray Enter never
/// allows anything.
pub fn show(ctx: &egui::Context, state: &mut State) {
    let Some(prompt) = state.prompts.first().cloned() else {
        state.focused = None;
        return;
    };
    let title = i18n::t(Key::McpPromptTitle);
    egui::Window::new(title)
        .id(egui::Id::unique("camdeck.mcp.confirmation"))
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                node.set_role(egui::accesskit::Role::Dialog);
                node.set_label(title);
                node.set_modal();
            });
            ui.label(format!(
                "{} {}",
                prompt.client,
                i18n::t(Key::McpPromptWants)
            ));
            ui.label(&prompt.action);
            ui.horizontal(|ui| {
                if ui.button(i18n::t(Key::McpAllowOnce)).clicked() {
                    state.choice = Some((prompt.id, Choice::Once));
                }
                if prompt.can_remember {
                    let session = ui.button(i18n::t(Key::McpAllowSession));
                    ui.ctx().accesskit_node_builder(session.id, |node| {
                        node.set_description(i18n::t(Key::McpAllowSessionHint));
                    });
                    if session.clicked() {
                        state.choice = Some((prompt.id, Choice::Session));
                    }
                }
                let deny = ui.button(i18n::t(Key::McpDeny));
                if state.focused != Some(prompt.id) {
                    deny.request_focus();
                    state.focused = Some(prompt.id);
                }
                if deny.clicked() {
                    state.choice = Some((prompt.id, Choice::Deny));
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use egui_kittest::kittest::Queryable;

    use super::*;

    fn harness(can_remember: bool) -> egui_kittest::Harness<'static, State> {
        i18n::set_lang(i18n::Lang::En);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 360.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                crate::ui::theme::install(ctx);
            })
            .build_ui_state(
                |ui, state: &mut State| show(ui.ctx(), state),
                State {
                    prompts: vec![Prompt {
                        id: 7,
                        client: "Test client".into(),
                        action: "Turn Eco mode on".into(),
                        can_remember,
                    }],
                    ..State::default()
                },
            );
        harness.run();
        harness
    }

    #[test]
    fn the_prompt_is_a_modal_dialog_with_deny_focused() {
        let mut harness = harness(true);
        assert!(
            harness
                .query_all_by_role(egui::accesskit::Role::Dialog)
                .count()
                > 0
        );
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
    }

    #[test]
    fn each_button_records_its_choice() {
        i18n::set_lang(i18n::Lang::En);
        for (label, expected) in [
            (i18n::t(Key::McpAllowOnce), Choice::Once),
            (i18n::t(Key::McpAllowSession), Choice::Session),
            (i18n::t(Key::McpDeny), Choice::Deny),
        ] {
            let mut harness = harness(true);
            harness.get_by_label(label).click();
            harness.run();
            assert_eq!(harness.state().choice, Some((7, expected)));
        }
    }

    #[test]
    fn a_shared_connection_is_not_offered_allow_for_session() {
        let harness = harness(false);
        assert!(
            harness
                .query_by_label(i18n::t(Key::McpAllowSession))
                .is_none()
        );
        assert!(harness.query_by_label(i18n::t(Key::McpAllowOnce)).is_some());
    }
}

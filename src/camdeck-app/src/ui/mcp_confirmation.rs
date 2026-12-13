//! The approval prompt for AI agent tool calls (ADR-0062). It draws the oldest waiting prompt and
//! records the user's choice; the queue, the timeout and the policy live in `crate::mcp_confirm`.

use eframe::egui;

use super::modal::{self, ModalSpec};
use super::theme::{self, DialogAction, space};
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

/// How long, in seconds, the Allow buttons of a new prompt ignore clicks, so the second click of
/// a double-click on the previous prompt cannot allow a call the user has not read.
const ALLOW_ARM_SECS: f64 = 0.4;

/// The prompts on screen and the answer the user just gave.
#[derive(Default)]
pub struct State {
    pub prompts: Vec<Prompt>,
    pub choice: Option<(u64, Choice)>,
    /// The prompt on screen and the egui time it first appeared.
    shown: Option<(u64, f64)>,
}

/// Draws the oldest prompt as a modal popup over the main window. Every answer is a secondary
/// button and Deny comes first and holds the focus, so a stray Enter never allows anything;
/// closing the popup (Esc or the close button) also denies. The Allow buttons of a new prompt
/// ignore clicks for [`ALLOW_ARM_SECS`].
pub fn show(ctx: &egui::Context, state: &mut State) {
    let Some(prompt) = state.prompts.first().cloned() else {
        state.shown = None;
        return;
    };
    let spec = ModalSpec::new(
        egui::Id::unique("camdeck.mcp.confirmation"),
        "mcp_confirmation",
        i18n::t(Key::McpPromptTitle),
    )
    .widths(360.0, 460.0)
    .resizable(false)
    .modal(true)
    .embedded(true);
    let outcome = modal::show_embedded_window(
        ctx,
        spec,
        state,
        |ui, _| {
            ui.label(format!(
                "{} {}",
                prompt.client,
                i18n::t(Key::McpPromptWants)
            ));
            ui.add_space(space::SM);
            ui.label(&prompt.action);
        },
        |ui, state, ()| footer(ui, state, &prompt),
    );
    let choice = if outcome.closed {
        Some(Choice::Deny)
    } else {
        outcome.value.flatten()
    };
    if let Some(choice) = choice {
        state.choice = Some((prompt.id, choice));
    }
}

/// The answers, left to right: Deny, Allow once and, when allowed, Allow for this session.
fn footer(ui: &mut egui::Ui, state: &mut State, prompt: &Prompt) -> Option<Choice> {
    let mut choices = vec![Choice::Deny, Choice::Once];
    let mut actions = vec![
        DialogAction::secondary(i18n::t(Key::McpDeny)),
        DialogAction::secondary(i18n::t(Key::McpAllowOnce)),
    ];
    if prompt.can_remember {
        choices.push(Choice::Session);
        actions.push(DialogAction::secondary(i18n::t(Key::McpAllowSession)));
    }
    let now = ui.input(|i| i.time);
    let first_frame = state.shown.is_none_or(|(id, _)| id != prompt.id);
    if first_frame {
        state.shown = Some((prompt.id, now));
    }
    let armed = state
        .shown
        .is_some_and(|(_, at)| now - at >= ALLOW_ARM_SECS);
    let responses = theme::dialog_action_responses(ui, &actions, first_frame.then_some(0));
    if let Some(session) = responses.get(2) {
        ui.ctx().accesskit_node_builder(session.id, |node| {
            node.set_description(i18n::t(Key::McpAllowSessionHint));
        });
    }
    responses
        .iter()
        .position(egui::Response::clicked)
        .map(|i| choices[i])
        .filter(|&c| c == Choice::Deny || armed)
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;

    fn harness(can_remember: bool) -> egui_kittest::Harness<'static, State> {
        harness_stepping(can_remember, 0.25)
    }

    /// A harness whose frames are `step_dt` seconds apart.
    fn harness_stepping(can_remember: bool, step_dt: f32) -> egui_kittest::Harness<'static, State> {
        i18n::set_lang(i18n::Lang::En);
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(640.0, 360.0))
            .with_step_dt(step_dt)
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
    fn deny_comes_first_and_holds_the_focus() {
        let harness = harness(true);
        let labels = [
            i18n::t(Key::McpDeny),
            i18n::t(Key::McpAllowOnce),
            i18n::t(Key::McpAllowSession),
        ];
        let lefts: Vec<f32> = labels
            .iter()
            .map(|l| harness.get_by_role_and_label(Role::Button, l).rect().min.x)
            .collect();
        assert!(lefts.windows(2).all(|w| w[0] < w[1]), "order: {lefts:?}");
        assert!(
            harness
                .get_by_role_and_label(Role::Button, labels[0])
                .accesskit_node()
                .is_focused()
        );
    }

    #[test]
    fn escape_denies() {
        let mut harness = harness(true);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
    }

    fn prompt(id: u64) -> Prompt {
        Prompt {
            id,
            client: "Test client".into(),
            action: "Turn Eco mode on".into(),
            can_remember: true,
        }
    }

    #[test]
    fn the_close_button_denies() {
        let mut harness = harness(true);
        harness.get_by_label(i18n::close_dialog()).click();
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
    }

    #[test]
    fn the_next_prompt_gets_the_deny_focus_again() {
        let mut harness = harness(true);
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
        harness.state_mut().prompts = vec![prompt(8)];
        harness.state_mut().choice = None;
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state().choice, Some((8, Choice::Deny)));
    }

    #[test]
    fn allow_ignores_clicks_right_after_a_prompt_appears() {
        let mut harness = harness_stepping(true, 0.05);
        harness.get_by_label(i18n::t(Key::McpAllowOnce)).click();
        harness.run();
        assert_eq!(harness.state().choice, None, "too soon to allow");
        harness.run_steps(10);
        harness.get_by_label(i18n::t(Key::McpAllowOnce)).click();
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Once)));

        // A quick second click lands on the next prompt: it must not answer it.
        harness.state_mut().prompts = vec![prompt(8)];
        harness.state_mut().choice = None;
        harness.run();
        harness.get_by_label(i18n::t(Key::McpAllowSession)).click();
        harness.run();
        assert_eq!(harness.state().choice, None, "carry-over click allowed");
    }

    #[test]
    fn deny_works_right_after_a_prompt_appears() {
        let mut harness = harness_stepping(true, 0.05);
        harness.get_by_label(i18n::t(Key::McpDeny)).click();
        harness.run();
        assert_eq!(harness.state().choice, Some((7, Choice::Deny)));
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

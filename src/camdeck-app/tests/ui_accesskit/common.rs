//! Shared checks for the per-screen AccessKit tests (UX-63): every interactive node has a name,
//! and keyboard focus can be walked with Tab. The screen harnesses stay in their own modules.

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

/// The roles a user can operate. Each node of one of these needs a non-empty accessible name.
const INTERACTIVE: [Role; 10] = [
    Role::Button,
    Role::CheckBox,
    Role::TextInput,
    Role::MultilineTextInput,
    Role::Link,
    Role::Switch,
    Role::RadioButton,
    Role::ComboBox,
    Role::Slider,
    Role::Tab,
];

/// The nodes of `harness` that are interactive and have no name, as `(role, bounds)`.
pub(crate) fn unnamed_interactive<S>(harness: &Harness<'_, S>) -> Vec<(Role, egui::Rect)> {
    INTERACTIVE
        .into_iter()
        .flat_map(|role| harness.query_all_by_role(role))
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_none_or(|l| l.trim().is_empty())
        })
        .map(|n| (n.accesskit_node().role(), n.rect()))
        .collect()
}

/// Panics, naming `screen`, if any interactive node has no accessible name.
pub(crate) fn assert_every_interactive_node_is_named<S>(harness: &Harness<'_, S>, screen: &str) {
    let unnamed = unnamed_interactive(harness);
    assert!(
        unnamed.is_empty(),
        "{screen}: interactive nodes without a name: {unnamed:?}"
    );
}

/// How many interactive nodes of `role` the screen shows now.
pub(crate) fn count_role<S>(harness: &Harness<'_, S>, role: Role) -> usize {
    harness.query_all_by_role(role).count()
}

/// The `(role, name)` of each focus stop a Tab walk visited.
pub(crate) type Stops = Vec<(Role, String)>;

/// The `(role, name)` of the node that holds the keyboard focus, if one does.
pub(crate) fn focused<S>(harness: &Harness<'_, S>) -> Option<(Role, String)> {
    INTERACTIVE
        .into_iter()
        .flat_map(|role| harness.query_all_by_role(role))
        .find(|n| n.is_focused())
        .map(|n| {
            (
                n.accesskit_node().role(),
                n.accesskit_node().label().unwrap_or_default(),
            )
        })
}

/// Presses Tab (at most `max` times) until the node `role` / `name` holds the focus. Returns the
/// `(role, name)` of every stop on the way, the last being the target when it was reached.
pub(crate) fn tab_to<S>(
    harness: &mut Harness<'_, S>,
    role: Role,
    name: &str,
    max: usize,
) -> Result<Stops, Stops> {
    let mut stops = Vec::new();
    for _ in 0..max {
        harness.key_press(egui::Key::Tab);
        harness.run();
        let Some(now) = focused(harness) else {
            continue;
        };
        let hit = now.0 == role && now.1 == name;
        stops.push(now);
        if hit {
            return Ok(stops);
        }
    }
    Err(stops)
}

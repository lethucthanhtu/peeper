//! The footer of the detection area editor: grid helpers, Save and Cancel, Retry after a failed
//! read, and the "Discard changes?" question (UX-41).
//!
//! The question replaces the buttons while [`Editor::confirm_discard`] is set. It follows the
//! inline confirmations of `ui/sync_settings.rs`: the safe answer ("Keep editing") comes first
//! in Tab order and takes focus when the question opens, so Enter keeps the edits; the
//! destructive answer is a danger button. The reducer decides when to ask.

use eframe::egui::{self, RichText};

use crate::detection_area::{AreaMsg, Editor, EditorPhase};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::theme::{self, space, text};

/// Draws the footer of the open editor.
pub(super) fn show(ui: &mut egui::Ui, state: &AppState, out: &mut Vec<Msg>) {
    let Some(ed) = state.area.editor() else {
        return;
    };
    if question(ui, ed, out) {
        return;
    }
    let editable = ed.editable();
    let saving = matches!(ed.phase, EditorPhase::Saving(_));
    ui.horizontal(|ui| {
        // Grid helpers on the left, the dialog actions on the right (Primary last).
        let ghost = theme::ButtonKind::Ghost;
        if theme::add_button(ui, ghost, i18n::t(Key::AreaSelectAll), editable).clicked() {
            out.push(Msg::Area(AreaMsg::Fill(true)));
        }
        if theme::add_button(ui, ghost, i18n::t(Key::AreaClear), editable).clicked() {
            out.push(Msg::Area(AreaMsg::Fill(false)));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let primary = theme::ButtonKind::Primary;
            if matches!(ed.phase, EditorPhase::ReadFailed(_)) {
                // Nothing to save yet: reading again is the way forward.
                if theme::add_button(ui, primary, i18n::retry(), true).clicked() {
                    out.push(Msg::Area(AreaMsg::Edit(ed.id.clone())));
                }
            } else if theme::add_button(ui, primary, i18n::t(Key::Save), ed.can_save()).clicked() {
                out.push(Msg::Area(AreaMsg::Save));
            }
            ui.add_space(space::SM);
            let secondary = theme::ButtonKind::Secondary;
            if theme::add_button(ui, secondary, i18n::cancel(), !saving).clicked() {
                out.push(Msg::Area(AreaMsg::Close));
            }
        });
    });
}

/// Remembers that the question has taken focus once, so a later frame does not take it back.
fn focused_id(ui: &egui::Ui) -> egui::Id {
    ui.scope_id().with("discard_focused")
}

/// Draws the question in place of the buttons and returns `true`; returns `false` and draws
/// nothing when the editor is not asking.
fn question(ui: &mut egui::Ui, ed: &Editor, out: &mut Vec<Msg>) -> bool {
    if !ed.confirm_discard {
        let key = focused_id(ui);
        ui.data_mut(|d| d.remove::<bool>(key));
        return false;
    }
    let question = i18n::t(Key::AreaDiscardAsk);
    let p = theme::palette();
    let q = ui.add(
        egui::Label::new(
            RichText::new(question)
                .font(theme::font(text::BODY_SM))
                .color(p.text),
        )
        .wrap(),
    );
    ui.ctx().accesskit_node_builder(q.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    ui.add_space(space::SM);
    let key = focused_id(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        let keep = theme::add_button(
            ui,
            theme::ButtonKind::Secondary,
            i18n::t(Key::AreaKeepEditing),
            true,
        );
        if !ui.data(|d| d.get_temp::<bool>(key).unwrap_or(false)) {
            keep.request_focus();
            ui.data_mut(|d| d.insert_temp(key, true));
        }
        if keep.clicked() {
            out.push(Msg::Area(AreaMsg::KeepEditing));
        }
        let discard = theme::add_button(
            ui,
            theme::ButtonKind::DangerSolid,
            i18n::t(Key::AreaDiscard),
            true,
        );
        if discard.clicked() {
            out.push(Msg::Area(AreaMsg::Discard));
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::area::{DetectionArea, DetectionZone};
    use camdeck_core::error::Error;
    use camdeck_core::ids::DeviceId;
    use eframe::egui::accesskit::{Live, Role};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;

    struct Hs {
        state: AppState,
        out: Vec<Msg>,
    }

    fn id() -> DeviceId {
        DeviceId::lan("a")
    }

    fn area(cells: &str) -> DetectionArea {
        DetectionArea::from_cells(DetectionZone::Motion, 2, 3, cells).expect("2x3 area")
    }

    /// The footer over an editor that went through `msgs`.
    fn footer_after(msgs: impl IntoIterator<Item = AreaMsg>) -> Harness<'static, Hs> {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&dir, &Config::default(), Layout::default());
        for m in msgs {
            state.area.update(m);
        }
        let mut h = Harness::builder()
            .with_size(egui::vec2(560.0, 120.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, hs: &mut Hs| {
                    let mut out = Vec::new();
                    show(ui, &hs.state, &mut out);
                    hs.out.extend(out);
                },
                Hs {
                    state,
                    out: Vec::new(),
                },
            );
        h.run();
        h
    }

    fn ready() -> Vec<AreaMsg> {
        vec![AreaMsg::Edit(id()), AreaMsg::Read(id(), Ok(area("000000")))]
    }

    fn dirty() -> Vec<AreaMsg> {
        let mut m = ready();
        m.push(AreaMsg::Fill(true));
        m
    }

    fn asking() -> Vec<AreaMsg> {
        let mut m = dirty();
        m.push(AreaMsg::Close);
        m
    }

    fn button(h: &Harness<'static, Hs>, label: &str) -> bool {
        h.query_by_role_and_label(Role::Button, label).is_some()
    }

    #[test]
    fn a_failed_read_offers_retry_instead_of_save_and_retry_reads_again() {
        let mut h = footer_after([
            AreaMsg::Edit(id()),
            AreaMsg::Read(id(), Err(Error::Timeout)),
        ]);
        assert!(!button(&h, i18n::t(Key::Save)), "nothing to save");
        h.get_by_role_and_label(Role::Button, i18n::retry()).click();
        h.run();
        assert!(
            h.state()
                .out
                .iter()
                .any(|m| matches!(m, Msg::Area(AreaMsg::Edit(d)) if *d == id())),
            "{:?}",
            h.state().out
        );
    }

    #[test]
    fn a_ready_editor_has_save_and_no_retry() {
        let h = footer_after(dirty());
        assert!(button(&h, i18n::t(Key::Save)));
        assert!(!button(&h, i18n::retry()));
    }

    #[test]
    fn cancel_asks_for_close_and_the_reducer_decides_whether_to_ask() {
        let mut h = footer_after(dirty());
        h.get_by_role_and_label(Role::Button, i18n::cancel())
            .click();
        h.run();
        assert!(matches!(h.state().out[..], [Msg::Area(AreaMsg::Close)]));
    }

    #[test]
    fn the_question_replaces_the_buttons_and_keeps_edits_is_focused() {
        let h = footer_after(asking());
        assert!(!button(&h, i18n::t(Key::Save)));
        assert!(!button(&h, i18n::cancel()));
        assert!(button(&h, i18n::t(Key::AreaDiscard)));
        let keep = h.get_by_role_and_label(Role::Button, i18n::t(Key::AreaKeepEditing));
        assert!(keep.is_focused(), "Enter keeps the edits");
        let q = h.get_by_label(i18n::t(Key::AreaDiscardAsk));
        assert_eq!(q.accesskit_node().live(), Live::Polite);
    }

    #[test]
    fn the_question_answers_keep_editing_and_discard() {
        let mut h = footer_after(asking());
        h.get_by_role_and_label(Role::Button, i18n::t(Key::AreaKeepEditing))
            .click();
        h.run();
        assert!(matches!(
            h.state().out[..],
            [Msg::Area(AreaMsg::KeepEditing)]
        ));
        let mut h = footer_after(asking());
        h.get_by_role_and_label(Role::Button, i18n::t(Key::AreaDiscard))
            .click();
        h.run();
        assert!(matches!(h.state().out[..], [Msg::Area(AreaMsg::Discard)]));
    }
}

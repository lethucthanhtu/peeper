//! The "Forget learned paths" toolbar action (ADR-0078 section 6a). It deletes what the map
//! learned about how people walk between cameras, so it asks in place first (UI DNA section 3.7):
//! the button turns into a short question with Cancel (first in Tab order, focused) and a danger
//! Forget. Esc is Cancel, and either answer sends the focus back to the button.

use eframe::egui::{self, RichText, accesskit::Role};

use super::cards::tool_button;
use crate::i18n::map::map2d;
use crate::i18n::{self, Key};
use crate::sitemap::SitemapMsg;
use crate::state::{AppState, Msg};
use crate::ui::confirm::{describe, polite};
use crate::ui::map::a11y::set_a11y;
use crate::ui::map::escape;
use crate::ui::theme::{self, ButtonKind, text};

/// An open question: the button it replaced, and whether Cancel has taken the focus yet.
#[derive(Clone, Copy)]
struct Asking {
    trigger: egui::Id,
    focused: bool,
}

fn asking_id() -> egui::Id {
    egui::Id::unique("camdeck.map.forget.asking")
}

/// Whether the action is offered: only while story tracking can have learned something.
pub(super) fn offered(state: &AppState) -> bool {
    state.settings.detection.story_tracking
}

/// Draws the button, or the question that replaced it, in the caller's row.
pub(super) fn show(ui: &mut egui::Ui, msgs: &mut Vec<Msg>) {
    let open = ui
        .data(|d| d.get_temp::<Option<Asking>>(asking_id()))
        .flatten();
    match open {
        None => button(ui),
        Some(asking) => ask(ui, asking, msgs),
    }
    // Read next frame by the map's own Escape, which must leave the key to the question.
    let still_open = ui
        .data(|d| d.get_temp::<Option<Asking>>(asking_id()))
        .flatten()
        .is_some();
    escape::question(ui.ctx(), still_open);
}

fn button(ui: &mut egui::Ui) {
    let label = map2d::forget();
    let tip = map2d::forget_tip();
    let resp = tool_button(ui, ButtonKind::Secondary, label).on_hover_text(tip);
    set_a11y(ui, &resp, Role::Button, label, Some(tip));
    if resp.clicked() {
        let asking = Asking {
            trigger: resp.id,
            focused: false,
        };
        ui.data_mut(|d| d.insert_temp(asking_id(), Some(asking)));
        ui.ctx().request_repaint();
    }
}

fn ask(ui: &mut egui::Ui, asking: Asking, msgs: &mut Vec<Msg>) {
    let question = map2d::forget_ask();
    let q = ui.label(
        RichText::new(question)
            .font(theme::font(text::BODY_SM))
            .color(theme::palette().text),
    );
    polite(ui, &q);
    let cancel = tool_button(ui, ButtonKind::Secondary, i18n::t(Key::Cancel));
    describe(ui, &cancel, question);
    let yes = tool_button(ui, ButtonKind::DangerSolid, map2d::forget_yes());
    describe(ui, &yes, question);
    if !asking.focused {
        cancel.request_focus();
        ui.data_mut(|d| {
            d.insert_temp(
                asking_id(),
                Some(Asking {
                    focused: true,
                    ..asking
                }),
            )
        });
    }
    let escaped = ui
        .ctx()
        .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    // Cancel wins over Forget in the same frame: a "no" must never turn into a delete.
    let answer = if cancel.clicked() || escaped {
        Some(false)
    } else if yes.clicked() {
        Some(true)
    } else {
        None
    };
    if let Some(forget) = answer {
        if forget {
            msgs.push(Msg::Sitemap(SitemapMsg::ForgetLearned));
        }
        ui.data_mut(|d| d.insert_temp(asking_id(), None::<Asking>));
        ui.memory_mut(|m| m.request_focus(asking.trigger));
        ui.ctx().request_repaint();
    }
}

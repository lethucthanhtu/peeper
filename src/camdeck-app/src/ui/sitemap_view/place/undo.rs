//! The line over the map after a heading was changed by hand: what it is now, and Undo (or Ctrl+Z)
//! for the same idle time as the toast of a correction.

use eframe::egui::{self, Key, Modifiers, Rect};

use super::look;
use crate::i18n::map::map2d_edit;
use crate::i18n::map::map2d_place::turn as say;
use crate::sitemap::{HeadingUndo, SitemapMsg};
use crate::state::Msg;
use crate::ui::map::view::toast::STAY_S;

use super::super::markers::Ctx;

/// Frames until the map must hold the new heading; the message that sets it is handled between
/// two frames.
const GRACE_PASSES: u64 = 2;

/// A heading that can still be undone.
#[derive(Debug)]
pub(super) struct Bar {
    undo: HeadingUndo,
    /// "Heading of Yard: left · 270°."
    line: String,
    /// The pass that saved it.
    since: u64,
    /// The map was seen with the new heading.
    seen: bool,
    /// Idle seconds counted so far.
    idle: f64,
    /// The clock of the last frame it was drawn in.
    last: Option<f64>,
    /// The pointer or the focus was on it in that frame: the time since then is not idle.
    held: bool,
}

impl Bar {
    pub(super) fn new(undo: HeadingUndo, line: String, since: u64) -> Self {
        Self {
            undo,
            line,
            since,
            seen: false,
            idle: 0.0,
            last: None,
            held: false,
        }
    }

    /// Whether the map still holds the heading this undoes.
    fn stands(&mut self, ctx: &egui::Context, cx: &Ctx) -> bool {
        if !cx.editable() {
            return false;
        }
        // An editable map is not enough: a later change may have replaced the heading. The first
        // frames are let through because the map may not hold it yet.
        let applies = self.undo.applies(cx.site);
        self.seen |= applies;
        applies || !self.seen && ctx.cumulative_pass_nr() <= self.since + GRACE_PASSES
    }

    /// Draws the line over `rect`; returns whether it stays for the next frame.
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        cx: &Ctx,
        rect: Rect,
        msgs: &mut Vec<Msg>,
    ) -> bool {
        let ctx = ui.ctx().clone();
        if !self.stands(&ctx, cx) {
            return false;
        }
        let now = ui.input(|i| i.time);
        let dt = self.last.map_or(0.0, |t| (now - t).max(0.0));
        self.last = Some(now);
        let line = format!("{} {}", self.line, say::undo_keys(STAY_S as u32));
        let (whole, button) = look::bar(ui, rect, &line, Some(map2d_edit::undo()));
        let (clicked, focused) = button.map_or((false, false), |b| (b.clicked(), b.has_focus()));
        let ctrl_z =
            !ctx.text_edit_focused() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        if clicked || ctrl_z {
            let undo = self.undo.clone();
            msgs.push(Msg::Sitemap(SitemapMsg::UndoHeading(undo)));
            return false;
        }
        if !self.held {
            self.idle += dt;
        }
        self.held = focused || ctx.pointer_hover_pos().is_some_and(|p| whole.contains(p));
        if self.idle >= STAY_S {
            return false;
        }
        let left = if self.held {
            STAY_S
        } else {
            STAY_S - self.idle
        };
        ctx.request_repaint_after_secs(left as f32);
        true
    }
}

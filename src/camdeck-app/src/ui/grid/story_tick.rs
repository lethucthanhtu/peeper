use std::time::{Duration, Instant};

use eframe::egui;

use crate::state::AppState;
use crate::story::Hub;

pub(crate) fn advance_story(state: &AppState, hub: &mut Hub, ctx: &egui::Context, now: Instant) {
    if hub.follow_settings(state) {
        hub.tick(state, now);
        if let Some(delay) = hub.next_expiry(now) {
            ctx.request_repaint_after(delay.max(Duration::from_millis(1)));
        }
    }
}

use std::time::{Duration, Instant};

use eframe::egui;

use crate::state::AppState;
use crate::story::Hub;

pub(crate) fn advance_story(
    state: &AppState,
    detect: &mut crate::ui::detect_overlay::DetectUi,
    ctx: &egui::Context,
    now: Instant,
) {
    detect.sync_story_tracking(state.settings.detection.story_tracking);
    let pending = detect.expire_pending_story(now);
    let hub = detect.story();
    advance_hub(state, hub, ctx, now, pending);
}

pub(crate) fn shutdown_story(state: &AppState, detect: &mut crate::ui::detect_overlay::DetectUi) {
    advance_story(state, detect, &egui::Context::default(), Instant::now());
    detect.shutdown();
}

pub(crate) fn advance_hub(
    state: &AppState,
    hub: &mut Hub,
    ctx: &egui::Context,
    now: Instant,
    pending: Option<Duration>,
) {
    if hub.follow_settings(state) {
        hub.tick(state, now);
    }
    request_story_wakeup(hub, ctx, now, pending);
}

/// Requests the next retained-story wake-up after either a clock tick or a newly fed frame.
pub(crate) fn request_story_wakeup(
    hub: &Hub,
    ctx: &egui::Context,
    now: Instant,
    pending: Option<Duration>,
) {
    if let Some(delay) = hub.next_expiry(now).into_iter().chain(pending).min() {
        ctx.request_repaint_after(delay.max(Duration::from_millis(1)));
    }
}

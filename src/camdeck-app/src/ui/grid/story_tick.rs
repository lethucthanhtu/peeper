use std::time::Instant;

use crate::state::AppState;
use crate::story::Hub;

pub(crate) fn advance_story(state: &AppState, hub: &mut Hub, now: Instant) {
    if hub.follow_settings(state) {
        hub.tick(state, now);
    }
}

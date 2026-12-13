//! The automatic build starts again when a new camera comes live, never after a Cancel with the
//! same cameras, and never when a camera only drops out and comes back (ADR-0078 S1).

use super::super::ViewState;
use super::{dev, effects, frame, live, starts, state_with};
use crate::sitemap::SitemapMsg;
use crate::state::AppState;

/// Sends what one frame of the view asked for; returns how many builds it started.
fn step(state: &mut AppState, mem: &mut ViewState) -> usize {
    let sent = frame(state, mem);
    let n = starts(&sent);
    for m in sent {
        crate::state::update(state, m);
    }
    n
}

#[test]
fn a_new_live_camera_after_a_cancel_starts_one_build() {
    let mut state = state_with(2);
    let mut mem = ViewState::default();
    live(&mut state, 0);
    assert_eq!(step(&mut state, &mut mem), 1);
    effects(&mut state, SitemapMsg::CancelBuild);
    assert_eq!(step(&mut state, &mut mem), 0, "same cameras after Cancel");
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 1, "a new camera is live");
    effects(&mut state, SitemapMsg::CancelBuild);
    assert_eq!(step(&mut state, &mut mem), 0);
}

#[test]
fn a_camera_that_drops_out_and_returns_does_not_start_a_build() {
    let mut state = state_with(2);
    let mut mem = ViewState::default();
    live(&mut state, 0);
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 1);
    effects(&mut state, SitemapMsg::CancelBuild);
    state.tiles.remove(&dev(1));
    assert_eq!(step(&mut state, &mut mem), 0, "a camera dropped out");
    live(&mut state, 1);
    assert_eq!(step(&mut state, &mut mem), 0, "the same camera is back");
}

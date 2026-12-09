//! UI: snapshot button of one tile.
//!
//! The button sends `Msg::Snapshot(id)`; the reducer picks the folder and wiring saves the
//! file and reports the path or the error as a banner (the toast).

use eframe::egui;

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use camdeck_media::session::StateKind;

use super::icons::{self, Icon};
use super::theme::size;
use crate::i18n;
use crate::state::{AppState, Msg};

/// A snapshot needs a picture: only while the tile is live.
pub fn snapshot_enabled(view: Option<&TileView>) -> bool {
    view.is_some_and(|v| matches!(v.state, StateKind::Live | StateKind::Refreshing))
}

pub fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId) -> Vec<Msg> {
    show_sized(ui, state, id, size::ICON_BUTTON)
}

pub fn show_sized(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> Vec<Msg> {
    show_inner(ui, state, id, side, false)
}

/// Snapshot icon button drawn on top of a dark video tile.
pub fn show_on_dark(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, side: f32) -> Vec<Msg> {
    show_inner(ui, state, id, side, true)
}

fn show_inner(
    ui: &mut egui::Ui,
    state: &AppState,
    id: &DeviceId,
    side: f32,
    on_dark: bool,
) -> Vec<Msg> {
    let enabled = snapshot_enabled(state.tiles.get(id));
    let tip = if enabled {
        i18n::snapshot()
    } else {
        i18n::snapshot_needs_live()
    };
    let resp = if on_dark {
        icons::button_on_dark(ui, Icon::Camera, tip, enabled, false, side)
    } else {
        icons::button_sized(ui, Icon::Camera, tip, enabled, false, side)
    };
    if resp.clicked() {
        vec![Msg::Snapshot(id.clone())]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use camdeck_core::caps::StreamId;

    fn view(state: StateKind) -> TileView {
        TileView {
            state,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Sub,
            retry: None,
        }
    }

    #[test]
    fn snapshot_only_while_live() {
        assert!(!snapshot_enabled(None));
        assert!(snapshot_enabled(Some(&view(StateKind::Live))));
        assert!(snapshot_enabled(Some(&view(StateKind::Refreshing))));
        for s in [
            StateKind::Opening,
            StateKind::Reconnecting,
            StateKind::Paused,
            StateKind::Closed,
        ] {
            assert!(!snapshot_enabled(Some(&view(s))), "{s:?}");
        }
    }

    #[test]
    fn snapshot_show_renders_enabled_when_live_and_disabled_otherwise() {
        use camdeck_config::model::{Config, Layout};
        use camdeck_config::paths::DataDir;

        let home = tempfile::tempdir().expect("tempdir");
        let data_dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut state = AppState::new(&data_dir, &Config::default(), Layout::default());
        let id = DeviceId::lan("cam-1");
        let ctx = egui::Context::default();
        super::super::theme::install(&ctx);

        let click = |pos: egui::Pos2, pressed: bool| egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..egui::RawInput::default()
        };

        // Disabled when tile is missing or not live: clicking emits nothing.
        let mut btn_rect = egui::Rect::NOTHING;
        super::super::theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let scope = ui.scope(|ui| show(ui, &state, &id));
            assert!(scope.inner.is_empty());
            btn_rect = scope.response.rect;
        });
        assert!(btn_rect.width() >= size::ICON_BUTTON);
        assert!(btn_rect.height() >= size::ICON_BUTTON);

        state.tiles.insert(id.clone(), view(StateKind::Opening));
        let pos = btn_rect.center();
        super::super::theme::run_headless(&ctx, click(pos, true), |ui| {
            let _ = show(ui, &state, &id);
        });
        let mut msgs_disabled = Vec::new();
        super::super::theme::run_headless(&ctx, click(pos, false), |ui| {
            msgs_disabled = show(ui, &state, &id);
        });
        assert!(
            msgs_disabled.is_empty(),
            "clicking disabled snapshot button must not emit Msg::Snapshot"
        );

        // Enabled when live: render one frame so the click sense registers, then click.
        state.tiles.insert(id.clone(), view(StateKind::Live));
        super::super::theme::run_headless(&ctx, egui::RawInput::default(), |ui| {
            let _ = show(ui, &state, &id);
        });
        super::super::theme::run_headless(&ctx, click(pos, true), |ui| {
            let _ = show(ui, &state, &id);
        });
        let mut msgs_live = Vec::new();
        super::super::theme::run_headless(&ctx, click(pos, false), |ui| {
            msgs_live = show(ui, &state, &id);
        });
        assert!(matches!(msgs_live.as_slice(), [Msg::Snapshot(d)] if d == &id));
    }
}

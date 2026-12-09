//! What the tile shows when a PTZ command did not work (audit UX-04): a toast with the reason
//! and a Retry button, once per streak, and a badge on the pad that stays until a command works.

use eframe::egui::{self, CornerRadius, Rect, Stroke};

use camdeck_core::ids::DeviceId;

use super::{PILL_CHECK, pad_rect_of, pill_rect, pill_size, speed_row_bottom};
use crate::i18n::{self, Key};
use crate::ptz_failure::notice_text;
use crate::state::{AppState, Msg};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, color, radius, size, space, text};
use crate::ui::toast::{Notice, ToastKind};
use crate::ui::toast_action::ToastAction;

/// Raises the toast when this failure streak was not told yet, and draws the badge while the
/// camera is failing. Pressing the badge asks for a Retry.
pub(super) fn show(ui: &mut egui::Ui, state: &AppState, id: &DeviceId, tile: Rect) -> Vec<Msg> {
    let mut msgs = Vec::new();
    if !state.ptz_failures.is_failing(id) {
        return msgs;
    }
    if let Some(reason) = state.ptz_failures.due(id) {
        Notice::new(
            ToastKind::Warning,
            notice_text(&state.display_name(id), reason),
        )
        .with_action(
            i18n::t(Key::Retry),
            ToastAction::RetryPtz { device: id.clone() },
        )
        .send(ui.ctx());
        msgs.push(Msg::PtzFailureAnnounced(id.clone()));
    }
    if badge(ui, id, tile) {
        msgs.push(Msg::RetryPtz(id.clone()));
    }
    msgs
}

/// The "Not responding" pill above the speed row, right-aligned with the pad. A warning icon
/// goes before the words, so the state is not told by colour alone. `true` when pressed.
fn badge(ui: &mut egui::Ui, id: &DeviceId, tile: Rect) -> bool {
    let painter = ui.painter_at(tile);
    let label = i18n::t(Key::PtzNotResponding);
    let galley = painter.layout_no_wrap(label.to_owned(), theme::font(text::CAPTION), color::TEXT);
    let content = egui::vec2(
        galley.size().x + PILL_CHECK + space::XS,
        galley.size().y.max(PILL_CHECK),
    );
    let bottom = speed_row_bottom(pad_rect_of(tile)) - size::BUTTON_H_SM - space::XS;
    let pill = pill_rect(tile.max.x - space::MD, bottom, pill_size(content));
    let resp = ui
        .interact(
            pill,
            egui::Id::unique(("camdeck.ptz.failing", id)),
            egui::Sense::click(),
        )
        .on_hover_text(i18n::t(Key::PtzNotRespondingHint))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let bg = if resp.hovered() {
        color::BG_ACTIVE
    } else {
        color::SCRIM
    };
    let rr = CornerRadius::same(radius::PILL);
    painter.rect_filled(pill, rr, bg);
    painter.rect_stroke(
        pill,
        rr,
        Stroke::new(
            if resp.has_focus() { 2.0 } else { 1.0 },
            if resp.has_focus() {
                theme::dark().accent
            } else {
                color::WARNING
            },
        ),
        egui::StrokeKind::Inside,
    );
    let icon_at = Rect::from_center_size(
        egui::pos2(pill.min.x + space::MD + PILL_CHECK / 2.0, pill.center().y),
        egui::vec2(PILL_CHECK, PILL_CHECK),
    );
    icons::paint(&painter, icon_at, Icon::Warning, color::WARNING);
    painter.galley(
        egui::pos2(
            icon_at.max.x + space::XS,
            pill.center().y - galley.size().y / 2.0,
        ),
        galley,
        color::TEXT,
    );
    resp.clicked()
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_config::paths::DataDir;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::ptz_failure::PtzFailReason;
    use crate::state::{PtzCmd, update};
    use crate::ui::toast::ToastHost;
    use crate::ui::toast_action::handle;

    fn cam() -> DeviceId {
        DeviceId::new("lan:fake-ptz")
    }

    struct Hs {
        state: AppState,
        host: ToastHost,
        msgs: Vec<Msg>,
    }

    fn state() -> AppState {
        let home = tempfile::tempdir().expect("tempdir");
        let dir = DataDir::resolve(Some(home.path().join("data").into()), home.path());
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            cam(),
            "Porch",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        AppState::new(&dir, &cfg, Layout::default())
    }

    fn badge_label() -> String {
        i18n::t(Key::PtzNotResponding).to_owned()
    }

    fn fail(state: &mut AppState) {
        update(
            state,
            Msg::PtzFailed(cam(), PtzCmd::Stop, PtzFailReason::Unreachable),
        );
    }

    fn harness(state: AppState) -> Harness<'static, Hs> {
        let hs = Hs {
            state,
            host: ToastHost::default(),
            msgs: Vec::new(),
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(400.0, 300.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                |ui, hs: &mut Hs| {
                    let tile = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
                    for msg in show(ui, &hs.state, &cam(), tile) {
                        if let Msg::PtzFailureAnnounced(d) = &msg {
                            update(&mut hs.state, Msg::PtzFailureAnnounced(d.clone()));
                        }
                        hs.msgs.push(msg);
                    }
                    hs.host.show(ui.ctx(), &[]);
                },
                hs,
            );
        h.run();
        h
    }

    #[test]
    fn a_camera_that_works_shows_neither_badge_nor_toast() {
        let h = harness(state());
        assert!(h.query_by_label(&badge_label()).is_none());
        assert!(h.state().host.queue().is_empty());
        assert!(h.state().msgs.is_empty());
    }

    #[test]
    fn a_failing_camera_shows_a_badge_with_icon_and_words_that_asks_for_a_retry() {
        let mut st = state();
        fail(&mut st);
        let mut h = harness(st);
        h.get_by_label(&badge_label()).click();
        h.run();
        assert!(
            h.state()
                .msgs
                .iter()
                .any(|m| matches!(m, Msg::RetryPtz(d) if *d == cam())),
            "{:?}",
            h.state().msgs
        );
    }

    #[test]
    fn the_first_failure_raises_one_warning_toast_with_a_retry_button() {
        let mut st = state();
        fail(&mut st);
        let h = harness(st);
        let toasts: Vec<_> = h.state().host.queue().visible().collect();
        assert_eq!(toasts.len(), 1, "{toasts:?}");
        assert_eq!(toasts[0].kind, ToastKind::Warning);
        assert!(toasts[0].text.contains("Porch"), "{}", toasts[0].text);
        let button = toasts[0].button.as_ref().expect("a Retry button");
        assert_eq!(button.label, i18n::t(Key::Retry));
        assert_eq!(button.action, ToastAction::RetryPtz { device: cam() });
        assert!(
            h.state()
                .msgs
                .iter()
                .any(|m| matches!(m, Msg::PtzFailureAnnounced(d) if *d == cam())),
            "the state is told the toast was shown"
        );
        h.get_by_label(i18n::t(Key::Retry));
    }

    #[test]
    fn a_streak_that_was_told_raises_no_second_toast() {
        let mut st = state();
        fail(&mut st);
        update(&mut st, Msg::PtzFailureAnnounced(cam()));
        fail(&mut st);
        let h = harness(st);
        assert!(h.state().host.queue().is_empty());
        assert!(h.state().msgs.is_empty());
        h.get_by_label(&badge_label());
    }

    #[test]
    fn pressing_the_toast_button_retries_the_failed_command() {
        let msgs = handle(&state(), ToastAction::RetryPtz { device: cam() });
        assert!(matches!(msgs.as_slice(), [Msg::RetryPtz(d)] if *d == cam()));
    }
}

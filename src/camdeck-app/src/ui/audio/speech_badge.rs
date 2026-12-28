//! The speech badge of a tile (ADR-0079): shows whenever the camera's sound is analysed, and says
//! so when the analysis has a problem. Colours come from the theme tokens (`theme::dark()`).

use camdeck_core::ids::DeviceId;
use camdeck_media::path::TileView;
use eframe::egui::{self, Rect};

use crate::i18n::speech_status as words;
use crate::state::{AppState, SpeechStatus};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, radius, space, text};

const HEIGHT: f32 = 22.0;
const ICON: f32 = 14.0;
const PAD: f32 = 6.0;
/// Width kept free at the right for the zoom pill.
const ZOOM_RESERVE: f32 = 64.0;

/// The badge's icon, or `None` when the tile shows none: the camera is not analysed, or the tile's
/// own state already says that it connects or is offline.
fn icon(status: SpeechStatus) -> Option<Icon> {
    match status {
        SpeechStatus::Off
        | SpeechStatus::NotStreaming
        | SpeechStatus::Starting
        | SpeechStatus::Reconnecting => None,
        SpeechStatus::Listening | SpeechStatus::Speech | SpeechStatus::Cooldown => {
            Some(Icon::Speech)
        }
        SpeechStatus::LowQuality
        | SpeechStatus::Degraded
        | SpeechStatus::NoAudio
        | SpeechStatus::UnsupportedCodec => Some(Icon::Warning),
    }
}

/// Draws the badge of camera `id` under the tile's other badges, which end at `bottom`, and
/// returns the top of the next one. On a narrow tile the word moves to the tip.
pub fn speech_badge(
    ui: &mut egui::Ui,
    tile: Rect,
    bottom: f32,
    state: &AppState,
    id: &DeviceId,
    view: Option<&TileView>,
) -> f32 {
    let top = bottom + space::XS;
    let status = state.speech_status(id, view);
    let Some(icon) = icon(status) else {
        return top;
    };
    let p = theme::dark();
    let fg = match icon {
        Icon::Warning => p.warning,
        _ => p.text,
    };
    let painter = ui.painter_at(tile);
    let word = painter.layout_no_wrap(
        words::label(status).to_owned(),
        theme::font(text::CAPTION),
        fg,
    );
    let bare = 2.0 * PAD + ICON;
    let full = bare + space::XS + word.size().x;
    let fits = full <= tile.width() - 2.0 * space::SM - ZOOM_RESERVE;
    let rect = Rect::from_min_size(
        egui::pos2(tile.min.x + space::SM, top),
        egui::vec2(if fits { full } else { bare }, HEIGHT),
    );
    painter.rect_filled(rect, egui::CornerRadius::same(radius::MD), p.scrim_soft);
    let mark = Rect::from_min_size(
        egui::pos2(rect.min.x + PAD, rect.center().y - ICON / 2.0),
        egui::vec2(ICON, ICON),
    );
    icons::paint(&painter, mark, icon, fg);
    if fits {
        let at = egui::pos2(
            mark.max.x + space::XS,
            rect.center().y - word.size().y / 2.0,
        );
        painter.galley(at, word, fg);
    }
    let name = words::titled(status);
    let badge = ui.scope_id().with(("camdeck.tile.speech", id));
    let resp = ui
        .interact(rect, badge, egui::Sense::hover())
        .on_hover_text(format!("{name}. {}", words::detail(status)));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
    rect.max.y + space::XS
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_core::caps::StreamId;
    use camdeck_core::ids::{PresetKey, ProviderId};
    use camdeck_media::session::StateKind;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::i18n;

    /// A tile of an opted-in camera whose last analyzer report is `report`.
    fn tile(session: StateKind, report: SpeechStatus, width: f32) -> Harness<'static, f32> {
        i18n::set_lang(i18n::Lang::En);
        let id = DeviceId::lan("cam-1");
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            id.clone(),
            "Front",
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10",
        ));
        let mut state = AppState::new(&crate::test_home::data_dir(), &cfg, Layout::default());
        state.preview = true;
        let mut audio = state.settings.audio.camera(&id);
        audio.speech = true;
        state.settings.audio.set_camera(&id, audio);
        state.analyzer_status.insert(id.clone(), report);
        let view = TileView {
            state: session,
            path: None,
            decoder: None,
            hint: None,
            stream: StreamId::Main,
            retry: None,
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(480.0, 320.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui_state(
                move |ui, next: &mut f32| {
                    let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 240.0));
                    *next = speech_badge(ui, rect, 40.0, &state, &id, Some(&view));
                },
                0.0,
            );
        h.run();
        h
    }

    #[test]
    fn an_analysed_tile_names_its_status() {
        for (report, name) in [
            (SpeechStatus::Listening, "Speech alerts: Listening"),
            (SpeechStatus::Speech, "Speech alerts: Speech"),
            (SpeechStatus::Cooldown, "Speech alerts: Waiting"),
            (SpeechStatus::NoAudio, "Speech alerts: No sound"),
        ] {
            let h = tile(StateKind::Live, report, 400.0);
            h.get_by_role_and_label(Role::Label, name);
            assert!(*h.state() > 40.0 + HEIGHT, "the next badge goes below");
        }
    }

    #[test]
    fn a_narrow_tile_keeps_the_name_for_a_screen_reader() {
        let h = tile(StateKind::Live, SpeechStatus::Listening, 110.0);
        h.get_by_role_and_label(Role::Label, "Speech alerts: Listening");
    }

    #[test]
    fn a_tile_that_does_not_stream_has_no_badge() {
        for session in [
            StateKind::Opening,
            StateKind::Reconnecting,
            StateKind::Paused,
            StateKind::Closed,
            StateKind::DeviceOffline,
        ] {
            let h = tile(session, SpeechStatus::Listening, 400.0);
            assert_eq!(h.query_all_by_role(Role::Label).count(), 0, "{session:?}");
            assert_eq!(*h.state(), 40.0 + space::XS, "{session:?}");
        }
    }
}

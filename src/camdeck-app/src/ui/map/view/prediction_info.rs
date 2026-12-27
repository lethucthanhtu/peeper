//! The "About prediction" button of the map toolbar and its popover: what the layer shows, why it
//! is off, and the places a person may be that the canvas does not show.

use eframe::egui::{self, Id, Key};

use crate::i18n::map::{predict, predict_view};
use crate::state::AppState;
use crate::story::{PredictionState, site};
use crate::ui::icons::{self, Icon};
use crate::ui::sitemap_view::{ChipKey, prediction_off_canvas};
use crate::ui::theme::{self, radius, space};

const WIDTH: f32 = 300.0;
const MAX_HEIGHT: f32 = 260.0;

/// The prediction of this frame, and the chips the canvas had no room for when it last drew.
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub state: &'a PredictionState,
    pub no_room: &'a [ChipKey],
}

/// The button and, while it is open, its popover. The button opens and closes it. Escape closes
/// only the popover: it is open in egui's memory, so the map's Escape leaves the key alone.
pub(super) fn show(ui: &mut egui::Ui, app: &AppState, shown: Shown<'_>) {
    let say = predict_view::about();
    let button = icons::button(ui, Icon::Info, say, true, false);
    let id = Id::unique(("map2d", "prediction", "about"));
    let was_open = egui::Popup::is_id_open(ui.ctx(), id);
    let toggle = button.clicked().then_some(egui::SetOpenCommand::Toggle);
    egui::Popup::new(id, ui.ctx().clone(), button.rect, ui.layer_id())
        .open_memory(toggle)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(WIDTH)
        .frame(
            theme::popup_frame(theme::palette())
                .corner_radius(radius::POPUP)
                .inner_margin(space::S14)
                .shadow(theme::toast_shadow()),
        )
        .accessible_name(say)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(MAX_HEIGHT)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    body(ui, app, shown);
                });
        });
    let closed = was_open && !egui::Popup::is_id_open(ui.ctx(), id);
    // A click elsewhere keeps the focus where the click put it.
    if closed && (button.clicked() || ui.input(|i| i.key_pressed(Key::Escape))) {
        button.request_focus();
    }
}

fn body(ui: &mut egui::Ui, app: &AppState, shown: Shown<'_>) {
    ui.label(predict_view::panel_body());
    ui.add_space(space::SM);
    match shown.state {
        PredictionState::Off => {
            ui.label(predict::off());
            ui.label(predict_view::counts_continue());
        }
        PredictionState::TrackingOff => {
            ui.label(predict::tracking_off());
        }
        PredictionState::On(model) => {
            let site = app.sitemap.site.as_ref();
            let entries = prediction_off_canvas(model, site, shown.no_room, |camera| {
                site::camera_name(app, camera)
            });
            if entries.is_empty() {
                return;
            }
            ui.label(predict_view::not_drawn());
            for entry in entries {
                ui.label(entry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::{CameraConfig, Config, Layout};
    use camdeck_core::ids::{DeviceId, PresetKey, ProviderId};
    use camdeck_sitemap::{CameraKey, Likelihood, StoryId, StoryState};
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::i18n::{self, Lang};
    use crate::story::{Assessment, Chip, Geometry, Prediction, StoryPrediction, Target};

    const GATE: &str = "synthetic-gate";

    fn app() -> AppState {
        i18n::set_lang(Lang::En);
        let mut cfg = Config::default();
        cfg.camera.push(CameraConfig::new(
            DeviceId::new(GATE),
            "Gate".to_owned(),
            ProviderId::lan(),
            PresetKey::new("generic"),
            "192.0.2.10".to_owned(),
        ));
        AppState::new(&crate::test_home::data_dir(), &cfg, Layout::default())
    }

    /// The popover of `state`, opened by a click on its button.
    fn opened(state: PredictionState) -> Harness<'static> {
        let app = app();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .with_context_setup(|ctx| {
                i18n::install_fonts(ctx);
                theme::install(ctx);
            })
            .build_ui(move |ui| {
                let shown = Shown {
                    state: &state,
                    no_room: &[],
                };
                show(ui, &app, shown);
            });
        harness.run();
        harness.get_by_label(predict_view::about()).click();
        harness.run();
        harness.get_by_label(predict_view::panel_body());
        harness
    }

    fn nowhere(target: Target, band: Option<Likelihood>) -> Chip {
        Chip {
            target,
            band,
            assessment: Assessment::NoWindow,
            geometry: Geometry::None,
        }
    }

    #[test]
    fn the_places_with_no_position_are_listed_one_by_one() {
        let near = CameraKey(GATE.to_owned());
        let chips = vec![
            nowhere(Target::LeftSite, Some(Likelihood::Likely)),
            nowhere(Target::Indoors, Some(Likelihood::Possible)),
            nowhere(Target::StandingStill, None),
            nowhere(Target::BlindSpot { id: 1, near }, None),
        ];
        let from = CameraKey(GATE.to_owned());
        let story = StoryPrediction {
            from,
            id: StoryId::new(1),
            state: StoryState::Overdue,
            chips,
        };
        let harness = opened(PredictionState::On(Prediction {
            paths: Vec::new(),
            stories: vec![story],
        }));
        harness.get_by_label(predict_view::not_drawn());
        for entry in [
            "Likely · Left the site",
            "Possible · Indoors",
            "Standing still",
            "Maybe in the blind spot near Gate",
        ] {
            harness.get_by_label(entry);
        }
    }

    #[test]
    fn with_everything_on_the_map_there_is_no_list() {
        let harness = opened(PredictionState::On(Prediction {
            paths: Vec::new(),
            stories: Vec::new(),
        }));
        assert!(harness.query_by_label(predict_view::not_drawn()).is_none());
    }

    #[test]
    fn it_says_that_story_tracking_is_off() {
        let harness = opened(PredictionState::TrackingOff);
        harness.get_by_label("Tracking story is off");
        assert!(harness.query_by_label(predict::off()).is_none());
    }

    #[test]
    fn it_says_that_prediction_is_off_and_that_the_counts_go_on() {
        let harness = opened(PredictionState::Off);
        harness.get_by_label("Prediction is off");
        harness.get_by_label(predict_view::counts_continue());
    }
}

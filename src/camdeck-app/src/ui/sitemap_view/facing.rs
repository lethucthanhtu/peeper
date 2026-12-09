//! Which way a camera looks, as words and numbers: the "which way does it look?" question card
//! (the camera's picture, the question, Looks right and Skip) and the camera panel's heading field
//! in whole degrees with its compass point beside it. The arrow on the map is in `turn`.

use std::fmt;
use std::time::Instant;

use eframe::egui::{self, RichText};

use camdeck_core::ids::DeviceId;
use camdeck_sitemap::CameraKey;
use camdeck_sitemap::build::{Answer, BuildState, Question};
use camdeck_sitemap::model::OwnerEdit;

use super::bearing::{self, Compass, Draft};
use super::markers::Ctx;
use super::panels::{answer, button, note};
use super::{ViewState, edit, words};
use crate::i18n::{self, Key};
use crate::state::{AppState, Msg};
use crate::ui::side_cards::PreviewCache;
use crate::ui::story_card::text::fill;
use crate::ui::theme::{self, ButtonKind, radius, space};

/// The tallest the camera's picture gets on the card, pixels.
const STILL_MAX_H: f32 = 170.0;

/// The camera's still pictures, kept as textures between frames, and the Peeper camera the
/// question's camera was last found as (looked up once per camera, not every frame).
#[derive(Default)]
pub struct StillCache {
    pictures: PreviewCache,
    device: Option<(CameraKey, Option<DeviceId>)>,
}

impl fmt::Debug for StillCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StillCache")
            .field("pictures", &self.pictures.len())
            .finish()
    }
}

impl StillCache {
    /// The Peeper camera `cam` is, if any.
    fn device_of(&mut self, state: &AppState, cam: &CameraKey) -> Option<DeviceId> {
        if self.device.as_ref().map(|(k, _)| k) != Some(cam) {
            let id = state
                .canonical_cameras()
                .into_iter()
                .find(|id| crate::sitemap::key_of(state, id) == *cam);
            self.device = Some((cam.clone(), id));
        }
        self.device.as_ref().and_then(|(_, id)| id.clone())
    }
}

/// The camera and the guessed heading of the open question, when it asks which way a camera looks.
pub fn open(state: &AppState) -> Option<(&CameraKey, f32)> {
    match state.sitemap.build.state() {
        BuildState::Asking(Question::CameraHeading { cam, guess_deg }) => Some((cam, *guess_deg)),
        _ => None,
    }
}

/// The compass point in words ("north-east").
pub fn compass_word(point: Compass) -> &'static str {
    i18n::t(match point {
        Compass::North => Key::SmCompassN,
        Compass::NorthEast => Key::SmCompassNE,
        Compass::East => Key::SmCompassE,
        Compass::SouthEast => Key::SmCompassSE,
        Compass::South => Key::SmCompassS,
        Compass::SouthWest => Key::SmCompassSW,
        Compass::West => Key::SmCompassW,
        Compass::NorthWest => Key::SmCompassNW,
    })
}

/// A heading the way it is shown: "135° south-east".
pub fn said(deg: f32) -> String {
    format!(
        "{}{} {}",
        bearing::shown_deg(deg),
        words::DEGREES,
        compass_word(Compass::of(deg))
    )
}

/// The "which way does it look?" card: the camera's latest picture, the question, the heading
/// being turned on the map, and Looks right (sends that heading) and Skip.
pub fn card(
    ui: &mut egui::Ui,
    cx: &Ctx,
    mem: &mut ViewState,
    question: &Question,
    (cam, guess): (&CameraKey, f32),
    msgs: &mut Vec<Msg>,
) {
    let p = theme::palette();
    let deg = Draft::sync(&mut mem.heading, cam, guess).deg;
    ui.add_space(space::MD);
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(radius::MD)
        .inner_margin(space::SM)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            still(ui, cx, mem, cam);
            ui.label(words::question(question, |k| cx.name(k)));
            ui.add_space(space::XS);
            ui.label(RichText::new(said(deg)).font(theme::font_semibold(theme::text::BODY)));
            note(ui, i18n::t(Key::SmHeadingArrowHint));
            ui.add_space(space::SM);
            ui.horizontal_wrapped(|ui| {
                if button(ui, ButtonKind::Primary, i18n::t(Key::SmLooksRight)).clicked() {
                    answer(mem, msgs, Answer::Value(deg));
                }
                if button(ui, ButtonKind::Ghost, i18n::t(Key::Skip)).clicked() {
                    answer(mem, msgs, Answer::Skip);
                }
            });
        });
}

/// The latest picture Peeper holds of `cam`, fitted into the card, or a line saying there is none.
fn still(ui: &mut egui::Ui, cx: &Ctx, mem: &mut ViewState, cam: &CameraKey) {
    let frame = mem.stills.device_of(cx.state, cam).and_then(|id| {
        mem.stills
            .pictures
            .get(ui.ctx(), cx.state, &id, Instant::now())
    });
    match frame {
        Some((tex, size)) => {
            let alt = fill(Key::SmHeadingStillAlt, &[("camera", &cx.name(cam))]);
            let fit = (ui.available_width() / size.x)
                .min(STILL_MAX_H / size.y)
                .min(1.0);
            ui.add(egui::Image::new((tex, size * fit)).alt_text(alt));
        }
        None => note(ui, i18n::t(Key::SmHeadingNoStill)),
    }
    ui.add_space(space::XS);
}

/// The heading field of the open camera: whole degrees 0 to 359 and the compass point beside it.
/// Comes back with the heading typed when the field is left (not with Escape) and it changed.
pub fn field(ui: &mut egui::Ui, buf: &mut String, yaw: f32, editable: bool) -> Option<OwnerEdit> {
    let shown = bearing::shown_deg(yaw);
    let name = ui.label(i18n::t(Key::SmHeadingField));
    let mut typed = None;
    ui.horizontal(|ui| {
        let (text, focused) = edit::text_field(ui, name.id, buf, &shown.to_string(), editable);
        typed = text
            .as_deref()
            .and_then(edit::parse_degrees)
            .filter(|d| bearing::shown_deg(*d) != shown);
        let point = match edit::parse_degrees(buf).filter(|_| focused) {
            Some(deg) => Compass::of(deg),
            None => Compass::of(f32::from(shown)),
        };
        ui.label(
            RichText::new(compass_word(point))
                .size(theme::text::BODY_SM)
                .color(theme::palette().text_muted),
        );
    });
    typed.map(OwnerEdit::CameraYaw)
}

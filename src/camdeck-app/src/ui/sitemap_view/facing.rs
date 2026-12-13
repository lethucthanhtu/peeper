//! Which way a camera looks, as words and numbers: the camera panel's heading field in whole
//! degrees with its compass point beside it.

use eframe::egui::{self, RichText};

use camdeck_sitemap::model::OwnerEdit;

use super::bearing::{self, Compass};
use super::edit;
use crate::i18n::{self, Key};
use crate::ui::theme;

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

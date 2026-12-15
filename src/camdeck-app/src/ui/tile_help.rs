//! The "How to fix" button on a tile card (UX-30).
//!
//! Some cards describe a problem the user must fix outside Peeper, and had no way forward. For
//! now only "FFmpeg is missing" is one: its card links to the project documentation, the only
//! help page there is. The link is data on the card ([`ProjectLink`]), so a card never carries
//! a URL of its own; the URL stays in [`crate::links`].

use camdeck_media::session::Hint;

use super::theme::{self, ButtonKind};
use crate::i18n::{self, Key};
use crate::links::{self, ProjectLink};

/// The help page of the card a stream `hint` produces, if it has one.
pub fn link_for(hint: Option<Hint>) -> Option<ProjectLink> {
    matches!(hint, Some(Hint::FfmpegMissing)).then_some(ProjectLink::Documentation)
}

/// Draws the "How to fix" button and opens `link` when it is pressed. It is the primary button
/// of a card that has no other action (`alone`), else a secondary one. Returns whether it was
/// pressed.
pub fn button(ui: &mut eframe::egui::Ui, link: ProjectLink, alone: bool) -> bool {
    let kind = if alone {
        ButtonKind::Primary
    } else {
        ButtonKind::Secondary
    };
    let label = i18n::t(Key::TileHowToFix);
    let b = theme::button_with_palette(theme::dark(), kind, label);
    let pressed = theme::add_kind(ui, kind, b, true).clicked();
    if pressed {
        links::open_project_link(ui.ctx(), link);
    }
    pressed
}

#[cfg(test)]
mod tests {
    use camdeck_core::ids::DeviceId;
    use camdeck_media::path::TileView;
    use camdeck_media::session::StateKind;
    use eframe::egui;

    use super::*;
    use crate::ui::tile::{self, Source, Speaker, TileInput};

    #[test]
    fn only_a_missing_ffmpeg_has_a_help_page() {
        assert_eq!(
            link_for(Some(Hint::FfmpegMissing)),
            Some(ProjectLink::Documentation)
        );
        assert_eq!(link_for(Some(Hint::DeviceOffline)), None);
        assert_eq!(link_for(Some(Hint::EnterPassword)), None);
        assert_eq!(link_for(None), None);
    }

    #[test]
    fn the_help_page_is_an_existing_https_link() {
        let url = ProjectLink::Documentation.url();
        assert!(url.starts_with("https://"), "{url}");
    }

    fn input<'a>(id: &'a DeviceId, view: Option<&'a TileView>) -> TileInput<'a> {
        TileInput {
            id,
            name: "Cam",
            view,
            texture: None,
            crop: camdeck_core::frame::CropRect::FULL,
            caps: None,
            debug: false,
            ptz_probe_failed: false,
            ptz_cloud: None,
            source: Source::Lan,
            selected: false,
            recording: None,
            talking: None,
            privacy_on: false,
            restarting: false,
            siren_on: false,
            speaker: Speaker::Off,
            zoom: crate::ui::zoom::TileZoom::default(),
            sharp: false,
            sharp_chip: None,
            detection_area: None,
            alarm: false,
            focused: false,
            reveal: 0.0,
            header: true,
            sign_in: None,
        }
    }

    fn ffmpeg_view() -> TileView {
        TileView {
            state: StateKind::Closed,
            path: None,
            decoder: None,
            hint: Some(Hint::FfmpegMissing),
            stream: camdeck_core::caps::StreamId::Main,
            retry: None,
        }
    }

    /// One frame of the tile with a pointer event list; returns what the frame produced.
    fn frame(
        ctx: &egui::Context,
        input: &TileInput<'_>,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(340.0, 220.0));
            let mut pw = String::new();
            tile::show(ui, rect, input, &mut pw, false, |_| {});
        });
        out.textures_delta.clear();
        out
    }

    fn button_bounds(out: &egui::FullOutput) -> Option<egui::accesskit::Rect> {
        out.platform_output
            .accesskit_update
            .as_ref()?
            .nodes
            .iter()
            .find(|(_, n)| {
                n.label() == Some(i18n::t(Key::TileHowToFix))
                    && n.role() == egui::accesskit::Role::Button
            })
            .map(|(_, n)| n.bounds().unwrap_or_default())
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        ctx.enable_accesskit();
        ctx
    }

    #[test]
    fn the_ffmpeg_card_offers_a_named_button() {
        let ctx = setup();
        let id = DeviceId::lan("cam-1");
        let v = ffmpeg_view();
        let input = input(&id, Some(&v));
        frame(&ctx, &input, vec![]);
        let out = frame(&ctx, &input, vec![]);
        assert!(button_bounds(&out).is_some(), "a How to fix button");
    }

    #[test]
    fn other_cards_have_no_help_button() {
        let ctx = setup();
        let id = DeviceId::lan("cam-1");
        let mut v = ffmpeg_view();
        v.hint = Some(Hint::DeviceOffline);
        let input = input(&id, Some(&v));
        frame(&ctx, &input, vec![]);
        let out = frame(&ctx, &input, vec![]);
        assert!(button_bounds(&out).is_none());
    }

    #[test]
    fn pressing_the_button_opens_the_documentation() {
        let ctx = setup();
        let id = DeviceId::lan("cam-1");
        let v = ffmpeg_view();
        let input = input(&id, Some(&v));
        frame(&ctx, &input, vec![]);
        let b = button_bounds(&frame(&ctx, &input, vec![])).expect("button");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut opened = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ] {
            let out = frame(&ctx, &input, events);
            opened.extend(out.platform_output.commands.iter().filter_map(|c| match c {
                egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                _ => None,
            }));
        }
        assert_eq!(opened, [ProjectLink::Documentation.url()]);
    }
}

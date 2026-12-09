//! An empty grid slot and the menu that fills it (UX-26, UX-69).
//!
//! The slot reads "Assign camera" to a screen reader and also says which slot it is. Pressing
//! it opens the list of cameras right over the tile, and each row is a named menu item.
//! Double-clicking an empty slot does nothing: there is no picture to take fullscreen.

use eframe::egui;

use camdeck_core::ids::DeviceId;

use super::{grid_nav, menu, tile};
use crate::state::Msg;

/// Draws the empty slot `slot` of `page` in `rect` and returns what the user chose.
///
/// `choices` are the cameras that can go here and `name` gives the label of one; with no
/// choices the slot is a plain empty tile that does not react.
pub fn show(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    id: egui::Id,
    (page, slot): (usize, usize),
    choices: &[DeviceId],
    name: impl Fn(&DeviceId) -> String,
) -> Vec<Msg> {
    let can_assign = !choices.is_empty();
    let resp = tile::empty(ui, rect, id, can_assign);
    grid_nav::name_empty(&resp, slot, can_assign);
    let mut msgs = Vec::new();
    if !can_assign {
        return msgs;
    }
    let popup = egui::Popup::menu(&resp)
        .anchor(rect)
        .align(egui::RectAlign::from_align2(egui::Align2::CENTER_CENTER))
        .align_alternatives(&[]);
    menu::list(popup, ui.ctx(), ("camdeck.tile.assign", slot), |ui| {
        for device in choices {
            if menu::item(ui, &name(device)).clicked() {
                msgs.push(Msg::AssignTile {
                    page,
                    slot,
                    device: Some(device.clone()),
                });
            }
        }
    });
    msgs
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;

    use super::*;
    use crate::i18n;
    use crate::ui::theme;

    const TILE: egui::Rect =
        egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(420.0, 340.0));

    fn cams() -> Vec<DeviceId> {
        vec![DeviceId::lan("a"), DeviceId::lan("b")]
    }

    fn setup() -> egui::Context {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        theme::set_mode(theme::ThemeMode::Dark);
        ctx.enable_accesskit();
        ctx
    }

    fn frame(
        ctx: &egui::Context,
        choices: &[DeviceId],
        events: Vec<egui::Event>,
    ) -> (Vec<Msg>, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..egui::RawInput::default()
        };
        let mut msgs = Vec::new();
        let mut out = ctx.run_ui(input, |ui| {
            let id = ui.scope_id().with(("camdeck.tile", 2usize));
            msgs = show(ui, TILE, id, (1, 2), choices, |d| {
                format!("Camera {}", d.as_str())
            });
        });
        out.textures_delta.clear();
        (msgs, out)
    }

    fn node(out: &egui::FullOutput, label: &str, role: Role) -> Option<egui::accesskit::Node> {
        out.platform_output
            .accesskit_update
            .as_ref()?
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == role)
            .map(|(_, n)| n.clone())
    }

    fn centre(n: &egui::accesskit::Node) -> egui::Pos2 {
        let b = n.bounds().unwrap_or_default();
        egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
    }

    fn press(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Frames of one click: move onto `at`, press, release.
    fn click(ctx: &egui::Context, choices: &[DeviceId], at: egui::Pos2) -> Vec<Msg> {
        let mut msgs = frame(ctx, choices, vec![egui::Event::PointerMoved(at)]).0;
        msgs.extend(frame(ctx, choices, vec![press(at, true)]).0);
        msgs.extend(frame(ctx, choices, vec![press(at, false)]).0);
        msgs
    }

    #[test]
    fn the_slot_is_an_assign_button_that_says_which_slot_it_is() {
        let ctx = setup();
        frame(&ctx, &cams(), vec![]);
        let out = frame(&ctx, &cams(), vec![]).1;
        let slot = node(&out, i18n::assign_camera(), Role::Button).expect("Assign camera button");
        assert_eq!(
            slot.description(),
            Some(i18n::grid_slot_empty_n(2).as_str())
        );
    }

    #[test]
    fn a_slot_with_no_cameras_is_named_as_empty_and_cannot_be_pressed() {
        let ctx = setup();
        frame(&ctx, &[], vec![]);
        let out = frame(&ctx, &[], vec![]).1;
        assert!(node(&out, &i18n::grid_slot_empty_n(2), Role::Label).is_some());
        assert!(node(&out, i18n::assign_camera(), Role::Button).is_none());
        let at = TILE.center();
        assert!(click(&ctx, &[], at).is_empty());
    }

    #[test]
    fn the_menu_opens_inside_the_tile_with_a_named_item_per_camera() {
        let ctx = setup();
        frame(&ctx, &cams(), vec![]);
        let at = TILE.center();
        click(&ctx, &cams(), at);
        frame(&ctx, &cams(), vec![]);
        let out = frame(&ctx, &cams(), vec![]).1;
        for label in ["Camera lan:a", "Camera lan:b"] {
            let item = node(&out, label, Role::MenuItem).expect("a menu item per camera");
            let b = item.bounds().expect("bounds");
            assert!(
                b.x0 >= f64::from(TILE.min.x)
                    && b.x1 <= f64::from(TILE.max.x)
                    && b.y0 >= f64::from(TILE.min.y)
                    && b.y1 <= f64::from(TILE.max.y),
                "{label} sits inside the tile: {b:?}"
            );
        }
    }

    #[test]
    fn choosing_a_camera_assigns_it_to_this_slot() {
        let ctx = setup();
        frame(&ctx, &cams(), vec![]);
        click(&ctx, &cams(), TILE.center());
        frame(&ctx, &cams(), vec![]);
        let out = frame(&ctx, &cams(), vec![]).1;
        let at = centre(&node(&out, "Camera lan:b", Role::MenuItem).expect("menu item"));
        let msgs = click(&ctx, &cams(), at);
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::AssignTile { page: 1, slot: 2, device: Some(d) }] if *d == DeviceId::lan("b")
            ),
            "{msgs:?}"
        );
    }

    #[test]
    fn double_clicking_an_empty_slot_does_not_go_fullscreen() {
        let ctx = setup();
        frame(&ctx, &cams(), vec![]);
        let at = TILE.center();
        let mut msgs = Vec::new();
        for _ in 0..2 {
            msgs.extend(frame(&ctx, &cams(), vec![egui::Event::PointerMoved(at)]).0);
            msgs.extend(frame(&ctx, &cams(), vec![press(at, true)]).0);
            msgs.extend(frame(&ctx, &cams(), vec![press(at, false)]).0);
        }
        assert!(
            !msgs.iter().any(|m| matches!(m, Msg::ToggleFullscreen(_))),
            "{msgs:?}"
        );
    }
}

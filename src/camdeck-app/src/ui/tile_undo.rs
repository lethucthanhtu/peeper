//! Removing a camera from a tile, with an "Undo" toast (UX-21, owner D14).
//!
//! No confirm dialog: removing a tile only empties the slot and the camera stays in the list,
//! so the cost of a slip is one click. [`remove`] returns the message that empties the slot and,
//! in the same call, raises a "Camera removed" toast whose "Undo" button puts the camera back
//! (see [`super::toast_action::ToastAction::RestoreTile`]).

use camdeck_core::ids::DeviceId;
use eframe::egui;

use super::toast::{Notice, ToastKind};
use super::toast_action::ToastAction;
use crate::i18n;
use crate::state::Msg;

/// The toast shown after a removal: the message plus an "Undo" button for `device` on `slot`.
pub fn notice(page: usize, slot: usize, device: &DeviceId) -> Notice {
    Notice::new(ToastKind::Info, i18n::grid_camera_removed()).with_action(
        i18n::grid_undo(),
        ToastAction::RestoreTile {
            page,
            slot,
            device: device.clone(),
        },
    )
}

/// Empties `slot` on `page` and offers to undo it. Call it where the user chose to remove the
/// camera `device`; push the returned message like any other.
pub fn remove(ctx: &egui::Context, page: usize, slot: usize, device: &DeviceId) -> Msg {
    notice(page, slot, device).send(ctx);
    Msg::AssignTile {
        page,
        slot,
        device: None,
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui::accesskit::Role;

    use super::*;
    use crate::ui::theme;
    use crate::ui::toast::{ToastEvents, ToastHost, ToastQueue};

    fn cam() -> DeviceId {
        DeviceId::lan("cam-7")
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
        host: &mut ToastHost,
        time: f64,
        events: Vec<egui::Event>,
    ) -> (ToastEvents, egui::FullOutput) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            time: Some(time),
            events,
            ..egui::RawInput::default()
        };
        let mut got = ToastEvents::default();
        let mut out = ctx.run_ui(input, |ui| got = host.show(ui.ctx(), &[]));
        out.textures_delta.clear();
        (got, out)
    }

    fn named(out: &egui::FullOutput, label: &str, role: Role) -> Option<egui::accesskit::Rect> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == role)
            .map(|(_, n)| n.bounds().unwrap_or_default())
    }

    #[test]
    fn removing_empties_the_slot() {
        let ctx = setup();
        let msg = remove(&ctx, 2, 5, &cam());
        assert!(matches!(
            msg,
            Msg::AssignTile {
                page: 2,
                slot: 5,
                device: None
            }
        ));
    }

    #[test]
    fn the_notice_carries_an_undo_for_the_same_tile() {
        let mut q = ToastQueue::default();
        q.push_notice(notice(1, 3, &cam()));
        let toast = q.visible().next().expect("one toast");
        assert_eq!(toast.text, i18n::grid_camera_removed());
        let b = toast.button.clone().expect("an Undo button");
        assert_eq!(b.label, i18n::grid_undo());
        let msgs = crate::ui::toast_action::handle(
            &crate::ui::toast_action::tests::empty_state(),
            b.action,
        );
        assert!(matches!(
            msgs.as_slice(),
            [Msg::AssignTile { page: 1, slot: 3, device: Some(d) }] if *d == cam()
        ));
    }

    #[test]
    fn removing_shows_a_toast_and_pressing_undo_assigns_the_camera_back() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let _ = remove(&ctx, 1, 3, &cam());
        frame(&ctx, &mut host, 0.0, vec![]);
        let out = frame(&ctx, &mut host, 0.0, vec![]).1;
        assert!(
            named(&out, i18n::grid_undo(), Role::Button).is_some(),
            "the toast has an Undo button"
        );
        let b = named(&out, i18n::grid_undo(), Role::Button).expect("button");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let state = crate::ui::toast_action::tests::empty_state();
        let mut msgs = Vec::new();
        for (n, events) in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ]
        .into_iter()
        .enumerate()
        {
            for action in frame(&ctx, &mut host, 0.1 * (n + 1) as f64, events)
                .0
                .actions
            {
                msgs.extend(crate::ui::toast_action::handle(&state, action));
            }
        }
        assert!(
            matches!(
                msgs.as_slice(),
                [Msg::AssignTile { page: 1, slot: 3, device: Some(d) }] if *d == cam()
            ),
            "{msgs:?}"
        );
    }
}

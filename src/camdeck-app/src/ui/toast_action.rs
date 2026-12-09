//! Buttons on in-app toasts ("Undo", "Retry", "Open folder").
//!
//! A toast carries at most one [`ToastAction`]: plain data, no closure, so toasts stay `Clone`
//! and `Eq` and nothing borrows application state. When the user presses the button,
//! [`super::toast::ToastHost::show`] hands the action back as an event and [`handle`] turns it
//! into messages. Each variant is owned by the module that raised it; that module keeps its own
//! handler and adds one arm here.
//!
//! Send one with [`super::toast::Notice`]:
//! `Notice::new(kind, text).with_action(label, ToastAction::...).send(ctx)`.

use camdeck_core::ids::DeviceId;

use crate::state::{AppState, Msg};

/// What a toast button does once pressed. Variants hold plain data only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// Puts a camera back on the tile it was just removed from (UX-21, lane 1).
    RestoreTile {
        page: usize,
        slot: usize,
        device: DeviceId,
    },
}

/// Turns a pressed toast button into the messages that carry it out. `state` is read so an
/// action that came too late does nothing: Undo never pushes out a camera that was put on the
/// tile after the removal.
pub fn handle(state: &AppState, action: ToastAction) -> Vec<Msg> {
    match action {
        ToastAction::RestoreTile { page, slot, device } => {
            let taken = state
                .layout
                .pages
                .get(page)
                .and_then(|p| p.get(slot))
                .is_some_and(Option::is_some);
            if taken {
                return Vec::new();
            }
            vec![Msg::AssignTile {
                page,
                slot,
                device: Some(device),
            }]
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use eframe::egui;

    use super::*;
    use crate::ui::theme;
    use crate::ui::toast::{Notice, ToastEvents, ToastHost, ToastKind, ToastQueue};

    /// A state with an empty grid; the tiles in `restore` are free.
    pub(crate) fn empty_state() -> AppState {
        let dir = camdeck_config::paths::DataDir::resolve(
            Some("E:\\unused".into()),
            std::path::Path::new("E:\\unused"),
        );
        AppState::new(
            &dir,
            &camdeck_config::model::Config::default(),
            Default::default(),
        )
    }

    fn restore() -> ToastAction {
        ToastAction::RestoreTile {
            page: 1,
            slot: 2,
            device: DeviceId::lan("cam-1"),
        }
    }

    #[test]
    fn restoring_a_tile_assigns_the_camera_back_to_its_slot() {
        let msgs = handle(&empty_state(), restore());
        assert!(matches!(
            msgs.as_slice(),
            [Msg::AssignTile { page: 1, slot: 2, device: Some(d) }] if *d == DeviceId::lan("cam-1")
        ));
    }

    #[test]
    fn undo_leaves_a_tile_alone_once_another_camera_sits_there() {
        let mut st = empty_state();
        st.layout.pages = vec![
            vec![None; 4],
            vec![None, None, Some(DeviceId::lan("cam-2")), None],
        ];
        assert!(handle(&st, restore()).is_empty());
    }

    #[test]
    fn a_toast_with_a_button_stays_longer_than_a_plain_one() {
        let mut q = ToastQueue::default();
        q.push(ToastKind::Success, "plain");
        q.push_notice(Notice::new(ToastKind::Success, "undo me").with_action("Undo", restore()));
        let gone = q.tick(Duration::from_secs(6), &[]);
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].text, "plain");
        let gone = q.tick(Duration::from_secs(4), &[]);
        assert_eq!(gone.len(), 1, "the button toast runs out after ten seconds");
    }

    #[test]
    fn a_repeated_message_takes_the_newest_button() {
        let mut q = ToastQueue::default();
        q.push_notice(Notice::new(ToastKind::Info, "Removed").with_action("Undo", restore()));
        let newer = ToastAction::RestoreTile {
            page: 0,
            slot: 0,
            device: DeviceId::lan("cam-2"),
        };
        q.push_notice(Notice::new(ToastKind::Info, "Removed").with_action("Undo", newer.clone()));
        let shown: Vec<_> = q.visible().collect();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].button.as_ref().map(|b| &b.action), Some(&newer));
    }

    // ---- egui side ----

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

    fn button_named(out: &egui::FullOutput, label: &str) -> Option<egui::accesskit::Rect> {
        let update = out.platform_output.accesskit_update.as_ref()?;
        update
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label) && n.role() == egui::accesskit::Role::Button)
            .map(|(_, n)| n.bounds().unwrap_or_default())
    }

    fn key(key: egui::Key, pressed: bool) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Shows an "Undo" toast and lets egui finish its sizing pass.
    fn undo_toast(ctx: &egui::Context, host: &mut ToastHost) -> egui::FullOutput {
        Notice::new(ToastKind::Success, "Camera removed")
            .with_action("Undo", restore())
            .send(ctx);
        frame(ctx, host, 0.0, vec![]);
        frame(ctx, host, 0.0, vec![]).1
    }

    #[test]
    fn the_button_is_named_by_its_caption_and_at_least_32_px_tall() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let out = undo_toast(&ctx, &mut host);
        let b = button_named(&out, "Undo").expect("an Undo button in the accessibility tree");
        assert!(b.y1 - b.y0 >= 32.0, "height {}", b.y1 - b.y0);
    }

    #[test]
    fn clicking_the_button_reports_its_action_and_closes_the_toast() {
        let ctx = setup();
        let mut host = ToastHost::default();
        let out = undo_toast(&ctx, &mut host);
        let b = button_named(&out, "Undo").expect("button");
        let at = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut actions = Vec::new();
        for (n, events) in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ]
        .into_iter()
        .enumerate()
        {
            actions.extend(
                frame(&ctx, &mut host, 0.1 * (n + 1) as f64, events)
                    .0
                    .actions,
            );
        }
        assert_eq!(actions, [restore()]);
        assert!(
            host.queue().is_empty(),
            "pressing the button closes the toast"
        );
    }

    #[test]
    fn tab_reaches_the_button_and_enter_presses_it() {
        let ctx = setup();
        let mut host = ToastHost::default();
        undo_toast(&ctx, &mut host);
        let mut actions = Vec::new();
        for (n, events) in [
            vec![key(egui::Key::Tab, true), key(egui::Key::Tab, false)],
            vec![key(egui::Key::Enter, true), key(egui::Key::Enter, false)],
            vec![],
        ]
        .into_iter()
        .enumerate()
        {
            actions.extend(
                frame(&ctx, &mut host, 0.1 * (n + 1) as f64, events)
                    .0
                    .actions,
            );
        }
        assert_eq!(actions, [restore()]);
    }
}

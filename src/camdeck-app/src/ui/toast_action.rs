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

use std::path::PathBuf;

use camdeck_core::ids::DeviceId;

use super::toast::{ToastButton, ToastKind};
use crate::saved_folder::SavedPaths;
use crate::state::{AppState, BannerKind, Msg};

/// `true` for an info banner that asks the user to act: "update available" and "update ready to
/// install" for the release the updater holds. They must not go away on a timer.
pub(super) fn banner_stays(state: &AppState, text: &str) -> bool {
    use crate::i18n;
    use crate::state::UpdateStatus;
    let release = match &state.update {
        UpdateStatus::Available(r)
        | UpdateStatus::Downloading { release: r, .. }
        | UpdateStatus::Ready(r, _) => r,
        _ => return false,
    };
    let version = release.version.to_string();
    text == i18n::update_banner(&version) || text == i18n::update_ready(&version)
}

/// The toast kind that shows a state banner of `kind`.
pub(super) fn toast_kind(kind: BannerKind) -> ToastKind {
    match kind {
        BannerKind::Info => ToastKind::Info,
        BannerKind::Success => ToastKind::Success,
        BannerKind::Warning => ToastKind::Warning,
        BannerKind::Error => ToastKind::Error,
    }
}

/// What a toast button does once pressed. Variants hold plain data only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastAction {
    /// Puts a camera back on the tile it was just removed from (UX-21, lane 1).
    RestoreTile {
        page: usize,
        slot: usize,
        device: DeviceId,
    },
    /// Sends the last PTZ command that failed on a camera again (UX-04, `ui::ptz`).
    RetryPtz { device: DeviceId },
    /// Shows the folder of a file that was just saved (UX-45, lane 2). `path` is the file.
    OpenFolder { path: PathBuf },
    /// Keeps the preset just deleted: its delete is held until this toast goes (UX-05,
    /// `crate::preset_undo`).
    UndoDeletePreset { device: DeviceId },
}

/// The **Open folder** button of a "saved" banner (snapshot, alarm picture, recording), or `None`
/// for a banner with no saved file behind it.
pub fn open_folder_button(saved: &SavedPaths, text: &str) -> Option<ToastButton> {
    Some(ToastButton {
        label: crate::i18n::clip_open_folder().to_owned(),
        action: ToastAction::OpenFolder {
            path: saved.path_of(text)?.to_path_buf(),
        },
    })
}

/// What happens when a toast goes away with its button not pressed. Only a held preset delete
/// waits on its toast: the camera gets the delete once Undo is no longer offered.
pub fn lapse(action: ToastAction) -> Vec<Msg> {
    match action {
        ToastAction::UndoDeletePreset { device } => vec![Msg::CommitPresetDelete(device)],
        ToastAction::RestoreTile { .. }
        | ToastAction::RetryPtz { .. }
        | ToastAction::OpenFolder { .. } => Vec::new(),
    }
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
        ToastAction::RetryPtz { device } => vec![Msg::RetryPtz(device)],
        ToastAction::OpenFolder { path } => vec![Msg::OpenFolderOf(path)],
        ToastAction::UndoDeletePreset { device } => vec![Msg::UndoDeletePreset(device)],
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use eframe::egui;

    use super::*;
    use crate::ui::theme;
    use crate::ui::toast::{Notice, ToastEvents, ToastHost, ToastQueue};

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
    fn undo_delete_preset_asks_to_put_the_preset_back() {
        let msgs = handle(
            &empty_state(),
            ToastAction::UndoDeletePreset {
                device: DeviceId::lan("cam-1"),
            },
        );
        assert!(
            matches!(msgs.as_slice(), [Msg::UndoDeletePreset(d)] if *d == DeviceId::lan("cam-1"))
        );
    }

    #[test]
    fn an_undo_delete_toast_that_lapses_sends_the_held_delete() {
        let msgs = lapse(ToastAction::UndoDeletePreset {
            device: DeviceId::lan("cam-1"),
        });
        assert!(
            matches!(msgs.as_slice(), [Msg::CommitPresetDelete(d)] if *d == DeviceId::lan("cam-1"))
        );
        assert!(lapse(restore()).is_empty());
        assert!(
            lapse(ToastAction::RetryPtz {
                device: DeviceId::lan("cam-1")
            })
            .is_empty()
        );
    }

    #[test]
    fn open_folder_asks_for_the_folder_of_the_saved_file() {
        let path = PathBuf::from(r"E:\Videos\cam.mp4");
        let msgs = handle(
            &empty_state(),
            ToastAction::OpenFolder { path: path.clone() },
        );
        assert!(matches!(msgs.as_slice(), [Msg::OpenFolderOf(p)] if *p == path));
    }

    #[test]
    fn a_saved_banner_gets_open_folder_and_any_other_banner_gets_none() {
        let mut saved = SavedPaths::default();
        let path = PathBuf::from(r"E:\Videos\cam.mp4");
        saved.remember("Recording saved".to_owned(), path.clone());
        let button = open_folder_button(&saved, "Recording saved").expect("a button");
        assert_eq!(button.label, crate::i18n::clip_open_folder());
        assert_eq!(button.action, ToastAction::OpenFolder { path });
        assert_eq!(open_folder_button(&saved, "Camera offline"), None);
    }

    #[test]
    fn a_saved_banner_toast_carries_its_open_folder_button() {
        let mut saved = SavedPaths::default();
        saved.remember("Snapshot saved".to_owned(), PathBuf::from(r"E:\s\a.jpg"));
        let mut q = ToastQueue::default();
        q.sync_banners_with(
            &[
                (ToastKind::Success, "Snapshot saved", false),
                (ToastKind::Info, "Hello", false),
            ],
            &|text| open_folder_button(&saved, text),
        );
        let buttons: Vec<_> = q.visible().map(|t| t.button.is_some()).collect();
        assert_eq!(buttons, [false, true], "newest first: only the saved one");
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
        let mut lapsed = Vec::new();
        for (n, events) in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true)],
            vec![press(false)],
        ]
        .into_iter()
        .enumerate()
        {
            let (got, _) = frame(&ctx, &mut host, 0.1 * (n + 1) as f64, events);
            actions.extend(got.actions);
            lapsed.extend(got.lapsed);
        }
        assert_eq!(actions, [restore()]);
        assert!(lapsed.is_empty(), "a pressed button did not lapse");
        assert!(
            host.queue().is_empty(),
            "pressing the button closes the toast"
        );
    }

    #[test]
    fn a_button_toast_that_runs_out_reports_its_button_as_lapsed_once() {
        let ctx = setup();
        let mut host = ToastHost::default();
        undo_toast(&ctx, &mut host);
        let mut lapsed = Vec::new();
        for n in 1..=12 {
            let (events, _) = frame(&ctx, &mut host, f64::from(n), vec![]);
            assert!(events.actions.is_empty());
            lapsed.extend(events.lapsed);
        }
        assert_eq!(lapsed, [restore()]);
        assert!(host.queue().is_empty());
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

    #[test]
    fn banner_kinds_map_to_toast_kinds() {
        assert_eq!(toast_kind(BannerKind::Info), ToastKind::Info);
        assert_eq!(toast_kind(BannerKind::Success), ToastKind::Success);
        assert_eq!(toast_kind(BannerKind::Warning), ToastKind::Warning);
        assert_eq!(toast_kind(BannerKind::Error), ToastKind::Error);
    }
}

//! The context menu of a camera row in the list (right click, or Shift+F10 on a focused row) and
//! the small strip under the search box that finishes its Rename and Remove actions.
//!
//! The menu offers Rename, Edit and Remove for cameras added by hand (LAN), and the area or
//! group choice for every camera. Rename and Remove first ask in the strip: Rename for the new
//! name, Remove for a confirmation. Only then is a message sent, and it is one the app already
//! knows: `RenameCamera` or `RemoveCamera`.

use camdeck_core::ids::DeviceId;
use eframe::egui::{self, RichText};

use super::confirm;
use super::icons::Icon;
use super::menu;
use super::theme::{self, ButtonKind, radius, space, text};
use crate::i18n::{self, Key};
use crate::state::{AppState, CameraView, Msg};

/// Longest camera name a rename keeps, in characters.
const NAME_MAX_CHARS: usize = 64;

/// What the user chose in a row's menu and has not finished yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// Typing a new name for the camera.
    Rename {
        /// The camera being renamed.
        id: DeviceId,
        /// The name as typed so far.
        text: String,
        /// The name field takes the keyboard focus on its first frame.
        focus: bool,
    },
    /// Waiting for the user to confirm removing the camera.
    Remove {
        /// The camera that would be removed.
        id: DeviceId,
        /// The Cancel button takes the keyboard focus on its first frame (the safe choice).
        focus: bool,
    },
}

impl RowAction {
    fn camera(&self) -> &DeviceId {
        match self {
            Self::Rename { id, .. } | Self::Remove { id, .. } => id,
        }
    }
}

/// Attaches the context menu to `row`, the response of `cam`'s list row or card. Rename and
/// Remove only set `action`; the strip carries them out. Returns the messages the other items
/// send at once.
pub fn attach(
    ui: &egui::Ui,
    state: &AppState,
    row: &egui::Response,
    cam: &CameraView,
    action: &mut Option<RowAction>,
) -> Vec<Msg> {
    let ctx = ui.ctx();
    let mut msgs = Vec::new();
    let menu_id = egui::Popup::default_response_id(row);
    // egui has no "context menu" key, so Shift+F10 is the keyboard way in.
    let keyboard_menu =
        row.has_focus() && ui.input(|i| i.modifiers.shift && i.key_pressed(egui::Key::F10));
    if keyboard_menu {
        egui::Popup::open_id(ctx, menu_id);
    }
    let mut popup = egui::Popup::context_menu(row);
    if egui::Popup::position_of_id(ctx, menu_id).is_none() {
        popup = popup.anchor(row.rect);
    }
    menu::list(popup, ctx, ("camdeck.list.row", &cam.id), |ui| {
        if cam.provider.is_lan() {
            camera_items(ui, cam, action, &mut msgs);
            menu::separator(ui);
        }
        place_items(ui, state, cam, &mut msgs);
    });
    msgs
}

/// Rename, Edit and Remove: the actions on the camera itself.
fn camera_items(
    ui: &mut egui::Ui,
    cam: &CameraView,
    action: &mut Option<RowAction>,
    msgs: &mut Vec<Msg>,
) {
    if menu::action(ui, Icon::Edit, i18n::t(Key::ShellRowRename)).clicked() {
        *action = Some(RowAction::Rename {
            id: cam.id.clone(),
            text: cam.name.clone(),
            focus: true,
        });
    }
    if menu::action(ui, Icon::Edit, i18n::t(Key::ShellRowEdit)).clicked() {
        // The add-camera dialog is where a camera's address and login are edited.
        msgs.push(Msg::OpenAddCamera);
    }
    if menu::action(ui, Icon::Trash, i18n::t(Key::ShellRowRemove)).clicked() {
        *action = Some(RowAction::Remove {
            id: cam.id.clone(),
            focus: true,
        });
    }
}

/// Where the camera is filed: "Move to area" when areas exist, else the legacy group dialog.
fn place_items(ui: &mut egui::Ui, state: &AppState, cam: &CameraView, msgs: &mut Vec<Msg>) {
    if state.areas().is_empty() {
        if menu::action(ui, Icon::Edit, i18n::t(Key::ListSetGroup)).clicked() {
            msgs.push(Msg::OpenCameraGroup(cam.id.clone()));
        }
        return;
    }
    let current_area = state.area_of(&cam.id).map(|a| a.id.as_str());
    menu::inset(ui, |ui| menu::heading(ui, i18n::t(Key::ListMoveToArea)));
    for area in state.areas() {
        let in_this = current_area == Some(area.id.as_str());
        if menu::choice_action(ui, Icon::Areas, &area.name, in_this).clicked() && !in_this {
            msgs.push(Msg::AssignCameraToArea {
                camera: cam.id.clone(),
                area_id: Some(area.id.clone()),
            });
        }
    }
    if current_area.is_some() {
        menu::separator(ui);
        if menu::action(ui, Icon::Close, i18n::t(Key::ListRemoveFromArea)).clicked() {
            msgs.push(Msg::AssignCameraToArea {
                camera: cam.id.clone(),
                area_id: None,
            });
        }
    }
}

/// The strip for a pending Rename or Remove, drawn under the search box. Nothing is drawn when
/// there is no pending action. Returns the message once the user confirms.
pub fn strip(ui: &mut egui::Ui, state: &AppState, action: &mut Option<RowAction>) -> Vec<Msg> {
    let mut msgs = Vec::new();
    let Some(current) = action.as_mut() else {
        return msgs;
    };
    // The camera went away while the strip was open (removed elsewhere): nothing to ask about.
    let Some(cam) = state.camera(current.camera()) else {
        *action = None;
        return msgs;
    };
    let name = state.display_name(&cam.id);
    let p = theme::palette();
    let done = egui::Frame::new()
        .fill(p.bg_hover)
        .corner_radius(egui::CornerRadius::same(radius::CONTROL))
        .inner_margin(egui::Margin::same(space::SM as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match current {
                RowAction::Rename { text, focus, .. } => {
                    rename_strip(ui, cam, &name, text, focus, &mut msgs)
                }
                RowAction::Remove { focus, .. } => remove_strip(ui, cam, &name, focus, &mut msgs),
            }
        })
        .inner;
    if done {
        *action = None;
    }
    ui.add_space(space::SM);
    msgs
}

/// The rename field with Save and Cancel. Returns whether the strip is finished.
fn rename_strip(
    ui: &mut egui::Ui,
    cam: &CameraView,
    name: &str,
    text: &mut String,
    focus: &mut bool,
    msgs: &mut Vec<Msg>,
) -> bool {
    let p = theme::palette();
    let label = i18n::shell_rename_label(name);
    ui.label(
        RichText::new(&label)
            .font(theme::font(text::CAPTION))
            .color(p.text_muted),
    );
    let edit = ui.add(
        egui::TextEdit::singleline(text)
            .id(egui::Id::NULL.with("camdeck.list.rename"))
            .font(theme::font(text::BODY))
            .desired_width(f32::INFINITY),
    );
    ui.ctx().accesskit_node_builder(edit.id, |node| {
        node.set_label(label.as_str());
    });
    if std::mem::take(focus) {
        edit.request_focus();
    }
    let (enter, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    let mut done = edit.lost_focus() && esc;
    let mut save = edit.lost_focus() && enter;
    ui.horizontal(|ui| {
        save |= ui
            .add(theme::button(ButtonKind::Primary, i18n::t(Key::Save)))
            .clicked();
        done |= ui
            .add(theme::button(ButtonKind::Secondary, i18n::cancel()))
            .clicked();
    });
    if save {
        msgs.extend(rename_msg(cam, text));
        done = true;
    }
    done
}

/// The shared inline question (Cancel first, Esc cancels). Returns whether the strip is finished.
fn remove_strip(
    ui: &mut egui::Ui,
    cam: &CameraView,
    name: &str,
    focus: &mut bool,
    msgs: &mut Vec<Msg>,
) -> bool {
    let question = i18n::shell_remove_ask(name);
    let answer = confirm::confirm(
        ui,
        focus,
        &question,
        i18n::t(Key::ShellRemoveConfirm),
        |_| {},
    );
    if answer == Some(true) {
        msgs.push(Msg::RemoveCamera(cam.id.clone()));
    }
    answer.is_some()
}

/// The message that renames `cam` to `typed`, or `None` when the name is blank or unchanged.
fn rename_msg(cam: &CameraView, typed: &str) -> Option<Msg> {
    let name: String = typed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(NAME_MAX_CHARS)
        .collect();
    if name.is_empty() || name == cam.name {
        return None;
    }
    Some(Msg::RenameCamera {
        device: cam.id.clone(),
        name,
    })
}

#[cfg(test)]
mod tests {
    use camdeck_config::model::CameraConfig;
    use camdeck_core::ids::PresetKey;
    use camdeck_core::ids::ProviderId;

    use super::*;
    use crate::ui::shell::tests::state_with;

    fn lan_cam() -> (DeviceId, CameraView) {
        let id = DeviceId::lan("cam-1");
        let st = state_with(&[(&id, "Front door")], false);
        let cam = st.camera(&id).expect("the camera").clone();
        (id, cam)
    }

    fn cloud_cam() -> CameraView {
        CameraConfig::new(
            DeviceId::bridge("b", "cam-9"),
            "Cloud cam",
            ProviderId::bridge("b"),
            PresetKey::new("generic"),
            "",
        )
        .into()
    }

    // -----------------------------------------------------------------------------------------
    // Pure parts
    // -----------------------------------------------------------------------------------------

    #[test]
    fn a_new_name_sends_rename_camera_for_that_camera() {
        let (id, cam) = lan_cam();
        match rename_msg(&cam, "  Back   yard ") {
            Some(Msg::RenameCamera { device, name }) => {
                assert_eq!(name, "Back yard");
                assert_eq!(device, id);
            }
            _ => panic!("expected RenameCamera"),
        }
    }

    #[test]
    fn a_blank_or_unchanged_name_sends_nothing() {
        let (_, cam) = lan_cam();
        assert!(rename_msg(&cam, "").is_none());
        assert!(rename_msg(&cam, "   ").is_none());
        assert!(rename_msg(&cam, "Front door").is_none());
    }

    #[test]
    fn a_very_long_name_is_cut() {
        let (_, cam) = lan_cam();
        let long = "x".repeat(200);
        match rename_msg(&cam, &long) {
            Some(Msg::RenameCamera { name, .. }) => {
                assert_eq!(name.chars().count(), NAME_MAX_CHARS);
            }
            _ => panic!("expected RenameCamera"),
        }
    }

    // -----------------------------------------------------------------------------------------
    // egui and AccessKit
    // -----------------------------------------------------------------------------------------

    struct Harness {
        ctx: egui::Context,
        state: AppState,
        cam: CameraView,
        action: Option<RowAction>,
        msgs: Vec<Msg>,
        row: egui::Rect,
        row_id: egui::Id,
        time: f64,
    }

    impl Harness {
        /// A harness whose state holds `cam` as its only camera.
        fn with(cam: CameraView) -> Self {
            let ctx = egui::Context::default();
            crate::i18n::install_fonts(&ctx);
            theme::install(&ctx);
            theme::set_mode(theme::ThemeMode::Dark);
            ctx.enable_accesskit();
            let (id, _) = lan_cam();
            let mut state = state_with(&[(&id, "placeholder")], false);
            state.cameras = vec![cam.clone()];
            Self {
                ctx,
                state,
                cam,
                action: None,
                msgs: Vec::new(),
                row: egui::Rect::NOTHING,
                row_id: egui::Id::NULL,
                time: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300.0, 500.0),
                )),
                time: Some(self.time),
                events,
                ..egui::RawInput::default()
            };
            let Self {
                state,
                cam,
                action,
                msgs,
                row,
                row_id,
                ..
            } = self;
            let mut out = self.ctx.run_ui(input, |ui| {
                msgs.extend(strip(ui, state, action));
                let resp = ui.allocate_response(egui::vec2(240.0, 46.0), egui::Sense::click());
                *row = resp.rect;
                *row_id = resp.id;
                msgs.extend(attach(ui, state, &resp, cam, action));
            });
            out.textures_delta.clear();
            out
        }

        fn settle(&mut self) -> egui::FullOutput {
            let mut out = self.frame(vec![]);
            for _ in 0..4 {
                out = self.frame(vec![]);
            }
            out
        }

        fn click_at(&mut self, at: egui::Pos2, button: egui::PointerButton) {
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![press(true)]);
            self.frame(vec![press(false)]);
            self.settle();
        }

        fn open_menu(&mut self) -> egui::FullOutput {
            self.settle();
            let at = self.row.center();
            self.click_at(at, egui::PointerButton::Secondary);
            self.settle()
        }

        fn click_node(&mut self, role: egui::accesskit::Role, label: &str) {
            let out = self.settle();
            let n = find(&out, role, label).unwrap_or_else(|| panic!("no {label:?} on screen"));
            let at = centre(n);
            self.click_at(at, egui::PointerButton::Primary);
        }
    }

    fn find<'a>(
        out: &'a egui::FullOutput,
        role: egui::accesskit::Role,
        label: &str,
    ) -> Option<&'a egui::accesskit::Node> {
        out.platform_output
            .accesskit_update
            .as_ref()?
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == role && n.label() == Some(label))
    }

    fn centre(n: &egui::accesskit::Node) -> egui::Pos2 {
        let r = n.bounds().expect("bounds");
        egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)
    }

    fn item(out: &egui::FullOutput, key: Key) -> Option<&egui::accesskit::Node> {
        find(out, egui::accesskit::Role::MenuItem, i18n::t(key))
    }

    #[test]
    fn a_right_click_on_a_lan_row_offers_rename_edit_and_remove() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        let out = h.open_menu();
        assert!(item(&out, Key::ShellRowRename).is_some(), "Rename");
        assert!(item(&out, Key::ShellRowEdit).is_some(), "Edit camera");
        assert!(item(&out, Key::ShellRowRemove).is_some(), "Remove camera");
        assert!(
            item(&out, Key::ListSetGroup).is_some(),
            "the group item stays"
        );
    }

    #[test]
    fn a_cloud_row_offers_only_the_group_item() {
        let mut h = Harness::with(cloud_cam());
        let out = h.open_menu();
        assert!(item(&out, Key::ListSetGroup).is_some());
        assert!(item(&out, Key::ShellRowRename).is_none());
        assert!(item(&out, Key::ShellRowEdit).is_none());
        assert!(item(&out, Key::ShellRowRemove).is_none());
    }

    #[test]
    fn shift_f10_on_a_focused_row_opens_the_menu() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.settle();
        let row_id = h.row_id;
        h.ctx.memory_mut(|m| m.request_focus(row_id));
        h.settle();
        assert!(
            h.ctx.memory(|m| m.has_focus(row_id)),
            "the row has the focus"
        );
        let f10 = |pressed| egui::Event::Key {
            key: egui::Key::F10,
            physical_key: Some(egui::Key::F10),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::SHIFT,
        };
        h.frame(vec![
            egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
            f10(true),
            f10(false),
        ]);
        h.frame(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
        let out = h.settle();
        assert!(
            item(&out, Key::ShellRowRename).is_some(),
            "the menu is open"
        );
    }

    #[test]
    fn edit_camera_opens_the_add_camera_dialog() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(egui::accesskit::Role::MenuItem, i18n::t(Key::ShellRowEdit));
        assert!(h.msgs.iter().any(|m| matches!(m, Msg::OpenAddCamera)));
    }

    #[test]
    fn rename_asks_for_the_name_and_saving_sends_edit_camera() {
        let (id, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(
            egui::accesskit::Role::MenuItem,
            i18n::t(Key::ShellRowRename),
        );
        assert!(
            matches!(h.action, Some(RowAction::Rename { .. })),
            "nothing is sent until the user saves"
        );
        assert!(h.msgs.is_empty());
        let out = h.settle();
        let label = i18n::shell_rename_label("Front door");
        assert!(
            find(&out, egui::accesskit::Role::TextInput, &label).is_some(),
            "a name field named {label:?}"
        );
        if let Some(RowAction::Rename { text, .. }) = h.action.as_mut() {
            *text = "Garage".to_owned();
        }
        h.click_node(egui::accesskit::Role::Button, i18n::t(Key::Save));
        match h.msgs.as_slice() {
            [Msg::RenameCamera { device, name }] => {
                assert_eq!(name, "Garage");
                assert_eq!(device, &id);
            }
            other => panic!("expected one RenameCamera, got {} messages", other.len()),
        }
        assert!(h.action.is_none(), "the strip closes");
    }

    #[test]
    fn cancelling_a_rename_sends_nothing() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(
            egui::accesskit::Role::MenuItem,
            i18n::t(Key::ShellRowRename),
        );
        h.click_node(egui::accesskit::Role::Button, i18n::cancel());
        assert!(h.msgs.is_empty());
        assert!(h.action.is_none());
    }

    #[test]
    fn remove_asks_first_and_confirming_sends_remove_camera() {
        let (id, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(
            egui::accesskit::Role::MenuItem,
            i18n::t(Key::ShellRowRemove),
        );
        assert!(matches!(h.action, Some(RowAction::Remove { .. })));
        assert!(h.msgs.is_empty(), "choosing Remove removes nothing yet");
        h.click_node(
            egui::accesskit::Role::Button,
            i18n::t(Key::ShellRemoveConfirm),
        );
        match h.msgs.as_slice() {
            [Msg::RemoveCamera(got)] => assert_eq!(*got, id),
            other => panic!("expected one RemoveCamera, got {} messages", other.len()),
        }
        assert!(h.action.is_none());
    }

    #[test]
    fn the_remove_question_is_the_shared_confirm_with_cancel_first() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(
            egui::accesskit::Role::MenuItem,
            i18n::t(Key::ShellRowRemove),
        );
        let out = h.settle();
        let x = |label: &str| {
            find(&out, egui::accesskit::Role::Button, label)
                .and_then(|n| n.bounds())
                .map(|r| r.x0)
                .unwrap_or_else(|| panic!("no {label:?} button"))
        };
        assert!(
            x(i18n::cancel()) < x(i18n::t(Key::ShellRemoveConfirm)),
            "Cancel comes before Remove"
        );
        let ask = i18n::shell_remove_ask(&h.state.display_name(&h.cam.id));
        let read_out = out
            .platform_output
            .accesskit_update
            .as_ref()
            .is_some_and(|u| {
                u.nodes.iter().any(|(_, n)| {
                    n.value() == Some(ask.as_str())
                        && n.live() == Some(egui::accesskit::Live::Polite)
                })
            });
        assert!(read_out, "the question is read out when it appears");
    }

    #[test]
    fn cancelling_a_remove_sends_nothing() {
        let (_, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.open_menu();
        h.click_node(
            egui::accesskit::Role::MenuItem,
            i18n::t(Key::ShellRowRemove),
        );
        h.click_node(egui::accesskit::Role::Button, i18n::cancel());
        assert!(h.msgs.is_empty());
        assert!(h.action.is_none());
    }

    #[test]
    fn a_pending_action_for_a_vanished_camera_is_dropped() {
        let (id, cam) = lan_cam();
        let mut h = Harness::with(cam);
        h.action = Some(RowAction::Remove { id, focus: false });
        h.state.cameras.clear();
        h.settle();
        assert!(h.action.is_none());
    }
}

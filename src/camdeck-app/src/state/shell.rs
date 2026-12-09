//! The window shell: dialogs, banners, the verification-code prompt and vendor names.

use camdeck_core::ids::{DeviceId, PresetId};

use super::effect::Effect;
use super::msg::Msg;
use super::{AppState, unrouted};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    /// Something the user asked for is done (saved, copied, signed in).
    Success,
    Warning,
    Error,
}

/// A message across the top of the window (config backup, read-only config, FFmpeg missing…).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub kind: BannerKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialog {
    Settings,
    About,
    /// The update dialog (ADR-0039): release notes, progress, "Install and restart".
    Update,
    AddCamera,
    Import,
    Bridges,
    VerifyCode(DeviceId),
    SavePreset {
        device: DeviceId,
        default_index: usize,
    },
    RenamePreset {
        device: DeviceId,
        preset: PresetId,
        initial: String,
    },
    PresetSchedule(DeviceId),
    /// The list group (room) of one camera.
    CameraGroup(DeviceId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dialogs {
    pub open: Option<Dialog>,
    /// The bridge whose card Accounts & bridges scrolls to and focuses when it opens, set by a
    /// bridge row in the sidebar. `None` focuses the first card.
    pub bridge_focus: Option<String>,
}

/// Opens and closes dialogs, shows and dismisses banners.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::OpenSettings => {
            state.notifications.open = false;
            let mut fx = open(state, Dialog::Settings);
            fx.push(Effect::ReadRunOnStartup);
            fx
        }
        Msg::OpenAbout => {
            state.notifications.open = false;
            open(state, Dialog::About)
        }
        Msg::OpenNotices => vec![Effect::OpenNotices],
        Msg::OpenAddCamera => {
            state.notifications.open = false;
            open(state, Dialog::AddCamera)
        }
        Msg::OpenImport => {
            state.notifications.open = false;
            open(state, Dialog::Import)
        }
        Msg::OpenBridges => {
            state.notifications.open = false;
            state.dialogs.bridge_focus = None;
            open(state, Dialog::Bridges)
        }
        Msg::OpenBridge(id) => {
            state.notifications.open = false;
            state.dialogs.bridge_focus = Some(id);
            open(state, Dialog::Bridges)
        }
        Msg::CloseDialog => {
            state.dialogs.open = None;
            // A sidebar row's target lasts one opening; the next one starts on the first card.
            state.dialogs.bridge_focus = None;
            Vec::new()
        }
        Msg::Banner(b) => {
            if !state.banners.contains(&b) {
                state.banners.push(b);
            }
            Vec::new()
        }
        Msg::FileSaved(text, path) => {
            state.saved_paths.remember(text.clone(), path);
            push_banner(state, BannerKind::Success, text);
            Vec::new()
        }
        Msg::OpenFolderOf(path) => crate::saved_folder::folder_effects(&path),
        Msg::DismissBanner(i) => {
            if i < state.banners.len() {
                state.banners.remove(i);
            }
            Vec::new()
        }
        Msg::ShellActivate => vec![Effect::ActivateWindow],
        Msg::Resumed => vec![Effect::ResumeAll],
        Msg::OpenVerifyCode(id) => open(state, Dialog::VerifyCode(id)),
        Msg::SubmitVerificationCode(id, secret) => {
            state.dialogs.open = None;
            vec![Effect::SetVerificationCode(id, secret)]
        }
        Msg::NamesUpdated(book) => {
            state.names = book;
            Vec::new()
        }
        other => unrouted(other),
    }
}

/// Adds a banner unless the same one is already showing.
pub(super) fn push_banner(state: &mut AppState, kind: BannerKind, text: String) {
    let b = Banner { kind, text };
    if !state.banners.contains(&b) {
        state.banners.push(b);
    }
}

pub(super) fn open(state: &mut AppState, d: Dialog) -> Vec<Effect> {
    state.dialogs.open = Some(d);
    Vec::new()
}

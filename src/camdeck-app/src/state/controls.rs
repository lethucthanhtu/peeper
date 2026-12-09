//! Camera controls: quick controls, camera settings, detection areas and maintenance.

use crate::cam_settings::{CamSettingsMsg, CamSettingsOut};
use crate::detection_area::{AreaMsg, AreaOut};
use crate::maintenance::{MaintMsg, MaintOut};

use crate::quick::{QuickMsg, QuickOut};

use super::effect::Effect;
use super::msg::Msg;
use super::shell::{Banner, BannerKind};
use super::{AppState, set_preset_area, unrouted};

/// Forwards control messages to their sub-reducers and turns the results into effects.
pub(super) fn reduce(state: &mut AppState, msg: Msg) -> Vec<Effect> {
    match msg {
        Msg::Quick(m) => {
            let known = match &m {
                QuickMsg::Open(id)
                | QuickMsg::Read(id, ..)
                | QuickMsg::Set(id, ..)
                | QuickMsg::Done(id, ..)
                | QuickMsg::SirenElapsed(id, ..) => state.camera(id).is_some(),
                QuickMsg::ConfirmSiren | QuickMsg::CancelSiren => true,
            };
            if !known {
                return Vec::new();
            }
            let out = state.quick.update(m);
            quick_effects(state, out)
        }
        Msg::CamSettings(m) => {
            let known = match &m {
                CamSettingsMsg::Open(id)
                | CamSettingsMsg::Read(id, ..)
                | CamSettingsMsg::Set(id, ..)
                | CamSettingsMsg::Done(id, ..) => state.camera(id).is_some(),
            };
            if !known {
                return Vec::new();
            }
            let out = state.cam_settings.update(m);
            cam_settings_effects(state, out)
        }
        Msg::Area(m) => {
            let known = match &m {
                AreaMsg::Toggle(id)
                | AreaMsg::Read(id, _)
                | AreaMsg::Edit(id)
                | AreaMsg::EditPreset { id, .. }
                | AreaMsg::Saved(id, ..) => state.camera(id).is_some(),
                AreaMsg::Paint { .. }
                | AreaMsg::Fill(_)
                | AreaMsg::Save
                | AreaMsg::Close
                | AreaMsg::Discard
                | AreaMsg::KeepEditing => true,
            };
            if !known {
                return Vec::new();
            }
            // The saved area of a preset comes from the config, not from the sender.
            let m = match m {
                AreaMsg::EditPreset { id, preset, .. } => {
                    let saved = state.preset_area(&id, &preset);
                    AreaMsg::EditPreset { id, preset, saved }
                }
                m => m,
            };
            let out = state.area.update(m);
            area_effects(state, out)
        }
        Msg::Maint(m) => {
            let known = match &m {
                MaintMsg::Open(id)
                | MaintMsg::Storage(id, _)
                | MaintMsg::RebootDone(id, _)
                | MaintMsg::Tick(id, _) => state.camera(id).is_some(),
                MaintMsg::Close
                | MaintMsg::AskReboot
                | MaintMsg::CancelReboot
                | MaintMsg::ConfirmReboot => true,
            };
            if !known {
                return Vec::new();
            }
            let out = state.maint.update(m);
            maint_effects(state, out)
        }
        other => unrouted(other),
    }
}

/// Turns what the quick-controls state asks for into effects (a failure becomes a banner).
pub(super) fn quick_effects(state: &mut AppState, out: Vec<QuickOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            QuickOut::Read(id, c) => fx.push(Effect::QuickRead(id, c)),
            QuickOut::Set(id, c, on, seq) => fx.push(Effect::QuickSet(id, c, on, seq)),
            QuickOut::WatchSiren(id, seq, d) => fx.push(Effect::QuickWatchSiren(id, seq, d)),
            QuickOut::Retry(id) => fx.push(Effect::RetryTile(id)),
            QuickOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

fn cam_settings_effects(state: &mut AppState, out: Vec<CamSettingsOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            CamSettingsOut::Read(id) => fx.push(Effect::CamSettingsRead(id)),
            CamSettingsOut::Set(id, key, val, seq) => {
                fx.push(Effect::CamSettingsSet(id, key, val, seq));
            }
            CamSettingsOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

pub(super) fn area_effects(state: &mut AppState, out: Vec<AreaOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            AreaOut::Read(id) => fx.push(Effect::AreaRead(id)),
            AreaOut::Set(id, area, seq) => fx.push(Effect::AreaSet(id, area, seq)),
            AreaOut::SetPreset(id, preset, area) => {
                fx.extend(set_preset_area(state, &id, &preset, Some(area)));
            }
        }
    }
    fx
}

fn maint_effects(state: &mut AppState, out: Vec<MaintOut>) -> Vec<Effect> {
    let mut fx = Vec::new();
    for o in out {
        match o {
            MaintOut::ReadStorage(id) => fx.push(Effect::MaintStorage(id)),
            MaintOut::Reboot(id) => fx.push(Effect::MaintReboot(id)),
            MaintOut::Schedule(id, seq, d) => fx.push(Effect::MaintSchedule(id, seq, d)),
            MaintOut::RetryTile(id) => fx.push(Effect::RetryTile(id)),
            MaintOut::Failed => push_quick_failed_banner(state),
        }
    }
    fx
}

fn push_quick_failed_banner(state: &mut AppState) {
    let b = Banner {
        kind: BannerKind::Error,
        text: crate::i18n::quick_failed().to_owned(),
    };
    if !state.banners.contains(&b) {
        state.banners.push(b);
    }
}

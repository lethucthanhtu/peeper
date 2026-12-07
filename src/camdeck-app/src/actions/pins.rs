//! The More-menu actions pinned to every camera's hover bar. The set is global and saved in
//! `[shortcuts] pinned` in pin order; an unset list means [`DEFAULT`] (the speaker). A pinned
//! button and a shortcut run the same action ([`super::dispatch::on_camera`]).

use camdeck_config::model::ShortcutsConfig;
use camdeck_core::caps::QuickControl;

use super::ActionId;

/// The pins of a config that never changed them: the speaker.
pub const DEFAULT: [ActionId; 1] = [ActionId::Mute];

/// The actions the More menu offers to pin, in menu order.
pub const PINNABLE: [ActionId; 9] = [
    ActionId::Mute,
    ActionId::QuickPrivacy,
    ActionId::QuickTracking,
    ActionId::QuickAlarmLight,
    ActionId::QuickImageFlip,
    ActionId::QuickStatusLed,
    ActionId::QuickSiren,
    ActionId::PresetSchedule,
    ActionId::DeviceSheet,
];

/// Whether `a` can be pinned.
pub fn pinnable(a: ActionId) -> bool {
    PINNABLE.contains(&a)
}

/// The pinned actions in pin order. Unknown, unpinnable and repeated ids are dropped, so a config
/// from a newer or hand-edited file still loads.
pub fn pinned(cfg: &ShortcutsConfig) -> Vec<ActionId> {
    let Some(ids) = &cfg.pinned else {
        return DEFAULT.to_vec();
    };
    let mut out = Vec::new();
    for a in ids.iter().filter_map(|id| ActionId::from_id(id)) {
        if pinnable(a) && !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// Whether `a` is pinned.
pub fn is_pinned(cfg: &ShortcutsConfig, a: ActionId) -> bool {
    pinned(cfg).contains(&a)
}

/// `cfg` with `a` pinned at the end, or unpinned when it was pinned. The saved list is edited as
/// it is, so ids this version does not know (from a newer Peeper) keep their place.
pub fn toggled(cfg: &ShortcutsConfig, a: ActionId) -> ShortcutsConfig {
    let mut list: Vec<String> = match &cfg.pinned {
        Some(ids) => ids.clone(),
        None => DEFAULT.iter().map(|a| a.id().to_string()).collect(),
    };
    if is_pinned(cfg, a) {
        list.retain(|id| ActionId::from_id(id) != Some(a));
    } else if pinnable(a) {
        list.push(a.id().to_string());
    }
    ShortcutsConfig {
        pinned: Some(list),
        ..cfg.clone()
    }
}

/// The pinnable action of a quick control, so the menu order follows [`QuickControl::ALL`].
pub fn of_quick(c: QuickControl) -> ActionId {
    ActionId::of_quick(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pinned: Option<&[&str]>) -> ShortcutsConfig {
        ShortcutsConfig {
            pinned: pinned.map(|p| p.iter().map(|s| s.to_string()).collect()),
            ..ShortcutsConfig::default()
        }
    }

    #[test]
    fn the_speaker_is_pinned_until_the_user_changes_the_pins() {
        assert_eq!(pinned(&cfg(None)), [ActionId::Mute]);
        assert!(pinned(&cfg(Some(&[]))).is_empty());
    }

    #[test]
    fn pins_keep_their_order_and_drop_what_cannot_be_pinned() {
        let c = cfg(Some(&[
            "camera.siren",
            "nope",
            "camera.mute",
            "view.fullscreen",
            "camera.siren",
        ]));
        assert_eq!(pinned(&c), [ActionId::QuickSiren, ActionId::Mute]);
    }

    #[test]
    fn toggling_appends_and_removes() {
        let c = toggled(&cfg(None), ActionId::DeviceSheet);
        assert_eq!(pinned(&c), [ActionId::Mute, ActionId::DeviceSheet]);
        assert!(is_pinned(&c, ActionId::DeviceSheet));
        let c = toggled(&c, ActionId::Mute);
        assert_eq!(pinned(&c), [ActionId::DeviceSheet]);
        assert_eq!(
            c.pinned.as_deref(),
            Some(&["camera.device_sheet".to_string()][..])
        );
        // Unpinning the last pin keeps an empty list, not the default.
        let c = toggled(&c, ActionId::DeviceSheet);
        assert!(pinned(&c).is_empty());
        // Actions that are not in the menu are not pinned.
        assert!(pinned(&toggled(&c, ActionId::Fullscreen)).is_empty());
    }

    #[test]
    fn toggling_keeps_the_ids_this_version_does_not_know() {
        let c = cfg(Some(&["camera.future", "camera.mute"]));
        let c = toggled(&c, ActionId::DeviceSheet);
        assert_eq!(
            c.pinned.as_deref(),
            Some(&["camera.future", "camera.mute", "camera.device_sheet"].map(String::from)[..])
        );
        let c = toggled(&c, ActionId::Mute);
        assert_eq!(
            c.pinned.as_deref(),
            Some(&["camera.future", "camera.device_sheet"].map(String::from)[..])
        );
    }

    #[test]
    fn every_quick_control_can_be_pinned() {
        for c in QuickControl::ALL {
            assert!(pinnable(of_quick(c)));
        }
    }
}
